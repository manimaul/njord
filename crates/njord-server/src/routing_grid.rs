//! Builds the routing grid: the files under `<chartTempData>/routing` that `njord-router` searches
//! for routes (`docs/AUTO_ROUTE.md`).
//!
//! The grid is drawn by [`njord_router::raster`] from the unrestricted charts. This module decides
//! what to draw and reads it from the database: [`build`] compares the charts with those the grid
//! was last drawn from, and draws again only the packs that a new, changed or deleted chart
//! touches. What is still to do is kept in `state.json` beside the packs, so a build that was
//! interrupted goes on where it was.
//!
//! The build takes no part in the ingest lock. It only reads the database, and it notes the charts
//! before it reads their objects, so that a chart written meanwhile differs from the note and is
//! drawn by the next build. It does wait while an ingest or a region export runs, which need the
//! same database and processors. Only one process may build on a data volume, the one that runs the
//! ingest workers.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::{StreamExt, TryStreamExt};
use njord_db::RoutingChart;
use njord_router::cell::{LEVEL_SCALES, MIN_LEVEL, TileId, native_level};
use njord_router::config::GRID_DIR;
use njord_router::pack::{
    COARSE_ROOT, FINE_ROOT, Pack, Tile, list_packs, read_generation, replace, roots_drawn_from,
    write_generation, write_pack,
};
use njord_router::raster::{
    ATTRIBUTES, ChartObject, ChartOutline, LAYERS, Source, has_tile, padded_bounds,
};
use serde::{Deserialize, Serialize};

use crate::ingest::IngestWorker;
use crate::state::AppState;

/// The version of the grid's rules and files. A change to either raises it, and every pack is then
/// drawn again.
const GRID_VERSION: u32 = 3;

/// The level whose tiles are each read from the database once and drawn with everything below.
const READ_LEVEL: u8 = 12;

/// How many of those tiles are read and drawn at once.
const CONCURRENCY: usize = 4;

/// How often the state is saved during a build.
const SAVE_EVERY: Duration = Duration::from_secs(10);

/// Why a build stopped.
#[derive(Debug)]
pub enum BuildError {
    /// A query failed.
    Db(njord_db::Error),
    /// A file could not be read or written.
    Io(std::io::Error),
    /// A drawing task failed.
    Task(tokio::task::JoinError),
}

impl std::fmt::Display for BuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BuildError::Db(e) => write!(f, "{e}"),
            BuildError::Io(e) => write!(f, "{e}"),
            BuildError::Task(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for BuildError {}

impl From<njord_db::Error> for BuildError {
    fn from(e: njord_db::Error) -> Self {
        BuildError::Db(e)
    }
}

impl From<std::io::Error> for BuildError {
    fn from(e: std::io::Error) -> Self {
        BuildError::Io(e)
    }
}

impl From<tokio::task::JoinError> for BuildError {
    fn from(e: tokio::task::JoinError) -> Self {
        BuildError::Task(e)
    }
}

/// What a [`build`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildResult {
    /// The grid agrees with the charts, after drawing this many packs.
    Current { drawn: usize },
    /// An ingest or a region export came in between. The rest is still to do.
    Interrupted,
}

/// A chart as the grid was last drawn from it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct DrawnChart {
    ingested: i64,
    scale: i32,
    bounds: [f64; 4],
}

/// The state of the grid: `state.json`.
#[derive(Debug, Default, Serialize, Deserialize)]
struct GridState {
    version: u32,
    charts: BTreeMap<String, DrawnChart>,
    /// The packs still to draw, each as its root's level, `x` and `y`. The finer level sorts
    /// after the coarser, and is drawn first.
    stale: BTreeSet<(u8, i32, i32)>,
}

impl GridState {
    fn path(dir: &Path) -> PathBuf {
        dir.join("state.json")
    }

    /// The saved state; an empty one, from which everything is drawn, when there is none, or it is
    /// damaged or of another version.
    fn load(dir: &Path) -> GridState {
        std::fs::read(Self::path(dir))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .filter(|state: &GridState| state.version == GRID_VERSION)
            .unwrap_or(GridState {
                version: GRID_VERSION,
                ..GridState::default()
            })
    }

    fn save(&self, dir: &Path) -> std::io::Result<()> {
        replace(&Self::path(dir), &serde_json::to_vec(self)?)
    }

