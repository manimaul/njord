//! The names of the seas and lands in a tile (`njord_symbology::layers::area_name`).
//!
//! An area goes on in other tiles and on other charts, and all of it is one thing with one name. [`read`] gets
//! what has the names that are in the tile, as far around it as the places in the tile depend on, and [`place`]
//! finds them ([`place_names`]).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use geo_types::{Coord, Geometry, Point, Rect};
use njord_db::{ChartInfo, Db, WholeFeature};
use njord_geo::geometry::envelope;
use njord_geo::{NAME_REACH, NamedObject, TILE_SYSTEM, place_names, seen_around};
use njord_model::JsonObject;
use njord_model::style::Anchor;
use njord_symbology::WaterBelow;
use njord_symbology::layers::area_name::{self, AreaName};

use crate::dangers::{self, Dangers, Hidden, Kind, SYMBOL};
use crate::tile_encoder::{Symbology, TileError, TileXyz, eligible, multi_polygon, symbolized};

/// How many zooms deeper than its own a tile is stretched and still has as many names as a tile of that zoom.
const NAME_ZOOMS: u32 = 3;
/// How far beyond a tile, in screen pixels, a name in it can hide a danger.
pub(crate) const DANGER_REACH: f64 = 180.0;

/// What a tile draws of the classes with names.
#[derive(Default)]
pub(crate) struct InTile {
    pub(crate) names: BTreeSet<AreaName>,
    /// The charts of the areas and points that have them.
    pub(crate) charts: BTreeSet<String>,
}

/// The areas and points around a tile that have one of the names in it.
pub(crate) struct Named {
    features: Vec<WholeFeature>,
    /// Those that are drawn, smallest scale first.
    charts: Vec<ChartInfo>,
}

/// Reads what [`place`] needs for tile `t`; `None` when there are no names in it.
///
/// Restricted charts are among it only with `include_restricted`. Without it their areas give no name, and do not
/// cover those of the charts under them.
///
/// # Errors
///
/// Returns [`TileError`] when a query fails.
pub(crate) async fn read(
    db: &Db,
    t: TileXyz,
    drawn: &InTile,
    include_restricted: bool,
) -> Result<Option<Named>, TileError> {
    if drawn.names.is_empty() {
        return Ok(None);
    }
    let reach = (NAME_REACH * PIXELS) as i32;
    let around = Geometry::Polygon(TILE_SYSTEM.create_tile_clip_polygon(t.x, t.y, t.z, reach));
    let Some(window) = envelope(&around) else {
        return Ok(None);
    };
    let mut charts = db.find_chart_info(&around).await?;
    charts.retain(|c| eligible(c, t.z, include_restricted));
    // A chart that is hidden by others costs as much to read as one that is not.
    let coverages: Vec<&Geometry> = charts.iter().map(|c| &c.covr).collect();
    let seen = seen_around(&coverages, (t.x, t.y, t.z));
    let of_charts: Vec<&str> = std::iter::zip(&charts, seen)
        .filter(|(c, seen)| *seen || drawn.charts.contains(&c.name))
        .map(|(c, _)| c.name.as_str())
        .collect();
    let texts: BTreeSet<&str> = drawn.names.iter().map(|n| n.text.as_str()).collect();
    let texts: Vec<&str> = texts.into_iter().collect();
    let features = db
        .find_named_features(window, &of_charts, &area_name::CLASSES, &texts, t.z as i32)
        .await?;
    Ok(Some(Named { features, charts }))
}

/// Tile pixels to a screen pixel.
const PIXELS: f64 = 8.0;

