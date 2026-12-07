//! `GET /v1/feature/{by}/{arg}`: feature lookup by layer (`layer/{layer}?start_id=`) or by
//! `LNAM` (`lnam/{lnam}`).

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

use super::{private, query_param};
use crate::chart_access::ChartAccess;
use crate::state::AppState;

/// Looks a feature up by layer or by `LNAM`, as `by` says.
///
/// - `layer/{layer}`: the next page of the layer's feature positions after id `start_id`
///   (default and fallback 0), with the layer's totals of features in unrestricted and in
///   restricted charts; an unknown layer is an empty page.
/// - `lnam/{lnam}`: the feature with that `LNAM`.
///
/// The route is public, and a restricted chart's features are left out of both lookups unless
/// the request carries a valid admin signature ([`ChartAccess::is_admin`]). A malformed or
/// expired signature is answered as no signature, never with a 401. A response made for the
/// admin carries `Cache-Control: private`.
///
/// Anything else, an unknown LNAM, an LNAM only restricted charts carry (for a request that is
/// not the admin's) or a database failure is an empty 404.
#[utoipa::path(get, path = "/v1/feature/{by}/{arg}", tag = "charts", operation_id = "feature",
    summary = "Look a feature up by layer or by LNAM",
    description = "`layer/{layer}`: the next page of the layer's feature positions after `start_id` \
(an unknown layer is an empty page), with the layer's totals of features in unrestricted and in \
restricted charts. `lnam/{lnam}`: the feature with that `LNAM`. A restricted chart's features are \
left out of both unless the request carries a valid admin `signature`; an invalid one is ignored, \
never refused.",
    params(
        ("by" = String, Path, example = "layer", description = "`layer` or `lnam`"),
        ("arg" = String, Path, example = "DEPARE", description = "The layer name, or the `LNAM`"),
        ("start_id" = Option<i64>, Query, description = "For `layer`: the previous page's `lastId`; 0 when absent or invalid")),
    responses(
        (status = 200, description = "The page, or the feature", body = crate::openapi::FeatureLookup),
        (status = 404, description = "`by` unknown, no such `LNAM`, or a database failure")),
    security((), ("admin_signature" = [])))]
pub async fn feature(
    access: ChartAccess,
    State(state): State<Arc<AppState>>,
    Path((by, arg)): Path<(String, String)>,
    Query(query): Query<Vec<(String, String)>>,
) -> Response {
    let not_found = || StatusCode::NOT_FOUND.into_response();
    let include_restricted = access.is_admin();
    // A response made for the admin may hold restricted charts' features.
    let served = |response: Response| {
        if include_restricted {
            private(response)
        } else {
            response
        }
    };
    match by.as_str() {
        "layer" => {
            let start_id = query_param(&query, "start_id")
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(0);
            let page = state
                .db
                .find_layer_positions_page(&arg, start_id, include_restricted)
                .await;
            match page {
                Ok(page) => served(Json(page).into_response()),
                Err(e) => {
                    tracing::error!("feature layer {arg}: {e}");
                    not_found()
                }
            }
        }
        "lnam" => match state.db.find_feature(&arg, include_restricted).await {
            Ok(Some(record)) => served(Json(record).into_response()),
            Ok(None) => not_found(),
            Err(e) => {
                tracing::error!("feature lnam {arg}: {e}");
                not_found()
            }
        },
        _ => not_found(),
    }
}
