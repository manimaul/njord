//! Scores the route search over a built routing grid against reference routes, with today's search
//! in the apps as the baseline.
//!
//! ```text
//! cargo run --release -p njord-router --example route_bench -- <grid dir> <routes.json> \
//!     [--geojson <file>] [--check]
//! ```
//!
//! A reference is `{"name", "draft"?, "height"?, "points": [[latitude, longitude], ...]}`. Its
//! first and last points are the trip. When it has more, the found routes are also measured
//! against it: `off` is the farthest any point of a reference leg is from the closest candidate.
//! `--check` fails when a route crosses a hazard or water too shallow, the 95th percentile of the
//! search times is 5 s or more, or a trip without a route is not marked `"noRoute": true`.
//!
//! The baseline follows the rules of the apps' `RouteFinder` (`docs/auto_route.md` in mxmariner):
//! depth and the distance to shore are all it knows. It reads the same grid, at 13 m cells, so it
//! is that search's judgment on this data, not its exact output.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use njord_model::{RoutePosition, RouteRequest};
use njord_router::astar::{Outcome, find};
use njord_router::cell::{
    TILE_CELLS, TileId, UNKNOWN, cell_meters, code_depth, distance_meters, to_cells, to_degrees,
};
use njord_router::cost::{BLOCKED, Budget, OPEN, Rules};
use njord_router::pack::Tile;
use njord_router::search::{along, routes};
use njord_router::store::Grid;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Reference {
    name: String,
    draft: Option<f64>,
    height: Option<f64>,
    points: Vec<(f64, f64)>,
    #[serde(default)]
    no_route: bool,
}

type Line = Vec<(f64, f64)>;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let grid_dir = PathBuf::from(args.next().ok_or("no grid directory")?);
    let references: Vec<Reference> =
        serde_json::from_slice(&std::fs::read(args.next().ok_or("no routes")?)?)?;
    let (mut geojson, mut check) = (None, false);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--geojson" => geojson = args.next(),
            "--check" => check = true,
            other => return Err(format!("unknown argument {other}").into()),
        }
    }
    let grid = Grid::new(grid_dir, 64 << 20);
    let mut features = Vec::new();
    let mut times = Vec::new();
    let mut problems = Vec::new();
    println!(
        "{:<32} {:>7} {:>5} {:>5} {:>6} {:>6} {:>7} {:>6} {:>7}",
        "", "nm", "cost", "legs", "lane", "zone", "least", "hazard", "off"
    );
    for reference in &references {
        let trip: Line = reference.points.iter().map(|p| (p.1, p.0)).collect();
        let (start, end) = (trip[0], trip[trip.len() - 1]);
        let position = |p: (f64, f64)| RoutePosition {
            latitude: p.1,
            longitude: p.0,
        };
        let request = RouteRequest {
            start: position(start),
            end: position(end),
            draft: reference.draft,
            height: reference.height,
        };
        let least = Rules::new(reference.draft, reference.height).least_depth;
        let begun = Instant::now();
        let budget = Budget::new(
            begun + Duration::from_secs(if check { 4 } else { 30 }),
            256 << 20,
            Arc::new(AtomicBool::new(false)),
        );
        let found = routes(&grid, &request, &budget);
        let took = begun.elapsed().as_secs_f64();
        times.push(took);
        println!(
            "{}: {took:.2} s, {} MB",
            reference.name,
            budget.peak() >> 20
        );
        let mut show = |kind: &str, line: &Line, cost: f64, off: Option<f64>| {
            let score = along(&grid, inner(line)).expect("the grid is readable");
            println!(
                "  {kind:<30} {:>7.1} {:>5.2} {:>5} {:>6.1} {:>6.1} {:>7.1} {:>6} {:>7}",
                length(line) / 1852.0,
                cost,
                line.len() - 1,
                score.lane_meters / 1852.0,
                score.forbidden_meters / 1852.0,
                score.shallowest,
                if score.shallowest_hazard < least {
                    "HIT"
                } else {
                    "-"
                },
                off.map_or(String::new(), |m| format!("{m:.0} m")),
            );
            features.push(json!({
                "type": "Feature",
                "properties": {"name": reference.name, "kind": kind},
                "geometry": {"type": "LineString", "coordinates": line},
            }));
            score
        };
        if trip.len() > 2 {
            show("reference", &trip, 0.0, None);
        }
        match &found {
            Ok(candidates) => {
                for (i, candidate) in candidates.iter().enumerate() {
                    let line: Line = candidate
                        .points
                        .iter()
                        .map(|p| (p.longitude, p.latitude))
                        .collect();
                    let off = (trip.len() > 2).then(|| farthest(&trip, &line));
                    let score = show(
                        &format!("route {}", i + 1),
                        &line,
                        candidate.relative_cost,
                        off,
                    );
                    if score.shallowest_hazard < least || score.shallowest < least {
                        problems.push(format!("{}: route {} is not safe", reference.name, i + 1));
                    }
                }
            }
            Err(failure) => {
                println!("  no route: {:?}", failure.code());
                if !reference.no_route {
                    problems.push(format!("{}: {:?}", reference.name, failure.code()));
                }
            }
        }
        let begun = Instant::now();
        match baseline(&grid, start, end) {
            Some(line) => {
                show("baseline", &line, 0.0, None);
            }
            None => println!("  baseline: no route"),
        }
        println!("  (baseline {:.2} s)", begun.elapsed().as_secs_f64());
    }
    times.sort_by(f64::total_cmp);
    let p95 = times[(times.len() * 95).div_ceil(100) - 1];
    println!("\np95 {p95:.2} s, cache {} MB", grid.stats().bytes >> 20);
    if p95 >= 5.0 {
        problems.push(format!("p95 is {p95:.2} s"));
    }
    if let Some(path) = geojson {
        let collection: Value = json!({"type": "FeatureCollection", "features": features});
        std::fs::write(path, collection.to_string())?;
    }
    for problem in &problems {
        println!("PROBLEM {problem}");
    }
    if check && !problems.is_empty() {
        return Err("the benchmark failed".into());
    }
    Ok(())
}

