//! The route search: from two positions to up to three clearly different routes.
//!
//! 1. The ends are moved to water the vessel can use, up to [`SNAP_METERS`] away.
//! 2. The coarse grid gives a way, hopefully: a coarse cell is open when there is a way through
//!    somewhere in it.
//! 3. The fine grid proves it, only in a corridor around it. Where the corridor turns out to be
//!    closed, the coarse steps that led through it are forbidden, and step 2 is taken again. Where
//!    it only leads through water that may be too shallow, the coarse grid learns it, and step 2
//!    looks for something better.
//! 4. The proven path is straightened into few legs, each checked against the same costs.
//! 5. Water near the ways found is made more expensive, and steps 2 to 4 look for another way,
//!    until there are three or none is good enough.
//!
//! Positions are never logged, by this module or by its callers.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::time::{Duration, Instant};

use njord_model::{RouteCandidate, RouteErrorCode, RoutePosition, RouteRequest};

use crate::astar::{Outcome, STEPS, find};
use crate::cell::{
    LAND, MAX_LEVEL, MIN_LEVEL, TILE_CELLS, TileId, UNKNOWN, UNKNOWN_OVERHEAD, cell_meters,
    code_depth, code_overhead, distance_meters, flag, to_cells, to_degrees, world_cells,
};
use crate::cost::{BLOCKED, Budget, Costs, Covering, OPEN, Rules, STEEP, Stop, View};
use crate::raster::walk;
use crate::store::Grid;

const NAUTICAL_MILE: f64 = 1852.0;
/// Positions farther apart than this are not searched.
const MAX_DISTANCE: f64 = 500.0 * NAUTICAL_MILE;
/// How far an end may be moved to water the vessel can use, in meters.
pub const SNAP_METERS: f64 = 250.0;
/// An end is only moved to water at least this large, in cells of the finest level: a pool behind
/// a breakwater, or between two hazards, leads nowhere.
const SNAP_WATER: usize = 1500;
/// The most cells of the coarse grid around the two ends.
const COARSE_CELLS: f64 = 5_000_000.0;
/// The finest level the first look uses.
const COARSE_LEVEL: u8 = 12;
/// How far from the coarse way the fine search looks, in meters, and at least this many coarse
/// cells.
const CORRIDOR_METERS: f64 = 700.0;
const CORRIDOR_CELLS: i32 = 3;
/// The length of the pieces a long way is refined in.
const PIECE_METERS: f64 = 12.0 * NAUTICAL_MILE;
/// This close to an end the fine search always uses the finest level.
const APPROACH_METERS: f64 = 5.0 * NAUTICAL_MILE;
/// How often a corridor may turn out to be closed before the search gives up on a way.
const MAX_REPAIRS: usize = 40;
/// How often the first way may be looked for again, because it led through water that may be too
/// shallow where the coarse grid had promised better.
const MAX_LOOKS: usize = 4;
/// This close to an end such water is taken as it is, in meters: the vessel has to get there.
const HARBOR_METERS: f64 = 500.0;
/// The most routes returned.
const MAX_ROUTES: usize = 3;
/// No route costs more than this many times the cheapest (judgment).
const MAX_RELATIVE_COST: f64 = 1.3;
/// What a leg may cost more than the path it replaces: this share of it, and this many meters of
/// open water for the turn it saves.
const LEG_SHARE: f64 = 0.01;
const TURN_METERS: f64 = 60.0;
/// What entering a [`STEEP`] cell adds to the cost of a leg, in cells of open water of
/// [`MAX_LEVEL`]: without it a leg would cut the corner of a shoal that a small turn avoids.
const STEEP_ENTRY: f64 = 20.0;

/// Finds the routes for `request`, the cheapest first.
///
/// When the time or the memory of `budget` runs out after a route was found, that route is the
/// answer.
///
/// # Errors
///
/// A [`Failure`]: why there is no route.
pub fn routes(
    grid: &Grid,
    request: &RouteRequest,
    budget: &Budget,
) -> Result<Vec<RouteCandidate>, Failure> {
    check_request(request)?;
    let start = (request.start.longitude, request.start.latitude);
    let end = (request.end.longitude, request.end.latitude);
    let direct = distance_meters(start, end);
    // Across the antimeridian the grid's two edges meet, and the search does not know it.
    if direct > MAX_DISTANCE || (start.0 - end.0).abs() > 180.0 {
        return Err(RouteErrorCode::TooFar.into());
    }
    let rules = Rules::new(request.draft, request.height);
    let fine = FineLevels::new(grid, budget, rules);
    let from = snap(&fine, budget, start, RouteErrorCode::StartNotNavigable)?;
    let to = snap(&fine, budget, end, RouteErrorCode::EndNotNavigable)?;
    let search = Search::new(grid, budget, rules, fine, from, to, direct);

    let first = search.next_way(None)?;
    let mut found = vec![first];
    let begun = budget.left();
    while found.len() < MAX_ROUTES {
        // Another way takes about as long as the first. Do not start what cannot be finished.
        if budget.left() < begun / 3 {
            break;
        }
        match search.next_way(Some(&found)) {
            Ok(way) => found.push(way),
            Err(Failure::NoRoute(_)) | Err(Failure::Stopped(Stop::Timeout | Stop::Memory)) => break,
            Err(e) => return Err(e),
        }
    }
    found.sort_by(|a, b| a.cost.total_cmp(&b.cost));
    let least = found[0].cost.max(f64::MIN_POSITIVE);
    found
        .iter()
        .filter(|way| way.cost <= least * MAX_RELATIVE_COST)
        .map(|way| describe(grid, &rules, start, end, way, (way.cost / least).max(1.0)))
        .collect()
}

