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
//!    A traffic lane (TSSLPT) with a direction also gets the places of its arrow, as points beside its
//!    polygon ([`add_lane_arrows`]).
//! 3. Where `include` is still not empty, the Natural Earth base features of the zoom's scale
//!    inside it (not in `info` mode).
//!
//! `info` mode returns the chart features instead, as WGS-84 GeoJSON before the pixel transform.
//! Geometry runs on the blocking pool; the database queries in between are async.
//!
//! Geometry runs on `geo`, not GEOS, so tiles differ from the golden fixtures in known ways:
//! boolean operations snap to a grid (about 1e-9 of the extent), rings may start at another
//! vertex, and repair keeps only polygons. The golden tile tests tolerate exactly these.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

use geo_types::{Geometry, MultiPolygon, Polygon, Rect};
use njord_db::{ChartFeature as DbFeature, ChartInfo, Db};
use njord_geo::geometry::{
    boundary, difference, envelope, intersection, is_empty, is_valid, lies_in, shared_edges,
    to_tile_pixels,
};
use njord_geo::{
    DirectedArea, PLACEMENT_REACH, TILE_SYSTEM, VectorTileEncoder, filter_props,
    find_base_map_scale, place_symbols,
};
use njord_model::{ChartFeatureInfo, IndexMap, JsonObject, Sprite};
use njord_symbology::validity::add_validity;
use njord_symbology::{ChartFeature, GeometryType, LayerFactory, WaterBelow, float_value};
use serde_json::Value;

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
        let charts = chart_inputs(db, t, include_restricted).await?;
        let sym = symbology.clone();
        let mut drawn =
            tokio::task::spawn_blocking(move || add_charts(&sym, t, charts, false)).await??;
        if drawn.has_lanes {
            let lanes = lane_inputs(db, t, include_restricted).await?;
            let sym = symbology.clone();
            drawn = tokio::task::spawn_blocking(move || {
                add_lane_arrows(&sym, t, lanes, &mut drawn.encoder)?;
                Ok::<_, TileError>(drawn)
            })
            .await??;
        }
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

/// The traffic lanes in and around tile `t`, as far as the arrows in it depend on them.
async fn lane_inputs(
    db: &Db,
    t: TileXyz,
    include_restricted: bool,
) -> Result<ChartInputs, TileError> {
    let around = Geometry::Polygon(lane_window(t));
    let mut charts = db.find_chart_info(&around).await?;
    charts.retain(|c| eligible(c, t.z, include_restricted));
    let names: Vec<String> = charts.iter().map(|c| c.name.clone()).collect();
    let features = db
        .find_layer_features_4326(&around, &names, LANE, t.z as i32)
        .await?;
    Ok(ChartInputs {
        charts,
        features,
        include_restricted,
    })
}

fn lane_window(t: TileXyz) -> Polygon {
    TILE_SYSTEM.create_tile_clip_polygon(t.x, t.y, t.z, PLACEMENT_REACH)
}

/// Whether `chart` is drawn at zoom `z`: `0 ≤ chart.zoom ≤ z`, and the chart is unrestricted
/// or `include_restricted` is set.
///
/// A restricted chart that is not drawn must not claim its coverage either, or the tile would
/// have a hole where the smaller-scale public charts and the base map should show. That is why
/// [`add_charts`] subtracts a chart's coverage under this same test.
fn eligible(chart: &ChartInfo, z: u32, include_restricted: bool) -> bool {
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
    /// Whether a traffic lane with a direction is among the features.
    has_lanes: bool,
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
    let mut has_lanes = false;
    for chart in &inputs.charts {
        if !is_empty(&Geometry::MultiPolygon(include.clone()))
            && eligible(chart, t.z, inputs.include_restricted)
        {
            let features = inputs.features.swap_remove(&chart.name).unwrap_or_default();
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
                let pixels = to_tile_pixels(&clipped, t.x, t.y, t.z, &TILE_SYSTEM);
                encoder.add_feature(&feature.layer, &props, &pixels);
                producers.extend(chart.producer);
                has_lanes |= feature.layer == LANE && float_value(&props, "ORIENT").is_some();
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
        has_lanes,
    })
}

/// The class of the parts of traffic lanes.
const LANE: &str = "TSSLPT";
/// The size in screen pixels of a lane's arrow, the sprite `TSSLPT51`.
const LANE_ARROW: (f64, f64) = (24.0, 52.0);