/// The part of a route the search answers for: without the legs that join its ends to the
/// positions asked for, when those are as short as a moved end's.
fn inner(line: &Line) -> &[(f64, f64)] {
    let short = |a, b| distance_meters(a, b) <= njord_router::search::SNAP_METERS * 1.1;
    let mut part = line.as_slice();
    if part.len() > 2 && short(part[0], part[1]) {
        part = &part[1..];
    }
    if part.len() > 2 && short(part[part.len() - 2], part[part.len() - 1]) {
        part = &part[..part.len() - 1];
    }
    part
}

fn length(line: &Line) -> f64 {
    line.windows(2).map(|w| distance_meters(w[0], w[1])).sum()
}

/// The farthest a place on `from` is from `to`, in meters.
fn farthest(from: &Line, to: &Line) -> f64 {
    let places = |line: &Line| -> Line {
        line.windows(2)
            .flat_map(|w| {
                let steps = (distance_meters(w[0], w[1]) / 100.0).ceil().max(1.0) as i32;
                let (a, b) = (w[0], w[1]);
                (0..=steps).map(move |i| {
                    let t = f64::from(i) / f64::from(steps);
                    (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1))
                })
            })
            .collect()
    };
    let to = places(to);
    places(from)
        .iter()
        .map(|p| {
            to.iter()
                .map(|q| distance_meters(*p, *q))
                .fold(f64::INFINITY, f64::min)
        })
        .fold(0.0, f64::max)
}

/// The route of the apps' own search: at least 5 m deep and 25 m from land, four times the cost
/// under 10 m and again within 100 m of land.
fn baseline(grid: &Grid, start: (f64, f64), end: (f64, f64)) -> Option<Line> {
    const LEVEL: u8 = 13;
    let meters = cell_meters(LEVEL, (start.1 + end.1) / 2.0);
    type Known = HashMap<(i32, i32), Option<(TileId, Arc<Tile>)>>;
    let tiles: RefCell<Known> = RefCell::default();
    let cost = |x: i32, y: i32| {
        let key = (x.div_euclid(TILE_CELLS), y.div_euclid(TILE_CELLS));
        let mut tiles = tiles.borrow_mut();
        let tile = tiles.entry(key).or_insert_with(|| {
            grid.covering(TileId::new(LEVEL, key.0, key.1))
                .expect("the grid is readable")
        });
        let Some((id, tile)) = tile else {
            return BLOCKED;
        };
        let shift = LEVEL - id.level;
        let (cx, cy) = ((x >> shift) & 255, (y >> shift) & 255);
        let i = (cy * TILE_CELLS + cx) as usize;
        let code = tile.depth.get(i);
        let land = f64::from(tile.land.get(i)) / 4.0 * meters * f64::from(1u32 << shift);
        if code <= UNKNOWN || code_depth(code) < 5.0 || land < 25.0 {
            return BLOCKED;
        }
        let shallow = if code_depth(code) < 10.0 { 4 } else { 1 };
        let near = if land < 100.0 { 4 } else { 1 };
        (u32::from(OPEN) * shallow * near).min(255) as u8
    };
    let snap = |p: (f64, f64)| {
        let (x, y) = to_cells(LEVEL, p.0, p.1);
        let (x, y) = (x.floor() as i32, y.floor() as i32);
        let reach = (250.0 / meters).ceil() as i32;
        (-reach..=reach)
            .flat_map(|dy| (-reach..=reach).map(move |dx| (dx, dy)))
            .filter(|(dx, dy)| cost(x + dx, y + dy) != BLOCKED)
            .min_by_key(|(dx, dy)| dx.abs().max(dy.abs()))
            .map(|(dx, dy)| (x + dx, y + dy))
    };
    let (from, to) = (snap(start)?, snap(end)?);
    let budget = Budget::new(
        Instant::now() + Duration::from_secs(20),
        1 << 30,
        Arc::new(AtomicBool::new(false)),
    );
    let Ok(Outcome::Found { path, .. }) = find(from, to, &cost, &|_, _, _| true, 1.5, &budget)
    else {
        return None;
    };
    let clear = |a: (i32, i32), b: (i32, i32)| {
        let steps = 2 * (b.0 - a.0).abs().max((b.1 - a.1).abs()).max(1);
        (0..=steps).all(|i| {
            let t = f64::from(i) / f64::from(steps);
            let at = |a: i32, b: i32| (f64::from(a) + 0.5 + t * f64::from(b - a)).floor() as i32;
            cost(at(a.0, b.0), at(a.1, b.1)) != BLOCKED
        })
    };
    let mut cells = vec![path[0]];
    let mut at = 0;
    while at + 1 < path.len() {
        let next = (at + 1..path.len())
            .step_by(8)
            .chain([path.len() - 1])
            .rev()
            .find(|&i| i == at + 1 || clear(path[at], path[i]))
            .unwrap_or(at + 1);
        cells.push(path[next]);
        at = next;
    }
    let mut line: Line = cells
        .into_iter()
        .map(|(x, y)| to_degrees(LEVEL, f64::from(x) + 0.5, f64::from(y) + 0.5))
        .collect();
    line.insert(0, start);
    line.push(end);
    Some(line)
}
