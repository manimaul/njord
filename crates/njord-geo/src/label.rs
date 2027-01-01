//! Where the text of a line or an area goes: a clearance, a name.
//!
//! A tile holds only a cut of an object, so a client that puts the text on it draws it in every tile, and at the
//! first point of a line instead of its middle. [`label_places`] finds the places from the whole object, or from
//! the parts of one that several charts hold, so each place is the same in whatever tile it is asked for. Unlike
//! a sign ([`place_symbols`](crate::place_symbols)), a text may cross the limits of its object: a bridge is
//! seldom as wide as its clearance.
//!
//! Everything here is in world pixels: the pixels of the whole map at one zoom ([`to_world`]).

use std::collections::HashMap;

use geo::{BoundingRect, Centroid, CoordsIter, Distance, Euclidean, Intersects, MapCoords};
use geo_types::{Coord, Geometry, Line, LineString, MultiPolygon, Point, Polygon, Rect, coord};

use crate::TILE_SYSTEM;
use crate::geometry::{intersection, length};

/// World pixels per screen pixel: MapLibre shows a vector tile 512 screen pixels wide at its own zoom.
const PER_SCREEN_PIXEL: f64 = TILE_SYSTEM.tile_size() as f64 / 512.0;
/// The circumference of the earth in meters, by which web maps are scaled.
const EARTH_CIRCUMFERENCE: f64 = 40_075_016.686;
const MAX_LATITUDE: f64 = 85.05112878;

/// How far apart two objects may be to count as one. The greater of the two distances holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gap {
    pub meters: f64,
    /// Screen pixels.
    pub pixels: f64,
}

impl Gap {
    /// This distance in the world pixels of zoom `z` at a row of the world.
    fn at(self, y: f64, z: u32) -> f64 {
        let size = TILE_SYSTEM.map_size(z) as f64;
        let angle = std::f64::consts::PI * (1.0 - 2.0 * y / size);
        let meter = angle.cosh() * size / EARTH_CIRCUMFERENCE;
        (self.meters * meter).max(self.pixels * PER_SCREEN_PIXEL)
    }

    /// Whether two geometries of the world at zoom `z` are within this distance of each other.
    pub fn spans(self, a: &Geometry, b: &Geometry, z: u32) -> bool {
        let (Some(around_a), Some(around_b)) = (a.bounding_rect(), b.bounding_rect()) else {
            return false;
        };
        let gap = [around_a, around_b]
            .iter()
            .map(|r| self.at(r.center().y, z))
            .fold(0.0, f64::max);
        grown(around_a, gap).intersects(&around_b) && Euclidean.distance(a, b) <= gap
    }

    /// Boxes in WGS-84 that together hold all that is within this distance of `geometry`, which is in the
    /// world of zoom `z`. They follow a long line instead of holding all the land beside it.
    pub fn around(self, geometry: &Geometry, z: u32) -> Vec<Rect> {
        /// The most boxes along the longer side.
        const MOST: f64 = 24.0;
        let Some(bounds) = geometry.bounding_rect() else {
            return Vec::new();
        };
        // The scale changes little over an object, but not at all is more than it does.
        let gap = self.at(bounds.center().y, z) * 1.25;
        let side = (bounds.width().max(bounds.height()) / MOST).max(8.0 * gap);
        let count = |extent: f64| (extent / side).ceil().max(1.0) as i32;
        let boxes = (0..count(bounds.height()))
            .flat_map(|row| (0..count(bounds.width())).map(move |column| (column, row)));
        boxes
            .map(|(column, row)| {
                let corner =
                    bounds.min() + coord! { x: f64::from(column) * side, y: f64::from(row) * side };
                Rect::new(corner, corner + coord! { x: side, y: side })
            })
            .filter(|part| part.intersects(geometry))
            .map(|part| {
                let part = grown(part, gap);
                Rect::new(from_world(part.min(), z), from_world(part.max(), z))
            })
            .collect()
    }
}

fn grown(r: Rect, by: f64) -> Rect {
    let by = coord! { x: by, y: by };
    Rect::new(r.min() - by, r.max() + by)
}

