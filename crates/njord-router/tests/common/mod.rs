//! A routing grid drawn from synthetic charts, in a square of sea around [`CENTER`].
#![allow(dead_code)]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use geo_types::{Geometry, LineString, Point, Polygon};
use njord_model::{RouteCandidate, RoutePosition, RouteRequest};
use njord_router::cell::{MIN_LEVEL, TileId};
use njord_router::cost::Budget;
use njord_router::pack::{
    COARSE_ROOT, FINE_ROOT, Tile, roots_drawn_from, write_generation, write_pack,
};
use njord_router::raster::{ChartObject, ChartOutline, Source};
use njord_router::search::{Failure, routes};
use njord_router::store::Grid;
use serde_json::{Value, json};

/// The middle of the synthetic sea, `(longitude, latitude)`.
pub const CENTER: (f64, f64) = (-40.0, 47.0);
/// Half the side of the sea, in meters.
pub const HALF: f64 = 5000.0;

/// The position `x` meters east and `y` meters north of [`CENTER`].
pub fn at(x: f64, y: f64) -> (f64, f64) {
    let degree = 111_195.0;
    (
        CENTER.0 + x / (degree * CENTER.1.to_radians().cos()),
        CENTER.1 + y / degree,
    )
}

/// A rectangle in meters from [`CENTER`].
pub fn area(west: f64, south: f64, east: f64, north: f64) -> Geometry {
    let corners = [
        (west, south),
        (east, south),
        (east, north),
        (west, north),
        (west, south),
    ];
    let ring: Vec<(f64, f64)> = corners.iter().map(|c| at(c.0, c.1)).collect();
    Polygon::new(LineString::from(ring), Vec::new()).into()
}

pub fn line(points: &[(f64, f64)]) -> Geometry {
    let points: Vec<(f64, f64)> = points.iter().map(|p| at(p.0, p.1)).collect();
    LineString::from(points).into()
}

pub fn point(x: f64, y: f64) -> Geometry {
    Point::from(at(x, y)).into()
}

pub fn object(chart: &str, layer: &str, geometry: Geometry, props: Value) -> ChartObject {
    ChartObject {
        chart: chart.to_owned(),
        layer: layer.to_owned(),
        geometry,
        props: serde_json::from_value(props).unwrap(),
    }
}

pub fn chart(name: &str, scale: i32, coverage: Geometry) -> ChartOutline {
    ChartOutline {
        name: name.to_owned(),
        scale,
        coverage,
    }
}

/// A grid in a directory of its own, which is removed with it.
pub struct TestGrid {
    pub grid: Grid,
    pub dir: PathBuf,
}