/// Why a search has no route.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The answer is that there is none, for this reason.
    NoRoute(RouteErrorCode),
    /// The search was stopped before it knew.
    Stopped(Stop),
}

impl From<RouteErrorCode> for Failure {
    fn from(code: RouteErrorCode) -> Self {
        Failure::NoRoute(code)
    }
}

impl From<Stop> for Failure {
    fn from(stop: Stop) -> Self {
        Failure::Stopped(stop)
    }
}

impl From<std::io::Error> for Failure {
    fn from(e: std::io::Error) -> Self {
        Failure::Stopped(Stop::Grid(e.to_string()))
    }
}

impl Failure {
    /// The code the failure is answered with.
    pub fn code(&self) -> RouteErrorCode {
        match self {
            Failure::NoRoute(code) => *code,
            Failure::Stopped(Stop::Timeout | Stop::Cancelled) => RouteErrorCode::Timeout,
            Failure::Stopped(Stop::Memory) => RouteErrorCode::TooComplex,
            Failure::Stopped(Stop::Grid(_)) => RouteErrorCode::Unavailable,
        }
    }
}

fn check_request(request: &RouteRequest) -> Result<(), Failure> {
    let position = |p: &RoutePosition| {
        (-85.0..=85.0).contains(&p.latitude) && (-180.0..=180.0).contains(&p.longitude)
    };
    let meters = |m: Option<f64>, most: f64| m.is_none_or(|m| m >= 0.0 && m <= most);
    let sound = position(&request.start)
        && position(&request.end)
        && meters(request.draft, 30.0)
        && meters(request.height, 100.0);
    if sound {
        Ok(())
    } else {
        Err(RouteErrorCode::InvalidRequest.into())
    }
}

/// A place in cells of [`MAX_LEVEL`].
type Place = (f64, f64);

/// The middle of cell `cell` of `level`.
fn middle(level: u8, cell: (i32, i32)) -> Place {
    let size = f64::from(1u32 << (MAX_LEVEL - level));
    (
        (f64::from(cell.0) + 0.5) * size,
        (f64::from(cell.1) + 0.5) * size,
    )
}

/// The cell of `level` that `place` is in.
fn cell_of(level: u8, place: Place) -> (i32, i32) {
    let size = f64::from(1u32 << (MAX_LEVEL - level));
    (
        (place.0 / size).floor() as i32,
        (place.1 / size).floor() as i32,
    )
}

/// The distance from `place` to the leg `a`–`b`.
fn distance_to_leg(place: Place, a: Place, b: Place) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let square = dx * dx + dy * dy;
    let t = if square > 0.0 {
        (((place.0 - a.0) * dx + (place.1 - a.1) * dy) / square).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (a.0 + t * dx - place.0).hypot(a.1 + t * dy - place.1)
}

/// The costs of the fine levels, each worked out as it is needed and shared by a whole search.
struct FineLevels<'a> {
    grid: &'a Grid,
    levels: Vec<Costs<'a>>,
}

impl<'a> FineLevels<'a> {
    fn new(grid: &'a Grid, budget: &'a Budget, rules: Rules) -> FineLevels<'a> {
        FineLevels {
            grid,
            levels: (MIN_LEVEL..=MAX_LEVEL)
                .map(|level| Costs::new(grid, budget, rules, level, View::Safe))
                .collect(),
        }
    }

    fn at(&self, level: u8) -> &Costs<'a> {
        &self.levels[usize::from(level - MIN_LEVEL)]
    }

    /// The cost of the straight leg from `a` to `b` on `level`, in cells of open water of
    /// [`MAX_LEVEL`]. `None` when it is blocked, or costs more than `limit`.
    fn leg(&self, level: u8, a: Place, b: Place, limit: f64) -> Option<f64> {
        let size = f64::from(1u32 << (MAX_LEVEL - level));
        let costs = self.at(level);
        let mut total = 0.0;
        let mut before = STEEP;
        let whole = walk(
            (a.0 / size, a.1 / size),
            (b.0 / size, b.1 / size),
            &mut |x, y, length| {
                let cost = costs.at(x, y);
                total += length * size * f64::from(cost) / f64::from(OPEN);
                if cost >= STEEP && before < STEEP {
                    total += STEEP_ENTRY;
                }
                before = cost;
                cost != BLOCKED && total <= limit
            },
        );
        whole.then_some(total)
    }

    /// The finest level the grid has around the cells of a coarse way, no finer than `most`.
    fn detail(&self, level: u8, cells: &[(i32, i32)], most: u8) -> std::io::Result<u8> {
        let mut seen = HashSet::new();
        let mut finest = level;
        for &cell in cells {
            let (x, y) = middle(level, cell);
            let side = f64::from(TILE_CELLS);
            let id = TileId::new(MAX_LEVEL, (x / side) as i32, (y / side) as i32).ancestor(most);
            if seen.insert(id)
                && let Some((found, _)) = self.grid.covering(id)?
            {
                finest = finest.max(found.level);
            }
        }
        Ok(finest.min(most))
    }
}