/// A WGS-84 geometry in the pixels of the whole map at zoom `z`, 4096 to a tile, from its top left. They are not
/// rounded, because at a small scale a bridge is narrower than one.
pub fn to_world(geometry: &Geometry, z: u32) -> Geometry {
    let size = TILE_SYSTEM.map_size(z) as f64;
    geometry.map_coords(|c| {
        let sin = c.y.clamp(-MAX_LATITUDE, MAX_LATITUDE).to_radians().sin();
        coord! {
            x: (c.x + 180.0) / 360.0 * size,
            y: (0.5 - ((1.0 + sin) / (1.0 - sin)).ln() / (4.0 * std::f64::consts::PI)) * size,
        }
    })
}

/// The WGS-84 position of a world pixel.
fn from_world(at: Coord, z: u32) -> Coord {
    let size = TILE_SYSTEM.map_size(z) as f64;
    let angle = std::f64::consts::PI * (1.0 - 2.0 * at.y / size);
    coord! { x: at.x / size * 360.0 - 180.0, y: angle.sinh().atan().to_degrees() }
}

/// A place of a label.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LabelPlace {
    /// In whole world pixels, so that exactly one tile holds it.
    pub at: Coord,
    /// The index of the part it is on.
    pub part: usize,
}

/// The places within `window` of the label that `parts` share: the lines and areas of one object, or of several
/// that count as one.
///
/// The first is in the middle of them all. When they are longer than twice `spacing`, in screen pixels, there
/// are more, about that far from each other, so that one is in sight wherever the map is. `window` only leaves
/// out those that are outside: the others do not depend on it, nor on what asks.
pub fn label_places(parts: &[&Geometry], spacing: f64, window: Rect) -> Vec<LabelPlace> {
    let whole: Vec<(usize, Geometry)> = parts.iter().map(|g| (*g).clone()).enumerate().collect();
    let Some(middle) = middle(&whole) else {
        return Vec::new();
    };
    let spacing = spacing * PER_SCREEN_PIXEL;
    let axes = axes(&whole, middle.at);
    // The world in squares of the spacing, along the parts, with the middle in the middle of the first.
    let square = |c: Coord| axes.map(|axis| (dot(c - middle.at, axis) / spacing + 0.5).floor());
    let corners = window.to_polygon().exterior().0.clone();
    let reach = |axis: usize| {
        let at = corners.iter().map(|c| square(*c)[axis]);
        let (low, high) = extent(at);
        low as i64..=high as i64
    };
    let bounds: Vec<Option<Rect>> = parts.iter().map(|g| g.bounding_rect()).collect();
    let mut places = vec![middle];
    let all = whole.iter().flat_map(|(_, g)| g.coords_iter());
    let outside: Vec<Coord> = all.filter(|c| square(*c) != [0.0, 0.0]).collect();
    if !outside.is_empty() {
        let held = |axis: usize| {
            let (low, high) = extent(outside.iter().map(|c| square(*c)[axis]));
            low.min(0.0) as i64..=high.max(0.0) as i64
        };
        let (columns, rows) = (held(0), held(1));
        let in_square = |(column, row): (i64, i64)| {
            if (column, row) == (0, 0) {
                return Some(middle);
            }
            if !columns.contains(&column) || !rows.contains(&row) {
                return None;
            }
            let center = middle.at + (axes[0] * column as f64 + axes[1] * row as f64) * spacing;
            let ring = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)]
                .map(|(x, y)| center + (axes[0] * x + axes[1] * y) * spacing);
            let mask = MultiPolygon(vec![Polygon::new(LineString(ring.to_vec()), vec![])]);
            let around = mask.bounding_rect()?;
            let pieces: Vec<(usize, Geometry)> = whole
                .iter()
                .zip(&bounds)
                .filter(|(_, b)| b.is_some_and(|b| b.intersects(&around)))
                .map(|((part, g), _)| (*part, intersection(g, &mask)))
                .collect();
            let is_long = axes.iter().any(|axis| {
                let along = pieces.iter().flat_map(|(_, g)| g.coords_iter());
                let (low, high) = extent(along.map(|c| dot(c, *axis)));
                high - low >= spacing / 2.0
            });
            is_long.then(|| self::middle(&pieces)).flatten()
        };
        let mut known: HashMap<(i64, i64), Option<LabelPlace>> = HashMap::new();
        let mut place_in =
            |square: (i64, i64)| *known.entry(square).or_insert_with(|| in_square(square));
        for row in common(reach(1), held(1)) {
            for column in common(reach(0), held(0)) {
                let own = (column, row);
                let Some(place) = place_in(own).filter(|_| own != (0, 0)) else {
                    continue;
                };
                // A bend goes through the corners of squares, whose places are then close. That nearer to the
                // middle is the one that stays.
                let order = |(x, y): (i64, i64)| (x * x + y * y, x, y);
                let is_near = (-1..=1)
                    .flat_map(|y| (-1..=1).map(move |x| (column + x, row + y)))
                    .filter(|other| order(*other) < order(own))
                    .filter_map(&mut place_in)
                    .any(|other| distance(other.at, place.at) < 0.6 * spacing);
                if !is_near {
                    places.push(place);
                }
            }
        }
    }
    places.retain(|p| window.intersects(&Point(p.at)));
    places
}

