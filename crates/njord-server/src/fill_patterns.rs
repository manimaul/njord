//! Which areas in a tile are filled with their pattern, and which are too small for it and have a single symbol
//! ([`area_pattern`]).
//!
//! The whole area decides, not the cut of it in one tile, so that two tiles never draw one area in two ways.

use std::collections::HashMap;

use geo_types::Geometry;
use njord_db::{ChartFeature, Db};
use njord_geo::geometry::envelope;
use njord_geo::{FillPattern, TILE_SYSTEM};
use njord_model::IndexMap;
use njord_symbology::layers::area_pattern;

use crate::tile_encoder::TileXyz;

/// The features of charts, by the name of the chart.
type Features = IndexMap<String, Vec<ChartFeature>>;

/// Whole geometries, by the name of their chart, their layer and their `LNAM`.
type Whole = HashMap<(String, String, String), Geometry>;

/// The whole of each area among the `features` of tile `t` that the edge of the tile cuts.
///
/// Only what the tile serves is looked up, so a chart its viewer may not see has no part in it.
///
/// # Errors
///
/// As [`Db::find_whole_geometries`], which is asked once, and only if there is such an area.
pub async fn cut_areas(db: &Db, t: TileXyz, features: &Features) -> njord_db::Result<Whole> {
    let (mut charts, mut lnams) = (Vec::new(), Vec::new());
    for (chart, features) in features {
        let before = lnams.len();
        let cut = features.iter().filter(|f| is_area(f) && is_cut(f, t));
        lnams.extend(cut.filter_map(lnam));
        if lnams.len() > before {
            charts.push(chart.clone());
        }
    }
    db.find_whole_geometries(&charts, &area_pattern::CLASSES, &lnams)
        .await
}

/// Marks the areas among the `features` of tile `t` that are large enough at its zoom to show their pattern.
///
/// `whole` is what [`cut_areas`] found. An area that is not in it is judged by the part in the tile.
pub fn mark(t: TileXyz, features: &mut Features, whole: &Whole) {
    for (chart, features) in features {
        for feature in features.iter_mut().filter(|f| is_area(f)) {
            let area = lnam(feature)
                .and_then(|lnam| whole.get(&(chart.clone(), feature.layer.clone(), lnam)))
                .or(feature.geometry.as_ref());
            let shows = match (area, area_pattern::spacing(&feature.layer)) {
                (Some(area), Some(spacing)) => FillPattern {
                    motif: spacing.symbol,
                    column: spacing.column,
                    row: spacing.row,
                    shift: spacing.shift,
                }
                .shows_in(area, t.z),
                _ => false,
            };
            if shows {
                area_pattern::mark(&mut feature.props);
            }
        }
    }
}

/// The `LNAM` of a feature, which names it within its chart and layer.
fn lnam(feature: &ChartFeature) -> Option<String> {
    Some(feature.props.get("LNAM")?.as_str()?.to_owned())
}

/// Whether a feature is an area of a class with a pattern.
fn is_area(feature: &ChartFeature) -> bool {
    area_pattern::CLASSES.contains(&feature.layer.as_str())
        && matches!(
            feature.geometry,
            Some(Geometry::Polygon(_) | Geometry::MultiPolygon(_))
        )
}

/// Whether a feature read for tile `t` ends where the reading did, and so may go on beyond it.
fn is_cut(feature: &ChartFeature, t: TileXyz) -> bool {
    // A little less than what is read for the tile, which reaches 15 pixels beyond it.
    let read = TILE_SYSTEM.create_tile_clip_polygon(t.x, t.y, t.z, 14);
    let (Some(area), Some(read)) = (
        feature.geometry.as_ref().and_then(envelope),
        envelope(&Geometry::Polygon(read)),
    ) else {
        return false;
    };
    area.min().x <= read.min().x
        || area.min().y <= read.min().y
        || area.max().x >= read.max().x
        || area.max().y >= read.max().y
}

#[cfg(test)]
mod tests {
    use super::*;
    use geo_types::Rect;
    use njord_geo::geometry::intersection;
    use njord_model::JsonObject;

    const Z: u32 = 12;

    /// An area of the class `MARCUL` around the edge between the two tiles of [`TILES`], in screen pixels to each
    /// side of it, and `height` pixels high.
    fn farm(left: f64, right: f64, height: f64) -> Geometry {
        let degrees = 360.0 / (512.0 * f64::from(Z).exp2());
        let lat = -100.0 * degrees;
        Geometry::Polygon(
            Rect::new(
                (-left * degrees, lat - height * degrees),
                (right * degrees, lat),
            )
            .to_polygon(),
        )
    }

    /// The tiles left and right of the meridian of Greenwich, south of the equator.
    fn tiles() -> [TileXyz; 2] {
        let middle = 1 << (Z - 1);
        [middle - 1, middle].map(|x| TileXyz { z: Z, x, y: middle })
    }

    fn features(geometry: Geometry) -> Features {
        let mut props = JsonObject::new();
        props.insert("LNAM".into(), "1".into());
        let feature = ChartFeature {
            layer: "MARCUL".into(),
            props,
            geometry: Some(geometry),
            associated_layer_names: Vec::new(),
            below_scale: false,
        };
        [("A".to_owned(), vec![feature])].into_iter().collect()
    }

    /// Whether the area is marked in each of the tiles, which read no more of it than their own part.
    fn marked(area: &Geometry) -> [bool; 2] {
        let key = ["A", "MARCUL", "1"].map(str::to_owned);
        let whole = Whole::from([(key.into(), area.clone())]);
        tiles().map(|t| {
            let read = TILE_SYSTEM.create_tile_clip_polygon(t.x, t.y, t.z, 15);
            let mut in_tile = features(intersection(area, &read.into()));
            assert!(is_cut(&in_tile["A"][0], t));
            mark(t, &mut in_tile, &whole);
            in_tile["A"][0].props.contains_key("_AP")
        })
    }

    /// The part in the left tile is too small for the pattern by itself.
    #[test]
    fn both_tiles_agree_on_an_area_between_them() {
        assert_eq!(marked(&farm(10.0, 190.0, 100.0)), [true, true]);
        assert_eq!(marked(&farm(10.0, 10.0, 10.0)), [false, false]);
    }

    #[test]
    fn an_area_inside_a_tile_is_judged_as_it_was_read() {
        let t = tiles()[1];
        let mut in_tile = features(farm(-100.0, 300.0, 100.0));
        assert!(!is_cut(&in_tile["A"][0], t));
        mark(t, &mut in_tile, &Whole::new());
        assert!(in_tile["A"][0].props.contains_key("_AP"));
    }

    /// Neither an area without an `LNAM` nor one the database no longer has is an error.
    #[test]
    fn an_area_that_was_not_found_is_judged_by_its_part_in_the_tile() {
        let t = tiles()[1];
        let read = TILE_SYSTEM.create_tile_clip_polygon(t.x, t.y, t.z, 15);
        let part = intersection(&farm(10.0, 300.0, 100.0), &read.into());
        for named in [true, false] {
            let mut in_tile = features(part.clone());
            if !named {
                in_tile["A"][0].props.shift_remove("LNAM");
            }
            assert!(is_cut(&in_tile["A"][0], t));
            mark(t, &mut in_tile, &Whole::new());
            assert!(in_tile["A"][0].props.contains_key("_AP"));
        }
    }
}
