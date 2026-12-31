//! Where symbols go in areas whose limits they must not cross: the arrow of a traffic lane, the sign of a
//! restricted area.
//!
//! MapLibre puts a polygon's symbol in the middle of each tile's cut of it, without asking whether it fits.
//! An area that a tile edge or a chart edge cuts then has a symbol on each piece, over its own limits and
//! over the next symbol, and areas that overlap have theirs on top of each other. [`place_symbols`] finds the
//! places on the server instead, one per tile and stretch of area, in a way that neighboring tiles agree on
//! without asking each other.

use std::collections::HashMap;

use geo::algorithm::bool_ops::unary_union;
use geo::{BooleanOps, BoundingRect, Intersects};
use geo_types::{Coord, Line, MultiPolygon, Point, Polygon, Rect, coord};

use crate::TILE_SYSTEM;

/// Tile pixels per screen pixel. MapLibre shows a vector tile 512 screen pixels wide at its own zoom, and
/// larger until the next, so what fits at this size fits at every zoom the tile is shown at.
const PER_SCREEN_PIXEL: f64 = TILE_SYSTEM.tile_size() as f64 / 512.0;
const TILE: f64 = TILE_SYSTEM.tile_size() as f64;

/// The most clearance that counts, and so how far beyond a tile its areas matter to its symbols. It is more
/// than half the diagonal of any symbol placed here.
const REACH: f64 = 64.0 * PER_SCREEN_PIXEL;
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
    /// Degrees clockwise from north, in which the symbol is turned. 0 for one that is upright.
    pub bearing: f64,
}

/// A symbol and the areas that have it.
#[derive(Clone, Debug, PartialEq)]
pub struct SymbolAreas {
    /// The size of the symbol in screen pixels, at most 90 from corner to corner. It is centered on its place.
    pub width: f64,
    pub height: f64,
    /// The least distance in screen pixels between two of these symbols in neighboring tiles, at most 512.
    pub spacing: f64,
    pub areas: Vec<DirectedArea>,
    /// Lines within the areas that these symbols must not cross either, in tile pixels as the areas are: where
    /// two of the areas border each other and both are outlined.
    pub borders: Vec<Line>,
}

/// A place [`place_symbols`] found.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// The middle of the symbol, in tile pixels.
    pub at: Coord,
    /// The index of the symbol.
    pub symbol: usize,
    /// The index of the area it is in, among those of the symbol.
    pub area: usize,
    /// How many zooms deeper than the tile's own the symbol fits, 0 when it does at once.
    pub zooms: u32,
}

/// The places in the tile for `symbols`, which are in order of precedence.
///
/// Areas of one symbol that touch or overlap count as one, unless their bearings differ. Each stretch of
/// them in the tile has at most one symbol, which lies wholly within them and may cross the tile's edge. It
/// goes around the symbols of higher precedence. A stretch it does not fit in has none, and neither has one
/// whose symbol would cover one of higher precedence in the next tile, or come close to its own kind there.
///
/// Where a client has no deeper tile it stretches this one, and the areas grow while the symbols do not. So a
/// stretch without a symbol gets one that fits up to `deeper` zooms later, with that number of zooms. It must
/// not be shown before.
///
/// For neighboring tiles to agree, their symbols have to be in the same order.
pub fn place_symbols(symbols: &[SymbolAreas], deeper: u32) -> Vec<Placement> {
    let mut lanes: Vec<Lane> = Vec::new();
    for (symbol, s) in symbols.iter().enumerate() {
        let mut groups = by_bearing(&s.areas);
        groups.sort_by(|a, b| a.bearing.total_cmp(&b.bearing));
        lanes.extend(groups.into_iter().map(|group| Lane {
            symbol,
            areas: &s.areas,
            borders: &s.borders,
            shape: unary_union(group.members.iter().flat_map(|i| &s.areas[*i].area.0)),
            half: coord! {
                x: s.width / 2.0 * PER_SCREEN_PIXEL + MARGIN,
                y: s.height / 2.0 * PER_SCREEN_PIXEL + MARGIN,
            },
            spacing: s.spacing * PER_SCREEN_PIXEL,
        }));
    }
    let mut rivals: HashMap<(i32, i32), Vec<Candidate>> = HashMap::new();
    let mut placements = Vec::new();
    for found in candidates(&lanes, (0, 0), deeper) {
        let reach = lanes[found.lane].spacing.max(2.0 * REACH);
        let beaten = neighbors()
            .filter(|tile| distance_to_tile(found.at, *tile) < reach)
            .any(|tile| {
                rivals
                    .entry(tile)
                    .or_insert_with(|| candidates(&lanes, tile, deeper))
                    .iter()
                    .any(|rival| rival.displaces(&found, lanes[found.lane].spacing))
            });
        if !beaten {
            placements.push(Placement {
                at: found.at,
                symbol: lanes[found.lane].symbol,
                area: found.area,
                zooms: found.zooms,
            });
        }
    }
    placements
}

