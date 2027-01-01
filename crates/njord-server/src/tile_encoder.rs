//! Tile assembly: chart and base map features from `njord-db`, styled by `njord-symbology` and
//! clipped and MVT-encoded by `njord-geo`.
//!
//! [`tile`] serves `/v1/tile/{z}/{x}/{y}`, [`info`] its `?info=true` variant and
//! [`archive_tile`] the region archives; the golden tiles are in `testdata/geo/tiles/`.
//!
//! For tile `z`/`x`/`y`, with `include` starting as the tile grown by 15 pixels:
//! 1. The charts whose coverage intersects the (unexpanded) tile, smallest scale first, and the
//!    features of those that are eligible, clipped by the database to the box of `include`. A
//!    chart is eligible with `0 ≤ zoom ≤ z`, and a restricted chart only when the caller says
//!    restricted charts may be drawn (`include_restricted`, see `docs/CHART_ACCESS_CONTROL.md`).
//! 2. Per chart: if it is eligible and `include` is not yet empty, each feature gets the
//!    symbology props (`pre_tile_encode`; a hazard's depend on the chart's depth areas under it,
//!    see `njord_symbology::isolated_danger`), its dates as numbers
//!    (`njord_symbology::validity`), the prop filter and `NAME` = the chart, and its geometry
//!    intersected with `include` (LIGHTS are not intersected, so a light keeps its full sector
//!    geometry); a valid non-empty result is encoded. A hazard below its own minimum zoom is left
//!    out unless it is an isolated danger. The chart's safety contour, which no feature
//!    holds, is built from its depth areas and encoded the same way into layer `SAFCON`
//!    ([`safety_contour`]). Then `include` loses the chart's coverage,
//!    so a smaller-scale chart drawn later never paints over a larger-scale one. Every
//!    intersecting chart, eligible or not, contributes its coverage boundary to layer `PLY`,
//!    with the prop `restricted` saying whether the chart is a restricted one.
//!    An area that ends at the edge of its chart, or of a larger-scale one, has its real limits as lines
//!    of the layer `LIMIT`, which the style outlines it by (`njord_symbology::layers::limit`).
//!    Where an area of the tile has a sign, such as a lane's arrow or the symbol of a restriction, the
//!    places of the signs are added as points of the layer `SIGN` ([`add_signs`]). The clearances, names and
//!    symbols that a line or area has once, wherever tiles and charts cut it, are points of the layer `LABEL`
//!    ([`labels`](crate::labels)), and so are the names of seas and lands ([`area_names`]). Both are kept off the
//!    dangers around, as far as they can be ([`dangers`]).
//! 3. Where `include` is still not empty, the Natural Earth base features of the zoom's scale
//!    inside it (not in `info` mode).
//!
//! `info` mode returns the chart features instead, as WGS-84 GeoJSON before the pixel transform.
//! Geometry runs on the blocking pool; the database queries in between are async.
//!
//! Geometry runs on `geo`, not GEOS, so tiles differ from the golden fixtures in known ways:
//! boolean operations snap to a grid (about 1e-9 of the extent), rings may start at another
//! vertex, and repair keeps only polygons. The golden tile tests tolerate exactly these.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

use geo::LinesIter;
use geo_types::{Coord, Geometry, Line, MultiPolygon, Point, Polygon, Rect, coord};
use njord_db::{ChartFeature as DbFeature, ChartInfo, Db};
use njord_geo::geometry::{
    borders as borders_between, boundary, difference, envelope, intersection, is_empty, is_valid,
    lies_in, outline_without, shared_edges, to_tile_pixels,
};
use njord_geo::{
    DirectedArea, PLACEMENT_REACH, SymbolAreas, TILE_SYSTEM, VectorTileEncoder, filter_props,
    find_base_map_scale, place_symbols,
};
use njord_model::{ChartFeatureInfo, IndexMap, JsonObject, Sprite};
use njord_symbology::feature::CURRENT_SYMBOL;
use njord_symbology::layers::label;
use njord_symbology::layers::limit;
use njord_symbology::layers::sign::{self, Sign};
use njord_symbology::layers::soundg;
use njord_symbology::validity::add_validity;
use njord_symbology::{ChartFeature, GeometryType, LayerFactory, WaterBelow, float_value};
use serde_json::Value;

use crate::area_names::{self, InTile};
use crate::dangers::{self, Kind};
use crate::fill_patterns;
use crate::labels;

/// What the encoder reads besides the database: the style rules and the prop filter's input.
pub struct Symbology {
    pub layers: LayerFactory,
    /// S-57 attribute acronyms of type `E` (enumerated), for the prop filter.
    pub enumerated: HashSet<String>,
}

/// A tile address: zoom `z`, column `x` and row `y`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TileXyz {
    pub z: u32,
    pub x: i64,
    pub y: i64,
}

/// Why a tile could not be assembled.
#[derive(Debug)]
pub enum TileError {
    /// A database query failed.
    Db(njord_db::Error),
    /// A feature prop held a JSON object, which the prop filter cannot encode.
    Props(njord_geo::UnexpectedObject),
    /// A blocking geometry task panicked or was cancelled.
    Join(tokio::task::JoinError),
}

impl fmt::Display for TileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TileError::Db(e) => write!(f, "{e}"),
            TileError::Props(e) => write!(f, "{e}"),
            TileError::Join(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for TileError {}

impl From<njord_db::Error> for TileError {
    fn from(e: njord_db::Error) -> Self {
        TileError::Db(e)
    }
}

impl From<tokio::task::JoinError> for TileError {
    fn from(e: tokio::task::JoinError) -> Self {
        TileError::Join(e)
    }
}

/// Encodes tile `t`: the charts, the base map where no chart covers it and, when `debug` is set,
/// a debug overlay naming the tile.
///
/// Restricted charts are drawn only with `include_restricted`. Without it a restricted chart
/// contributes its `PLY` outline alone, and the public charts and base map beneath it show.
///
/// # Errors
///
/// Returns [`TileError`] when a query fails, a prop cannot be encoded or a blocking task fails.
pub async fn tile(
    db: &Db,
    symbology: Arc<Symbology>,
    t: TileXyz,
    debug: bool,
    include_restricted: bool,
) -> Result<Vec<u8>, TileError> {
    let (encoder, _) = assemble(db, symbology, t, debug, false, include_restricted).await?;
    Ok(tokio::task::spawn_blocking(move || encoder.encode()).await?)
}

/// One tile of a region archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveTile {
    /// The encoded vector tile.
    pub bytes: Vec<u8>,
    /// The IHO producer codes (`DSID_AGEN`) of the charts that have a feature in the tile. A
    /// chart without a producer code adds nothing. The archive's manifest entry reports the
    /// union over its tiles, from which a seller calculates licensing usage.
    pub producers: BTreeSet<i32>,
}

/// Encodes tile `t` for a region archive, or `None` when it would be empty.
///
/// A chart region gets the live tile and the `WORLD` region (`base_map_only`) the base map alone.
/// A tile with no content beyond the `PLY` coverage outline is `None`, which is what keeps an
/// archive sparse. Restricted charts are drawn only with `include_restricted`, which is whether
/// the region is a licensed one. The tile comes with the producer codes of the charts drawn
/// into it, which may be charts from beyond the region: a tile draws every chart in its bounds.
///
/// # Errors
///
/// As [`tile`].
pub async fn archive_tile(
    db: &Db,
    symbology: Arc<Symbology>,
    t: TileXyz,
    base_map_only: bool,
    include_restricted: bool,
) -> Result<Option<ArchiveTile>, TileError> {
    let (encoder, producers) =
        assemble(db, symbology, t, false, base_map_only, include_restricted).await?;
    Ok(tokio::task::spawn_blocking(move || {
        encoder.has_features(&["PLY"]).then(|| ArchiveTile {
            bytes: encoder.encode(),
            producers,
        })
    })
    .await?)
}