    /// Takes over the charts there are now, and marks the packs stale that the difference touches.
    /// `packs` are the roots of the packs there are.
    fn update(&mut self, charts: &[RoutingChart], packs: &[TileId]) {
        let now: BTreeMap<String, DrawnChart> = charts
            .iter()
            .map(|c| {
                let chart = DrawnChart {
                    ingested: c.ingested_micros,
                    scale: c.scale,
                    bounds: c.bounds,
                };
                (c.name.clone(), chart)
            })
            .collect();
        let differs = |a: &BTreeMap<String, DrawnChart>, b: &BTreeMap<String, DrawnChart>| {
            a.iter()
                .filter(|(name, chart)| b.get(*name) != Some(chart))
                .map(|(_, chart)| chart.clone())
                .collect::<Vec<_>>()
        };
        let mut changed = differs(&now, &self.charts);
        changed.extend(differs(&self.charts, &now));
        let nothing_drawn = self.charts.is_empty();
        self.charts = now;
        // A fine pack exists only where a detailed chart is, but a small-scale chart that covers
        // an ocean changes it too, where the detailed chart ends.
        let mut fine: BTreeSet<TileId> = packs
            .iter()
            .copied()
            .filter(|p| p.level == FINE_ROOT)
            .collect();
        for chart in self.charts.values() {
            if native_level(chart.scale) >= FINE_ROOT {
                fine.extend(roots_drawn_from(FINE_ROOT, chart.bounds));
            }
        }
        let mut stale: BTreeSet<TileId> = BTreeSet::new();
        for chart in &changed {
            stale.extend(roots_drawn_from(COARSE_ROOT, chart.bounds));
            stale.extend(
                roots_drawn_from(FINE_ROOT, chart.bounds)
                    .into_iter()
                    .filter(|root| fine.contains(root)),
            );
        }
        if nothing_drawn {
            // Whatever is there was drawn by other rules, or from charts nobody remembers.
            stale.extend(packs);
        }
        self.stale
            .extend(stale.into_iter().map(|t| (t.level, t.x, t.y)));
    }
}

/// Brings the grid up to date with the charts.
///
/// Does nothing when it already is. Stops after a pack when an ingest or an export wants to work
/// (`may_go_on` answers `false`); calling again goes on.
///
/// # Errors
///
/// A [`BuildError`]. What was drawn before it is kept.
pub async fn build(
    state: &AppState,
    may_go_on: impl Fn() -> bool,
) -> Result<BuildResult, BuildError> {
    let dir = state.config.chart_temp_data.join(GRID_DIR);
    std::fs::create_dir_all(&dir)?;
    let charts = state.db.find_routing_charts().await?;
    let mut grid = GridState::load(&dir);
    grid.update(&charts, &list_packs(&dir)?);
    if grid.stale.is_empty() && read_generation(&dir).is_some() {
        return Ok(BuildResult::Current { drawn: 0 });
    }
    tracing::info!("routing grid: {} pack(s) to draw", grid.stale.len());
    grid.save(&dir)?;
    let mut saved = Instant::now();
    let mut drawn = 0;
    while let Some(&(level, x, y)) = grid.stale.last() {
        if !may_go_on() {
            grid.save(&dir)?;
            return Ok(BuildResult::Interrupted);
        }
        let root = TileId::new(level, x, y);
        let tiles = draw_pack(state, &dir, root).await?;
        write_pack(&dir, root, &tiles)?;
        drawn += 1;
        grid.stale.remove(&(level, x, y));
        if saved.elapsed() >= SAVE_EVERY {
            grid.save(&dir)?;
            saved = Instant::now();
        }
    }
    grid.save(&dir)?;
    // Only now, so that the router never takes a half-built first grid for the whole one.
    write_generation(&dir, &jiff::Timestamp::now().as_microsecond().to_string())?;
    tracing::info!("routing grid: current, {drawn} pack(s) drawn");
    Ok(BuildResult::Current { drawn })
}

