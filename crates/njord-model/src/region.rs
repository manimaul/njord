//! `GET /v1/regions`: the mobile region archive manifest.

use geojson::{GeoJson, Geometry};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// One configured region. The archive fields (`archive`, `archiveSize`, `archiveSha256`,
/// `createdAt` and `producerCodes`) stay `null` until the region has been exported.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct RegionManifestEntry {
    pub name: String,
    pub description: String,
    /// WKT of the region polygon.
    pub coverage: String,
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub coverage_geo: GeoJson,
    /// Always a `Point`.
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<Object>))]
    pub label_point: Option<Geometry>,
    pub archive: Option<String>,
    #[serde(default)]
    pub archive_size: Option<i64>,
    #[serde(default)]
    pub archive_sha256: Option<String>,
    #[serde(default, with = "crate::instant::option")]
    pub created_at: Option<Timestamp>,
    /// Whether the region is a licensed one: it includes restricted (license-encumbered)
    /// charts, and every tile of its archive is encrypted. This is the region's configuration,
    /// so it is known before the first export.
    pub restricted: bool,
    /// The IHO producer codes (`DSID_AGEN`) of every chart drawn into a tile of the listed
    /// archive, ascending, unrestricted producers included. A seller calculates licensing usage
    /// from it. `null` for an archive written before the codes were recorded.
    #[serde(default)]
    pub producer_codes: Option<Vec<i32>>,
}
