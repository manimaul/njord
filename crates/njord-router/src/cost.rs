//! What a cell of the routing grid costs a vessel, or that the vessel cannot cross it.
//!
//! A cost is relative to the same distance in open, deep water, whose cost is [`OPEN`]. Everything
//! here that is a number is a judgment, to be settled against reference routes
//! (`docs/AUTO_ROUTE.md`, "The rules").

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use crate::cell::{
    TILE_AREA, TILE_CELLS, TileId, UNKNOWN, cell_meters, code_depth, code_overhead, flag,
    to_degrees,
};
use crate::pack::Tile;
use crate::raster::distances;
use crate::store::Grid;

/// The cost of a cell that cannot be crossed.
pub const BLOCKED: u8 = 0;
/// The cost of a cell of open, deep water.
pub const OPEN: u8 = 16;
/// The least cost there is, along the edge of a traffic lane: what an estimate of the way ahead
/// must assume to never be too high.
pub const LEAST: u8 = 15;

/// The least depth used without a draft, in meters, as the apps' own search has it.
const DEFAULT_DEPTH: f64 = 5.0;
/// The water kept under the keel: this share of the draft, and at least [`LEAST_UNDER_KEEL`].
const UNDER_KEEL_SHARE: f64 = 0.2;
const LEAST_UNDER_KEEL: f64 = 0.5;
/// The air kept above the mast, in meters.
const ABOVE_MAST: f64 = 1.0;
/// Closer to land than this is blocked, in meters.
const LAND_STANDOFF: f64 = 25.0;
/// Closer than this to land or to water too shallow costs more, in meters.
const PREFERRED_CLEARANCE: f64 = 100.0;
/// What the least usable depth, and the closest usable distance to an edge, add to a cost of 1.
/// Both fade: the first to nothing at twice the least depth, the second at the preferred clearance.
const SHALLOW_EXTRA: f64 = 2.0;
const NEAR_EDGE_EXTRA: f64 = 2.0;
/// The cost of a traffic lane. The cheapest way across a strip that costs three times as much
/// enters it at most 20° off square.
const LANE_FACTOR: f64 = 3.0;
/// The cost of an area where entry is restricted, or that is to be avoided.
const CAUTION_FACTOR: f64 = 2.0;
/// What being at the edge of a channel adds to a cost of 1, and the distance from the edge at which
/// half of it is left, in meters.
const CHANNEL_EDGE_EXTRA: f64 = 0.6;
const CHANNEL_HALF_DISTANCE: f64 = 20.0;

/// The water one vessel can use.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rules {
    /// The least depth it can cross, in meters.
    pub least_depth: f64,
    /// The least clearance it fits under, in meters; `None` when its height is not known.
    pub least_overhead: Option<f64>,
}

impl Rules {
    /// The rules for a vessel of this draft and height, in meters, where they are known.
    pub fn new(draft: Option<f64>, height: Option<f64>) -> Rules {
        Rules {
            least_depth: draft.map_or(DEFAULT_DEPTH, |d| {
                d + (d * UNDER_KEEL_SHARE).max(LEAST_UNDER_KEEL)
            }),
            least_overhead: height.map(|h| h + ABOVE_MAST),
        }
    }
}

/// Why a search stopped before it had an answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// The deadline passed.
    Timeout,
    /// The search needed more memory than it may use.
    Memory,
    /// Nobody waits for the answer any more.
    Cancelled,
    /// The routing grid could not be read.
    Grid(String),
}

/// What one search may use: time, and memory.
pub struct Budget {
    deadline: Instant,
    memory: usize,
    used: Cell<usize>,
    peak: Cell<usize>,
    cancelled: Arc<AtomicBool>,
}

impl Budget {
    /// A budget of `memory` bytes until `deadline`, or until `cancelled` is set.
    pub fn new(deadline: Instant, memory: usize, cancelled: Arc<AtomicBool>) -> Budget {
        Budget {
            deadline,
            memory,
            used: Cell::new(0),
            peak: Cell::new(0),
            cancelled,
        }
    }

    /// Whether the search may go on.
    ///
    /// # Errors
    ///
    /// The [`Stop`] that ends it.
    pub fn check(&self) -> Result<(), Stop> {
        if self.cancelled.load(Ordering::Relaxed) {
            Err(Stop::Cancelled)
        } else if self.used.get() > self.memory {
            Err(Stop::Memory)
        } else if Instant::now() >= self.deadline {
            Err(Stop::Timeout)
        } else {
            Ok(())
        }
    }

    /// Counts `bytes` as used; [`check`](Self::check) reports it when that is too much.
    pub fn take(&self, bytes: usize) {
        self.used.set(self.used.get() + bytes);
        self.peak.set(self.peak.get().max(self.used.get()));
    }

    /// Gives back `bytes` that were [taken](Self::take).
    pub fn give_back(&self, bytes: usize) {
        self.used.set(self.used.get().saturating_sub(bytes));
    }

    /// The most memory used at one time so far, in bytes.
    pub fn peak(&self) -> usize {
        self.peak.get()
    }