/// Draws the tiles of one pack.
async fn draw_pack(
    state: &AppState,
    dir: &Path,
    root: TileId,
) -> Result<Vec<(TileId, Vec<u8>)>, BuildError> {
    let levels = if root.level == FINE_ROOT {
        FINE_ROOT..=READ_LEVEL
    } else {
        MIN_LEVEL..=FINE_ROOT - 1
    };
    let (coarsest, finest) = (*levels.start(), *levels.end());
    let charts = Arc::new(outlines(state, padded_bounds(root)).await?);
    let below = |level: u8| {
        let side = 1 << (level - root.level);
        (0..side)
            .flat_map(move |y| (0..side).map(move |x| (x, y)))
            .map(move |(x, y)| TileId::new(level, root.x * side + x, root.y * side + y))
    };
    let mut encoded = Vec::new();
    // The tiles of the level below the one being drawn.
    let mut finer: BTreeMap<TileId, Tile> = BTreeMap::new();
    if root.level == FINE_ROOT {
        let ids: Vec<TileId> = below(READ_LEVEL)
            .filter(|&id| has_tile(charts.iter(), id))
            .collect();
        let mut drawing = futures_util::stream::iter(ids)
            .map(|id| draw_subtree(state, charts.clone(), id))
            .buffer_unordered(CONCURRENCY);
        while let Some((id, tiles, tile)) = drawing.try_next().await? {
            encoded.extend(tiles);
            finer.extend(tile.map(|t| (id, t)));
        }
    } else {
        // The first tile of each fine pack in the area, which the fine packs hold by now.
        let dir = dir.to_owned();
        let ids: Vec<TileId> = below(FINE_ROOT).collect();
        finer = tokio::task::spawn_blocking(move || {
            let mut tiles = BTreeMap::new();
            for id in ids {
                if let Some(pack) = Pack::open(&dir, id)?
                    && let Some(tile) = pack.read(id)?
                {
                    tiles.insert(id, tile);
                }
            }
            Ok::<_, std::io::Error>(tiles)
        })
        .await??;
    }
    let first = if root.level == FINE_ROOT {
        finest - 1
    } else {
        finest
    };
    for level in (coarsest..=first).rev() {
        let mut drawn = BTreeMap::new();
        for id in below(level) {
            if !has_tile(charts.iter(), id) {
                continue;
            }
            let children = id.children().map(|child| finer.remove(&child));
            // A quarter without a finer tile has no chart more detailed than this level, so such
            // charts, and there may be hundreds of them beside it, need not be read.
            let objects = if children.iter().any(Option::is_none) {
                objects(state, id, least_scale(level)).await?
            } else {
                Vec::new()
            };
            let charts = charts.clone();
            let tile = tokio::task::spawn_blocking(move || {
                let coarse: Vec<ChartOutline> = charts
                    .iter()
                    .filter(|c| native_level(c.scale) <= level)
                    .cloned()
                    .collect();
                Source::new(&coarse, &objects).tile(id, &children.each_ref().map(Option::as_ref))
            })
            .await?;
            encoded.push((id, tile.encode()));
            drawn.insert(id, tile);
        }
        finer = drawn;
    }
    encoded.sort_by_key(|(id, _)| *id);
    Ok(encoded)
}

/// Reads and draws a tile of [`READ_LEVEL`] and every tile below it.
async fn draw_subtree(
    state: &AppState,
    charts: Arc<Vec<ChartOutline>>,
    id: TileId,
) -> Result<(TileId, Vec<(TileId, Vec<u8>)>, Option<Tile>), BuildError> {
    let objects = objects(state, id, 0).await?;
    Ok(tokio::task::spawn_blocking(move || {
        let (tiles, tile) = Source::new(&charts, &objects).subtree(id);
        (id, tiles, tile)
    })
    .await?)
}

/// The largest scale, as its denominator, of the charts that are no more detailed than `level`.
fn least_scale(level: u8) -> i32 {
    LEVEL_SCALES
        .iter()
        .rfind(|(finer, _)| *finer > level)
        .map_or(0, |(_, scale)| scale + 1)
}

async fn outlines(state: &AppState, bounds: [f64; 4]) -> Result<Vec<ChartOutline>, BuildError> {
    Ok(state
        .db
        .find_routing_coverages(bounds)
        .await?
        .into_iter()
        .map(|(name, scale, coverage)| ChartOutline {
            name,
            scale,
            coverage,
        })
        .collect())
}