/// Charts (unless `base_map_only`), then the base map where no chart covers the tile, then the
/// debug overlay. Returns the encoder and the producer codes of the charts drawn.
async fn assemble(
    db: &Db,
    symbology: Arc<Symbology>,
    t: TileXyz,
    debug: bool,
    base_map_only: bool,
    include_restricted: bool,
) -> Result<(VectorTileEncoder, BTreeSet<i32>), TileError> {
    let (mut encoder, include, producers) = if base_map_only {
        let include = MultiPolygon(vec![
            TILE_SYSTEM.create_tile_clip_polygon(t.x, t.y, t.z, 15),
        ]);
        (VectorTileEncoder::new(), include, BTreeSet::new())
    } else {
        let mut charts = chart_inputs(db, t, include_restricted).await?;
        let whole = fill_patterns::cut_areas(db, t, &charts.features).await?;
        let sym = symbology.clone();
        let mut drawn = tokio::task::spawn_blocking(move || {
            fill_patterns::mark(t, &mut charts.features, &whole);
            add_charts(&sym, t, charts, false)
        })
        .await??;
        let safety_depth = f64::from(symbology.layers.cx.config.safety_depth);
        let (areas, labels, named, dangers) = tokio::try_join!(
            async {
                if drawn.has_signs {
                    sign_inputs(db, t, include_restricted).await.map(Some)
                } else {
                    Ok(None)
                }
            },
            async {
                if drawn.has_labels {
                    let found = labels::find(db, symbology.clone(), t, include_restricted);
                    found.await.map(Some)
                } else {
                    Ok(None)
                }
            },
            area_names::read(db, t, &drawn.names, include_restricted),
            async {
                let (reach, deepest) = if drawn.has_labels {
                    (labels::DANGER_REACH, Some(safety_depth))
                } else if !drawn.names.names.is_empty() {
                    (area_names::DANGER_REACH, None)
                } else {
                    return Ok(dangers::Dangers::default());
                };
                dangers::read(db, t, reach, deepest, include_restricted).await
            },
        )?;
        let sym = symbology.clone();
        drawn = tokio::task::spawn_blocking(move || {
            let labels = labels.map_or_else(Vec::new, |found| labels::place(found, &dangers, t));
            let signs = match areas {
                Some(areas) => add_signs(&sym, t, areas, &labels, &mut drawn.encoder)?,
                None => Vec::new(),
            };
            let names = match named {
                Some(named) => {
                    let symbols = drawn_dangers(&drawn.encoder);
                    area_names::place(&sym, named, &drawn.names, signs, &dangers, &symbols, t)?
                }
                None => Vec::new(),
            };
            for (props, at) in labels.into_iter().chain(names) {
                drawn
                    .encoder
                    .add_feature(label::LAYER, &props, &Geometry::Point(at));
            }
            Ok::<_, TileError>(drawn)
        })
        .await??;
        (drawn.encoder, drawn.include, drawn.producers)
    };
    let base = if is_empty(&Geometry::MultiPolygon(include.clone())) {
        Vec::new()
    } else {
        let include = Geometry::MultiPolygon(include);
        db.find_base_features(find_base_map_scale(t.z), &include)
            .await?
    };
    tokio::task::spawn_blocking(move || {
        render_base_map(&symbology, t, &mut encoder, base)?;
        if debug {
            let mut props = JsonObject::new();
            props.insert("DMSG".into(), format!("{}, {}, {}", t.z, t.x, t.y).into());
            encoder.add_debug_envelope("DEBUG", &props);
        }
        Ok::<_, TileError>((encoder, producers))
    })
    .await?
}

/// Lists the chart features tile `t` would draw, in WGS-84, without base map or `PLY`
/// (`?info=true`). With the same `include_restricted`, these are the features of exactly the
/// charts [`tile`] draws.
///
/// # Errors
///
/// As [`tile`].
pub async fn info(
    db: &Db,
    symbology: Arc<Symbology>,
    t: TileXyz,
    include_restricted: bool,
) -> Result<Vec<ChartFeatureInfo>, TileError> {
    let charts = chart_inputs(db, t, include_restricted).await?;
    let drawn =
        tokio::task::spawn_blocking(move || add_charts(&symbology, t, charts, true)).await??;
    Ok(drawn.infos)
}

/// The charts whose coverage intersects a tile, and the features of those that are drawn.
struct ChartInputs {
    charts: Vec<ChartInfo>,
    features: IndexMap<String, Vec<DbFeature>>,
    /// Whether restricted charts are drawn. Carried here so [`add_charts`] draws exactly the
    /// charts whose features [`chart_inputs`] fetched.
    include_restricted: bool,
}

async fn chart_inputs(
    db: &Db,
    t: TileXyz,
    include_restricted: bool,
) -> Result<ChartInputs, TileError> {
    let envelope = Geometry::Polygon(TILE_SYSTEM.create_tile_clip_polygon(t.x, t.y, t.z, 0));
    let include = Geometry::Polygon(TILE_SYSTEM.create_tile_clip_polygon(t.x, t.y, t.z, 15));
    let charts = db.find_chart_info(&envelope).await?;
    let eligible: Vec<String> = charts
        .iter()
        .filter(|c| eligible(c, t.z, include_restricted))
        .map(|c| c.name.clone())
        .collect();
    let features = db
        .find_all_chart_features_4326(&include, &eligible, t.z as i32)
        .await?;
    Ok(ChartInputs {
        charts,
        features,
        include_restricted,
    })
}

/// The areas in and around tile `t` that can have a sign, as far as the signs in it depend on them.
async fn sign_inputs(
    db: &Db,
    t: TileXyz,
    include_restricted: bool,
) -> Result<ChartInputs, TileError> {
    let around = Geometry::Polygon(sign_window(t));
    let mut charts = db.find_chart_info(&around).await?;
    charts.retain(|c| eligible(c, t.z, include_restricted));
    let names: Vec<String> = charts.iter().map(|c| c.name.clone()).collect();
    let features = db
        .find_layers_features_4326(&around, &names, &sign::CLASSES, t.z as i32)
        .await?;
    Ok(ChartInputs {
        charts,
        features,
        include_restricted,
    })
}

fn sign_window(t: TileXyz) -> Polygon {
    TILE_SYSTEM.create_tile_clip_polygon(t.x, t.y, t.z, PLACEMENT_REACH)
}

/// Whether `chart` is drawn at zoom `z`: `0 ≤ chart.zoom ≤ z`, and the chart is unrestricted
/// or `include_restricted` is set.
///
/// A restricted chart that is not drawn must not claim its coverage either, or the tile would
/// have a hole where the smaller-scale public charts and the base map should show. That is why
/// [`add_charts`] subtracts a chart's coverage under this same test.
pub(crate) fn eligible(chart: &ChartInfo, z: u32, include_restricted: bool) -> bool {
    chart.zoom >= 0 && chart.zoom as i64 <= z as i64 && (include_restricted || !chart.restricted)
}

/// What [`add_charts`] drew.
struct Assembled {
    encoder: VectorTileEncoder,
    /// The part of the tile no chart claimed, for the base map.
    include: MultiPolygon,
    /// The features drawn, in `info` mode.
    infos: Vec<ChartFeatureInfo>,
    /// The producer codes of the charts that have a feature in the tile.
    producers: BTreeSet<i32>,
    /// Whether an area with a sign is among the features.
    has_signs: bool,
    /// Whether a line or area with a label is among the features.
    has_labels: bool,
    /// The names of the seas and lands among them.
    names: InTile,
}