/// The places on `parts` that are up to `far` screen pixels each way from `at`: one in each square of 16 pixels of
/// the world, in the middle of what is in it. That a label may stand there instead of at `at`, in whatever tile.
pub fn places_near(parts: &[&Geometry], at: Coord, far: f64) -> Vec<LabelPlace> {
    const SIDE: f64 = 16.0 * PER_SCREEN_PIXEL;
    let far = coord! { x: far, y: far } * PER_SCREEN_PIXEL;
    let square = |c: Coord| [(c.x / SIDE).floor() as i64, (c.y / SIDE).floor() as i64];
    let ([west, north], [east, south]) = (square(at - far), square(at + far));
    let corner = |x: i64, y: i64| coord! { x: x as f64 * SIDE, y: y as f64 * SIDE };
    let cut = |whole: &[(usize, Geometry)], to: Rect| -> Vec<(usize, Geometry)> {
        let mask = MultiPolygon(vec![to.to_polygon()]);
        whole
            .iter()
            .filter(|(_, g)| g.bounding_rect().is_some_and(|b| b.intersects(&to)))
            .map(|(part, g)| (*part, intersection(g, &mask)))
            .collect()
    };
    let whole: Vec<(usize, Geometry)> = parts.iter().map(|g| (*g).clone()).enumerate().collect();
    let near = cut(
        &whole,
        Rect::new(corner(west, north), corner(east + 1, south + 1)),
    );
    (north..=south)
        .flat_map(|y| (west..=east).map(move |x| (x, y)))
        .filter_map(|(x, y)| middle(&cut(&near, Rect::new(corner(x, y), corner(x + 1, y + 1)))))
        .collect()
}

/// The least and the greatest of `values`.
fn extent(values: impl Iterator<Item = f64>) -> (f64, f64) {
    values.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), v| {
        (low.min(v), high.max(v))
    })
}

fn common(
    a: std::ops::RangeInclusive<i64>,
    b: std::ops::RangeInclusive<i64>,
) -> std::ops::RangeInclusive<i64> {
    *a.start().max(b.start())..=*a.end().min(b.end())
}

/// The direction in which the parts are longest, and the one across it.
fn axes(parts: &[(usize, Geometry)], from: Coord) -> [Coord; 2] {
    let farthest = |from: Coord| {
        let all = parts.iter().flat_map(|(_, g)| g.coords_iter());
        all.max_by(|a, b| distance(*a, from).total_cmp(&distance(*b, from)))
            .unwrap_or(from)
    };
    let end = farthest(from);
    let along = farthest(end) - end;
    let length = dot(along, along).sqrt();
    let along = if length > 0.0 {
        along / length
    } else {
        coord! { x: 1.0, y: 0.0 }
    };
    [along, coord! { x: -along.y, y: along.x }]
}