    /// The time left.
    pub fn left(&self) -> std::time::Duration {
        self.deadline.saturating_duration_since(Instant::now())
    }
}

/// How the cells of a summarized level are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// A cell is open when the vessel can get through somewhere in it. For finding where a way
    /// could lead, which a finer search then proves.
    Hopeful,
    /// A cell is open when the vessel can cross it anywhere. For the way itself.
    Safe,
}

/// The address of a tile within its level.
type Key = (i32, i32);
/// The costs of a tile's cells, `None` where there is no chart.
type TileCosts = Option<Rc<[u8]>>;

/// The costs of the cells of one level for one vessel, worked out a tile at a time.
pub struct Costs<'a> {
    grid: &'a Grid,
    budget: &'a Budget,
    rules: Rules,
    level: u8,
    view: View,
    /// The least [`crate::cell::depth_code`] the vessel can cross.
    least_code: u8,
    tiles: RefCell<HashMap<Key, TileCosts>>,
    last: RefCell<(Key, TileCosts)>,
    error: RefCell<Option<Stop>>,
}

impl<'a> Costs<'a> {
    pub fn new(
        grid: &'a Grid,
        budget: &'a Budget,
        rules: Rules,
        level: u8,
        view: View,
    ) -> Costs<'a> {
        let least_code = (2..=254)
            .find(|&code| code_depth(code) >= rules.least_depth)
            .unwrap_or(255);
        Costs {
            grid,
            budget,
            rules,
            level,
            view,
            least_code,
            tiles: RefCell::new(HashMap::new()),
            last: RefCell::new(((-1, -1), None)),
            error: RefCell::new(None),
        }
    }

    pub fn level(&self) -> u8 {
        self.level
    }

    /// The cost of a cell of the level, [`BLOCKED`] when the vessel cannot cross it.
    ///
    /// A grid that cannot be read is blocked; [`check`](Self::check) tells it from land.
    #[inline]
    pub fn at(&self, x: i32, y: i32) -> u8 {
        let key = (x >> 8, y >> 8);
        let index = (((y & 255) << 8) | (x & 255)) as usize;
        {
            let last = self.last.borrow();
            if last.0 == key {
                return last.1.as_ref().map_or(BLOCKED, |t| t[index]);
            }
        }
        let known = self.tiles.borrow().get(&key).cloned();
        let tile = known.unwrap_or_else(|| self.work_out(key));
        let cost = tile.as_ref().map_or(BLOCKED, |t| t[index]);
        *self.last.borrow_mut() = (key, tile);
        cost
    }

    /// Whether every cost so far could be read.
    ///
    /// # Errors
    ///
    /// [`Stop::Grid`] when the grid could not be read.
    pub fn check(&self) -> Result<(), Stop> {
        self.error.borrow().clone().map_or(Ok(()), Err)
    }

    fn work_out(&self, key: Key) -> TileCosts {
        let tile = match self.tile_costs(TileId::new(self.level, key.0, key.1)) {
            Ok(tile) => tile,
            Err(e) => {
                self.error
                    .borrow_mut()
                    .get_or_insert(Stop::Grid(e.to_string()));
                None
            }
        };
        if tile.is_some() {
            self.budget.take(TILE_AREA);
        }
        self.tiles.borrow_mut().insert(key, tile.clone());
        tile
    }

    fn tile_costs(&self, id: TileId) -> std::io::Result<TileCosts> {
        let last = (1 << self.level) - 1;
        if !(0..=last).contains(&id.x) || !(0..=last).contains(&id.y) {
            return Ok(None);
        }
        let Some(middle) = Covering::of(self.grid, id)? else {
            return Ok(None);
        };
        let (_, y0) = id.origin();
        let latitude = to_degrees(self.level, 0.0, f64::from(y0 + TILE_CELLS / 2)).1;
        let meters = cell_meters(self.level, latitude);
        let shoals = match self.view {
            View::Safe if meters <= PREFERRED_CLEARANCE => Some(self.shoals(id, meters)?),
            _ => None,
        };
        let mut costs = vec![BLOCKED; TILE_AREA];
        for y in 0..TILE_CELLS {
            for x in 0..TILE_CELLS {
                let i = (y * TILE_CELLS + x) as usize;
                let shoal = shoals.as_ref().map(|s| f64::from(s.at(x, y)) * meters);
                costs[i] = self.cell_cost(&middle, middle.index(x, y), meters, shoal);
            }
        }
        Ok(Some(costs.into()))
    }

    /// The cost of cell `i` of `covering`'s tile, `shoal` meters from water too shallow.
    fn cell_cost(&self, covering: &Covering, i: usize, meters: f64, shoal: Option<f64>) -> u8 {
        let tile = &covering.tile;
        let flags = tile.flags.get(i);
        let code = match self.view {
            View::Safe => tile.depth.get(i),
            View::Hopeful => tile.best.get(i),
        };
        if code < self.least_code || flags & (flag::SEPARATION | flag::NO_ENTRY) != 0 {
            return BLOCKED;
        }
        let quarter = meters * f64::from(1u32 << covering.shift) / 4.0;
        let land = f64::from(tile.land.get(i)) * quarter;
        let mut cost = 1.0;
        let too_low = self
            .rules
            .least_overhead
            .is_some_and(|least| code_overhead(tile.overhead.get(i)) < least);
        match self.view {
            View::Safe => {
                if too_low || tile.hazard.get(i) < self.least_code || land < LAND_STANDOFF {
                    return BLOCKED;
                }
            }
            // A bridge has a higher span beside a low one: the finer search finds out.
            View::Hopeful if too_low => cost *= LANE_FACTOR,
            View::Hopeful => {}
        }
        let least = self.rules.least_depth;
        cost *= 1.0 + SHALLOW_EXTRA * (1.0 - (code_depth(code) - least) / least).clamp(0.0, 1.0);
        // A channel runs between shoals. How far to keep from them is what its edge says.
        if flags & flag::CHANNEL == 0 {
            let edge = shoal.unwrap_or(land).min(land);
            cost *= 1.0 + NEAR_EDGE_EXTRA * (1.0 - edge / PREFERRED_CLEARANCE).clamp(0.0, 1.0);
        }
        if flags & flag::LANE != 0 {
            cost *= LANE_FACTOR;
        }
        if flags & flag::CAUTION != 0 {
            cost *= CAUTION_FACTOR;
        }
        if flags & flag::CHANNEL != 0 && self.view == View::Safe {
            let from_edge = f64::from(tile.edge.get(i)) * quarter;
            cost *= 1.0
                + CHANNEL_EDGE_EXTRA * CHANNEL_HALF_DISTANCE / (CHANNEL_HALF_DISTANCE + from_edge);
        }
        if cost == 1.0 && flags & flag::LANE_EDGE != 0 {
            return LEAST;
        }
        (cost * f64::from(OPEN)).round().min(255.0) as u8
    }

    /// The distance of the tile's cells to water too shallow, or land.
    fn shoals(&self, id: TileId, meters: f64) -> std::io::Result<Shoals> {
        let pad = ((PREFERRED_CLEARANCE / meters).ceil() as i32 + 1).min(TILE_CELLS);
        let side = TILE_CELLS + 2 * pad;
        let mut shallow = vec![true; (side * side) as usize];
        for (dy, dx) in (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (dy, dx))) {
            let near = TileId::new(id.level, id.x + dx, id.y + dy);
            let last = (1 << id.level) - 1;
            if !(0..=last).contains(&near.x) || !(0..=last).contains(&near.y) {
                continue;
            }
            let covering = Covering::of(self.grid, near)?;
            // The part of the neighbor inside the padding, in its own cells.
            let span = |d: i32| match d {
                -1 => TILE_CELLS - pad..TILE_CELLS,
                0 => 0..TILE_CELLS,
                _ => 0..pad,
            };
            for y in span(dy) {
                for x in span(dx) {
                    let to = (y + dy * TILE_CELLS + pad) * side + x + dx * TILE_CELLS + pad;
                    let code = covering
                        .as_ref()
                        .map_or(UNKNOWN, |c| c.tile.depth.get(c.index(x, y)));
                    shallow[to as usize] = code < self.least_code;
                }
            }
        }
        Ok(Shoals {
            pad,
            side,
            distance: distances(side, |i| shallow[i]),
        })
    }
}