impl Drop for TestGrid {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The grid of a sea 30 m deep on a 1:12000 chart named `sea`, with `objects` in it, each on that
/// chart.
pub fn sea(objects: Vec<(&str, Geometry, Value)>) -> TestGrid {
    let whole = area(-HALF, -HALF, HALF, HALF);
    let mut all = vec![object(
        "sea",
        "DEPARE",
        whole.clone(),
        json!({"DRVAL1": 30.0}),
    )];
    all.extend(
        objects
            .into_iter()
            .map(|(layer, geometry, props)| object("sea", layer, geometry, props)),
    );
    draw(&[chart("sea", 12_000, whole)], &all)
}

pub fn draw(charts: &[ChartOutline], objects: &[ChartObject]) -> TestGrid {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "njord-router-test-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let source = Source::new(charts, objects);
    let (west, south) = at(-2.0 * HALF, -2.0 * HALF);
    let (east, north) = at(2.0 * HALF, 2.0 * HALF);
    let bounds = [west, south, east, north];
    let mut tops: Vec<(TileId, Tile)> = Vec::new();
    for root in roots_drawn_from(FINE_ROOT, bounds) {
        let (tiles, top) = source.subtree(root);
        write_pack(&dir, root, &tiles).unwrap();
        tops.extend(top.map(|t| (root, t)));
    }
    let top = |id| tops.iter().find(|(top, _)| *top == id).map(|(_, t)| t);
    for root in roots_drawn_from(COARSE_ROOT, bounds) {
        let mut tiles = Vec::new();
        for id in tiles_below(root, MIN_LEVEL).filter(|&id| source.has_tile(id)) {
            let children = id.children().map(|child| {
                source
                    .has_tile(child)
                    .then(|| source.tile(child, &child.children().map(top)))
            });
            for (id, tile) in id.children().iter().zip(&children) {
                tiles.extend(tile.as_ref().map(|t| (*id, t.encode())));
            }
            let tile = source.tile(id, &children.each_ref().map(Option::as_ref));
            tiles.push((id, tile.encode()));
        }
        write_pack(&dir, root, &tiles).unwrap();
    }
    write_generation(&dir, "1").unwrap();
    TestGrid {
        grid: Grid::new(&dir, 64 << 20),
        dir,
    }
}

fn tiles_below(root: TileId, level: u8) -> impl Iterator<Item = TileId> {
    let side = 1 << (level - root.level);
    (0..side * side)
        .map(move |i| TileId::new(level, root.x * side + i % side, root.y * side + i / side))
}

pub fn budget(time: Duration, memory: usize) -> Budget {
    Budget::new(
        Instant::now() + time,
        memory,
        Arc::new(AtomicBool::new(false)),
    )
}

/// A request between two places in meters from [`CENTER`].
pub fn request(start: (f64, f64), end: (f64, f64)) -> RouteRequest {
    let position = |p: (f64, f64)| {
        let (longitude, latitude) = at(p.0, p.1);
        RoutePosition {
            latitude,
            longitude,
        }
    };
    RouteRequest {
        start: position(start),
        end: position(end),
        draft: Some(2.0),
        height: None,
    }
}

impl TestGrid {
    pub fn routes(&self, request: &RouteRequest) -> Result<Vec<RouteCandidate>, Failure> {
        routes(
            &self.grid,
            request,
            &budget(Duration::from_secs(600), 256 << 20),
        )
    }

    /// The cheapest route for `request`, as places in meters from [`CENTER`].
    pub fn best(&self, request: &RouteRequest) -> (RouteCandidate, Vec<(f64, f64)>) {
        let route = self.routes(request).unwrap().remove(0);
        let places = places(&route);
        (route, places)
    }
}

/// The places of a route in meters from [`CENTER`], at most 5 m apart.
pub fn places(route: &RouteCandidate) -> Vec<(f64, f64)> {
    let unit = at(1.0, 1.0);
    let meters: Vec<(f64, f64)> = route
        .points
        .iter()
        .map(|p| {
            (
                (p.longitude - CENTER.0) / (unit.0 - CENTER.0),
                (p.latitude - CENTER.1) / (unit.1 - CENTER.1),
            )
        })
        .collect();
    let mut all = vec![meters[0]];
    for leg in meters.windows(2) {
        let (dx, dy) = (leg[1].0 - leg[0].0, leg[1].1 - leg[0].1);
        let steps = (dx.hypot(dy) / 5.0).ceil().max(1.0) as i32;
        all.extend((1..=steps).map(|i| {
            let t = f64::from(i) / f64::from(steps);
            (leg[0].0 + t * dx, leg[0].1 + t * dy)
        }));
    }
    all
}

/// How much of a route's places lie in a rectangle, in meters.
pub fn inside(places: &[(f64, f64)], west: f64, south: f64, east: f64, north: f64) -> f64 {
    places
        .windows(2)
        .filter(|w| (west..=east).contains(&w[0].0) && (south..=north).contains(&w[0].1))
        .map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1))
        .sum()
}

/// The least distance of a route's places to a place.
pub fn closest(places: &[(f64, f64)], to: (f64, f64)) -> f64 {
    places
        .iter()
        .map(|p| (p.0 - to.0).hypot(p.1 - to.1))
        .fold(f64::INFINITY, f64::min)
}