/// The place in the middle of all `pieces`, each of which has the index of its part. It is on one of them: half
/// way along a single line, and inside an area where the center of all of them is, or beside it.
fn middle(pieces: &[(usize, Geometry)]) -> Option<LabelPlace> {
    let place = |at: Coord, part| LabelPlace {
        at: coord! { x: at.x.round(), y: at.y.round() },
        part,
    };
    let pieces: Vec<&(usize, Geometry)> = pieces
        .iter()
        .filter(|(_, g)| !matches!(g, Geometry::Point(_) | Geometry::MultiPoint(_)))
        .filter(|(_, g)| length(g) > 0.0)
        .collect();
    if let [(part, Geometry::LineString(line))] = pieces[..] {
        return Some(place(half_way(line)?, *part));
    }
    // By length, not by area, so that a bridge that one chart has as a line and the next as an area counts alike.
    let (mut sum, mut total) = (coord! { x: 0.0, y: 0.0 }, 0.0);
    for (_, g) in &pieces {
        let sides = if areas(g).next().is_some() { 2.0 } else { 1.0 };
        let weight = length(g) / sides;
        sum = sum + Coord::from(g.centroid()?) * weight;
        total += weight;
    }
    if total <= 0.0 {
        return None;
    }
    let center = sum / total;
    let holds = |g: &Geometry| areas(g).any(|p| p.intersects(&Point(center)));
    if let Some((part, _)) = pieces.iter().find(|(_, g)| holds(g)) {
        return Some(place(center, *part));
    }
    let nearest = pieces.iter().flat_map(|(part, g)| {
        edges(g).map(move |edge| {
            let at = nearest_on(&edge, center);
            (distance(at, center), at, *part, g)
        })
    });
    let (_, at, part, g) = nearest.min_by(|a, b| a.0.total_cmp(&b.0))?;
    Some(place(inward(g, center, at).unwrap_or(at), part))
}

/// Half way across an area, going from `center` outside of it into it at its edge at `at`.
fn inward(geometry: &Geometry, center: Coord, at: Coord) -> Option<Coord> {
    let way = at - center;
    let across = |edge: Line| {
        let along = edge.end - edge.start;
        let turn = way.x * along.y - way.y * along.x;
        let from = edge.start - center;
        let on_way = (from.x * along.y - from.y * along.x) / turn;
        let on_edge = (from.x * way.y - from.y * way.x) / turn;
        // Beyond the edge it goes in by, whose own crossing is at 1.
        (turn != 0.0 && (0.0..=1.0).contains(&on_edge) && on_way > 1.0 + 1e-9).then_some(on_way)
    };
    let area = areas(geometry).find(|p| p.intersects(&Point(at)))?;
    let out = edges(&Geometry::Polygon(area.clone()))
        .filter_map(across)
        .min_by(f64::total_cmp)?;
    let inside = center + way * ((1.0 + out) / 2.0);
    area.intersects(&Point(inside)).then_some(inside)
}

/// The point half way along a line.
fn half_way(line: &LineString) -> Option<Coord> {
    let mut left = line.lines().map(|l| distance(l.start, l.end)).sum::<f64>() / 2.0;
    for l in line.lines() {
        let long = distance(l.start, l.end);
        if long > 0.0 && left <= long {
            return Some(l.start + (l.end - l.start) * (left / long));
        }
        left -= long;
    }
    line.0.last().copied()
}

/// The polygons of a geometry.
fn areas(geometry: &Geometry) -> impl Iterator<Item = &Polygon> {
    let areas = match geometry {
        Geometry::Polygon(p) => std::slice::from_ref(p),
        Geometry::MultiPolygon(mp) => &mp.0[..],
        _ => &[],
    };
    areas.iter()
}

/// The segments of the lines, or of the outlines of the areas, of a geometry.
fn edges(geometry: &Geometry) -> impl Iterator<Item = Line> {
    let mut lines: Vec<&LineString> = Vec::new();
    match geometry {
        Geometry::LineString(l) => lines.push(l),
        Geometry::MultiLineString(mls) => lines.extend(&mls.0),
        _ => {}
    }
    let rings = areas(geometry).flat_map(|p| std::iter::once(p.exterior()).chain(p.interiors()));
    lines.extend(rings);
    lines.into_iter().flat_map(|l| l.lines())
}