/// Moves an end to the closest water the vessel can use.
fn snap(
    fine: &FineLevels,
    budget: &Budget,
    position: (f64, f64),
    refusal: RouteErrorCode,
) -> Result<Place, Failure> {
    let costs = fine.at(MAX_LEVEL);
    let (px, py) = to_cells(MAX_LEVEL, position.0, position.1);
    let (cx, cy) = (px.floor() as i32, py.floor() as i32);
    let reach = (SNAP_METERS / cell_meters(MAX_LEVEL, position.1)).ceil() as i32;
    let mut around: Vec<(i32, i32)> = (-reach..=reach)
        .flat_map(|dy| (-reach..=reach).map(move |dx| (dx, dy)))
        .filter(|(dx, dy)| dx * dx + dy * dy <= reach * reach)
        .collect();
    around.sort_unstable_by_key(|(dx, dy)| dx * dx + dy * dy);
    let mut pools: HashSet<(i32, i32)> = HashSet::new();
    for (dx, dy) in around {
        let cell = (cx + dx, cy + dy);
        if costs.at(cell.0, cell.1) == BLOCKED || pools.contains(&cell) {
            continue;
        }
        let water = flood(costs, cell, SNAP_WATER);
        budget.check()?;
        if water.len() >= SNAP_WATER {
            return Ok(middle(MAX_LEVEL, cell));
        }
        pools.extend(water);
    }
    costs.check()?;
    Err(refusal.into())
}

/// The open cells connected to `from` by their sides, up to `most` of them.
fn flood(costs: &Costs, from: (i32, i32), most: usize) -> HashSet<(i32, i32)> {
    let mut seen = HashSet::from([from]);
    let mut next = VecDeque::from([from]);
    while let Some((x, y)) = next.pop_front() {
        for (dx, dy) in &STEPS[..4] {
            if seen.len() >= most {
                return seen;
            }
            let cell = (x + dx, y + dy);
            if costs.at(cell.0, cell.1) != BLOCKED && seen.insert(cell) {
                next.push_back(cell);
            }
        }
    }
    seen
}

/// The coarse cells the search may use, and one bit for each.
#[derive(Clone, Copy)]
struct Area {
    x0: i32,
    y0: i32,
    width: i32,
    height: i32,
}

impl Area {
    fn index(&self, x: i32, y: i32) -> Option<usize> {
        let (x, y) = (x - self.x0, y - self.y0);
        ((0..self.width).contains(&x) && (0..self.height).contains(&y))
            .then(|| y as usize * self.width as usize + x as usize)
    }
}

/// A set of the cells of an [`Area`].
struct Cells {
    area: Area,
    bits: Vec<u64>,
}

impl Cells {
    fn none(area: Area) -> Cells {
        let cells = area.width as usize * area.height as usize;
        Cells {
            area,
            bits: vec![0; cells.div_ceil(64)],
        }
    }

    fn insert(&mut self, x: i32, y: i32) {
        if let Some(i) = self.area.index(x, y) {
            self.bits[i / 64] |= 1 << (i % 64);
        }
    }

    #[inline]
    fn contains(&self, x: i32, y: i32) -> bool {
        self.area
            .index(x, y)
            .is_some_and(|i| self.bits[i / 64] & (1 << (i % 64)) != 0)
    }

    /// Adds every cell within `radius` cells of `cells`.
    fn insert_around(&mut self, cells: &[(i32, i32)], radius: i32) {
        // Half the radius apart, the squares still overlap.
        let step = (radius / 2).max(1) as usize;
        for &(cx, cy) in cells.iter().step_by(step).chain(cells.last()) {
            for y in cy - radius..=cy + radius {
                for x in cx - radius..=cx + radius {
                    self.insert(x, y);
                }
            }
        }
    }
}

/// A way that has been proven on the fine grid.
struct Way {
    /// The coarse cells it was found through.
    coarse: Vec<(i32, i32)>,
    /// The ends of its legs.
    legs: Vec<Place>,
    /// Its cost in cells of open water of [`MAX_LEVEL`].
    cost: f64,
}

/// The cells of a path and the level they are on.
type FinePath = (Rc<Vec<(i32, i32)>>, u8);

/// What a fine path was looked for with: the coarse cells its corridor is around, the cells of
/// [`MAX_LEVEL`] it runs between, and the level it was first tried at.
type PieceKey = (Vec<(i32, i32)>, (i32, i32), (i32, i32), u8);

/// A coarse cell and the index in [`STEPS`] of a step out of it.
type Step = ((i32, i32), usize);

struct Search<'a> {
    budget: &'a Budget,
    fine: FineLevels<'a>,
    coarse: Costs<'a>,
    area: Area,
    from: Place,
    to: Place,
    /// The distance between the ends in meters.
    direct: f64,
    /// The side of a coarse cell in meters.
    meters: f64,
    /// Coarse steps the fine grid has shown to be closed.
    closed: RefCell<HashSet<Step>>,
    /// What coarse cells have turned out to cost where that is much more than the coarse grid says.
    learned: RefCell<HashMap<(i32, i32), u8>>,
    /// The fine paths found so far. A way that was closed in one place is looked for again, and is
    /// mostly the same.
    refined: RefCell<HashMap<PieceKey, FinePath>>,
}