fn add_charts(
    symbology: &Symbology,
    t: TileXyz,
    mut inputs: ChartInputs,
    info: bool,
) -> Result<Assembled, TileError> {
    let mut encoder = VectorTileEncoder::new();
    let mut include = MultiPolygon(vec![
        TILE_SYSTEM.create_tile_clip_polygon(t.x, t.y, t.z, 15),
    ]);
    let mut infos = Vec::new();
    let mut producers = BTreeSet::new();
    let mut has_signs = false;
    let mut has_labels = false;
    let mut names = InTile::default();
    let tile = include.clone();
    let tolerance = CUT_TOLERANCE * 360.0 / f64::from(t.z).exp2();
    for chart in &inputs.charts {
        if !is_empty(&Geometry::MultiPolygon(include.clone()))
            && eligible(chart, t.z, inputs.include_restricted)
        {
            let features = inputs.features.swap_remove(&chart.name).unwrap_or_default();
            let cuts = if info {
                Vec::new()
            } else {
                cuts(&tile, &include, &chart.covr, tolerance)
            };
            let mut waters = waters_below(&features);
            let contour = (!info)
                .then(|| safety_contour(&features, symbology.layers.cx.config.safety_depth))
                .flatten();
            for (i, feature) in features.into_iter().enumerate() {
                let water = waters.remove(&i).unwrap_or_default();
                let mut props = symbolized(symbology, &feature, water)?;
                if feature.below_scale && !is_marked_isolated(&props) {
                    continue;
                }
                props.insert("NAME".into(), Value::String(chart.name.clone()));
                let Some(geometry) = feature.geometry else {
                    continue;
                };
                let clipped = if feature.layer == "LIGHTS" {
                    geometry
                } else {
                    intersection(&geometry, &include)
                };
                if !is_valid(&clipped) || is_empty(&clipped) {
                    continue;
                }
                if info {
                    infos.push(ChartFeatureInfo {
                        layer: feature.layer.clone(),
                        props: props.clone(),
                        geom: Some(geojson::Geometry::from(&clipped)),
                    });
                }
                if !info && !matches!(clipped, Geometry::Point(_) | Geometry::MultiPoint(_)) {
                    has_labels |= label::mark(&feature.layer, &mut props);
                }
                if !info && let Some(name) = label::mark_named(&feature.layer, &mut props) {
                    names.names.insert(name);
                    names.charts.insert(chart.name.clone());
                }
                if limit::CLASSES.contains(&feature.layer.as_str())
                    && let Some(limits) = outline_without(&clipped, &cuts, tolerance)
                {
                    let of_limits = limit::mark(&feature.layer, &mut props);
                    if !is_empty(&limits) {
                        let pixels = to_tile_pixels(&limits, t.x, t.y, t.z, &TILE_SYSTEM);
                        encoder.add_feature(limit::LAYER, &of_limits, &pixels);
                    }
                }
                let pixels = to_tile_pixels(&clipped, t.x, t.y, t.z, &TILE_SYSTEM);
                encoder.add_feature(&feature.layer, &props, &pixels);
                producers.extend(chart.producer);
                has_signs |= is_area(&clipped) && !sign::of(&feature.layer, &props).is_empty();
            }
            if let Some(contour) = contour.map(|c| intersection(&c, &include))
                && !is_empty(&contour)
            {
                let mut props = JsonObject::new();
                props.insert("NAME".into(), Value::String(chart.name.clone()));
                let pixels = to_tile_pixels(&contour, t.x, t.y, t.z, &TILE_SYSTEM);
                encoder.add_feature("SAFCON", &props, &pixels);
            }
            if let Some(covr) = multi_polygon(&chart.covr)
                && let Some(rest) = difference(&include, &covr)
            {
                include = rest;
            }
        }
        if let Some(edge) = boundary(&chart.covr) {
            let pixels = to_tile_pixels(&edge, t.x, t.y, t.z, &TILE_SYSTEM);
            // The chart's own flag, not what this request may see: the outline says a chart
            // needs a license whether or not its features were drawn.
            let mut props = JsonObject::new();
            props.insert("restricted".into(), Value::Bool(chart.restricted));
            encoder.add_feature("PLY", &props, &pixels);
        }
    }
    Ok(Assembled {
        encoder,
        include,
        infos,
        producers,
        has_signs,
        has_labels,
        names,
    })
}

/// How far from a chart's edge an area's edge still lies along it, as a part of the tile: half a unit of the
/// tile's own coordinates, which no zoom shows.
const CUT_TOLERANCE: f64 = 0.5 / 4096.0;

/// The lines in a tile where the areas of a chart end without being at their limits: the edge of its coverage
/// `covr`, and that of the larger-scale charts, which bounds the part of the tile that is left for it
/// (`include`). The bounds of the tile itself (`tile`) are not among them, because they are out of sight.
fn cuts(tile: &MultiPolygon, include: &MultiPolygon, covr: &Geometry, tolerance: f64) -> Vec<Line> {
    let Some(bounds) = envelope(&Geometry::MultiPolygon(tile.clone())) else {
        return Vec::new();
    };
    let (min, max) = (bounds.min(), bounds.max());
    let on_bounds = |line: &Line| {
        let along = |a: f64, b: f64, side: f64| {
            (a - side).abs() <= tolerance && (b - side).abs() <= tolerance
        };
        let (a, b) = (line.start, line.end);
        [min.x, max.x].iter().any(|side| along(a.x, b.x, *side))
            || [min.y, max.y].iter().any(|side| along(a.y, b.y, *side))
    };
    let in_tile = |line: &Line| {
        let (a, b) = (line.start, line.end);
        a.x.min(b.x) <= max.x
            && a.x.max(b.x) >= min.x
            && a.y.min(b.y) <= max.y
            && a.y.max(b.y) >= min.y
    };
    let edges =
        |areas: &MultiPolygon| -> Vec<Line> { areas.lines_iter().filter(in_tile).collect() };
    let mut cuts = edges(include);
    cuts.retain(|line| !on_bounds(line));
    cuts.extend(multi_polygon(covr).iter().flat_map(edges));
    cuts
}

/// The least distance in screen pixels between two of the same arrow in neighboring tiles.
const ARROW_SPACING: f64 = 128.0;
/// The same for the upright signs, whose areas are seldom as narrow as a lane.
const SIGN_SPACING: f64 = 256.0;
/// How many zooms deeper than its own a tile is stretched and still has signs for areas that are too narrow
/// before. One more, and a sign's place, in whole tile pixels, would be too coarse.
const SIGN_ZOOMS: u32 = 4;

const EXTENT: f64 = TILE_SYSTEM.tile_size() as f64;
/// Tile pixels per screen pixel, at the zoom of the tile.
const PER_SCREEN_PIXEL: f64 = EXTENT / 512.0;
/// Half the size in screen pixels of what is drawn at a point, such as a buoy, for want of its sprite's.
const MARK: [f64; 2] = [16.0, 16.0];

