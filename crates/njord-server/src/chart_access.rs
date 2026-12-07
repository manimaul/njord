//! What a request may see of the restricted charts.
//!
//! A restricted chart is license-encumbered: its producer is not one of the server's
//! `unRestrictedProducers`, and its features are served only to a request that is entitled to
//! them. [`ChartAccess`] is that entitlement, read from the request. The tile route asks it
//! whether the restricted charts in one tile may be drawn, and the feature route whether the
//! request is the admin's. Design: `docs/CHART_ACCESS_CONTROL.md`.
//!
//! There are two entitlements. The admin's signature opens every restricted chart everywhere.
//! A region token ([`crate::region_token`]) opens the restricted charts in the tiles that the
//! licensed regions it names lie in, and nowhere else: online, a region is a place.

use std::convert::Infallible;
use std::sync::Arc;

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use geo::Intersects;
use geo_types::Geometry;
use njord_geo::TILE_SYSTEM;

use crate::config::ChartsConfig;
use crate::handlers::has_admin_signature;
use crate::region_token;
use crate::state::AppState;
use crate::tile_encoder::TileXyz;

/// A licensed region as the tile route knows it: a configured region flagged `restricted`
/// (`RegionExportConfig::is_licensed`), with its coverage parsed once.
#[derive(Clone, Debug, PartialEq)]
pub struct LicensedRegion {
    /// The region's configured name, which a token names it by.
    pub name: String,
    /// The region's coverage, in WGS 84 longitude and latitude.
    pub coverage: Geometry,
}

impl LicensedRegion {
    /// The licensed regions of `config`, each with its coverage parsed from WKT.
    ///
    /// # Errors
    ///
    /// Returns the name of the first licensed region whose coverage does not parse. Such a
    /// region must stop the server at startup: a token for it would silently grant nothing.
    pub fn all(config: &ChartsConfig) -> Result<Vec<LicensedRegion>, String> {
        config
            .region_exports
            .iter()
            .filter(|region| region.is_licensed())
            .map(|region| {
                crate::regions::wkt_geometry(&region.coverage)
                    .map(|coverage| LicensedRegion {
                        name: region.name.clone(),
                        coverage,
                    })
                    .ok_or_else(|| region.name.clone())
            })
            .collect()
    }
}

/// What a request may see of the restricted charts.
///
/// An extractor that never rejects: the routes that take it are public, so a request with no
/// entitlement, or with a malformed or expired one, is served the public data instead of an
/// error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChartAccess {
    /// The request carries a valid admin signature (the `signature` query parameter, verified
    /// as [`crate::handlers::Signed`] verifies it): it may see every restricted chart.
    Admin,
    /// The licensed regions the request is entitled to, by region name: the entries of a valid
    /// region token (`Authorization: Bearer`) that have not expired and name a licensed region
    /// this server is configured with. Empty for a request with no token, or with one that does
    /// not verify.
    Regions(Vec<String>),
}

impl ChartAccess {
    /// Whether the request may see the restricted charts in tile `t`.
    ///
    /// True for the admin in every tile. For a token, true when the tile's envelope intersects
    /// the coverage of a region it grants, a shared boundary included. That is the envelope the
    /// tile encoder finds a tile's charts with, so a region's token opens exactly the tiles the
    /// region's archive holds: at low zoom a tile is wide, and it shows restricted charts well
    /// beyond the region's polygon, as the archive tile of that coordinate does.
    pub fn sees_restricted_in(&self, state: &AppState, t: TileXyz) -> bool {
        match self {
            ChartAccess::Admin => true,
            ChartAccess::Regions(granted) if granted.is_empty() => false,
            ChartAccess::Regions(granted) => {
                let tile = TILE_SYSTEM.create_tile_clip_polygon(t.x, t.y, t.z, 0);
                state.licensed_regions.iter().any(|region| {
                    granted.contains(&region.name) && region.coverage.intersects(&tile)
                })
            }
        }
    }

    /// Whether the request carries a valid admin signature.
    pub fn is_admin(&self) -> bool {
        matches!(self, ChartAccess::Admin)
    }
}

impl FromRequestParts<Arc<AppState>> for ChartAccess {
    type Rejection = Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, Infallible> {
        if has_admin_signature(parts, state) {
            return Ok(ChartAccess::Admin);
        }
        let config = &state.config;
        let now = jiff::Timestamp::now().as_second() as f64;
        let granted = region_token::bearer(&parts.headers)
            .map(|token| {
                region_token::regions(
                    token,
                    &config.chart_access_jwt_secrets,
                    config.chart_access_jwt_issuer.as_deref(),
                    now,
                )
            })
            .unwrap_or_default()
            .into_iter()
            .filter(|name| state.licensed_regions.iter().any(|r| &r.name == name))
            .collect();
        Ok(ChartAccess::Regions(granted))
    }
}