impl<'a> Search<'a> {
    fn new(
        grid: &'a Grid,
        budget: &'a Budget,
        rules: Rules,
        fine: FineLevels<'a>,
        from: Place,
        to: Place,
        direct: f64,
    ) -> Search<'a> {
        // Room for a detour: half the distance, from 8 to 30 nautical miles, to every side.
        let margin = (direct / 2.0).clamp(8.0 * NAUTICAL_MILE, 30.0 * NAUTICAL_MILE);
        let latitude = to_degrees(MAX_LEVEL, 0.0, (from.1 + to.1) / 2.0).1;
        let around = margin / cell_meters(MAX_LEVEL, latitude);
        let (west, east) = (from.0.min(to.0) - around, from.0.max(to.0) + around);
        let (north, south) = (from.1.min(to.1) - around, from.1.max(to.1) + around);
        let mut level = COARSE_LEVEL;
        let size = |level: u8| f64::from(1u32 << (MAX_LEVEL - level));
        while level > MIN_LEVEL
            && (east - west) * (south - north) / size(level).powi(2) > COARSE_CELLS
        {
            level -= 1;
        }
        let last = world_cells(level) as i32 - 1;
        let place = |v: f64| ((v / size(level)).floor() as i32).clamp(0, last);
        let (x0, y0) = (place(west), place(north));
        Search {
            budget,
            fine,
            coarse: Costs::new(grid, budget, rules, level, View::Hopeful),
            area: Area {
                x0,
                y0,
                width: place(east) - x0 + 1,
                height: place(south) - y0 + 1,
            },
            from,
            to,
            direct,
            meters: cell_meters(level, latitude),
            closed: RefCell::new(HashSet::new()),
            learned: RefCell::new(HashMap::new()),
            refined: RefCell::new(HashMap::new()),
        }
    }

    fn level(&self) -> u8 {
        self.coarse.level()
    }

    /// The cheapest way, or with `found` the cheapest that is clearly different from those.
    fn next_way(&self, found: Option<&[Way]>) -> Result<Way, Failure> {
        let found = found.unwrap_or_default();
        let least = found.iter().map(|w| w.cost).fold(f64::INFINITY, f64::min);
        let mut near = Cells::none(self.area);
        // Wide enough that the next way does not run beside the last one.
        let radius = (self.apart() / self.meters).ceil() as i32;
        for way in found {
            near.insert_around(&way.coarse, radius);
        }
        // Each try makes the water near the ways found more expensive than the last.
        let factors: &[f32] = if found.is_empty() {
            &[1.0]
        } else {
            &[1.4, 2.5]
        };
        let mut refusal = Failure::NoRoute(RouteErrorCode::NoRoute);
        for &factor in factors {
            let mut repairs = 0;
            let mut looks = 0;
            let mut best: Option<Way> = None;
            loop {
                let coarse = match (self.coarse_path(&near, factor), best.take()) {
                    (Ok(coarse), before) => {
                        best = before;
                        coarse
                    }
                    // Looking for something better does not lose what there is.
                    (Err(_), Some(before)) => return Ok(before),
                    (Err(e), None) => return Err(e),
                };
                if !found.is_empty() {
                    let cost = self.coarse_cost(&coarse);
                    let cheapest = found
                        .iter()
                        .map(|w| self.coarse_cost(&w.coarse))
                        .fold(f64::INFINITY, f64::min);
                    // A little more than the limit, as the fine cost decides.
                    if cost > cheapest * MAX_RELATIVE_COST * 1.1 {
                        return Err(refusal);
                    }
                    if !found.iter().all(|w| self.differs(&coarse, &w.coarse)) {
                        break;
                    }
                }
                let known = self.learned.borrow().len();
                let refined = match (self.refine(&coarse), best.take()) {
                    (Ok(refined), before) => {
                        best = before;
                        refined
                    }
                    (Err(_), Some(before)) => return Ok(before),
                    (Err(e), None) => return Err(e),
                };
                match refined {
                    Some((legs, cost)) => {
                        if cost > least * MAX_RELATIVE_COST {
                            return Err(refusal);
                        }
                        // The fine search may have come back to a way there is already.
                        if found.iter().any(|w| self.same(&legs, &w.legs)) {
                            break;
                        }
                        let way = Way { coarse, legs, cost };
                        let way = match best.take() {
                            Some(before) if before.cost <= way.cost => before,
                            _ => way,
                        };
                        looks += 1;
                        let surprised = self.learned.borrow().len() > known;
                        if !found.is_empty() || !surprised || looks >= MAX_LOOKS {
                            return Ok(way);
                        }
                        best = Some(way);
                    }
                    None => {
                        repairs += 1;
                        // The first way is looked for until the time is up; others are a bonus.
                        if repairs > MAX_REPAIRS || (!found.is_empty() && repairs > 6) {
                            if let Some(best) = best {
                                return Ok(best);
                            }
                            refusal = RouteErrorCode::NoRoute.into();
                            return Err(refusal);
                        }
                    }
                }
            }
        }
        Err(refusal)
    }

    /// How far apart two ways must be somewhere to be different, in meters.
    fn apart(&self) -> f64 {
        (self.direct * 0.03).max(500.0)
    }

    /// The cheapest way over the coarse grid, with the cells of `near` costing `factor` times more.
    fn coarse_path(&self, near: &Cells, factor: f32) -> Result<Vec<(i32, i32)>, Failure> {
        let level = self.level();
        let (start, goal) = (cell_of(level, self.from), cell_of(level, self.to));
        let closed = self.closed.borrow();
        let learned = self.learned.borrow();
        let cost = |x: i32, y: i32| {
            if self.area.index(x, y).is_none() {
                return BLOCKED;
            }
            let mut cost = self.coarse.at(x, y);
            if cost != BLOCKED
                && !learned.is_empty()
                && let Some(&known) = learned.get(&(x, y))
            {
                cost = cost.max(known);
            }
            if (x, y) == start || (x, y) == goal {
                cost = cost.max(OPEN);
            }
            if factor > 1.0 && near.contains(x, y) {
                cost = (f32::from(cost) * factor).min(255.0) as u8;
            }
            cost
        };
        let open = |x, y, step| closed.is_empty() || !closed.contains(&((x, y), step));
        let outcome = find(start, goal, &cost, &open, 1.0, self.budget)?;
        self.coarse.check()?;
        match outcome {
            Outcome::Found { path, .. } => Ok(path),
            Outcome::Closed { .. } => Err(RouteErrorCode::NoRoute.into()),
        }
    }

    /// The cost of a coarse way without anything added, in coarse cells of open water.
    fn coarse_cost(&self, path: &[(i32, i32)]) -> f64 {
        path.windows(2)
            .map(|w| {
                let length = f64::from(w[1].0 - w[0].0).hypot(f64::from(w[1].1 - w[0].1));
                let cost = |c: (i32, i32)| f64::from(self.coarse.at(c.0, c.1).max(OPEN));
                length * (cost(w[0]) + cost(w[1])) / 2.0 / f64::from(OPEN)
            })
            .sum()
    }

    /// Whether `way` goes another way than `other`: somewhere it is [`apart`](Self::apart) from it,
    /// with land in between, or water that is or may be too shallow. Two lines through the same open water are one way.
    fn differs(&self, way: &[(i32, i32)], other: &[(i32, i32)]) -> bool {
        let apart = self.apart() / self.meters;
        let samples = (way.len() / 200).max(1);
        let others: Vec<(i32, i32)> = other.iter().copied().step_by(samples).collect();
        let mut between = 0;
        for &(x, y) in way.iter().step_by(samples) {
            let Some(&(ox, oy)) = others.iter().min_by_key(|(ox, oy)| {
                let (dx, dy) = (i64::from(ox - x), i64::from(oy - y));
                dx * dx + dy * dy
            }) else {
                return true;
            };
            if f64::from(ox - x).hypot(f64::from(oy - y)) < apart {
                continue;
            }
            let center = |x, y| (f64::from(x) + 0.5, f64::from(y) + 0.5);
            let clear = walk(center(x, y), center(ox, oy), &mut |x, y, _| {
                (OPEN - 1..STEEP).contains(&self.coarse.at(x, y))
            });
            if !clear {
                between += 1;
            }
        }
        // More than one line of sight blocked, so that a single rock does not make a second way.
        between >= 3
    }

    /// Whether the legs of one way nowhere get far from those of another.
    fn same(&self, legs: &[Place], other: &[Place]) -> bool {
        /// How far apart the places are that are compared, in cells of [`MAX_LEVEL`].
        const SAMPLE: f64 = 30.0;
        // Straightening moves a way a little closer to the other than the coarse cells were.
        let apart =
            self.apart() * 0.6 / self.meters * f64::from(1u32 << (MAX_LEVEL - self.level()));
        legs.windows(2).all(|leg| {
            let (a, b) = (leg[0], leg[1]);
            let steps = ((b.0 - a.0).hypot(b.1 - a.1) / SAMPLE).ceil().max(1.0) as i32;
            (0..=steps).all(|i| {
                let t = f64::from(i) / f64::from(steps);
                let place = (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1));
                other
                    .windows(2)
                    .any(|leg| distance_to_leg(place, leg[0], leg[1]) < apart)
            })
        })
    }

    /// Proves a coarse way on the fine grid: the ends of its legs, and its cost.
    ///
    /// `None` when its corridor is closed somewhere. The coarse steps through that place are then
    /// forbidden from now on.
    fn refine(&self, coarse: &[(i32, i32)]) -> Result<Option<(Vec<Place>, f64)>, Failure> {
        let length = coarse.len() as f64 * self.meters;
        // The longer the way, the coarser its middle: 60 nautical miles fit the finest level.
        let miles = length / NAUTICAL_MILE;
        let most = match miles {
            ..=60.0 => MAX_LEVEL,
            ..=160.0 => MAX_LEVEL - 1,
            ..=320.0 => MAX_LEVEL - 2,
            _ => MAX_LEVEL - 3,
        };
        let pieces = self.pieces(coarse, most)?;
        let mut points: Vec<(Place, u8)> = Vec::new();
        let mut at = self.from;
        for (i, piece) in pieces.iter().enumerate() {
            let goal = pieces.get(i + 1).map_or(self.to, |next| next.seam);
            let cells = &coarse[piece.first..=piece.last];
            let Some((path, level)) = self.refine_piece(cells, at, goal, piece.level)? else {
                return Ok(None);
            };
            self.learn(&coarse[piece.first..=piece.last], &path, level);
            points.pop();
            points.extend(self.pull(&path, level).into_iter().map(|p| (p, level)));
            at = goal;
        }
        // The path starts and ends in the middle of cells; the ends are places of their own.
        let last = points.len() - 1;
        (points[0].0, points[last].0) = (self.from, self.to);
        self.straighten(&mut points)?;
        let cost = points
            .windows(2)
            .map(|w| self.leg_cost(w[0], w[1]).unwrap_or(f64::INFINITY))
            .sum();
        self.fine_check()?;
        Ok(Some((points.into_iter().map(|p| p.0).collect(), cost)))
    }

    /// Remembers what the coarse cells around `cells` really cost, where the cheapest fine `path`
    /// through them is steep and the coarse grid had promised better.
    ///
    /// Nothing cheaper leads through the corridor there, so all of its width is as expensive.
    fn learn(&self, cells: &[(i32, i32)], path: &[(i32, i32)], level: u8) {
        let shift = level - self.level();
        let costs = self.fine.at(level);
        let harbor = HARBOR_METERS / self.meters;
        let ends = [self.from, self.to].map(|end| cell_of(self.level(), end));
        let mut steep: HashMap<(i32, i32), (u32, u32)> = HashMap::new();
        for &(x, y) in path {
            let sum = steep.entry((x >> shift, y >> shift)).or_default();
            sum.0 += u32::from(costs.at(x, y));
            sum.1 += 1;
        }
        let radius = self.corridor_radius();
        let mut learned = self.learned.borrow_mut();
        for ((cx, cy), (sum, count)) in steep {
            let cost = (sum / count) as u8;
            let promised = self.coarse.at(cx, cy).max(OPEN);
            let in_harbor = ends
                .iter()
                .any(|e| f64::from(e.0 - cx).hypot(f64::from(e.1 - cy)) <= harbor);
            if cost < STEEP || promised >= STEEP || in_harbor {
                continue;
            }
            for &(x, y) in cells {
                if (x - cx).abs() <= radius && (y - cy).abs() <= radius {
                    for cell in (-radius..=radius)
                        .flat_map(|dy| (-radius..=radius).map(move |dx| (cx + dx, cy + dy)))
                    {
                        let known = learned.entry(cell).or_insert(cost);
                        *known = (*known).max(cost);
                    }
                    break;
                }
            }
        }
    }

    /// How far around a coarse way the fine search looks, in coarse cells.
    fn corridor_radius(&self) -> i32 {
        ((CORRIDOR_METERS / self.meters).ceil() as i32).max(CORRIDOR_CELLS)
    }

    fn fine_check(&self) -> Result<(), Stop> {
        self.budget.check()?;
        self.fine.levels.iter().try_for_each(Costs::check)
    }

    /// Divides a coarse way into pieces that are refined one after the other, at the level each
    /// needs. They meet in open water, where it does not matter much where exactly.
    fn pieces(&self, coarse: &[(i32, i32)], most: u8) -> Result<Vec<Piece>, Failure> {
        let per_piece = ((PIECE_METERS / self.meters) as usize).max(8);
        let approach = (APPROACH_METERS / self.meters) as usize;
        let last = coarse.len() - 1;
        let mut cuts = vec![(0, self.from)];
        let mut target = if most < MAX_LEVEL {
            approach
        } else {
            per_piece
        };
        while target + per_piece / 2 < last {
            let slack = per_piece / 6;
            let window = target.saturating_sub(slack)..=(target + slack).min(last - 1);
            let mut candidates: Vec<usize> = window.collect();
            candidates
                .sort_by_key(|&i| (self.coarse.at(coarse[i].0, coarse[i].1), i.abs_diff(target)));
            // A place is good when it is open on the coarsest level the pieces beside it may use.
            let level = most.max(self.level());
            let place = candidates.iter().take(24).find_map(|&i| {
                let cell = cell_of(level, middle(self.level(), coarse[i]));
                (self.fine.at(level).at(cell.0, cell.1) != BLOCKED)
                    .then(|| (i, middle(level, cell)))
            });
            if let Some(place) = place {
                cuts.push(place);
            }
            target += per_piece;
            // The last approach starts a piece of its own.
            if most < MAX_LEVEL && target < last - approach.min(last) && target + per_piece > last {
                target = last - approach;
            }
        }
        let mut pieces = Vec::with_capacity(cuts.len());
        for (i, &(first, seam)) in cuts.iter().enumerate() {
            let end = cuts.get(i + 1).map_or(last, |c| c.0);
            let cells = &coarse[first..=end];
            let near_end = first < approach || end + approach > last;
            let most = if near_end { MAX_LEVEL } else { most };
            pieces.push(Piece {
                first,
                last: end,
                seam,
                level: self.fine.detail(self.level(), cells, most)?,
            });
        }
        Ok(pieces)
    }

    /// The cheapest fine path from `from` to `to` in the corridor around `cells`, and the level it
    /// is on, first tried at `level` and then at finer ones. `None` when there is none at any, as
    /// [`refine`](Self::refine) says.
    fn refine_piece(
        &self,
        cells: &[(i32, i32)],
        from: Place,
        to: Place,
        level: u8,
    ) -> Result<Option<FinePath>, Failure> {
        let key = (
            cells.to_vec(),
            cell_of(MAX_LEVEL, from),
            cell_of(MAX_LEVEL, to),
            level,
        );
        if let Some(path) = self.refined.borrow().get(&key) {
            return Ok(Some(path.clone()));
        }
        let radius = self.corridor_radius();
        let mut corridor = Cells::none(self.around(cells, radius));
        corridor.insert_around(cells, radius);
        let finest = self.fine.detail(self.level(), cells, MAX_LEVEL)?;
        let mut level = level;
        loop {
            let shift = level - self.level();
            let costs = self.fine.at(level);
            let (start, goal) = (cell_of(level, from), cell_of(level, to));
            let cost = |x: i32, y: i32| {
                if corridor.contains(x >> shift, y >> shift) {
                    let cost = costs.at(x, y);
                    // The ends were found open on a finer level.
                    if (x, y) == start || (x, y) == goal {
                        cost.max(OPEN)
                    } else {
                        cost
                    }
                } else {
                    BLOCKED
                }
            };
            let outcome = find(start, goal, &cost, &|_, _, _| true, 1.0, self.budget)?;
            costs.check()?;
            match outcome {
                Outcome::Found { path, .. } => {
                    self.budget
                        .take((path.len() + key.0.len()) * size_of::<(i32, i32)>());
                    let path = (Rc::new(path), level);
                    self.refined.borrow_mut().insert(key, path.clone());
                    return Ok(Some(path));
                }
                Outcome::Closed { .. } if level < finest => level += 1,
                Outcome::Closed { reached } => {
                    let reached: HashSet<(i32, i32)> = reached
                        .cells()
                        .iter()
                        .map(|(x, y)| (x >> shift, y >> shift))
                        .collect();
                    if self.forbid(&corridor, &reached) {
                        return Ok(None);
                    }
                    return Err(RouteErrorCode::NoRoute.into());
                }
            }
        }
    }

    /// The part of the area that holds `cells` and `radius` cells around them.
    fn around(&self, cells: &[(i32, i32)], radius: i32) -> Area {
        let least = |f: fn(&(i32, i32)) -> i32| cells.iter().map(f).min().unwrap_or(0) - radius;
        let most = |f: fn(&(i32, i32)) -> i32| cells.iter().map(f).max().unwrap_or(0) + radius;
        let x0 = least(|c| c.0).max(self.area.x0);
        let y0 = least(|c| c.1).max(self.area.y0);
        Area {
            x0,
            y0,
            width: most(|c| c.0).min(self.area.x0 + self.area.width - 1) - x0 + 1,
            height: most(|c| c.1).min(self.area.y0 + self.area.height - 1) - y0 + 1,
        }
    }

    /// Forbids every coarse step in `corridor` out of the cells the fine search reached, and back.
    /// Whether any of them was still allowed.
    fn forbid(&self, corridor: &Cells, reached: &HashSet<(i32, i32)>) -> bool {
        let mut closed = self.closed.borrow_mut();
        let before = closed.len();
        for &(x, y) in reached {
            for (i, (dx, dy)) in STEPS.iter().enumerate() {
                let next = (x + dx, y + dy);
                if corridor.contains(next.0, next.1) && !reached.contains(&next) {
                    let back = STEPS
                        .iter()
                        .position(|s| *s == (-dx, -dy))
                        .expect("every step has its opposite");
                    closed.insert(((x, y), i));
                    closed.insert((next, back));
                }
            }
        }
        closed.len() > before
    }

    /// Replaces the steps of a fine path by as few legs as cost no more than they do.
    fn pull(&self, path: &[(i32, i32)], level: u8) -> Vec<Place> {
        let places: Vec<Place> = path.iter().map(|&c| middle(level, c)).collect();
        let mut so_far = Vec::with_capacity(places.len());
        let mut total = 0.0;
        so_far.push(0.0);
        for pair in places.windows(2) {
            total += self
                .fine
                .leg(level, pair[0], pair[1], f64::INFINITY)
                // A diagonal step, whose exact line runs through a corner.
                .unwrap_or_else(|| (pair[1].0 - pair[0].0).hypot(pair[1].1 - pair[0].1));
            so_far.push(total);
        }
        let turn = self.turn(places[0]);
        let good = |i: usize, j: usize| {
            let path = so_far[j] - so_far[i];
            self.fine
                .leg(level, places[i], places[j], path * (1.0 + LEG_SHARE) + turn)
                .is_some()
        };
        let mut legs = vec![places[0]];
        let mut at = 0;
        while at + 1 < places.len() {
            // Twice as far each time while it works, then the last place that does.
            let mut reach = 1;
            while at + reach * 2 < places.len() && good(at, at + reach * 2) {
                reach *= 2;
            }
            let mut low = at + reach;
            let mut high = (at + reach * 2).min(places.len());
            while high - low > 1 {
                let half = (low + high) / 2;
                if good(at, half) {
                    low = half;
                } else {
                    high = half;
                }
            }
            legs.push(places[low]);
            at = low;
        }
        legs
    }

    /// What one turn is worth, in cells of open water.
    fn turn(&self, at: Place) -> f64 {
        let latitude = to_degrees(MAX_LEVEL, at.0, at.1).1;
        TURN_METERS / cell_meters(MAX_LEVEL, latitude)
    }

    /// The cost of the leg between two points, on the finer of their levels.
    fn leg_cost(&self, a: (Place, u8), b: (Place, u8)) -> Option<f64> {
        self.fine.leg(a.1.max(b.1), a.0, b.0, f64::INFINITY)
    }

    /// Moves the ends of the legs, and removes them, while that makes the route cheaper.
    fn straighten(&self, points: &mut Vec<(Place, u8)>) -> Result<(), Failure> {
        const ROUNDS: usize = 6;
        const DISTANCES: [f64; 4] = [48.0, 12.0, 3.0, 1.0];
        for _ in 0..ROUNDS {
            let mut better = false;
            let mut i = 1;
            while i + 1 < points.len() {
                self.budget.check()?;
                let (before, here, after) = (points[i - 1], points[i], points[i + 1]);
                let via =
                    |p: (Place, u8)| Some(self.leg_cost(before, p)? + self.leg_cost(p, after)?);
                let mut least = via(here).unwrap_or(f64::INFINITY);
                let level = before.1.max(here.1).max(after.1);
                let turn = self.turn(here.0);
                if self
                    .fine
                    .leg(level, before.0, after.0, least + turn)
                    .is_some()
                {
                    points.remove(i);
                    better = true;
                    continue;
                }
                let mut best = here;
                for distance in DISTANCES {
                    let around = best;
                    for (dx, dy) in STEPS {
                        let place = (
                            around.0.0 + f64::from(dx) * distance,
                            around.0.1 + f64::from(dy) * distance,
                        );
                        if let Some(cost) = via((place, around.1))
                            && cost < least * 0.9995
                        {
                            (best, least) = ((place, around.1), cost);
                        }
                    }
                }
                if best != here {
                    points[i] = best;
                    better = true;
                }
                i += 1;
            }
            if !better {
                break;
            }
        }
        Ok(())
    }
}

