//! Features: `/v1/feature/…` and `/v1/geojson`.

use serde::{Deserialize, Serialize};

use crate::JsonObject;
use crate::chart::Chart;
use geojson::GeoJson;

/// `GET /v1/feature/lnam/{lnam}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct FeatureRecord {
    pub id: i64,
    pub layer: String,
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub props: JsonObject,
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub geom: GeoJson,
    #[serde(rename = "chart_name")]
    pub chart_name: String,
    pub zoom_min: i32,
    pub zoom_max: i32,
}

/// `GET /v1/feature/layer/{layer}?start_id=`: one page, resumed from `last_id`.
///
/// `items` holds a restricted chart's features only for a request with a valid admin signature.
/// The two totals count the whole layer, not the page, and are the same for every request, so a
/// client can tell how many features were left out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct LayerQueryResultPage {
    pub last_id: i64,
    pub items: Vec<LayerQueryResult>,
    /// The layer's features in unrestricted charts.
    pub total_unrestricted: i64,
    /// The layer's features in restricted charts.
    pub total_restricted: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct LayerQueryResult {
    pub id: i64,
    pub lat: f64,
    pub lng: f64,
    pub zoom: f32,
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub props: JsonObject,
    pub chart_name: String,
    pub geom_type: String,
}

/// A feature inserted by `POST /v1/geojson?chart_name=&layer_name=`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FeatureInsert {
    pub layer_name: String,
    pub chart: Chart,
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub geo: GeoJson,
}

/// A `{"first": …, "second": …}` pair.
///
/// `POST /v1/geojson` responds with `Pair<i32, FeatureInsert>`: the rows inserted, and the insert.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Pair<A, B> {
    pub first: A,
    pub second: B,
}