/// Adds the signs of the areas in the tile ([`sign`]), as points with the props of the area each is in, and
/// flags the soundings that give way to one ([`make_room`]). All else of the tile has to be in `encoder`, except
/// its `labels`, the points of [`label::LAYER`] that the names of seas and lands are not among.
///
/// The signs lie within their areas and apart from each other ([`place_symbols`]). For that the areas have to
/// be whole, so `inputs` holds those of the neighboring tiles too. As in [`add_charts`], a chart draws only
/// where no larger-scale one does.
///
/// Areas with the same sign can share it where they meet ([`Sign::group`]). It is then on one side of the line
/// between them when both are of one chart, whose areas are each outlined.
///
/// An area too narrow for its sign has one that is shown when the tile is stretched, because a region archive
/// has no tiles deeper than the zoom of the chart.
///
/// The points are not in `info` mode, because they are no chart objects.
///
/// Answers the boxes that the signs shown at the tile's own zoom take up, in tile pixels.
fn add_signs(
    symbology: &Symbology,
    t: TileXyz,
    mut inputs: ChartInputs,
    labels: &[(JsonObject, Point)],
    encoder: &mut VectorTileEncoder,
) -> Result<Vec<Rect>, TileError> {
    let mut include = MultiPolygon(vec![sign_window(t)]);
    // The props of each area that has a sign.
    let mut areas: Vec<JsonObject> = Vec::new();
    // By sign and what can share it, in the same order in every tile. Each area is with its index in `areas`.
    let mut signs: BTreeMap<(Sign, String), Vec<(usize, DirectedArea)>> = BTreeMap::new();
    // The borders between outlined areas of one chart that share a sign, by the same.
    let mut borders: BTreeMap<(Sign, String), Vec<Line>> = BTreeMap::new();
    for chart in &inputs.charts {
        let features = inputs.features.swap_remove(&chart.name).unwrap_or_default();
        let mut outlined: BTreeMap<(Sign, String), Vec<&Geometry>> = BTreeMap::new();
        for feature in &features {
            let Some(geometry) = feature.geometry.as_ref().filter(|g| is_area(g)) else {
                continue;
            };
            let mut props = symbolized(symbology, feature, WaterBelow::default())?;
            let own = sign::of(&feature.layer, &props);
            if own.is_empty() {
                continue;
            }
            let visible = intersection(geometry, &include);
            let pixels = to_tile_pixels(&visible, t.x, t.y, t.z, &TILE_SYSTEM);
            let Some(area) = multi_polygon(&pixels) else {
                continue;
            };
            for sign in own {
                let bearing = float_value(&props, "ORIENT").filter(|_| sign.is_turned());
                let directed = DirectedArea {
                    area: area.clone(),
                    bearing: bearing.map_or(0.0, f64::from),
                };
                let key = (sign, sign.group(&feature.layer, &props));
                // The parts of a route are one route.
                if !sign.is_turned() && limit::CLASSES.contains(&feature.layer.as_str()) {
                    outlined.entry(key.clone()).or_default().push(geometry);
                }
                let of_sign = signs.entry(key).or_default();
                of_sign.push((areas.len(), directed));
            }
            props.insert("NAME".into(), Value::String(chart.name.clone()));
            areas.push(props);
        }
        for (key, areas) in outlined {
            let lines = Geometry::MultiLineString(borders_between(&areas));
            if !is_empty(&lines) {
                let visible = intersection(&lines, &include);
                let pixels = to_tile_pixels(&visible, t.x, t.y, t.z, &TILE_SYSTEM);
                borders
                    .entry(key)
                    .or_default()
                    .extend(line_segments(&pixels));
            }
        }
        if let Some(rest) = multi_polygon(&chart.covr).and_then(|c| difference(&include, &c)) {
            include = rest;
        }
    }
    let (kinds, symbols): (Vec<_>, Vec<_>) = signs
        .into_iter()
        .map(|(key, of_sign)| {
            let borders = borders.remove(&key).unwrap_or_default();
            let sign = key.0;
            let (indexes, areas): (Vec<_>, Vec<_>) = of_sign.into_iter().unzip();
            let [width, height] = sign.size().map(f64::from);
            let spacing = if sign.is_turned() {
                ARROW_SPACING
            } else {
                SIGN_SPACING
            };
            let symbol = SymbolAreas {
                width,
                height,
                spacing,
                areas,
                borders,
            };
            ((sign, indexes), symbol)
        })
        .unzip();
    let mut boxes = Vec::new();
    let mut swept = Vec::new();
    for place in place_symbols(&symbols, SIGN_ZOOMS) {
        let (sign, indexes) = &kinds[place.symbol];
        let mut props = areas[indexes[place.area]].clone();
        if sign.mark(&mut props, t.z, place.zooms) {
            encoder.add_feature(sign::LAYER, &props, &Geometry::Point(place.at.into()));
            let depth = sign::swept_depth(&props);
            swept.extend(depth.map(|depth| (place.at, depth)));
            if place.zooms == 0 {
                boxes.push(sign_box(*sign, place.at, depth.is_some()));
            }
        }
    }
    let labels: Vec<(Coord, [f64; 2])> = labels
        .iter()
        .filter_map(|(props, at)| Some((at.0, label::room(props)?)))
        .collect();
    let safety_depth = f64::from(symbology.layers.cx.config.safety_depth);
    make_room(encoder, &swept, &labels, safety_depth);
    Ok(boxes)
}

/// The places in tile pixels of the dangers with a symbol that the tile draws, also of one that is there before its own
/// zoom.
fn drawn_dangers(encoder: &VectorTileEncoder) -> Vec<(Coord, Kind)> {
    let dangers = encoder.features().filter_map(|(layer, _, geometry)| {
        let kind = Kind::of(layer).filter(|kind| *kind != Kind::Sounding)?;
        match geometry {
            Geometry::Point(at) => Some((at.0, kind)),
            _ => None,
        }
    });
    dangers.collect()
}

/// The box in tile pixels that `sign` takes up at a place, whichever way it is turned, with the text of a
/// [swept depth](sign::swept_depth).
fn sign_box(sign: Sign, at: Coord, is_swept: bool) -> Rect {
    if is_swept {
        let [across, up, down] = sign::SWEPT_ROOM.map(|v| v * PER_SCREEN_PIXEL);
        return Rect::new(
            at - coord! { x: across, y: up },
            at + coord! { x: across, y: down },
        );
    }
    let [width, height] = sign.size().map(f64::from);
    let (width, height) = if sign.is_turned() {
        (width.hypot(height), width.hypot(height))
    } else {
        (width, height)
    };
    let half = coord! { x: width, y: height } * (PER_SCREEN_PIXEL / 2.0);
    Rect::new(at - half, at + half)
}