/// A piece of a coarse way.
struct Piece {
    /// Its first and last coarse cell, by their place in the way.
    first: usize,
    last: usize,
    /// Where it starts.
    seam: Place,
    /// The level to try first.
    level: u8,
}

/// A route touches the depth of a cell when it is in it for this long, in meters. The cells on the
/// border of a shoal are shallow as a whole, and brushing the corner of one is not crossing it.
const TOUCH_METERS: f64 = 2.0;

/// What the finest grid says along a route.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Along {
    /// How much of it lies in a traffic lane or a separation zone, in meters.
    pub lane_meters: f64,
    /// How much of it lies where the vessel must not go, in meters: on land, in water that is
    /// certainly too shallow, on a hazard, under something too low, or where entry is prohibited.
    pub blocked_meters: f64,
    /// How much of it lies in water whose charted range begins too shallow, or within the standoff
    /// of a hazard, in meters.
    pub doubtful_meters: f64,
    /// How much of it lies where no chart gives a depth, in meters.
    pub uncharted_meters: f64,
    /// The least charted depth, in meters. Infinity when none is charted.
    pub shallowest: f64,
    /// The least clearance under anything that crosses over it, in meters. 0 when one is not known.
    pub lowest_overhead: f64,
}

/// Reads the finest grid along the legs between `points`, `(longitude, latitude)` positions, for a
/// vessel with these `rules`.
///
/// # Errors
///
/// The grid cannot be read.
pub fn along(grid: &Grid, rules: &Rules, points: &[(f64, f64)]) -> std::io::Result<Along> {
    let mut found = Along {
        lane_meters: 0.0,
        blocked_meters: 0.0,
        doubtful_meters: 0.0,
        uncharted_meters: 0.0,
        shallowest: f64::INFINITY,
        lowest_overhead: f64::INFINITY,
    };
    let least = rules.least_code();
    let mut tiles: HashMap<(i32, i32), Option<Covering>> = HashMap::new();
    let mut error = None;
    for pair in points.windows(2) {
        let meters = cell_meters(MAX_LEVEL, (pair[0].1 + pair[1].1) / 2.0);
        let ends = [pair[0], pair[1]].map(|p| to_cells(MAX_LEVEL, p.0, p.1));
        walk(ends[0], ends[1], &mut |x, y, length| {
            let key = (x.div_euclid(TILE_CELLS), y.div_euclid(TILE_CELLS));
            let covering = match tiles.entry(key) {
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::hash_map::Entry::Vacant(e) => {
                    match Covering::of(grid, TileId::new(MAX_LEVEL, key.0, key.1)) {
                        Ok(covering) => e.insert(covering),
                        Err(e) => {
                            error = Some(e);
                            return false;
                        }
                    }
                }
            };
            let Some(covering) = covering else {
                found.uncharted_meters += length * meters;
                return true;
            };
            let i = covering.index(x.rem_euclid(TILE_CELLS), y.rem_euclid(TILE_CELLS));
            let tile = &covering.tile;
            let flags = tile.flags.get(i);
            if flags & (flag::LANE | flag::SEPARATION) != 0 {
                found.lane_meters += length * meters;
            }
            let depth = tile.depth.get(i);
            let overhead = tile.overhead.get(i);
            let clearance = code_overhead(overhead);
            let hazard = tile.hazard.get(i) < least;
            if depth == LAND
                || tile.deepest.get(i) < least
                || hazard && flags & flag::HAZARD != 0
                || rules.least_overhead.is_some_and(|least| clearance < least)
                || flags & flag::NO_ENTRY != 0
            {
                found.blocked_meters += length * meters;
            }
            if depth == UNKNOWN {
                found.uncharted_meters += length * meters;
            } else if length * meters >= TOUCH_METERS {
                found.shallowest = found.shallowest.min(code_depth(depth));
                if depth < least || hazard {
                    found.doubtful_meters += length * meters;
                }
            }
            found.lowest_overhead = found.lowest_overhead.min(match overhead {
                UNKNOWN_OVERHEAD => 0.0,
                _ => clearance,
            });
            true
        });
    }
    error.map_or(Ok(found), Err)
}

