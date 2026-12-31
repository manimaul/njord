//! Where a symbol with a direction goes in an area it must not leave, such as the arrow of a traffic lane.
//!
//! MapLibre puts a polygon's symbol in the middle of each tile's cut of it, without asking whether it fits.
//! A lane that a tile edge or a chart edge cuts then has an arrow on each piece, over its own limits and
//! over the next arrow. [`place_symbols`] finds the places on the server instead, one per tile and stretch
//! of lane, in a way that neighboring tiles agree on without asking each other.

use geo::algorithm::bool_ops::unary_union;
use geo::{BooleanOps, BoundingRect, Intersects};
use geo_types::{Coord, MultiPolygon, Point, Polygon, Rect, coord};

use crate::TILE_SYSTEM;

/// Tile pixels per screen pixel. MapLibre shows a vector tile 512 screen pixels wide at its own zoom, and
/// larger until the next, so what fits at this size fits at every zoom the tile is shown at.
const PER_SCREEN_PIXEL: f64 = TILE_SYSTEM.tile_size() as f64 / 512.0;
const TILE: f64 = TILE_SYSTEM.tile_size() as f64;

/// The most clearance that counts, and so how far beyond a tile its areas matter to its symbols. It is more
/// than half the diagonal of any symbol placed here.
const REACH: f64 = 64.0 * PER_SCREEN_PIXEL;
/// Symbols of like bearing in neighboring tiles are at least this far apart.
const SPACING: f64 = 128.0 * PER_SCREEN_PIXEL;
/// What a symbol keeps free on each side, for the line along the limit.
const MARGIN: f64 = 2.0 * PER_SCREEN_PIXEL;
/// The distance between the places that are tried.
const GRID: f64 = 8.0 * PER_SCREEN_PIXEL;
/// How much clearance a place may give up to be one pixel nearer the middle of the tile. Less than 1, so
/// that the middle of a lane wins over the middle of the tile.
const PULL: f64 = 0.25;
/// Areas whose bearings differ by no more than this many degrees are one lane, as the pieces of a lane on
/// two charts are, whose bearings are rounded differently.
const SAME_BEARING: f64 = 5.0;

/// How far beyond a tile, in tile pixels, [`place_symbols`] needs the areas: the neighboring tiles, and what
/// their own symbols depend on.
pub const PLACEMENT_REACH: i32 = TILE as i32 + REACH as i32 + 1;

/// An area with a bearing.
#[derive(Clone, Debug, PartialEq)]
pub struct DirectedArea {
    /// In tile pixels from the top left of the tile that is drawn, up to [`PLACEMENT_REACH`] beyond it.
    pub area: MultiPolygon,
    /// Degrees clockwise from north, in which the symbol is turned.
    pub bearing: f64,
}

/// A place [`place_symbols`] found.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// The middle of the symbol, in tile pixels.
    pub at: Coord,
    /// The index of the area it is in.
    pub area: usize,
}

/// The places in the tile for a symbol `width` by `height` screen pixels, which is centered on its place and
/// turned to the bearing of the area.
///
/// Touching areas of like bearing count as one. Each stretch of them in the tile has at most one symbol, which
/// lies wholly within them and may cross the tile's edge. A stretch it does not fit in has none, and neither
/// has one whose symbol would come close to a better placed one in the next tile.
///
/// Areas must not overlap.
pub fn place_symbols(areas: &[DirectedArea], width: f64, height: f64) -> Vec<Placement> {
    let half = coord! {
        x: width / 2.0 * PER_SCREEN_PIXEL + MARGIN,
        y: height / 2.0 * PER_SCREEN_PIXEL + MARGIN,
    };
    let lanes: Vec<(f64, MultiPolygon)> = by_bearing(areas)
        .into_iter()
        .map(|members| {
            let polygons = members.iter().flat_map(|i| &areas[*i].area.0);
            (areas[members[0]].bearing, unary_union(polygons))
        })
        .collect();
    let mut placements = Vec::new();
    for (_, lane) in &lanes {
        let mut rivals: Option<Vec<Candidate>> = None;
        for found in candidates(areas, lane, (0, 0), half) {
            let near_edge = [found.at.x, found.at.y]
                .iter()
                .any(|v| *v < SPACING || *v > TILE - SPACING);
            let beaten = near_edge
                && rivals
                    .get_or_insert_with(|| {
                        neighbors()
                            .flat_map(|tile| candidates(areas, lane, tile, half))
                            .collect()
                    })
                    .iter()
                    .any(|rival| distance(rival.at, found.at) < SPACING && rival.beats(&found));
            if !beaten {
                placements.push(Placement {
                    at: found.at,
                    area: found.area,
                });
            }
        }
    }
    placements
}