fn nearest_on(edge: &Line, to: Coord) -> Coord {
    let along = edge.end - edge.start;
    let length = dot(along, along);
    if length == 0.0 {
        return edge.start;
    }
    edge.start + along * (dot(to - edge.start, along) / length).clamp(0.0, 1.0)
}

fn dot(a: Coord, b: Coord) -> f64 {
    a.x * b.x + a.y * b.y
}

fn distance(a: Coord, b: Coord) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use geo_types::{MultiLineString, line_string, polygon};

    const EVERYWHERE: f64 = 1e7;

    /// All places on `parts`, whose sizes are in screen pixels.
    fn places(parts: &[Geometry], spacing: f64) -> Vec<LabelPlace> {
        let window = Rect::new((-EVERYWHERE, -EVERYWHERE), (EVERYWHERE, EVERYWHERE));
        places_in(parts, spacing, window)
    }

    fn places_in(parts: &[Geometry], spacing: f64, window: Rect) -> Vec<LabelPlace> {
        let world: Vec<Geometry> = parts
            .iter()
            .map(|g| g.map_coords(|c| c * PER_SCREEN_PIXEL))
            .collect();
        label_places(&world.iter().collect::<Vec<_>>(), spacing, window)
    }

    fn at(places: &[LabelPlace]) -> Vec<(f64, f64)> {
        let pixels = places.iter().map(|p| p.at / PER_SCREEN_PIXEL);
        pixels.map(|c| (c.x, c.y)).collect()
    }

    fn deck(x0: f64, x1: f64, y: f64) -> Geometry {
        Rect::new((x0, y), (x1, y + 4.0)).to_polygon().into()
    }

    /// Half of the length of a bent cable is on its long part, wherever its middle vertex is.
    #[test]
    fn a_line_is_labeled_half_way() {
        let cable = line_string![(x: 0.0, y: 0.0), (x: 10.0, y: 0.0), (x: 10.0, y: 50.0)];
        assert_eq!(at(&places(&[cable.into()], 512.0)), [(10.0, 20.0)]);
    }

    /// The center of a curved bridge is beside it. Its label is on it, between its two sides.
    #[test]
    fn an_area_is_labeled_inside() {
        assert_eq!(at(&places(&[deck(0.0, 100.0, 8.0)], 512.0)), [(50.0, 10.0)]);
        let curved = polygon![
            (x: 0.0, y: 0.0), (x: 0.0, y: 40.0), (x: 100.0, y: 40.0), (x: 100.0, y: 0.0),
            (x: 96.0, y: 0.0), (x: 96.0, y: 36.0), (x: 4.0, y: 36.0), (x: 4.0, y: 0.0),
        ];
        assert_eq!(at(&places(&[curved.into()], 512.0)), [(50.0, 38.0)]);
    }

    /// Two decks have one label, on one of them and not in the water between, and so have a line and an area that
    /// two charts have of one bridge.
    #[test]
    fn parts_share_the_middle_of_them_all() {
        let decks = [deck(0.0, 100.0, 0.0), deck(0.0, 100.0, 20.0)];
        let found = places(&decks, 512.0);
        assert_eq!(found.len(), 1);
        let (x, y) = at(&found)[0];
        assert_eq!((x, y - 20.0 * found[0].part as f64), (50.0, 2.0));

        let line = line_string![(x: 0.0, y: 2.0), (x: 100.0, y: 2.0)];
        let (x, _) = at(&places(&[line.into(), deck(100.0, 200.0, 0.0)], 512.0))[0];
        assert!((x - 100.0).abs() < 3.0, "{x}");
    }

    /// One label up to twice the spacing. Beyond that they are at the spacing from the middle, in any direction, and
    /// what looks for them tile by tile finds each once.
    #[test]
    fn a_long_line_has_labels_at_a_distance() {
        for angle in [0.0_f64, 20.0, 45.0, 90.0, 130.0] {
            let (sin, cos) = angle.to_radians().sin_cos();
            let line = |length: f64| -> Geometry {
                line_string![(x: 0.0, y: 0.0), (x: length * cos, y: length * sin)].into()
            };
            assert_eq!(places(&[line(1000.0)], 512.0).len(), 1, "{angle}");
            let all = places(&[line(2100.0)], 512.0);
            // Three whole squares, and more than half of one at each end.
            assert_eq!(all.len(), 5, "{angle}");
            for (i, a) in all.iter().enumerate() {
                for b in &all[..i] {
                    let apart = distance(a.at, b.at) / PER_SCREEN_PIXEL;
                    assert!(apart >= 384.0, "{angle}: {apart}");
                }
            }
            let size = TILE_SYSTEM.tile_size() as f64;
            let mut by_tile = Vec::new();
            for (x, y) in (-6..6).flat_map(|x| (-6..6).map(move |y| (x, y))) {
                let corner = coord! { x: f64::from(x), y: f64::from(y) } * size;
                let last = coord! { x: size - 1.0, y: size - 1.0 };
                by_tile.extend(places_in(
                    &[line(2100.0)],
                    512.0,
                    Rect::new(corner, corner + last),
                ));
            }
            let sorted = |mut places: Vec<LabelPlace>| {
                places.sort_by(|a, b| (a.at.x, a.at.y).partial_cmp(&(b.at.x, b.at.y)).unwrap());
                places
            };
            assert_eq!(sorted(by_tile), sorted(all), "{angle}");
        }
    }

    /// What a larger-scale chart has cut out of the middle of a cable has no label of this one.
    #[test]
    fn a_label_is_on_a_piece_that_is_there() {
        let pieces = MultiLineString(vec![
            line_string![(x: 0.0, y: 0.0), (x: 40.0, y: 0.0)],
            line_string![(x: 60.0, y: 0.0), (x: 90.0, y: 0.0)],
        ]);
        let (x, y) = at(&places(&[pieces.into()], 512.0))[0];
        assert!(y == 0.0 && ((0.0..=40.0).contains(&x) || (60.0..=90.0).contains(&x)));
        let nothing = Geometry::MultiLineString(MultiLineString(vec![]));
        assert_eq!(places(&[nothing], 512.0), []);
    }

    /// A gap in meters holds at every latitude, and one in pixels when the scale is so small that it is more.
    #[test]
    fn a_gap_is_the_greater_of_two() {
        let meter = 360.0 / EARTH_CIRCUMFERENCE;
        for latitude in [0.0_f64, 60.0] {
            let east = |meters: f64| meters * meter / latitude.to_radians().cos();
            let pole = |x: f64| -> Geometry {
                let line = line_string![(x: x, y: latitude), (x: x, y: latitude + 0.001)];
                to_world(&line.into(), 14)
            };
            let gap = Gap {
                meters: 50.0,
                pixels: 1.0,
            };
            assert!(gap.spans(&pole(0.0), &pole(east(49.0)), 14));
            assert!(!gap.spans(&pole(0.0), &pole(east(51.0)), 14));
            // 10 pixels are 48 m at the equator, and half of that at 60 degrees.
            let gap = Gap {
                meters: 0.0,
                pixels: 10.0,
            };
            assert_eq!(
                gap.spans(&pole(0.0), &pole(east(40.0)), 14),
                latitude == 0.0
            );
        }
    }

    /// Everything within the gap of a line is in one of its boxes, which leave out most of the land beside it.
    #[test]
    fn boxes_follow_a_line() {
        let line = line_string![(x: -122.0, y: 47.0), (x: -121.5, y: 47.4)];
        let gap = Gap {
            meters: 50.0,
            pixels: 4.0,
        };
        let boxes = gap.around(&to_world(&line.into(), 14), 14);
        for i in 0..=100 {
            let t = f64::from(i) / 100.0;
            let on = coord! { x: -122.0 + 0.5 * t, y: 47.0 + 0.4 * t };
            let near = on + coord! { x: 0.0006, y: 0.0 };
            assert!(boxes.iter().any(|b| b.intersects(&on)), "{on:?}");
            assert!(boxes.iter().any(|b| b.intersects(&near)), "{near:?}");
        }
        let covered: f64 = boxes.iter().map(|b| b.width() * b.height()).sum();
        assert!(covered < 0.5 * 0.4 / 5.0, "{covered}");
    }
}