/// Flags the swept depths in the tile that are [clear](sign::CLEAR), and the soundings that give way to them
/// ([`soundg::GIVES_WAY`]). `swept` holds the place and depth of each that is shown at once, `labels` the place of
/// each clearance, name and symbol of a line or area, and [the room](label::room) it takes there.
///
/// The client draws a swept depth only where it meets nothing, and a sounding that gave way to one that is not
/// drawn would be missing for nothing. So a swept depth is not clear where another symbol is in the way, a
/// sounding that is no deeper or not below `safety_depth`, or the edge of the tile, beyond which either can be.
fn make_room(
    encoder: &mut VectorTileEncoder,
    swept: &[(Coord, f64)],
    labels: &[(Coord, [f64; 2])],
    safety_depth: f64,
) {
    let mut clear = BTreeSet::new();
    let mut giving_way = BTreeSet::new();
    for (place, depth) in swept {
        let meets = |at: Coord, half: [f64; 2]| {
            let away = (at - *place) / PER_SCREEN_PIXEL;
            sign::meets_swept_depth([away.x, away.y], half)
        };
        let edges = [
            coord! { x: 0.0, y: place.y },
            coord! { x: EXTENT, y: place.y },
            coord! { x: place.x, y: 0.0 },
            coord! { x: place.x, y: EXTENT },
        ];
        if edges.into_iter().any(|edge| meets(edge, soundg::ROOM))
            || labels.iter().any(|(at, room)| meets(*at, *room))
        {
            continue;
        }
        let mut own = None;
        let mut deeper = Vec::new();
        let is_clear = encoder.features().all(|(layer, i, geometry)| {
            let point = match geometry {
                Geometry::Point(point) => Some(point.0),
                _ => None,
            };
            match (layer, point) {
                ("SOUNDG", Some(at)) if meets(at, soundg::ROOM) => {
                    let sounding = encoder.property(layer, i, "METERS").and_then(Value::as_f64);
                    deeper.push(i);
                    sounding.is_some_and(|s| s > *depth && s > safety_depth)
                }
                (sign::LAYER, Some(at)) if at == *place => {
                    own = Some(i);
                    true
                }
                (sign::LAYER, Some(at)) => {
                    let symbol = encoder.property(layer, i, "SY").and_then(Value::as_str);
                    let is_late = encoder.property(layer, i, sign::FROM_ZOOM).is_some();
                    is_late || !meets(at, symbol.map_or([0.0; 2], sign::room))
                }
                // These yield to a swept depth.
                ("SOUNDG" | "SBDARE" | "SEAARE", _) => true,
                // The description of a light is beside it.
                ("LIGHTS", Some(at)) => !meets(at, [110.0, 16.0]),
                // They have a depth too, and one that is no point has it anywhere.
                ("OBSTRN" | "UWTROC" | "WRECKS", _) => envelope(geometry).is_none_or(|bounds| {
                    let half = (bounds.max() - bounds.min()) / (2.0 * PER_SCREEN_PIXEL);
                    let [width, height] = soundg::ROOM;
                    !meets(bounds.center(), [half.x + width, half.y + height])
                }),
                (_, Some(at)) => !meets(at, MARK),
                _ => true,
            }
        });
        if is_clear {
            clear.extend(own);
            giving_way.extend(deeper);
        }
    }
    encoder.flag(sign::LAYER, &clear, sign::CLEAR);
    encoder.flag("SOUNDG", &giving_way, soundg::GIVES_WAY);
}

fn render_base_map(
    symbology: &Symbology,
    t: TileXyz,
    encoder: &mut VectorTileEncoder,
    features: Vec<DbFeature>,
) -> Result<(), TileError> {
    for feature in features {
        let props = symbolized(symbology, &feature, WaterBelow::default())?;
        let Some(geometry) = feature.geometry else {
            continue;
        };
        if is_valid(&geometry) && !is_empty(&geometry) {
            let pixels = to_tile_pixels(&geometry, t.x, t.y, t.z, &TILE_SYSTEM);
            encoder.add_feature(&feature.layer, &props, &pixels);
        }
    }
    Ok(())
}

/// The safety contour of one chart: the edges between its depth areas that are shallower than
/// `safety_depth` and those that are not. `None` when it has none in the tile.
///
/// This is how S-52 finds it (`DEPARE03`, Presentation Library 4.0, Part I, §13.2.1). A chart seldom
/// has a contour of exactly `safety_depth`, and these edges are then its next deeper contour. An area is
/// as shallow as its DRVAL1, and one that states none counts as drying.
///
/// The edge between safe water and land or an unsurveyed area is not part of it: the coastline and the
/// area's own symbols mark that.
fn safety_contour(features: &[DbFeature], safety_depth: f32) -> Option<Geometry> {
    let areas = features
        .iter()
        .filter(|f| matches!(f.layer.as_str(), "DEPARE" | "DRGARE"))
        .filter_map(|f| Some((float_value(&f.props, "DRVAL1"), f.geometry.as_ref()?)));
    let (mut safe, mut shallow) = (Vec::new(), Vec::new());
    for (depth, geometry) in areas {
        if depth.is_some_and(|d| d >= safety_depth) {
            safe.push(geometry);
        } else {
            shallow.push(geometry);
        }
    }
    shared_edges(&safe, &shallow)
}

/// The water under each hazard (OBSTRN, UWTROC, WRECKS) among one chart's `features`, by index.
///
/// The depth areas are the same features, so they are clipped to the tile as the hazards are. A
/// hazard area that crosses tiles is therefore judged by the part in this one, which is also the
/// part that gets a symbol.
fn waters_below(features: &[DbFeature]) -> HashMap<usize, WaterBelow> {
    let is_hazard = |f: &DbFeature| matches!(f.layer.as_str(), "OBSTRN" | "UWTROC" | "WRECKS");
    if !features.iter().any(is_hazard) {
        return HashMap::new();
    }
    let areas: Vec<(&DbFeature, &Geometry, Rect)> = features
        .iter()
        .filter(|f| matches!(f.layer.as_str(), "DEPARE" | "DRGARE" | "UNSARE"))
        .filter_map(|f| {
            let geometry = f.geometry.as_ref()?;
            Some((f, geometry, envelope(geometry)?))
        })
        .collect();
    let mut waters = HashMap::new();
    for (i, hazard) in features.iter().enumerate().filter(|(_, f)| is_hazard(f)) {
        let Some((geometry, bounds)) = hazard
            .geometry
            .as_ref()
            .and_then(|g| Some((g, envelope(g)?)))
        else {
            continue;
        };
        let mut water = WaterBelow::default();
        for (area, shape, area_bounds) in &areas {
            if !apart(&bounds, area_bounds) && lies_in(geometry, shape) {
                if area.layer == "UNSARE" {
                    water.unsurveyed = true;
                } else {
                    water
                        .shallowest_depths
                        .extend(float_value(&area.props, "DRVAL1"));
                }
            }
        }
        waters.insert(i, water);
    }
    waters
}

/// Whether two boxes have no point in common.
fn apart(a: &Rect, b: &Rect) -> bool {
    a.max().x < b.min().x || b.max().x < a.min().x || a.max().y < b.min().y || b.max().y < a.min().y
}

/// The feature's props after the symbology's `pre_tile_encode` rules and the prop filter.
pub(crate) fn symbolized(
    symbology: &Symbology,
    feature: &DbFeature,
    water_below: WaterBelow,
) -> Result<JsonObject, TileError> {
    let mut f = ChartFeature {
        layer: feature.layer.clone(),
        geometry_type: feature.geometry.as_ref().map(geometry_type),
        props: feature.props.clone(),
        associated_layer_names: feature.associated_layer_names.clone(),
        water_below,
    };
    symbology.layers.pre_tile_encode(&mut f);
    add_validity(&mut f.props);
    filter_props(&mut f.props, |key| symbology.enumerated.contains(key))
        .map_err(TileError::Props)?;
    Ok(f.props)
}

/// Whether the symbology took a hazard for an isolated danger, the only one to show at a smaller scale than
/// the chart gives it.
fn is_marked_isolated(props: &JsonObject) -> bool {
    let symbol = props.get(CURRENT_SYMBOL).or_else(|| props.get("SY"));
    symbol.and_then(Value::as_str) == Some(Sprite::ISODGR01.as_str())
}

fn geometry_type(g: &Geometry) -> GeometryType {
    match g {
        Geometry::Point(_) => GeometryType::Point,
        Geometry::MultiPoint(_) => GeometryType::MultiPoint,
        Geometry::Line(_) | Geometry::LineString(_) => GeometryType::LineString,
        Geometry::MultiLineString(_) => GeometryType::MultiLineString,
        Geometry::Polygon(_) | Geometry::Rect(_) | Geometry::Triangle(_) => GeometryType::Polygon,
        Geometry::MultiPolygon(_) => GeometryType::MultiPolygon,
        Geometry::GeometryCollection(_) => GeometryType::GeometryCollection,
    }
}

fn is_area(g: &Geometry) -> bool {
    matches!(g, Geometry::Polygon(_) | Geometry::MultiPolygon(_))
}

/// The segments of a line or lines; none of any other geometry.
fn line_segments(g: &Geometry) -> Vec<Line> {
    match g {
        Geometry::LineString(line) => line.lines().collect(),
        Geometry::MultiLineString(lines) => lines.iter().flat_map(|l| l.lines()).collect(),
        _ => Vec::new(),
    }
}

