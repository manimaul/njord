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
//!    symbology props (`pre_tile_encode`), the prop filter and `NAME` = the chart, and its geometry
//!    intersected with `include` (LIGHTS are not intersected, so a light keeps its full sector
//!    geometry); a valid non-empty result is encoded. Then `include` loses the chart's coverage,
//!    so a smaller-scale chart drawn later never paints over a larger-scale one. Every
//!    intersecting chart, eligible or not, contributes its coverage boundary to layer `PLY`,
//!    with the prop `restricted` saying whether the chart is a restricted one.
//! 3. Where `include` is still not empty, the Natural Earth base features of the zoom's scale
//!    inside it (not in `info` mode).
//!
//! `info` mode returns the chart features instead, as WGS-84 GeoJSON before the pixel transform.
//! Geometry runs on the blocking pool; the database queries in between are async.
//!
//! Geometry runs on `geo`, not GEOS, so tiles differ from the golden fixtures in known ways:
//! boolean operations snap to a grid (about 1e-9 of the extent), rings may start at another
//! vertex, and repair keeps only polygons. The golden tile tests tolerate exactly these.

use std::collections::{BTreeSet, HashSet};
use std::fmt;
use std::sync::Arc;

use geo_types::{Geometry, MultiPolygon};
use njord_db::{ChartFeature as DbFeature, ChartInfo, Db};
use njord_geo::geometry::{boundary, difference, intersection, is_empty, is_valid, to_tile_pixels};
use njord_geo::{TILE_SYSTEM, VectorTileEncoder, filter_props, find_base_map_scale};
use njord_model::{ChartFeatureInfo, IndexMap, JsonObject};
use njord_symbology::{ChartFeature, LayerFactory};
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
        let drawn =
            tokio::task::spawn_blocking(move || add_charts(&sym, t, charts, false)).await??;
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
    for chart in &inputs.charts {
        if !is_empty(&Geometry::MultiPolygon(include.clone()))
            && eligible(chart, t.z, inputs.include_restricted)
        {
            for feature in inputs.features.swap_remove(&chart.name).unwrap_or_default() {
                let mut props = symbolized(symbology, &feature)?;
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
    })
}

fn render_base_map(
    symbology: &Symbology,
    t: TileXyz,
    encoder: &mut VectorTileEncoder,
    features: Vec<DbFeature>,
) -> Result<(), TileError> {
    for feature in features {
        let props = symbolized(symbology, &feature)?;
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

/// The feature's props after the symbology's `pre_tile_encode` rules and the prop filter.
fn symbolized(symbology: &Symbology, feature: &DbFeature) -> Result<JsonObject, TileError> {
    let mut f = ChartFeature {
        layer: feature.layer.clone(),
        geometry_type: None,
        props: feature.props.clone(),
        associated_layer_names: feature.associated_layer_names.clone(),
    };
    symbology.layers.pre_tile_encode(&mut f);
    filter_props(&mut f.props, |key| symbology.enumerated.contains(key))
        .map_err(TileError::Props)?;
    Ok(f.props)
}

fn multi_polygon(g: &Geometry) -> Option<MultiPolygon> {
    match g {
        Geometry::Polygon(p) => Some(MultiPolygon(vec![p.clone()])),
        Geometry::MultiPolygon(mp) => Some(mp.clone()),
        _ => None,
    }
}