/// Adds the arrow of each traffic lane in the tile, as points of the lanes' own layer with the props of the
/// lane they are in.
///
/// The arrows lie within the lanes and apart from each other ([`place_symbols`]). For that the lanes have to
/// be whole, so `inputs` holds those of the neighboring tiles too. As in [`add_charts`], a chart draws only
/// where no larger-scale one does.
///
/// The points are not in `info` mode, because they are no chart objects. The polygons keep their `SY` for
/// the released apps, whose style draws it.
fn add_lane_arrows(
    symbology: &Symbology,
    t: TileXyz,
    mut inputs: ChartInputs,
    encoder: &mut VectorTileEncoder,
) -> Result<(), TileError> {
    let mut include = MultiPolygon(vec![lane_window(t)]);
    let (mut lanes, mut areas) = (Vec::new(), Vec::new());
    for chart in &inputs.charts {
        for feature in inputs.features.swap_remove(&chart.name).unwrap_or_default() {
            let (Some(bearing), Some(geometry)) =
                (float_value(&feature.props, "ORIENT"), &feature.geometry)
            else {
                continue;
            };
            let pixels = to_tile_pixels(
                &intersection(geometry, &include),
                t.x,
                t.y,
                t.z,
                &TILE_SYSTEM,
            );
            if let Some(area) = multi_polygon(&pixels) {
                areas.push(DirectedArea {
                    area,
                    bearing: f64::from(bearing),
                });
                lanes.push((&chart.name, feature));
            }
        }
        if let Some(rest) = multi_polygon(&chart.covr).and_then(|c| difference(&include, &c)) {
            include = rest;
        }
    }
    for place in place_symbols(&areas, LANE_ARROW.0, LANE_ARROW.1) {
        let (chart, lane) = &lanes[place.area];
        let mut props = symbolized(symbology, lane, WaterBelow::default())?;
        props.insert("NAME".into(), Value::String((*chart).clone()));
        encoder.add_feature(LANE, &props, &Geometry::Point(place.at.into()));
    }
    Ok(())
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
fn symbolized(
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
    props.get("SY").and_then(Value::as_str) == Some(Sprite::ISODGR01.as_str())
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

fn multi_polygon(g: &Geometry) -> Option<MultiPolygon> {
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

    /// The arrows of the lanes in `charts`, which are in order of scale, in tile 0/0/0, as the name
    /// of the chart each is from.
    fn lane_arrows(charts: Vec<(&str, Geometry, Vec<DbFeature>)>) -> Vec<String> {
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
        add_lane_arrows(
            &symbology(),
            TileXyz { z: 0, x: 0, y: 0 },
            inputs,
            &mut encoder,
        )
        .unwrap();
        let view = decode_to_json(&encoder.encode()).unwrap();
        let layers = view["layers"].as_array().unwrap();
        let features = layers
            .iter()
            .flat_map(|l| l["features"].as_array().unwrap());
        features
            .map(|f| {
                assert_eq!(
                    (&f["type"], &f["props"]["SY"]),
                    (&json!("POINT"), &json!("TSSLPT51"))
                );
                f["props"]["NAME"].as_str().unwrap().to_owned()
            })
            .collect()
    }

    fn rect(x0: f64, x1: f64) -> Geometry {
        Geometry::Rect(Rect::new((x0, -40.0), (x1, 40.0)))
    }

    /// A lane on two neighboring charts has one arrow, and a smaller-scale chart below them adds none of its
    /// own where they cover it.
    #[test]
    fn a_lane_has_one_arrow_whatever_charts_it_is_on() {
        let lane = |x0, x1, orient| feature("TSSLPT", rect(x0, x1), json!({"ORIENT": orient}));
        let arrows = lane_arrows(vec![
            ("EAST", rect(0.0, 30.0), vec![lane(0.0, 14.0, 1.0)]),
            ("WEST", rect(-30.0, 0.0), vec![lane(-14.0, 0.0, 359.0)]),
            ("SMALL", rect(-30.0, 30.0), vec![lane(-14.0, 14.0, 2.0)]),
        ]);
        assert_eq!(arrows.len(), 1, "{arrows:?}");
        assert_ne!(arrows[0], "SMALL");
        // Half the lane is too narrow, and a lane without a direction has no arrow.
        let half = vec![lane(0.0, 14.0, 1.0)];
        assert!(lane_arrows(vec![("EAST", rect(0.0, 30.0), half)]).is_empty());
        let undirected = vec![feature("TSSLPT", rect(-14.0, 14.0), json!({}))];
        assert!(lane_arrows(vec![("ONE", rect(-30.0, 30.0), undirected)]).is_empty());
    }

    /// The room an arrow is given is the size of its sprite.
    #[test]
    fn the_lane_arrow_has_the_size_of_its_sprite() {
        let sheet = njord_testdata::load(
            &njord_testdata::repo_root()
                .join("crates/njord-server/resources/www/sprites/day_simplified@2x.json"),
        );
        let sprite = &sheet["TSSLPT51"];
        let size =
            |side: &str| sprite[side].as_f64().unwrap() / sprite["pixelRatio"].as_f64().unwrap();
        assert_eq!((size("width"), size("height")), LANE_ARROW);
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
}