/// The eight tiles around the one that is drawn, by column and row from it.
fn neighbors() -> impl Iterator<Item = (i32, i32)> {
    (-1..=1)
        .flat_map(|y| (-1..=1).map(move |x| (x, y)))
        .filter(|tile| *tile != (0, 0))
}

/// The indexes of the areas in groups of like bearing. Bearings that differ little in steps, as around a
/// bend, are one group: only pieces that touch are joined, and each symbol takes the bearing of its own piece.
fn by_bearing(areas: &[DirectedArea]) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (i, area) in areas.iter().enumerate() {
        let (mut joined, apart): (Vec<_>, Vec<_>) = groups.into_iter().partition(|group| {
            group
                .iter()
                .any(|j| turn(areas[*j].bearing, area.bearing) <= SAME_BEARING)
        });
        let mut group: Vec<usize> = joined.drain(..).flatten().collect();
        group.push(i);
        groups = apart;
        groups.push(group);
    }
    groups
}

/// The angle between two bearings, 0 to 180.
fn turn(a: f64, b: f64) -> f64 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

/// The best place for a symbol in one stretch of lane in one tile.
#[derive(Clone, Copy, Debug)]
struct Candidate {
    at: Coord,
    area: usize,
    score: f64,
}

impl Candidate {
    /// Whether this one stays when two are too close. Every tile must decide alike, so a tie goes by place.
    fn beats(&self, other: &Candidate) -> bool {
        // Whole units: the same place seen from two tiles can differ in the last bits.
        let key = |c: &Candidate| {
            (
                c.score.round() as i64,
                c.at.x.round() as i64,
                c.at.y.round() as i64,
            )
        };
        key(self) > key(other)
    }
}

/// The best place in each stretch of `lane` in the tile `column`, `row` from the one that is drawn.
///
/// It depends only on the lane within [`REACH`] of that tile, so every tile that asks finds the same.
fn candidates(
    areas: &[DirectedArea],
    lane: &MultiPolygon,
    (column, row): (i32, i32),
    half: Coord,
) -> Vec<Candidate> {
    let origin = coord! { x: f64::from(column) * TILE, y: f64::from(row) * TILE };
    let bounds = Rect::new(
        coord! { x: origin.x - REACH, y: origin.y - REACH },
        coord! { x: origin.x + TILE + REACH, y: origin.y + TILE + REACH },
    );
    if !lane.bounding_rect().is_some_and(|b| b.intersects(&bounds)) {
        return Vec::new();
    }
    lane.intersection(&bounds.to_polygon())
        .iter()
        .filter_map(|stretch| best_place(areas, stretch, origin, half))
        .collect()
}

fn best_place(
    areas: &[DirectedArea],
    stretch: &Polygon,
    origin: Coord,
    half: Coord,
) -> Option<Candidate> {
    let edges: Vec<(Coord, Coord)> = std::iter::once(stretch.exterior())
        .chain(stretch.interiors())
        .flat_map(|ring| ring.lines().map(|l| (l.start, l.end)))
        .collect();
    let middle = coord! { x: origin.x + TILE / 2.0, y: origin.y + TILE / 2.0 };
    // How good a place is, `None` outside of the lane or the tile.
    let score = |at: Coord| {
        let in_tile = (origin.x..origin.x + TILE).contains(&at.x)
            && (origin.y..origin.y + TILE).contains(&at.y);
        let clearance = if in_tile {
            clearance(&edges, at)?
        } else {
            return None;
        };
        Some(clearance.min(REACH) - PULL * distance(at, middle))
    };
    let steps = (TILE / GRID) as usize;
    let mut tried: Vec<(f64, Coord)> = (0..steps * steps)
        .filter_map(|i| {
            let at = coord! {
                x: origin.x + ((i % steps) as f64 + 0.5) * GRID,
                y: origin.y + ((i / steps) as f64 + 0.5) * GRID,
            };
            // Nowhere within a step of a place this close to the edge is wide enough.
            (clearance(&edges, at)? > half.x.min(half.y) - GRID).then_some(())?;
            Some((score(at)?, at))
        })
        .collect();
    tried.sort_by(|a, b| b.0.total_cmp(&a.0));
    tried.into_iter().find_map(|(mut best, mut at)| {
        // Onto the middle of the lane, which the grid can miss by half a step.
        for step in [GRID / 2.0, GRID / 4.0, GRID / 8.0] {
            for (dx, dy) in neighbors() {
                let next =
                    coord! { x: at.x + f64::from(dx) * step, y: at.y + f64::from(dy) * step };
                if let Some(s) = score(next).filter(|s| *s > best) {
                    (best, at) = (s, next);
                }
            }
        }
        let point = Point(at);
        let area = areas.iter().position(|a| a.area.intersects(&point))?;
        fits(&edges, at, areas[area].bearing, half).then_some(Candidate {
            at,
            area,
            score: best,
        })
    })
}