/// The objects that `tile` and the tiles below it are drawn from.
async fn objects(
    state: &AppState,
    tile: TileId,
    least_scale: i32,
) -> Result<Vec<ChartObject>, BuildError> {
    Ok(state
        .db
        .find_routing_objects(padded_bounds(tile), least_scale, LAYERS, ATTRIBUTES)
        .await?
        .into_iter()
        .map(|o| ChartObject {
            chart: o.chart_name,
            layer: o.layer,
            geometry: o.geometry,
            props: o.props,
        })
        .collect())
}

/// The background task that keeps the routing grid current; see the [module docs](self).
pub struct RoutingGridWorker {
    state: Arc<AppState>,
}

impl RoutingGridWorker {
    /// The wait while an ingest or a region export is queued or running.
    pub const POLL: Duration = Duration::from_secs(5);
    /// The wait when the grid is current, or could not be built. A change of the charts that wakes
    /// nobody, such as a nuke, is noticed after it.
    pub const IDLE: Duration = Duration::from_secs(15 * 60);

    pub fn new(state: Arc<AppState>) -> RoutingGridWorker {
        RoutingGridWorker { state }
    }

    /// Runs forever.
    pub async fn run(self) {
        let free =
            || self.state.lock.is_free() && IngestWorker::pending_zips(&self.state).is_empty();
        loop {
            if !free() {
                self.idle(Self::POLL).await;
                continue;
            }
            match build(&self.state, free).await {
                // Look again at once: the charts may have changed during the build.
                Ok(BuildResult::Current { drawn: 1.. }) => {}
                Ok(BuildResult::Interrupted) => self.idle(Self::POLL).await,
                Ok(BuildResult::Current { drawn: 0 }) => self.idle(Self::IDLE).await,
                Err(e) => {
                    tracing::error!("routing grid: {e}");
                    self.idle(Self::IDLE).await;
                }
            }
        }
    }

    /// Sleeps `d`, or until woken.
    async fn idle(&self, d: Duration) {
        let _ = tokio::time::timeout(d, self.state.grid_wake.notified()).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chart(name: &str, scale: i32, bounds: [f64; 4]) -> RoutingChart {
        RoutingChart {
            name: name.to_owned(),
            scale,
            ingested_micros: 1,
            bounds,
        }
    }

    fn drawn(charts: &[RoutingChart]) -> GridState {
        let mut state = GridState::load(Path::new("/nonexistent"));
        state.update(charts, &[]);
        state
    }

    #[test]
    fn only_what_a_changed_chart_touches_is_drawn_again() {
        let harbor = chart("harbor", 12_000, [-122.5, 47.5, -122.4, 47.6]);
        let far = chart("far", 12_000, [-70.1, 42.0, -70.0, 42.1]);
        let mut state = drawn(&[harbor.clone(), far.clone()]);
        let all = std::mem::take(&mut state.stale);
        state.update(&[harbor.clone(), far.clone()], &[]);
        assert!(state.stale.is_empty(), "nothing changed");
        let mut newer = far;
        newer.ingested_micros = 2;
        state.update(&[harbor, newer], &[]);
        assert!(!state.stale.is_empty() && state.stale.len() < all.len());
        // The west coast is untouched.
        assert!(
            state
                .stale
                .iter()
                .all(|(level, x, _)| *x > (1 << level) / 4)
        );
    }

    #[test]
    fn a_deleted_chart_leaves_its_packs_to_be_removed() {
        let harbor = chart("harbor", 12_000, [-122.5, 47.5, -122.4, 47.6]);
        let mut state = drawn(std::slice::from_ref(&harbor));
        let packs: Vec<TileId> = std::mem::take(&mut state.stale)
            .into_iter()
            .map(|(level, x, y)| TileId::new(level, x, y))
            .collect();
        state.update(&[], &packs);
        assert_eq!(state.stale.len(), packs.len());
    }

    #[test]
    fn a_small_scale_chart_marks_no_fine_packs_where_there_is_no_detail() {
        let ocean = chart("ocean", 3_000_000, [-160.0, 10.0, -120.0, 50.0]);
        let state = drawn(&[ocean]);
        assert!(
            state
                .stale
                .iter()
                .all(|(level, _, _)| *level == COARSE_ROOT)
        );
    }

    #[test]
    fn the_least_scale_agrees_with_the_levels() {
        for level in MIN_LEVEL..FINE_ROOT + 2 {
            let scale = least_scale(level);
            assert!(native_level(scale) <= level && native_level(scale - 1) > level);
        }
    }
}