/// The points with the names in tile `t`: the props of each and its place in tile pixels.
///
/// `drawn` is what [`read`] got. `taken` are boxes in tile pixels that something else has, such as the signs of the
/// tile, which a name goes around where it can. `drawn_dangers` are the places in tile pixels of the dangers with a
/// symbol that the tile draws, and `dangers` those around it too.
///
/// No name hides such a symbol. One goes around them, or has the side on which it hides none, or waits for a zoom at
/// which there is one.
///
/// # Errors
///
/// Returns [`TileError`] when a prop cannot be encoded.
pub(crate) fn place(
    symbology: &Arc<Symbology>,
    named: Named,
    drawn: &InTile,
    mut taken: Vec<Rect>,
    dangers: &Dangers,
    drawn_dangers: &[(Coord, Kind)],
    t: TileXyz,
) -> Result<Vec<(JsonObject, Point)>, TileError> {
    // Every tile has to see the objects in the same order.
    let rank: HashMap<&str, usize> = named
        .charts
        .iter()
        .enumerate()
        .map(|(i, c)| (c.name.as_str(), i))
        .collect();
    let mut members = Vec::new();
    let mut shown: BTreeMap<&AreaName, usize> = BTreeMap::new();
    for whole in &named.features {
        let (Some(chart), Some(geometry)) = (
            rank.get(whole.chart.as_str()),
            whole.feature.geometry.as_ref(),
        ) else {
            continue;
        };
        let props = symbolized(symbology, &whole.feature, WaterBelow::default())?;
        let name = AreaName::of(&whole.feature.layer, &props);
        if let Some(name) = name.and_then(|n| drawn.names.get(&n)) {
            let next = shown.len();
            let name = *shown.entry(name).or_insert(next);
            members.push((*chart, whole, geometry, name, props));
        }
    }
    members.sort_by_key(|(chart, whole, ..)| (*chart, whole.id));
    let mut sizes = vec![[0.0; 2]; shown.len()];
    for (.., name, props) in &members {
        let text = props.get("OBJNAM").and_then(|v| v.as_str());
        sizes[*name] = area_name::size(text.unwrap_or_default());
    }
    let objects: Vec<NamedObject> = members
        .iter()
        .map(|(chart, _, geometry, name, _)| NamedObject {
            name: *name,
            chart: *chart,
            geometry,
        })
        .collect();
    let coverages: Vec<&Geometry> = named.charts.iter().map(|c| &c.covr).collect();
    let tile = (t.x, t.y, t.z);
    let areas: Vec<_> = named
        .charts
        .iter()
        .map(|c| Some((envelope(&c.covr)?, multi_polygon(&c.covr)?)))
        .collect();
    let charts = std::iter::zip(&named.charts, &areas);
    let charts: Vec<_> = charts.map(|(c, a)| (c.name.as_str(), a.as_ref())).collect();
    let mut seen = dangers.seen(&charts);
    let corner = dangers::corner(t);
    for (at, kind) in drawn_dangers {
        seen.add(corner + *at, *kind);
    }
    taken.extend(seen.boxes(t));
    let places = place_names(&objects, &coverages, &sizes, &taken, NAME_ZOOMS, tile);
    Ok(places
        .into_iter()
        .filter_map(|p| {
            let (_, whole, _, _, props) = &members[p.object];
            let mut props = props.clone();
            props.insert("NAME".into(), whole.chart.clone().into());
            let text = props.get("OBJNAM").and_then(|v| v.as_str())?;
            let sides = area_name::sides(text, p.room);
            let near = seen.near(corner + p.at, DANGER_REACH);
            let (zooms, only) = (p.zooms..=NAME_ZOOMS).find_map(|zooms| {
                let is_free =
                    |text| near.under(text, corner + p.at, zooms, SYMBOL) == Hidden::default();
                if sides.own.iter().all(|(_, text)| is_free(*text)) {
                    return Some((zooms, Vec::new()));
                }
                let all = sides.own.iter().chain(&sides.others);
                let free = all.filter(|(_, text)| is_free(*text));
                let only: Vec<Anchor> = free.map(|(side, _)| *side).take(2).collect();
                (!only.is_empty()).then_some((zooms, only))
            })?;
            let point = area_name::point(&whole.feature.layer, props, p.room, &only, t.z, zooms)?;
            Some((point, Point(p.at)))
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    use geo_types::{Coord, coord};
    use njord_db::ChartFeature;
    use njord_symbology::layers::label;
    use njord_symbology::{ColorLibrary, LayerFactory, SymbologyConfig};
    use serde_json::json;

    const TILE: TileXyz = TileXyz {
        z: 12,
        x: 650,
        y: 1420,
    };

    /// The area between two corners, in screen pixels from the top left of [`TILE`].
    fn area(from: [f64; 2], to: [f64; 2]) -> Geometry {
        let tile = TILE_SYSTEM.create_tile_clip_polygon(TILE.x, TILE.y, TILE.z, 0);
        let bounds = envelope(&Geometry::Polygon(tile)).unwrap();
        let at = |[x, y]: [f64; 2]| -> Coord {
            let part = coord! { x: x / 512.0 * bounds.width(), y: y / 512.0 * bounds.height() };
            coord! { x: bounds.min().x + part.x, y: bounds.max().y - part.y }
        };
        Rect::new(at(from), at(to)).to_polygon().into()
    }

    fn chart(name: &str, covr: Geometry) -> ChartInfo {
        ChartInfo {
            name: name.into(),
            scale: 10_000,
            zoom: 12,
            covr,
            restricted: false,
            producer: None,
        }
    }

    fn feature(id: i64, chart: &str, layer: &str, name: &str, geometry: Geometry) -> WholeFeature {
        WholeFeature {
            id,
            chart: chart.into(),
            feature: ChartFeature {
                layer: layer.into(),
                props: json!({"OBJNAM": name}).as_object().unwrap().clone(),
                geometry: Some(geometry),
                associated_layer_names: Vec::new(),
                below_scale: false,
            },
        }
    }

    /// The names placed now, and not later: the class, the name and the chart of each, with its place.
    fn placed(named: Named, taken: &[Rect]) -> Vec<([String; 3], Point)> {
        let now = all_placed(named, taken, &[]).into_iter();
        let now = now.filter(|(p, _)| !p.contains_key("_SZ"));
        now.map(|(p, at)| {
            assert!(!p.contains_key(label::Label::Name.prop()));
            let text = |key: &str| p[key].as_str().unwrap().to_owned();
            ([text("_CL"), text("OBJNAM"), text("NAME")], at)
        })
        .collect()
    }

    /// The names placed for any zoom, with `dangers` in tile pixels.
    fn all_placed(
        named: Named,
        taken: &[Rect],
        dangers: &[(Coord, Kind)],
    ) -> Vec<(JsonObject, Point)> {
        let symbology = Arc::new(Symbology {
            layers: LayerFactory::new(SymbologyConfig::default(), ColorLibrary::default()),
            enumerated: HashSet::new(),
        });
        let names = named
            .features
            .iter()
            .filter_map(|f| AreaName::of(&f.feature.layer, &f.feature.props))
            .collect();
        let drawn = InTile {
            names,
            charts: BTreeSet::new(),
        };
        let (none, taken) = (Dangers::default(), taken.to_vec());
        place(&symbology, named, &drawn, taken, &none, dangers, TILE).unwrap()
    }

    fn everywhere() -> Geometry {
        area([-900.0, -900.0], [900.0, 900.0])
    }

    /// An island on two charts, and once more as a region, has one name. The bay named after it has its own.
    #[test]
    fn an_island_has_one_name_and_its_bay_another() {
        let charts = vec![
            chart("LARGE", area([256.0, 0.0], [512.0, 512.0])),
            chart("SMALL", everywhere()),
        ];
        let island = area([100.0, 100.0], [500.0, 300.0]);
        let features = vec![
            feature(1, "SMALL", "LNDARE", "Reef Island", island.clone()),
            feature(2, "LARGE", "LNDARE", "REEF ISLAND", island.clone()),
            feature(3, "LARGE", "LNDRGN", "Reef Island", island),
            feature(
                4,
                "LARGE",
                "SEAARE",
                "Reef Island",
                area([300.0, 350.0], [400.0, 450.0]),
            ),
        ];
        let mut found = placed(Named { features, charts }, &[]);
        found.sort_by_key(|(text, _)| text.clone());
        let texts: Vec<&str> = found.iter().map(|(text, _)| text[0].as_str()).collect();
        assert_eq!(texts, ["LNDARE", "SEAARE"], "{found:?}");
    }

    /// A chart that is not drawn has no part in it: an area of it gives no place, and what it would cover is seen.
    #[test]
    fn a_chart_that_is_not_drawn_has_no_part() {
        let bay = area([100.0, 100.0], [300.0, 300.0]);
        let features = || {
            vec![
                feature(1, "PUBLIC", "SEAARE", "Bay", bay.clone()),
                feature(2, "RESTRICTED", "SEAARE", "Bay", bay.clone()),
            ]
        };
        let public = || chart("PUBLIC", everywhere());
        let both = Named {
            features: features(),
            charts: vec![chart("RESTRICTED", bay.clone()), public()],
        };
        assert_eq!(placed(both, &[])[0].0[2], "RESTRICTED");
        let one = Named {
            features: features(),
            charts: vec![public()],
        };
        let found = placed(one, &[]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0[2], "PUBLIC");
    }

    /// A name has the sides at which it hides no danger. With one at each it waits for a zoom at which they are farther
    /// away, and with one on its place it has none.
    #[test]
    fn a_name_hides_no_danger() {
        // A point, which has one place.
        let at = envelope(&area([256.0, 256.0], [256.0, 256.0])).unwrap();
        let named = || Named {
            features: vec![feature(
                1,
                "ONE",
                "LNDRGN",
                "Reef",
                Geometry::Point(Point(at.min())),
            )],
            charts: vec![chart("ONE", everywhere())],
        };
        let free = all_placed(named(), &[], &[]);
        let now = |found: &[(JsonObject, Point)]| {
            let now: Vec<_> = found
                .iter()
                .filter(|(p, _)| !p.contains_key("_SZ"))
                .cloned()
                .collect();
            now.first().map(|(p, _)| p.get("_SD").cloned())
        };
        assert_eq!(now(&free), Some(None));
        let place = free[0].1.0;
        let danger = |x: f64, y: f64, kind| (place + coord! { x: x * 8.0, y: y * 8.0 }, kind);
        for kind in [Kind::Hazard, Kind::Pile] {
            // To the right and the left: above and below are left.
            let beside = [danger(25.0, 0.0, kind), danger(-25.0, 0.0, kind)];
            let only = now(&all_placed(named(), &[], &beside)).unwrap().unwrap();
            let sides = [only.as_i64().unwrap() % 10, only.as_i64().unwrap() / 10];
            assert_eq!(sides, [4, 5], "{kind:?}");
            let around: Vec<_> = [-22.0, 0.0, 22.0]
                .into_iter()
                .flat_map(|x| [-16.0, 0.0, 16.0].map(|y| danger(x, y, kind)))
                .filter(|(at, _)| *at != place)
                .collect();
            let found = all_placed(named(), &[], &around);
            assert_eq!(now(&found), None, "{kind:?}");
            assert_eq!(found[0].0["_SZ"], 13, "{kind:?}");
        }
    }

    #[test]
    fn a_name_goes_around_a_sign() {
        let named = || Named {
            features: vec![feature(
                1,
                "ONE",
                "SEAARE",
                "Sound",
                area([56.0, 56.0], [456.0, 456.0]),
            )],
            charts: vec![chart("ONE", everywhere())],
        };
        let free = placed(named(), &[])[0].1;
        let half = coord! { x: 160.0, y: 160.0 };
        let sign = Rect::new(free.0 - half, free.0 + half);
        let moved = placed(named(), &[sign])[0].1;
        let away = moved.0 - free.0;
        assert!(away.y.abs() > 160.0 || away.x.abs() > 160.0, "{away:?}");
    }
}
