//! GDAL fields to JSON props, plus the derived props ingest relies on: `METERS` on soundings,
//! `MINZ`/`MAXZ` next to `SCAMIN`/`SCAMAX`, and `QUAPOS`, the quality of the position.

use std::collections::HashMap;

use njord_model::JsonObject;
use serde_json::Value;

use crate::ogr::{Dataset, FeatureRef, Geometry, Layer};
use njord_geo::tile_system::{TILE_SYSTEM, TWEAK_ZOOM_TO_SCALE_BY};

/// One feature as ingest inserts it: GDAL-mapped props and the geometry as read.
#[derive(Clone, Debug)]
pub struct Feature {
    /// Every set, non-null field in GDAL field order (strings and dates as strings, booleans,
    /// numbers, arrays), with:
    /// - `METERS` first on `SOUNDG` features: the sounding's Z;
    /// - `MINZ` just before `SCAMIN` and `MAXZ` just before `SCAMAX`: the scale's zoom at the
    ///   centre latitude of the feature's envelope (0 without a geometry);
    /// - `QUAPOS` last, when part of the feature's position is of low accuracy: the value of the first
    ///   such part. S-57 keeps it on the spatial primitives (nodes and edges) a feature is made of. An area
    ///   has it only when it is a hazard, because the edges of any other area are lines of their own.
    ///
    /// The fields that link a feature to its primitives are left out.
    pub props: JsonObject,
    /// The geometry as GDAL read it, unrepaired; `None` for a feature without one.
    pub geometry: Option<Geometry>,
}

/// GDAL's fields for the primitives a feature is made of, one entry per primitive in each.
const LINKAGES: [&str; 5] = ["NAME_RCNM", "NAME_RCID", "ORNT", "USAG", "MASK"];

/// The primitives of low positional accuracy: record name and record id to `QUAPOS`.
///
/// Those are the values 2 (unsurveyed) to 9 (estimated), which is S-52's division too (`QUAPNT02`,
/// Presentation Library 4.0, Part I, §13.2.8).
#[derive(Default)]
pub(crate) struct PositionQuality(HashMap<(i32, i32), i32>);

impl PositionQuality {
    pub(crate) fn read(dataset: &Dataset) -> PositionQuality {
        let mut quality = HashMap::new();
        for name in ["IsolatedNode", "ConnectedNode", "Edge"] {
            let Some(mut layer) = dataset.layer(name) else {
                continue;
            };
            let low = layer.map_features(|f| {
                let (mut record, mut id, mut quapos) = (None, None, None);
                for field in f.fields() {
                    match field.name.as_str() {
                        "RCNM" => record = int_value(&field.value),
                        "RCID" => id = int_value(&field.value),
                        "QUAPOS" => quapos = int_value(&field.value),
                        _ => {}
                    }
                }
                let quapos = quapos.filter(|q| (2..=9).contains(q))?;
                Some(((record?, id?), quapos))
            });
            quality.extend(low.into_iter().flatten());
        }
        PositionQuality(quality)
    }

    /// The first low quality among the primitives with these record names and ids.
    fn of(&self, records: &Value, ids: &Value) -> Option<i32> {
        let (records, ids) = (records.as_array()?, ids.as_array()?);
        records
            .iter()
            .zip(ids)
            .find_map(|(r, i)| self.0.get(&(int_value(r)?, int_value(i)?)).copied())
    }
}

pub(crate) fn read_layer(
    layer: &mut Layer<'_>,
    name: &str,
    positions: &PositionQuality,
) -> Vec<Feature> {
    let is_sounding = name == "SOUNDG";
    let is_hazard_area_class = matches!(name, "OBSTRN" | "WRECKS");
    layer.map_features(|f| {
        let (mut feature, [records, ids]) = read(&f, is_sounding);
        // PRIM 3 is an area.
        let is_area = feature.props.get("PRIM").and_then(int_value) == Some(3);
        if (!is_area || is_hazard_area_class)
            && let Some(quapos) = positions.of(&records, &ids)
        {
            feature.props.insert("QUAPOS".into(), quapos.into());
        }
        feature
    })
}

/// A feature without `QUAPOS`, and the record names and ids of its primitives.
fn read(f: &FeatureRef<'_>, is_sounding: bool) -> (Feature, [Value; 2]) {
    let geometry = f.geometry();
    let mut props = JsonObject::new();
    if is_sounding && let Some(g) = &geometry {
        props.insert("METERS".into(), Value::from(g.first_z()));
    }
    let latitude = || {
        geometry.as_ref().map_or(0.0, |g| {
            let e = g.envelope();
            (e.south + e.north) / 2.0
        })
    };
    let mut primitives = [Value::Null, Value::Null];
    for field in f.fields() {
        if let Some(i) = LINKAGES.iter().position(|l| *l == field.name) {
            if let Some(link) = primitives.get_mut(i) {
                *link = field.value;
            }
            continue;
        }
        let zoom_key = match field.name.as_str() {
            "SCAMIN" => Some("MINZ"),
            "SCAMAX" => Some("MAXZ"),
            _ => None,
        };
        if let Some(key) = zoom_key
            && let Some(scale) = int_value(&field.value)
        {
            let zoom =
                TILE_SYSTEM.scale_to_zoom_int(f64::from(scale), latitude(), TWEAK_ZOOM_TO_SCALE_BY);
            props.insert(key.into(), Value::from(zoom));
        }
        props.insert(field.name, field.value);
    }
    (Feature { props, geometry }, primitives)
}

/// A JSON primitive's content parsed as an `i32`, so `12`, `"12"` and `"+12"` give 12 while
/// `12.0`, `true` and out-of-range values give `None`.
pub(crate) fn int_value(v: &Value) -> Option<i32> {
    match v {
        Value::Number(n) if !n.is_f64() => n.as_i64().and_then(|i| i32::try_from(i).ok()),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}