/// The wire form of a way, between the positions that were asked for.
fn describe(
    grid: &Grid,
    rules: &Rules,
    start: (f64, f64),
    end: (f64, f64),
    way: &Way,
    relative_cost: f64,
) -> Result<RouteCandidate, Failure> {
    let inner: Vec<(f64, f64)> = way
        .legs
        .iter()
        .map(|p| to_degrees(MAX_LEVEL, p.0, p.1))
        .collect();
    // What the water says is about the part the search answers for, not about the last meters to
    // a dock.
    let along = along(grid, rules, &inner)?;
    let mut points = inner;
    // An end that was already in open water, to within a cell, needs no leg of its own.
    let near = |a: (f64, f64), b| distance_meters(a, b) < 1.5 * cell_meters(MAX_LEVEL, a.1);
    if near(start, points[0]) {
        points[0] = start;
    } else {
        points.insert(0, start);
    }
    let last = points.len() - 1;
    if last > 0 && near(end, points[last]) {
        points[last] = end;
    } else {
        points.push(end);
    }
    Ok(RouteCandidate {
        distance_meters: points.windows(2).map(|w| distance_meters(w[0], w[1])).sum(),
        points: points
            .into_iter()
            .map(|(longitude, latitude)| RoutePosition {
                latitude,
                longitude,
            })
            .collect(),
        relative_cost,
        lane_meters: along.lane_meters,
        doubtful_meters: along.doubtful_meters,
        uncharted_meters: along.uncharted_meters,
        shallowest_meters: along
            .shallowest
            .is_finite()
            .then_some(along.shallowest.max(0.0)),
        lowest_overhead_meters: along
            .lowest_overhead
            .is_finite()
            .then_some(along.lowest_overhead),
    })
}

/// The deadline `limit` from now.
pub fn deadline(limit: Duration) -> Instant {
    Instant::now() + limit
}