pub(crate) fn multi_polygon(g: &Geometry) -> Option<MultiPolygon> {
    match g {
        Geometry::Polygon(p) => Some(MultiPolygon(vec![p.clone()])),
        Geometry::MultiPolygon(mp) => Some(mp.clone()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geo_types::{Rect, point, polygon};
    use njord_geo::mvt::view::decode_to_json;
    use njord_symbology::{ColorLibrary, SymbologyConfig};
    use serde_json::json;

    fn symbology() -> Symbology {
        let colors = njord_testdata::load(
            &njord_testdata::repo_root().join("crates/njord-server/resources/colors.json"),
        );
        Symbology {
            layers: LayerFactory::new(
                SymbologyConfig::default(),
                ColorLibrary::new(serde_json::from_value(colors).unwrap()),
            ),
            enumerated: HashSet::new(),
        }
    }

    /// The symbol of every hazard of one chart, by its `LNAM`, as [`add_charts`] draws it.
    fn symbols(features: Vec<DbFeature>) -> HashMap<String, Value> {
        let symbology = symbology();
        let inputs = ChartInputs {
            charts: vec![ChartInfo {
                name: "TEST".into(),
                scale: 10_000,
                zoom: 0,
                covr: Geometry::Rect(Rect::new((-1.0, -1.0), (1.0, 1.0))),
                restricted: false,
                producer: None,
            }],
            features: IndexMap::from_iter([("TEST".to_owned(), features)]),
            include_restricted: false,
        };
        let drawn = add_charts(&symbology, TileXyz { z: 0, x: 0, y: 0 }, inputs, true).unwrap();
        drawn
            .infos
            .into_iter()
            .filter(|f| f.props.contains_key("LNAM"))
            .map(|f| {
                let sy = f.props.get("SY").cloned().unwrap_or_default();
                (f.props["LNAM"].as_str().unwrap().to_owned(), sy)
            })
            .collect()
    }

    fn feature(layer: &str, geometry: Geometry, props: Value) -> DbFeature {
        DbFeature {
            layer: layer.into(),
            geometry: Some(geometry),
            props: props.as_object().unwrap().clone(),
            associated_layer_names: Vec::new(),
            below_scale: false,
        }
    }

    fn square(x0: f64, x1: f64) -> Geometry {
        Geometry::Polygon(
            polygon![(x: x0, y: 0.0), (x: x1, y: 0.0), (x: x1, y: 0.5), (x: x0, y: 0.5)],
        )
    }

    /// Shallow water lies west of longitude 0.5 and deep water east of it. The same wreck is an
    /// isolated danger in the deep water only, and a foul area must reach into it, not merely
    /// border it. The depth areas come after the hazards, as rows may.
    #[test]
    fn isolated_dangers_by_the_water_below() {
        let wreck = |lnam| json!({"LNAM": lnam, "CATWRK": 2, "WATLEV": 3});
        let foul = |lnam| json!({"LNAM": lnam, "CATOBS": 6, "WATLEV": 3});
        let symbols = symbols(vec![
            feature("WRECKS", point!(x: 0.2, y: 0.2).into(), wreck("shallow")),
            feature("WRECKS", point!(x: 0.7, y: 0.2).into(), wreck("deep")),
            feature("WRECKS", point!(x: 0.5, y: 0.2).into(), wreck("edge")),
            feature("WRECKS", point!(x: 0.95, y: 0.2).into(), wreck("nowhere")),
            feature("OBSTRN", square(0.3, 0.5), foul("bordering")),
            feature("OBSTRN", square(0.3, 0.6), foul("reaching")),
            feature(
                "DEPARE",
                square(0.0, 0.5),
                json!({"DRVAL1": 0.0, "DRVAL2": 5.4}),
            ),
            feature(
                "DEPARE",
                square(0.5, 0.9),
                json!({"DRVAL1": 9.1, "DRVAL2": 18.2}),
            ),
        ]);
        for (lnam, symbol) in [
            ("shallow", "WRECKS05"),
            ("deep", "ISODGR01"),
            ("edge", "ISODGR01"),
            ("nowhere", "WRECKS05"),
            ("bordering", "OBSTRN01"),
            ("reaching", "ISODGR01"),
        ] {
            assert_eq!(symbols[lnam], symbol, "{lnam}");
        }
    }

    /// Below the zoom that SCAMIN gives them, a rock in deep water is still drawn and one in shallow water is
    /// not.
    #[test]
    fn only_isolated_dangers_show_below_their_scale() {
        let rock = |lnam, x| DbFeature {
            below_scale: true,
            ..feature(
                "UWTROC",
                point!(x: x, y: 0.2).into(),
                json!({"LNAM": lnam, "WATLEV": 3}),
            )
        };
        let symbols = symbols(vec![
            rock("shallow", 0.2),
            rock("deep", 0.7),
            feature("DEPARE", square(0.0, 0.5), json!({"DRVAL1": 0.0})),
            feature("DEPARE", square(0.5, 0.9), json!({"DRVAL1": 9.1})),
        ]);
        assert_eq!(symbols.len(), 1);
        assert_eq!(symbols["deep"], "ISODGR01");
    }

    /// The signs of the areas in `charts`, which are in order of scale, in tile 0/0/0: the symbol of each and
    /// the name of the chart it is from.
    fn signs(charts: Vec<(&str, Geometry, Vec<DbFeature>)>) -> Vec<(String, String)> {
        let points = sign_points(charts).into_iter();
        points.map(|(symbol, chart, _)| (symbol, chart)).collect()
    }

    /// The same with the column of each sign, in tile pixels.
    fn sign_points(charts: Vec<(&str, Geometry, Vec<DbFeature>)>) -> Vec<(String, String, f64)> {
        let inputs = ChartInputs {
            charts: charts
                .iter()
                .map(|(name, covr, _)| ChartInfo {
                    name: (*name).into(),
                    scale: 10_000,
                    zoom: 0,
                    covr: covr.clone(),
                    restricted: false,
                    producer: None,
                })
                .collect(),
            features: charts
                .into_iter()
                .map(|(name, _, features)| (name.to_owned(), features))
                .collect(),
            include_restricted: false,
        };
        let mut encoder = VectorTileEncoder::new();
        let t = TileXyz { z: 0, x: 0, y: 0 };
        add_signs(&symbology(), t, inputs, &[], &mut encoder).unwrap();
        let view = decode_to_json(&encoder.encode()).unwrap();
        let layers = view["layers"].as_array().unwrap();
        let features = layers.iter().flat_map(|l| {
            assert_eq!(l["name"], sign::LAYER);
            l["features"].as_array().unwrap()
        });
        features
            .map(|f| {
                assert_eq!(f["type"], "POINT");
                let prop = |key: &str| f["props"][key].as_str().unwrap().to_owned();
                let x = f["geometry"][0][0][0].as_f64().unwrap();
                (prop("SY"), prop("NAME"), x)
            })
            .collect()
    }

    fn rect(x0: f64, x1: f64) -> Geometry {
        Geometry::Polygon(Rect::new((x0, -40.0), (x1, 40.0)).to_polygon())
    }

    /// A lane on two neighboring charts has one arrow, and a smaller-scale chart below them adds none of its
    /// own where they cover it.
    #[test]
    fn a_lane_has_one_arrow_whatever_charts_it_is_on() {
        let lane = |x0, x1, orient| feature("TSSLPT", rect(x0, x1), json!({"ORIENT": orient}));
        let arrows = signs(vec![
            ("EAST", rect(0.0, 30.0), vec![lane(0.0, 14.0, 1.0)]),
            ("WEST", rect(-30.0, 0.0), vec![lane(-14.0, 0.0, 359.0)]),
            ("SMALL", rect(-30.0, 30.0), vec![lane(-14.0, 14.0, 2.0)]),
        ]);
        assert_eq!(arrows.len(), 1, "{arrows:?}");
        assert_eq!(arrows[0].0, "TSSLPT51");
        assert_ne!(arrows[0].1, "SMALL");
        // A lane without a direction has no arrow.
        let undirected = vec![feature("TSSLPT", rect(-14.0, 14.0), json!({}))];
        assert!(signs(vec![("ONE", rect(-30.0, 30.0), undirected)]).is_empty());
    }

    /// Half a lane is too narrow for the arrow in the world tile. It has the arrow of a later zoom, from the
    /// first that the style draws late, and names need not go around that one.
    #[test]
    fn a_narrow_lane_has_its_arrow_later() {
        let lane = feature("TSSLPT", rect(0.0, 14.0), json!({"ORIENT": 1}));
        let areas = |z: u32| {
            let t = TileXyz {
                z,
                x: (1 << z) / 2,
                y: ((1 << z) / 2 - 1).max(0),
            };
            let inputs = ChartInputs {
                charts: vec![ChartInfo {
                    name: "ONE".into(),
                    scale: 10_000,
                    zoom: 0,
                    covr: rect(0.0, 30.0),
                    restricted: false,
                    producer: None,
                }],
                features: IndexMap::from_iter([("ONE".to_owned(), vec![lane.clone()])]),
                include_restricted: false,
            };
            let mut encoder = VectorTileEncoder::new();
            let boxes = add_signs(&symbology(), t, inputs, &[], &mut encoder).unwrap();
            let view = decode_to_json(&encoder.encode()).unwrap();
            let arrow = &view["layers"][0]["features"][0];
            let from = arrow["props"]["_SZ"].clone();
            // Only what is shown now is in the way of a name.
            assert_eq!(boxes.len(), usize::from(from.is_null()));
            for taken in boxes {
                let at = |i: usize| arrow["geometry"][0][0][i].as_f64().unwrap();
                assert!((taken.center().x - at(0)).abs() <= 0.5);
                assert!((taken.center().y - at(1)).abs() <= 0.5);
                assert!((400.0..600.0).contains(&taken.width()), "{taken:?}");
            }
            from
        };
        assert_eq!(areas(0), 11);
        assert_eq!(areas(1), Value::Null);
    }

    /// The names of waters keep off the bracket of a swept depth and off the text below it.
    #[test]
    fn the_box_of_a_swept_depth_has_its_text() {
        let sign = Sign::all().find(|s| s.sprite() == Sprite::SWPARE51);
        let at = coord! { x: 1000.0, y: 1000.0 };
        let [with, without] = [true, false].map(|is| sign_box(sign.expect("a sign"), at, is));
        assert!(with.max().y > without.max().y + 10.0 * PER_SCREEN_PIXEL);
        assert!(with.width() > without.width());
    }

    /// Areas with the same restriction share its symbol where they overlap. One with other dates has its
    /// own, because it is not always there, and so has one with another restriction.
    #[test]
    fn overlapping_restrictions_share_a_symbol() {
        let area = |layer, x1, props| feature(layer, rect(-60.0, x1), props);
        let of = |features| {
            let mut found = signs(vec![("ONE", rect(-90.0, 90.0), features)]);
            found.sort();
            found.into_iter().map(|(sy, _)| sy).collect::<Vec<_>>()
        };
        let forbidden = area("RESARE", 60.0, json!({"RESTRN": [7]}));
        let dredged = area("DRGARE", 50.0, json!({"RESTRN": [7]}));
        assert_eq!(of(vec![forbidden.clone(), dredged.clone()]), ["ENTRES51"]);
        let summer = json!({"RESTRN": [7], "PERSTA": "--0401", "PEREND": "--1031"});
        assert_eq!(
            of(vec![forbidden.clone(), area("RESARE", 50.0, summer)]),
            ["ENTRES51", "ENTRES51"]
        );
        let anchoring = area("CBLARE", 50.0, json!({"RESTRN": [1]}));
        assert_eq!(
            of(vec![forbidden, dredged, anchoring]),
            ["ACHRES51", "CBLARE51", "ENTRES51"]
        );
    }

    /// A swept depth is clear, and the deeper soundings by it give way, unless something else is near: a sounding
    /// that is no deeper or dangerous, a mark, a hazard, another sign, a clearance or the edge of the tile.
    #[test]
    fn soundings_give_way_to_a_clear_swept_depth() {
        let at = |x: f64, y: f64| coord! { x: x * PER_SCREEN_PIXEL, y: y * PER_SCREEN_PIXEL };
        let place = at(256.0, 256.0);
        // Whether the swept depth is clear, and the depths that give way.
        let flagged = |place: Coord, others: &[(&str, Geometry, Value)]| {
            // The labels are not in the encoder yet.
            let (labels, others): (Vec<_>, Vec<_>) = others
                .iter()
                .partition(|(layer, ..)| *layer == label::LAYER);
            let labels: Vec<(Coord, [f64; 2])> = labels
                .iter()
                .filter_map(|(_, geometry, props)| {
                    let at = envelope(geometry)?.center();
                    Some((at, label::room(props.as_object()?)?))
                })
                .collect();
            let mut encoder = VectorTileEncoder::new();
            let mut add = |layer: &str, geometry: &Geometry, props: Value| {
                encoder.add_feature(layer, props.as_object().unwrap(), geometry);
            };
            for (depth, x, y) in [(13.0, 5.0, -5.0), (20.0, 60.0, 30.0), (14.0, 90.0, 0.0)] {
                let point = Geometry::Point((place + at(x, y)).into());
                add("SOUNDG", &point, json!({"METERS": depth}));
            }
            add("SBDARE", &Geometry::Point(place.into()), json!({}));
            for (layer, geometry, props) in others {
                add(layer, geometry, props.clone());
            }
            let sign = json!({"SY": "SWPARE51", "METERS": 12.0});
            add(sign::LAYER, &Geometry::Point(place.into()), sign);
            make_room(&mut encoder, &[(place, 12.0)], &labels, 6.0);
            let view = decode_to_json(&encoder.encode()).unwrap();
            let mut clear = false;
            let mut depths = Vec::new();
            for layer in view["layers"].as_array().unwrap() {
                for feature in layer["features"].as_array().unwrap() {
                    clear |= feature["props"][sign::CLEAR] == true;
                    if feature["props"][soundg::GIVES_WAY] == true {
                        assert_eq!(layer["name"], "SOUNDG");
                        depths.push(feature["props"]["METERS"].as_f64().unwrap());
                    }
                }
            }
            (clear, depths)
        };
        let point = |x: f64, y: f64| Geometry::Point((place + at(x, y)).into());
        let area = |x0: f64, x1: f64| {
            let bounds = Rect::new(place + at(x0, -5.0), place + at(x1, 5.0));
            Geometry::Polygon(bounds.to_polygon())
        };
        let clear = (true, vec![13.0, 20.0]);
        assert_eq!(flagged(place, &[]), clear);
        for (layer, geometry, props) in [
            ("SOUNDG", point(-90.0, 0.0), json!({"METERS": 2.0})),
            ("BOYLAT", point(80.0, 0.0), json!({})),
            ("OBSTRN", area(-200.0, -100.0), json!({})),
            ("DEPARE", area(-200.0, 200.0), json!({})),
            ("SIGN", point(0.0, 80.0), json!({"SY": "ACHRES51"})),
            (
                "SIGN",
                point(0.0, 20.0),
                json!({"SY": "ACHRES51", "_SZ": 15}),
            ),
            (
                "LABEL",
                point(-150.0, 0.0),
                json!({"_TV": true, "VERCLR": 9.1}),
            ),
            (
                "LABEL",
                point(0.0, 20.0),
                json!({"_TV": true, "VERCLR": 9.1, "_SZ": 15}),
            ),
        ] {
            let others = [(layer, geometry, props)];
            assert_eq!(flagged(place, &others), clear, "{others:?}");
        }
        for (layer, geometry, props) in [
            ("SOUNDG", point(-50.0, 0.0), json!({"METERS": 12.0})),
            ("SOUNDG", point(-50.0, 0.0), json!({"METERS": 5.0})),
            ("BOYLAT", point(50.0, 0.0), json!({})),
            ("LIGHTS", point(-120.0, 0.0), json!({})),
            ("WRECKS", point(60.0, 0.0), json!({})),
            ("OBSTRN", area(-200.0, -60.0), json!({})),
            ("SIGN", point(0.0, 50.0), json!({"SY": "ACHRES51"})),
            (
                "LABEL",
                point(-90.0, 0.0),
                json!({"_TV": true, "VERCLR": 9.1}),
            ),
        ] {
            let others = [(layer, geometry, props)];
            assert_eq!(flagged(place, &others), (false, vec![]), "{others:?}");
        }
        assert_eq!(flagged(at(60.0, 256.0), &[]), (false, vec![]));
    }

    /// Each berth has its sign, also where two border each other, and the part of one on the next chart shares
    /// it. The points and lines of these classes have none.
    #[test]
    fn neighboring_berths_have_a_sign_each() {
        let berth = |x0, x1, name| feature("ACHBRT", rect(x0, x1), json!({"OBJNAM": name}));
        let charts = vec![
            (
                "WEST",
                rect(-90.0, 0.0),
                vec![berth(-60.0, -30.0, "A1"), berth(-30.0, 0.0, "A2")],
            ),
            (
                "EAST",
                rect(0.0, 90.0),
                vec![berth(0.0, 10.0, "A2"), berth(10.0, 40.0, "A3")],
            ),
        ];
        assert_eq!(signs(charts).len(), 3);
        let point = Geometry::Point(point!(x: 10.0, y: 10.0));
        let line = Geometry::LineString(vec![(0.0, 0.0), (50.0, 0.0)].into());
        let others = vec![
            feature("ACHBRT", point, json!({"OBJNAM": "A1"})),
            feature("RECTRC", line, json!({"ORIENT": 90, "TRAFIC": 4})),
        ];
        assert!(signs(vec![("ONE", rect(-90.0, 90.0), others)]).is_empty());
    }

    /// Neighbors on one chart are outlined each, so the sign they share is beside the line between them. The
    /// parts of one area on two charts have no line there.
    #[test]
    fn a_shared_sign_is_not_on_the_line_between_two_areas() {
        let caution = |x0, x1| feature("CTNARE", rect(x0, x1), json!({"INFORM": "Shoal"}));
        let from_the_line = |charts| {
            let found = sign_points(charts);
            assert_eq!(found.len(), 1, "{found:?}");
            (found[0].2 - 2048.0).abs()
        };
        let one = vec![caution(-30.0, 0.0), caution(0.0, 30.0)];
        assert!(from_the_line(vec![("ONE", rect(-90.0, 90.0), one)]) > 80.0);
        let two = vec![
            ("WEST", rect(-90.0, 0.0), vec![caution(-30.0, 0.0)]),
            ("EAST", rect(0.0, 90.0), vec![caution(0.0, 30.0)]),
        ];
        assert!(from_the_line(two) < 80.0);
    }

    /// The safety contour (safety depth 6 m) is the border of the first water that is deep enough, here
    /// 9.1 m because the chart has no 6 m contour, with a dredged area and an area without a DRVAL1 on
    /// its shallow side. Neither the border between two shallow areas nor the shore is part of it.
    #[test]
    fn the_safety_contour_is_the_next_deeper_contour_of_the_chart() {
        let features = [
            feature("LNDARE", square(-0.2, 0.0), json!({})),
            feature("DEPARE", square(0.0, 0.1), json!({"DRVAL1": 0.0})),
            feature("DRGARE", square(0.1, 0.2), json!({"DRVAL1": 5.4})),
            feature("DEPARE", square(0.2, 0.3), json!({"DRVAL1": 9.1})),
            feature("DEPARE", square(0.3, 0.4), json!({"DRVAL1": 18.2})),
            feature("DEPARE", square(0.4, 0.5), json!({"DRVAL1": null})),
        ];
        let Some(Geometry::MultiLineString(lines)) = safety_contour(&features, 6.0) else {
            panic!("two lines expected");
        };
        let mut at: Vec<f64> = lines.iter().map(|l| l.0[0].x).collect();
        at.sort_by(f64::total_cmp);
        assert_eq!(at, [0.2, 0.4]);
        assert!(lines.iter().all(|l| l.0.len() == 2 && l.0[0].x == l.0[1].x));
        // Water as deep as the safety depth is safe.
        assert!(safety_contour(&features[..3], 5.4).is_some());
        assert!(safety_contour(&features[..2], 6.0).is_none());
    }

    /// A cable area that goes on in the next chart, and one of a smaller-scale chart that goes on under both, are
    /// not outlined along the edges of the charts. One that ends before them keeps its own outline.
    #[test]
    fn an_area_has_no_limit_at_the_edge_of_a_chart() {
        let area = |x0, x1| {
            let bounds = Rect::new((x0, -20.0), (x1, 20.0)).to_polygon();
            feature("CBLARE", bounds.into(), json!({}))
        };
        let charts = [
            ("EAST", rect(0.0, 30.0), vec![area(0.0, 14.0)]),
            (
                "WEST",
                rect(-30.0, 0.0),
                vec![area(-14.0, 0.0), area(-25.0, -20.0)],
            ),
            ("SMALL", rect(-60.0, 60.0), vec![area(20.0, 45.0)]),
        ];
        let inputs = ChartInputs {
            charts: charts
                .iter()
                .map(|(name, covr, _)| ChartInfo {
                    name: (*name).into(),
                    scale: 10_000,
                    zoom: 0,
                    covr: covr.clone(),
                    restricted: false,
                    producer: None,
                })
                .collect(),
            features: charts
                .into_iter()
                .map(|(name, _, features)| (name.to_owned(), features))
                .collect(),
            include_restricted: false,
        };
        let t = TileXyz { z: 0, x: 0, y: 0 };
        let drawn = add_charts(&symbology(), t, inputs, false).unwrap();
        let view = decode_to_json(&drawn.encoder.encode()).unwrap();
        let features = |layer: &str| {
            let layers = view["layers"].as_array().unwrap();
            let layer = layers.iter().find(|l| l["name"] == layer).unwrap();
            layer["features"].as_array().unwrap().clone()
        };
        let areas = features("CBLARE");
        let whole: Vec<_> = areas
            .iter()
            .filter(|f| f["props"]["_CUT"] != true)
            .collect();
        assert_eq!((areas.len(), whole.len()), (4, 1));
        let limits = features(limit::LAYER);
        assert_eq!(limits.len(), 3, "{limits:?}");
        for limit in limits {
            assert_eq!(limit["props"]["_CL"], "CBLARE");
            assert_eq!(limit["type"], "LINESTRING", "{limit}");
            // Three sides of a rectangle.
            let lines = limit["geometry"].as_array().unwrap();
            assert_eq!(lines.len(), 1, "{limit}");
            assert_eq!(lines[0].as_array().unwrap().len(), 4, "{limit}");
        }
    }
}
