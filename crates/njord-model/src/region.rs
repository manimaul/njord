//! `GET /v1/regions`: the mobile region archive manifest.

use geojson::{GeoJson, Geometry};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// The store products a region is sold as: an entry's `product` in the manifest, and a region's
/// `product` in `regionExports`.
///
/// Njord reports it and never acts on it. A key issuer gives the key of a licensed region's
/// archive to a purchase of one of [`product_ids`](Self::product_ids), and a client offers the
/// region for sale under them (`docs/CHART_ACCESS_CONTROL.md`, "The manifest: `product`").
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct RegionProduct {
    /// What a client shows as the name of the purchase.
    pub title: String,
    /// What a client shows to describe the purchase.
    pub description: String,
    /// The store products that open the region. A valid configuration lists at least one, and
    /// no key twice.
    pub product_ids: Vec<RegionProductId>,
}

/// One store product that opens a region, with its terms.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct RegionProductId {
    /// The store product id, the same string in every store the product is sold in.
    pub key: String,
    /// How many days after a subscription period of this product ends an installed copy of the
    /// region stays usable.
    pub ttl_grace_days: u32,
}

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
    /// The store products the region is sold as, as configured. `null` for a region with none.
    /// Like `restricted` it is the region's configuration, so it is known before the first
    /// export.
    #[serde(default)]
    pub product: Option<RegionProduct>,
}