/// The areas of one symbol that have about the same bearing.
struct Lane<'a> {
    symbol: usize,
    /// All of the symbol's areas.
    areas: &'a [DirectedArea],
    borders: &'a [Line],
    /// The areas of this bearing as one shape.
    shape: MultiPolygon,
    /// Half the size of the symbol with its margin, in tile pixels.
    half: Coord,
    /// In tile pixels.
    spacing: f64,
}

impl Lane<'_> {
    /// The symbol of this lane, whose index is `index`, at a place, or `None` when that is in none of its
    /// areas.
    fn candidate(&self, index: usize, at: Coord, score: f64) -> Option<Candidate> {
        let point = Point(at);
        let area = self.areas.iter().position(|a| a.area.intersects(&point))?;
        Some(Candidate {
            at,
            lane: index,
            area,
            zooms: 0,
            score,
            bearing: self.areas[area].bearing,
            half: self.half,
        })
    }
}

/// The eight tiles around the one that is drawn, by column and row from it.
fn neighbors() -> impl Iterator<Item = (i32, i32)> {
    (-1..=1)
        .flat_map(|y| (-1..=1).map(move |x| (x, y)))
        .filter(|tile| *tile != (0, 0))
}

fn distance_to_tile(at: Coord, (column, row): (i32, i32)) -> f64 {
    let beyond = |v: f64, tile: i32| {
        let start = f64::from(tile) * TILE;
        (start - v).max(v - start - TILE).max(0.0)
    };
    beyond(at.x, column).hypot(beyond(at.y, row))
}

/// Areas of like bearing, by index.
struct Group {
    /// The least of the members' bearings.
    bearing: f64,
    members: Vec<usize>,
}