impl Drop for Costs<'_> {
    fn drop(&mut self) {
        let tiles = self.tiles.borrow().values().flatten().count();
        self.budget.give_back(tiles * TILE_AREA);
    }
}

struct Shoals {
    pad: i32,
    side: i32,
    distance: Vec<f32>,
}

impl Shoals {
    fn at(&self, x: i32, y: i32) -> f32 {
        self.distance[((y + self.pad) * self.side + x + self.pad) as usize]
    }
}

/// The grid tile that answers for a tile of a level: that tile, or a coarser one above it.
pub struct Covering {
    pub tile: Arc<Tile>,
    /// How many levels coarser the answering tile is.
    pub shift: u8,
    /// The first cell of the tile asked for, in the cells of its level.
    origin: (i32, i32),
}

impl Covering {
    /// # Errors
    ///
    /// The grid cannot be read.
    pub fn of(grid: &Grid, id: TileId) -> std::io::Result<Option<Covering>> {
        Ok(grid.covering(id)?.map(|(found, tile)| Covering {
            tile,
            shift: id.level - found.level,
            origin: id.origin(),
        }))
    }

    /// Where in the answering tile cell `(x, y)` of the tile asked for lies.
    #[inline]
    pub fn index(&self, x: i32, y: i32) -> usize {
        let x = ((self.origin.0 + x) >> self.shift) & (TILE_CELLS - 1);
        let y = ((self.origin.1 + y) >> self.shift) & (TILE_CELLS - 1);
        (y * TILE_CELLS + x) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_least_depth_is_the_draft_with_water_under_it() {
        assert_eq!(Rules::new(None, None).least_depth, 5.0);
        assert_eq!(Rules::new(Some(1.5), None).least_depth, 2.0);
        assert_eq!(Rules::new(Some(5.0), None).least_depth, 6.0);
        assert_eq!(Rules::new(None, Some(18.0)).least_overhead, Some(19.0));
    }
}
