//! `GET /v1/tile/{z}/{x}/{y}[?info=true]`: the vector tiles.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

use super::{private, query_param, vary_authorization, web, with_content_type};
use crate::chart_access::ChartAccess;
use crate::state::AppState;
use crate::tile_encoder::{self, TileXyz};

/// The highest zoom served.
pub const MAX_ZOOM: i32 = 24;

/// The vector tile (`application/protobuf`), or with `info=true` (case-insensitive) its chart
/// features as JSON.
///
/// - Coordinates that are not all integers fall through to the web app ([`web::fallback`]), as
///   for a path no route matches.
/// - `0 ≤ z ≤` [`MAX_ZOOM`] and `0 ≤ x, y < 2^z` are checked first; anything else is an empty
///   400, with nothing encoded or cached.
/// - A restricted chart's features are in the tile, and in `info`, only for a request that may
///   see restricted charts there ([`ChartAccess`]): one with a valid admin signature, or with a
///   region token (`Authorization: Bearer`) for a licensed region the tile lies in. Any other
///   request, a malformed or expired signature or token included, gets the public tile and
///   never a 401. A response that holds restricted charts carries `Cache-Control: private`.
/// - Every tile and `info` response carries `Vary: Authorization`: the public tile and a token
///   holder's have the same URL, so a cache must not serve one for the other.
/// - With `useTileCache` on and `debugTile` off, a tile is served from and stored in the tile
///   cache, in the variant the request may see; `info` never touches it.
/// - A database failure is an empty 500 and nothing is cached, rather than a tile missing the
///   failed query's features.
#[utoipa::path(get, path = "/v1/tile/{z}/{x}/{y}", tag = "tiles", operation_id = "tile",
    summary = "One vector tile",
    description = "The Mapbox Vector Tile of the chart and base map features in the tile, or with \
`info=true` those features as JSON. Non-integer coordinates fall through to the web app. A \
restricted chart contributes its `PLY` outline alone unless the request carries a valid admin \
`signature`, or a region token (`Authorization: Bearer`) for a licensed region the tile lies in; \
an invalid one of either is ignored, never refused.",
    params(
        ("z" = u32, Path, example = 14, description = "Zoom, 0 to 30"),
        ("x" = u32, Path, example = 2619, description = "Column, 0 to 2^z - 1"),
        ("y" = u32, Path, example = 5779, description = "Row (XYZ scheme), 0 to 2^z - 1"),
        ("info" = Option<bool>, Query, description = "`true` for the tile's chart features as JSON instead of the tile")),
    responses(
        (status = 200, description = "The tile, or with `info=true` its features",
            content(
                (crate::openapi::Binary = "application/protobuf"),
                (Vec<njord_model::ChartFeatureInfo> = "application/json"))),
        (status = 400, description = "Coordinates out of range"),
        (status = 500, description = "Database failure")),
    security((), ("admin_signature" = []), ("region_token" = [])))]
pub async fn tile(
    access: ChartAccess,
    State(state): State<Arc<AppState>>,
    Path((z, x, y)): Path<(String, String, String)>,
    Query(query): Query<Vec<(String, String)>>,
    request: Request,
) -> Response {
    let (Ok(z), Ok(x), Ok(y)) = (z.parse::<i32>(), x.parse::<i32>(), y.parse::<i32>()) else {
        return web::fallback(State(state), request.uri().clone()).await;
    };
    if !(0..=MAX_ZOOM).contains(&z)
        || !(0..1i64 << z).contains(&(x as i64))
        || !(0..1i64 << z).contains(&(y as i64))
    {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let t = TileXyz {
        z: z as u32,
        x: x as i64,
        y: y as i64,
    };
    let include_restricted = access.sees_restricted_in(&state, t);
    // What the tile holds depends on the request's token, so every answer varies by it; one made
    // with restricted charts is for this requester alone.
    let served = |response: Response| {
        let response = vary_authorization(response);
        if include_restricted {
            private(response)
        } else {
            response
        }
    };
    let info = query_param(&query, "info").is_some_and(|v| v.eq_ignore_ascii_case("true"));
    if info {
        let features =
            tile_encoder::info(&state.db, state.symbology.clone(), t, include_restricted).await;
        return match features {
            Ok(features) => served(Json(features).into_response()),
            Err(e) => {
                tracing::error!("tile info {z}/{x}/{y}: {e}");
                vary_authorization(StatusCode::INTERNAL_SERVER_ERROR.into_response())
            }
        };
    }
    let cached = state.config.use_tile_cache && !state.config.debug_tile;
    if cached && let Some(bytes) = state.tile_cache.get(z, x, y, include_restricted).await {
        return served(with_content_type("application/protobuf", bytes));
    }
    match tile_encoder::tile(
        &state.db,
        state.symbology.clone(),
        t,
        state.config.debug_tile,
        include_restricted,
    )
    .await
    {
        Ok(bytes) => {
            if cached {
                state
                    .tile_cache
                    .put(z, x, y, include_restricted, &bytes)
                    .await;
            }
            served(with_content_type("application/protobuf", bytes))
        }
        Err(e) => {
            tracing::error!("tile {z}/{x}/{y}: {e}");
            vary_authorization(StatusCode::INTERNAL_SERVER_ERROR.into_response())
        }
    }
}