/// The areas in groups of like bearing. Bearings that differ little in steps, as around a bend, are one
/// group: only pieces that touch are joined, and each symbol takes the bearing of its own piece.
fn by_bearing(areas: &[DirectedArea]) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for (i, area) in areas.iter().enumerate() {
        let (joined, apart): (Vec<_>, Vec<_>) = groups.into_iter().partition(|group| {
            let like = |j: &usize| turn(areas[*j].bearing, area.bearing) <= SAME_BEARING;
            // Those of an upright symbol are all alike, and can be many.
            group.members.first().is_some_and(like) || group.members.iter().any(like)
        });
        let mut group = Group {
            bearing: area.bearing,
            members: Vec::new(),
        };
        for other in joined {
            group.bearing = group.bearing.min(other.bearing);
            group.members.extend(other.members);
        }
        group.members.push(i);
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

/// The best place for a symbol in one stretch of area in one tile.
#[derive(Clone, Copy, Debug)]
struct Candidate {
    at: Coord,
    /// The index of the [`Lane`], which is also its precedence.
    lane: usize,
    area: usize,
    /// As in [`Placement`].
    zooms: u32,
    score: f64,
    bearing: f64,
    half: Coord,
}

impl Candidate {
    /// Whether this one, of a neighboring tile, stays and `other` does not.
    fn displaces(&self, other: &Candidate, spacing: f64) -> bool {
        if self.lane == other.lane {
            distance(self.at, other.at) < spacing * self.shrink(other) && self.beats(other)
        } else {
            self.lane < other.lane && self.meets(other)
        }
    }

    /// The size of a screen pixel in the first zoom that shows both symbols, to that of the tile's own.
    fn shrink(&self, other: &Candidate) -> f64 {
        0.5_f64.powi(self.zooms.max(other.zooms) as i32)
    }

    /// Whether this one stays when two of a kind are too close: the one that shows first, else the one in the
    /// better place. Every tile must decide alike, so a tie goes by place.
    fn beats(&self, other: &Candidate) -> bool {
        // Whole units: the same place seen from two tiles can differ in the last bits.
        let key = |c: &Candidate| {
            (
                std::cmp::Reverse(c.zooms),
                c.score.round() as i64,
                c.at.x.round() as i64,
                c.at.y.round() as i64,
            )
        };
        key(self) > key(other)
    }

    /// Whether the two symbols, with their margins, have a point in common once both are shown.
    fn meets(&self, other: &Candidate) -> bool {
        let shrink = self.shrink(other);
        let between = other.at - self.at;
        // Two boxes are apart when they are along one of their own axes.
        !self.axes().iter().chain(&other.axes()).any(|axis| {
            let along = |c: Coord| (c.x * axis.x + c.y * axis.y).abs();
            let extent = |c: &Candidate| {
                let [x, y] = c.axes();
                (c.half.x * along(x) + c.half.y * along(y)) * shrink
            };
            along(between) >= extent(self) + extent(other)
        })
    }

    /// The directions of the symbol's width and height.
    fn axes(&self) -> [Coord; 2] {
        let (sin, cos) = self.bearing.to_radians().sin_cos();
        [coord! { x: cos, y: sin }, coord! { x: -sin, y: cos }]
    }
}

/// The best place in each stretch of `lanes` in the tile `column`, `row` from the one that is drawn, apart
/// from each other.
///
/// It depends only on the lanes within [`REACH`] of that tile, so every tile that asks finds the same.
fn candidates(lanes: &[Lane], (column, row): (i32, i32), deeper: u32) -> Vec<Candidate> {
    let origin = coord! { x: f64::from(column) * TILE, y: f64::from(row) * TILE };
    let bounds = Rect::new(
        coord! { x: origin.x - REACH, y: origin.y - REACH },
        coord! { x: origin.x + TILE + REACH, y: origin.y + TILE + REACH },
    );
    let mut found: Vec<Candidate> = Vec::new();
    for (i, lane) in lanes.iter().enumerate() {
        if !lane
            .shape
            .bounding_rect()
            .is_some_and(|b| b.intersects(&bounds))
        {
            continue;
        }
        for stretch in &lane.shape.intersection(&bounds.to_polygon()) {
            let outline = Outline::new(stretch, origin, lane.borders);
            let place = best_place(lane, i, &outline, &found)
                .or_else(|| later_place(lane, i, &outline, &found, deeper));
            found.extend(place);
        }
    }
    found
}

/// The best place for a symbol at the tile's own zoom.
fn best_place(
    lane: &Lane,
    index: usize,
    outline: &Outline,
    taken: &[Candidate],
) -> Option<Candidate> {
    let origin = outline.origin;
    let middle = coord! { x: origin.x + TILE / 2.0, y: origin.y + TILE / 2.0 };
    let score = |at: Coord, clearance: f64| clearance - PULL * distance(at, middle);
    let least = lane.half.x.min(lane.half.y);
    let steps = (TILE / GRID) as usize;
    let mut tried: Vec<(f64, Coord)> = Vec::new();
    for row in 0..steps {
        let y = origin.y + (row as f64 + 0.5) * GRID;
        let crossings = outline.crossings(y);
        for column in 0..steps {
            let at = coord! { x: origin.x + (column as f64 + 0.5) * GRID, y: y };
            if crossings.iter().filter(|x| **x > at.x).count() % 2 == 0 {
                continue;
            }
            let clearance = outline.clearance(at);
            // Nowhere within a step of a place this close to the edge is wide enough.
            if clearance > least - GRID {
                tried.push((score(at, clearance), at));
            }
        }
    }
    tried.sort_by(|a, b| b.0.total_cmp(&a.0));
    let tile = |at: Coord| {
        (origin.x..origin.x + TILE).contains(&at.x) && (origin.y..origin.y + TILE).contains(&at.y)
    };
    tried.into_iter().find_map(|first| {
        // Onto the middle of the lane, which the grid can miss by half a step.
        let (mut best, mut at) = first;
        for step in [GRID / 2.0, GRID / 4.0, GRID / 8.0] {
            for (dx, dy) in neighbors() {
                let next =
                    coord! { x: at.x + f64::from(dx) * step, y: at.y + f64::from(dy) * step };
                if tile(next) && outline.contains(next) {
                    let s = score(next, outline.clearance(next));
                    if s > best {
                        (best, at) = (s, next);
                    }
                }
            }
        }
        // The middle may be taken where the place beside it is free.
        [(best, at), first].into_iter().find_map(|(score, at)| {
            if outline.clearance(at) < least {
                return None;
            }
            let place = lane.candidate(index, at, score)?;
            (outline.holds(&place) && !taken.iter().any(|t| t.meets(&place))).then_some(place)
        })
    })
}

/// The place where a symbol that does not fit at the tile's own zoom fits first, at most `deeper` zooms later.
fn later_place(
    lane: &Lane,
    index: usize,
    outline: &Outline,
    taken: &[Candidate],
    deeper: u32,
) -> Option<Candidate> {
    if deeper == 0 {
        return None;
    }
    // The room for a symbol around a place: up to the limits, and to halfway to the next symbol. Negative
    // outside of the area.
    let room = |at: Coord| {
        let clearance = outline.clearance(at);
        if outline.contains(at) {
            taken
                .iter()
                .map(|t| distance(t.at, at) / 2.0)
                .fold(clearance, f64::min)
        } else {
            -clearance
        }
    };
    // Squares of the tile, by the middle and half the side. One that cannot hold a better place is dropped,
    // and the others are divided.
    let half = REACH / 2.0;
    let count = (TILE / REACH) as usize;
    let mut squares: Vec<(Coord, f64)> = (0..count * count)
        .map(|i| {
            let (x, y) = ((i % count) as f64, (i / count) as f64);
            let at = outline.origin + coord! { x: x * REACH + half, y: y * REACH + half };
            (at, half)
        })
        .collect();
    // No symbol is as small as this at the deepest zoom.
    let (mut best, mut place) = (2.0, None);
    while !squares.is_empty() {
        let mut open: Vec<(Coord, f64, f64)> = Vec::new();
        for (at, half) in squares {
            let room = room(at);
            if room > best {
                (best, place) = (room, Some(at));
            }
            open.push((at, half, room + half * std::f64::consts::SQRT_2));
        }
        squares = open
            .into_iter()
            .filter(|(_, half, most)| *half > 1.0 && *most > best + 1.0)
            .flat_map(|(at, half, _)| {
                let q = half / 2.0;
                [(-q, -q), (q, -q), (-q, q), (q, q)].map(|(x, y)| (at + coord! { x: x, y: y }, q))
            })
            .collect();
    }
    let place = lane.candidate(index, place?, best)?;
    (1..=deeper)
        .map(|zooms| Candidate { zooms, ..place })
        .find(|p| outline.holds(p) && !taken.iter().any(|t| t.meets(p)))
}

type Edge = (Coord, Coord);

/// The edges of a stretch of area in and around a tile, by where they are: an area can have thousands.
struct Outline {
    origin: Coord,
    edges: Vec<Edge>,
    /// The edges, and the borders, that may be in each square of [`REACH`] a side, by row, from [`REACH`] beyond the tile's
    /// top left.
    squares: Vec<Vec<Edge>>,
}

impl Outline {
    /// The number of squares on each side: the tile's, and one more all around.
    const SIDE: usize = (TILE / REACH) as usize + 2;

    /// `borders` are only what a symbol keeps clear of: they do not bound the stretch.
    fn new(stretch: &Polygon, origin: Coord, borders: &[Line]) -> Outline {
        let mut outline = Outline {
            origin,
            edges: std::iter::once(stretch.exterior())
                .chain(stretch.interiors())
                .flat_map(|ring| ring.lines().map(|l| (l.start, l.end)))
                .collect(),
            squares: vec![Vec::new(); Self::SIDE * Self::SIDE],
        };
        let borders = borders.iter().map(|l| (l.start, l.end));
        for (a, b) in outline.edges.clone().into_iter().chain(borders) {
            let ((x0, y0), (x1, y1)) = (outline.square(a), outline.square(b));
            for y in y0.min(y1)..=y0.max(y1) {
                for x in x0.min(x1)..=x0.max(x1) {
                    outline.squares[y * Self::SIDE + x].push((a, b));
                }
            }
        }
        outline
    }

    fn square(&self, at: Coord) -> (usize, usize) {
        let index = |v: f64, from: f64| {
            (((v - from) / REACH + 1.0).floor().max(0.0) as usize).min(Self::SIDE - 1)
        };
        (index(at.x, self.origin.x), index(at.y, self.origin.y))
    }

    /// The edges that may lie within [`REACH`] of `at`, some more than once.
    fn near(&self, at: Coord) -> impl Iterator<Item = &Edge> {
        let (x, y) = self.square(at);
        (y.saturating_sub(1)..=(y + 1).min(Self::SIDE - 1)).flat_map(move |y| {
            (x.saturating_sub(1)..=(x + 1).min(Self::SIDE - 1))
                .flat_map(move |x| &self.squares[y * Self::SIDE + x])
        })
    }

    /// Where the horizontal line at `y` crosses the edges. A place on it is inside when an odd number of
    /// them lie to its right.
    fn crossings(&self, y: f64) -> Vec<f64> {
        self.edges
            .iter()
            .filter(|(a, b)| (a.y > y) != (b.y > y))
            .map(|(a, b)| (b.x - a.x) * (y - a.y) / (b.y - a.y) + a.x)
            .collect()
    }

    fn contains(&self, at: Coord) -> bool {
        self.crossings(at.y).iter().filter(|x| **x > at.x).count() % 2 == 1
    }

    /// The distance from `at` to the nearest edge, at most [`REACH`].
    fn clearance(&self, at: Coord) -> f64 {
        self.near(at)
            .map(|&(a, b)| {
                let along = b - a;
                let length = along.x * along.x + along.y * along.y;
                let t = if length > 0.0 {
                    (((at.x - a.x) * along.x + (at.y - a.y) * along.y) / length).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                distance(at, a + along * t)
            })
            .fold(REACH, f64::min)
    }

    /// Whether the symbol, at the zoom that first shows it, meets none of the edges, and so is inside as its
    /// middle is.
    fn holds(&self, symbol: &Candidate) -> bool {
        let half = symbol.half * symbol.shrink(symbol);
        let (sin, cos) = symbol.bearing.to_radians().sin_cos();
        // Into the symbol's own axes. Pixels run down, so clockwise on the map is the usual rotation here.
        let own = |c: Coord| {
            let d = c - symbol.at;
            coord! { x: d.x * cos + d.y * sin, y: d.y * cos - d.x * sin }
        };
        !self.near(symbol.at).any(|&(a, b)| {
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
    const SPACING: f64 = 128.0;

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

    fn arrows(areas: &[DirectedArea]) -> SymbolAreas {
        SymbolAreas {
            width: ARROW.0,
            height: ARROW.1,
            spacing: SPACING,
            areas: areas.to_vec(),
            borders: Vec::new(),
        }
    }

    fn place(areas: &[DirectedArea]) -> Vec<Placement> {
        place_symbols(&[arrows(areas)], 0)
    }

    /// The places of `symbols` in the tile `column`, `row` from this one, found as that tile does, from what
    /// lies around it.
    fn place_in(symbols: &[SymbolAreas], column: i32, row: i32) -> Vec<Placement> {
        let shift = coord! { x: f64::from(column) * TILE, y: f64::from(row) * TILE };
        let reach = f64::from(PLACEMENT_REACH);
        let window = Rect::new((-reach, -reach), (TILE + reach, TILE + reach)).to_polygon();
        let moved: Vec<_> = symbols
            .iter()
            .map(|s| SymbolAreas {
                areas: s
                    .areas
                    .iter()
                    .map(|a| DirectedArea {
                        area: a.area.map_coords(|c| c - shift).intersection(&window),
                        bearing: a.bearing,
                    })
                    .collect(),
                ..s.clone()
            })
            .collect();
        place_symbols(&moved, 4)
            .into_iter()
            .map(|p| Placement {
                at: p.at + shift,
                ..p
            })
            .collect()
    }

    /// The places in this tile and the eight around it.
    fn place_around(symbols: &[SymbolAreas]) -> Vec<Placement> {
        neighbors()
            .chain([(0, 0)])
            .flat_map(|(x, y)| place_in(symbols, x, y))
            .collect()
    }

    /// The box a symbol of a size covers, in this tile's pixels, `zooms` deeper.
    fn covered(p: &Placement, (width, height): (f64, f64), bearing: f64, zooms: u32) -> Polygon {
        let middle = (p.at.x / PER_SCREEN_PIXEL, p.at.y / PER_SCREEN_PIXEL);
        let half = 0.5_f64.powi(zooms as i32 + 1);
        Polygon::new(
            LineString(corners(middle, width * half, height * half, bearing)),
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
                let arrows = place_around(&[arrows(std::slice::from_ref(&lane))]);
                let what = format!("bearing {bearing}, shift {shift}: {arrows:?}");
                let at_once = arrows.iter().filter(|a| a.zooms == 0).count();
                assert!((2..=9).contains(&at_once), "{what}");
                for (i, a) in arrows.iter().enumerate() {
                    let arrow = covered(a, ARROW, bearing, a.zooms);
                    assert!(lane.area.contains(&arrow), "{what}");
                    for b in &arrows[..i] {
                        let grown = f64::from(1 << a.zooms.max(b.zooms));
                        let apart = distance(a.at, b.at) * grown;
                        assert!(apart >= SPACING * PER_SCREEN_PIXEL, "{what}");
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
            let arrow = covered(p, ARROW, areas[p.area].bearing, 0);
            assert!(areas[p.area].area.contains(&arrow));
        }
    }

    /// An upright sign, and its areas as boxes of `[x0, y0, x1, y1]` in screen pixels.
    fn sign(width: f64, height: f64, boxes: &[[f64; 4]]) -> SymbolAreas {
        SymbolAreas {
            width,
            height,
            spacing: 256.0,
            areas: boxes
                .iter()
                .map(|b| {
                    let [x0, y0, x1, y1] = b.map(|v| v * PER_SCREEN_PIXEL);
                    DirectedArea {
                        area: MultiPolygon(vec![Rect::new((x0, y0), (x1, y1)).to_polygon()]),
                        bearing: 0.0,
                    }
                })
                .collect(),
            borders: Vec::new(),
        }
    }

    /// Two areas with the same sign that lie on each other, as a restricted area in a larger one, have one.
    #[test]
    fn overlapping_areas_share_a_sign() {
        let areas = [[-900.0, -900.0, 900.0, 900.0], [100.0, 100.0, 400.0, 400.0]];
        assert_eq!(place_symbols(&[sign(40.0, 40.0, &areas)], 0).len(), 1);
    }

    /// Two outlined areas that border each other share a sign, which is on one side of their common limit.
    #[test]
    fn a_shared_sign_does_not_cross_a_border() {
        let mut signs = sign(
            40.0,
            40.0,
            &[[156.0, 0.0, 256.0, 512.0], [256.0, 0.0, 356.0, 512.0]],
        );
        let middle = |signs: &SymbolAreas| {
            let found = place_symbols(std::slice::from_ref(signs), 0);
            assert_eq!(found.len(), 1);
            (found[0].at.x / PER_SCREEN_PIXEL - 256.0).abs()
        };
        assert!(middle(&signs) < 20.0);
        let x = 256.0 * PER_SCREEN_PIXEL;
        signs.borders = vec![Line::new((x, 0.0), (x, TILE))];
        assert!(middle(&signs) >= 22.0);
    }

    /// Two different signs of one area are beside each other, and the second gives way where there is no room
    /// for both.
    #[test]
    fn signs_do_not_cover_each_other() {
        let pair = |area: [f64; 4]| [sign(40.0, 40.0, &[area]), sign(56.0, 52.0, &[area])];
        let wide = pair([100.0, 200.0, 400.0, 260.0]);
        let found = place_symbols(&wide, 0);
        assert_eq!(found.len(), 2);
        let boxes: Vec<_> = found
            .iter()
            .map(|p| covered(p, (wide[p.symbol].width, wide[p.symbol].height), 0.0, 0))
            .collect();
        assert!(!boxes[0].intersects(&boxes[1]));
        let found = place_symbols(&pair([200.0, 200.0, 290.0, 260.0]), 0);
        assert_eq!(found.iter().map(|p| p.symbol).collect::<Vec<_>>(), [0]);
    }

    /// Lanes that cross an area with a sign over nine tiles, wherever the tile edges are: nothing covers
    /// anything or leaves its area, and each has at least one symbol.
    #[test]
    fn tiles_agree_on_signs() {
        for bearing in (0..180).step_by(30).map(f64::from) {
            for shift in [0.0, 90.0, 256.0, 400.0] {
                let area = [shift - 100.0, -300.0, shift + 40.0, 500.0];
                let symbols = [
                    arrows(&[lane((256.0, 256.0), 60.0, 1400.0, bearing)]),
                    sign(40.0, 40.0, &[area]),
                    sign(56.0, 52.0, &[area, [-400.0, 100.0, 700.0, 170.0]]),
                ];
                let found = place_around(&symbols);
                let what = format!("bearing {bearing}, shift {shift}: {found:?}");
                let shape = |p: &Placement, zooms| {
                    let s = &symbols[p.symbol];
                    let bearing = if p.symbol == 0 { bearing } else { 0.0 };
                    covered(p, (s.width, s.height), bearing, zooms)
                };
                for (i, a) in found.iter().enumerate() {
                    let areas = &symbols[a.symbol].areas;
                    let whole = unary_union(areas.iter().flat_map(|x| &x.area.0));
                    assert!(whole.contains(&shape(a, a.zooms)), "{what}");
                    for b in &found[..i] {
                        let zooms = a.zooms.max(b.zooms);
                        assert!(!shape(a, zooms).intersects(&shape(b, zooms)), "{what}");
                    }
                }
                let at_once = |s| found.iter().any(|p| p.symbol == s && p.zooms == 0);
                assert!((0..3).all(at_once), "{what}");
            }
        }
    }

    /// A long limit with thousands of corners is no reason for a slow tile.
    #[test]
    fn a_ragged_area_is_searched_quickly() {
        let ring = (0..20_000)
            .map(|i| {
                let angle = f64::from(i) / 20_000.0 * std::f64::consts::TAU;
                let radius = 9_000.0 + f64::from(i % 7) * 40.0;
                coord! { x: 2_048.0 + radius * angle.cos(), y: 6_000.0 + radius * angle.sin() }
            })
            .collect();
        let areas = [DirectedArea {
            area: MultiPolygon(vec![Polygon::new(ring, vec![])]),
            bearing: 0.0,
        }];
        let symbols = [SymbolAreas {
            areas: areas.to_vec(),
            ..sign(56.0, 52.0, &[])
        }];
        let started = std::time::Instant::now();
        assert_eq!(place_symbols(&symbols, 4).len(), 1);
        assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
    }

    /// A symbol that is too large for its area at the tile's own zoom is there from the zoom at which it fits,
    /// and two in one narrow area do not cover each other then.
    #[test]
    fn a_narrow_area_has_its_symbol_at_a_deeper_zoom() {
        // 44 pixels with the margins, in 12 pixels that double with each zoom.
        let strip = [100.0, 200.0, 400.0, 212.0];
        let found = place_symbols(&[sign(40.0, 40.0, &[strip])], 4);
        assert_eq!(found.iter().map(|p| p.zooms).collect::<Vec<_>>(), [2]);
        assert!((found[0].at.y / PER_SCREEN_PIXEL - 206.0).abs() < 0.5);
        assert_eq!(place_symbols(&[sign(40.0, 40.0, &[strip])], 1), []);

        let two = [sign(40.0, 40.0, &[strip]), sign(40.0, 40.0, &[strip])];
        let found = place_symbols(&two, 4);
        assert_eq!(found.iter().map(|p| p.zooms).collect::<Vec<_>>(), [2, 2]);
        assert!(distance(found[0].at, found[1].at) * 4.0 >= 44.0 * PER_SCREEN_PIXEL);
    }
}