/// The distance from `at` to the nearest edge of a polygon, or `None` when `at` is outside of it.
fn clearance(edges: &[(Coord, Coord)], at: Coord) -> Option<f64> {
    let mut inside = false;
    let mut nearest = f64::INFINITY;
    for &(a, b) in edges {
        if (a.y > at.y) != (b.y > at.y) && at.x < (b.x - a.x) * (at.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
        let along = b - a;
        let length = along.x * along.x + along.y * along.y;
        let t = if length > 0.0 {
            (((at.x - a.x) * along.x + (at.y - a.y) * along.y) / length).clamp(0.0, 1.0)
        } else {
            0.0
        };
        nearest = nearest.min(distance(at, a + along * t));
    }
    inside.then_some(nearest)
}

/// Whether a box around `at`, which is inside of the polygon, meets none of the polygon's edges, and so is
/// inside too. `half` is half its size and `bearing` how it is turned.
fn fits(edges: &[(Coord, Coord)], at: Coord, bearing: f64, half: Coord) -> bool {
    let (sin, cos) = bearing.to_radians().sin_cos();
    // Into the box's own axes. Pixels run down, so clockwise on the map is the usual rotation here.
    let own = |c: Coord| {
        let d = c - at;
        coord! { x: d.x * cos + d.y * sin, y: d.y * cos - d.x * sin }
    };
    !edges.iter().any(|&(a, b)| {
        let (a, b) = (own(a), own(b));
        let (mut from, mut to) = (0.0_f64, 1.0_f64);
        for (start, delta, limit) in [(a.x, b.x - a.x, half.x), (a.y, b.y - a.y, half.y)] {
            if delta == 0.0 {
                if start.abs() > limit {
                    return false;
                }
                continue;
            }
            let (t0, t1) = ((-limit - start) / delta, (limit - start) / delta);
            from = from.max(t0.min(t1));
            to = to.min(t0.max(t1));
        }
        from <= to
    })
}

fn distance(a: Coord, b: Coord) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use geo::{Contains, MapCoords};
    use geo_types::{LineString, polygon};

    const ARROW: (f64, f64) = (24.0, 52.0);

    /// A straight lane through `middle` (screen pixels), `width` wide and as long as `length`.
    fn lane(middle: (f64, f64), width: f64, length: f64, bearing: f64) -> DirectedArea {
        let ring = corners(middle, width / 2.0, length / 2.0, bearing);
        DirectedArea {
            area: MultiPolygon(vec![Polygon::new(LineString(ring), vec![])]),
            bearing,
        }
    }

    /// The corners of a turned box, in tile pixels.
    fn corners(middle: (f64, f64), across: f64, along: f64, bearing: f64) -> Vec<Coord> {
        let (sin, cos) = bearing.to_radians().sin_cos();
        [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
            .iter()
            .map(|(x, y)| {
                let (x, y) = (x * across, y * along);
                coord! {
                    x: (middle.0 + x * cos - y * sin) * PER_SCREEN_PIXEL,
                    y: (middle.1 + x * sin + y * cos) * PER_SCREEN_PIXEL,
                }
            })
            .collect()
    }

    fn place(areas: &[DirectedArea]) -> Vec<Placement> {
        place_symbols(areas, ARROW.0, ARROW.1)
    }

    /// The areas as the tile `column`, `row` from this one has them, and its places as this one has them.
    fn place_in(areas: &[DirectedArea], column: i32, row: i32) -> Vec<Placement> {
        let shift = coord! { x: f64::from(column) * TILE, y: f64::from(row) * TILE };
        let reach = f64::from(PLACEMENT_REACH);
        let window = Rect::new((-reach, -reach), (TILE + reach, TILE + reach)).to_polygon();
        let moved: Vec<_> = areas
            .iter()
            .map(|a| DirectedArea {
                area: a.area.map_coords(|c| c - shift).intersection(&window),
                bearing: a.bearing,
            })
            .collect();
        place(&moved)
            .into_iter()
            .map(|p| Placement {
                at: p.at + shift,
                ..p
            })
            .collect()
    }

    fn arrow_at(p: &Placement, bearing: f64) -> Polygon {
        let middle = (p.at.x / PER_SCREEN_PIXEL, p.at.y / PER_SCREEN_PIXEL);
        Polygon::new(
            LineString(corners(middle, ARROW.0 / 2.0, ARROW.1 / 2.0, bearing)),
            vec![],
        )
    }

    #[test]
    fn an_arrow_is_in_the_middle_of_its_lane() {
        let found = place(&[lane((256.0, 256.0), 60.0, 2000.0, 0.0)]);
        assert_eq!(found.len(), 1);
        assert!(distance(found[0].at, coord! { x: 2048.0, y: 2048.0 }) < 2.0 * PER_SCREEN_PIXEL);
    }

    /// The limits of a lane win: 24 pixels of arrow and 2 on each side need 28.
    #[test]
    fn a_lane_that_is_too_narrow_or_short_has_none() {
        assert_eq!(place(&[lane((256.0, 256.0), 26.0, 2000.0, 30.0)]), []);
        assert_eq!(place(&[lane((256.0, 256.0), 30.0, 2000.0, 30.0)]).len(), 1);
        assert_eq!(place(&[lane((256.0, 256.0), 200.0, 50.0, 30.0)]), []);
    }

    /// Two charts meet in the middle of a lane, and round its bearing differently. It is still one lane.
    #[test]
    fn a_chart_edge_does_not_divide_a_lane() {
        let half = |from: f64, to: f64, bearing| DirectedArea {
            area: MultiPolygon(vec![polygon![
                (x: from * PER_SCREEN_PIXEL, y: 100.0 * PER_SCREEN_PIXEL),
                (x: to * PER_SCREEN_PIXEL, y: 100.0 * PER_SCREEN_PIXEL),
                (x: to * PER_SCREEN_PIXEL, y: 300.0 * PER_SCREEN_PIXEL),
                (x: from * PER_SCREEN_PIXEL, y: 300.0 * PER_SCREEN_PIXEL),
            ]]),
            bearing,
        };
        // Neither half is wide enough for an arrow.
        let (west, east) = (half(236.0, 256.0, 359.0), half(256.0, 276.0, 1.0));
        assert_eq!(place(std::slice::from_ref(&west)), []);
        assert_eq!(place(&[west.clone(), east]).len(), 1);
        // The other direction is another lane.
        assert_eq!(place(&[west, half(256.0, 276.0, 180.0)]), []);
    }

    /// Lanes at every angle over nine tiles: each arrow lies in its lane, no two overlap or crowd each other,
    /// and no long stretch is without one.
    #[test]
    fn tiles_agree() {
        for bearing in (0..180).step_by(15).map(f64::from) {
            for shift in [0.0, 100.0, 250.0] {
                let lane = lane((256.0 + shift, 256.0), 40.0, 1400.0, bearing);
                let areas = [lane.clone()];
                let arrows: Vec<Placement> = neighbors()
                    .chain([(0, 0)])
                    .flat_map(|(x, y)| place_in(&areas, x, y))
                    .collect();
                let what = format!("bearing {bearing}, shift {shift}: {arrows:?}");
                assert!((2..=9).contains(&arrows.len()), "{what}");
                for (i, a) in arrows.iter().enumerate() {
                    assert!(lane.area.contains(&arrow_at(a, bearing)), "{what}");
                    for b in &arrows[..i] {
                        assert!(distance(a.at, b.at) >= SPACING, "{what}");
                    }
                }
            }
        }
    }

    /// At a bend each part of the lane has its own arrow, or none, but never one across the bend.
    #[test]
    fn arrows_do_not_cross_a_bend() {
        let part = |points: [(f64, f64); 4], bearing| DirectedArea {
            area: MultiPolygon(vec![Polygon::new(
                points
                    .iter()
                    .map(|(x, y)| coord! { x: x * PER_SCREEN_PIXEL, y: y * PER_SCREEN_PIXEL })
                    .collect(),
                vec![],
            )]),
            bearing,
        };
        let areas = [
            part(
                [
                    (100.0, 100.0),
                    (400.0, 100.0),
                    (360.0, 150.0),
                    (100.0, 150.0),
                ],
                90.0,
            ),
            part(
                [
                    (400.0, 100.0),
                    (400.0, 400.0),
                    (360.0, 400.0),
                    (360.0, 150.0),
                ],
                180.0,
            ),
        ];
        let found = place(&areas);
        assert_eq!(found.len(), 2);
        for p in &found {
            let arrow = arrow_at(p, areas[p.area].bearing);
            assert!(areas[p.area].area.contains(&arrow));
        }
    }
}
