//! The chart feature the layerables symbolize, and its symbology prop setters.

use njord_model::{Color, JsonObject, Sprite};
use serde_json::Value;

/// The prop with the symbol of a wreck, rock or obstruction for which `SY` has another, that of the released
/// MX Mariner apps: their bundled style cannot write a depth into the symbol for a danger of known depth.
pub const CURRENT_SYMBOL: &str = "_SY";

/// The geometry primitive of a feature, as the fixtures name it (`geometry_type`).
///
/// Only a rule that draws lines and areas differently reads it, such as
/// [`Obstrn`](crate::layers::obstrn::Obstrn)'s.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GeometryType {
    Point,
    MultiPoint,
    LineString,
    MultiLineString,
    Polygon,
    MultiPolygon,
    GeometryCollection,
}

impl GeometryType {
    pub fn is_point(self) -> bool {
        matches!(self, GeometryType::Point | GeometryType::MultiPoint)
    }

    pub fn is_line(self) -> bool {
        matches!(
            self,
            GeometryType::LineString | GeometryType::MultiLineString
        )
    }

    /// Parses the fixtures' upper-case OGR names (`POINT`, `LINESTRING`, …); `NONE` and anything
    /// unknown is `None`.
    pub fn from_fixture_name(name: &str) -> Option<GeometryType> {
        Some(match name {
            "POINT" => GeometryType::Point,
            "MULTIPOINT" => GeometryType::MultiPoint,
            "LINESTRING" => GeometryType::LineString,
            "MULTILINESTRING" => GeometryType::MultiLineString,
            "POLYGON" => GeometryType::Polygon,
            "MULTIPOLYGON" => GeometryType::MultiPolygon,
            "GEOMETRYCOLLECTION" => GeometryType::GeometryCollection,
            _ => return None,
        })
    }
}

/// The water a feature lies in, as the depth areas of its chart state it.
///
/// Only the hazards (OBSTRN, UWTROC and WRECKS) read it, to tell an isolated danger from a hazard
/// in water that is shallow anyway ([`is_isolated_danger`](crate::isolated_danger::is_isolated_danger)).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WaterBelow {
    /// DRVAL1, the shallowest depth in meters, of every depth area (DEPARE) and dredged area
    /// (DRGARE) the feature lies in. An area that states none is left out.
    pub shallowest_depths: Vec<f32>,
    /// Whether the feature lies in an unsurveyed area (UNSARE).
    pub unsurveyed: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChartFeature {
    /// The S-57 object class acronym (`BOYLAT`), which selects the layerable by key.
    pub layer: String,
    /// The geometry, which decides nothing but how a hazard is drawn; `None` for a feature without
    /// one, which no tile holds.
    pub geometry_type: Option<GeometryType>,
    /// S-57 attributes as GDAL maps them; [`Layerable::pre_tile_encode`](crate::Layerable::pre_tile_encode)
    /// adds the symbology props in place, and insertion order is kept.
    pub props: JsonObject,
    /// The object classes of the features that share this feature's position, looked up by the
    /// database when the tile is built. Only TOPMAR reads
    /// it, to tell a floating platform (a buoy) from a rigid one (a beacon); the fixtures call it
    /// `assoc`.
    pub associated_layer_names: Vec<String>,
    /// The water under the feature, found when the tile is built; empty for a feature that is not
    /// a hazard.
    pub water_below: WaterBelow,
}

impl ChartFeature {
    pub fn new(layer: impl Into<String>, props: JsonObject) -> Self {
        ChartFeature {
            layer: layer.into(),
            props,
            ..Default::default()
        }
    }

    fn set(&mut self, key: impl Into<String>, value: impl Into<Value>) {
        self.props.insert(key.into(), value.into());
    }

    /// Sets `EA`, which keeps [`area_layer_with_point_symbol`](crate::LayerBuilder::area_layer_with_point_symbol)
    /// off an area and [`line_layer_with_point_symbol`](crate::LayerBuilder::line_layer_with_point_symbol)
    /// off a line.
    pub fn exclude_area_point_symbol(&mut self) {
        self.set("EA", true);
    }

    /// Sets the point symbol, `SY`.
    pub fn point_symbol(&mut self, symbol: Sprite) {
        self.set("SY", symbol.as_str());
    }

    /// Gives the feature another symbol for the released MX Mariner apps, whose bundled style reads `SY` alone.
    ///
    /// The one it has, which [`Symbol::Current`](crate::Symbol::Current) draws, goes to [`CURRENT_SYMBOL`]. That
    /// prop is left out when the two are the same.
    pub fn symbol_of_released_apps(&mut self, symbol: Sprite) {
        let current = self.props.insert("SY".into(), symbol.as_str().into());
        if let Some(current) = current.filter(|s| s != symbol.as_str()) {
            self.set(CURRENT_SYMBOL, current);
        }
    }

    /// Sets the numbered point symbol `SY<num>`, for a feature with more than one.
    pub fn point_symbol_n(&mut self, symbol: Sprite, num: i32) {
        self.set(format!("SY{num}"), symbol.as_str());
    }

    /// Sets the area fill pattern, `AP`.
    pub fn area_pattern(&mut self, pattern: Sprite) {
        self.set("AP", pattern.as_str());
    }

    /// Sets the area fill colour, `AC`.
    pub fn area_color(&mut self, color: Color) {
        self.set("AC", color.as_str());
    }

    /// Sets the line pattern, `LP`.
    pub fn line_pattern(&mut self, pattern: Sprite) {
        self.set("LP", pattern.as_str());
    }

    /// Sets the line colour, `LC`.
    pub fn line_color(&mut self, color: Color) {
        self.set("LC", color.as_str());
    }
}
