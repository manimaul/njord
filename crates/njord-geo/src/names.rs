//! Where the names of seas and lands go.
//!
//! A client writes the name of an area on each piece of it in each tile, so one island has its name as often as
//! the tiles and the charts cut it. [`place_names`] finds the places instead: one for a thing that fits on a
//! screen, and for a larger one places far apart, whatever number of objects and charts it is made of.
//!
//! The tiles are made one at a time and have to agree on the places without asking each other. So everything
//! here is decided on squares of the whole map: a square is in an area or not, whichever tile asks. A tile looks
//! [`NAME_REACH`] beyond itself, which is as far as its decisions depend on.
//!
//! Lengths are in screen pixels at the zoom of the tile, of which it has 512 each way.

use std::collections::HashMap;
use std::rc::Rc;

use geo::{BoundingRect, InteriorPoint, Intersects};
use geo_types::{Coord, Geometry, LineString, Point, Polygon, Rect, coord};

use crate::TILE_SYSTEM;

/// How often a name repeats on a large thing, about, and the size up to which a thing has its name once: what a
/// screen shows. This is the one number to change for more names or fewer, to 512, 768 or 1,024; the rest follows.
const REPEAT: f64 = 1024.0;
/// The least distance between two places of one name on one large thing, where the rule can see both. Two that both
/// only fill a gap may be as close as half of [`REPEAT`].
const SPACING: f64 = REPEAT * 0.78;
/// The side of the squares that each have one candidate for a name. Neighbors never both have it.
const SIDE: f64 = REPEAT / 2.0;
/// How far beyond a tile [`place_names`] needs the areas: three of those squares, on whose places those in the tile
/// depend, one more when the edge of a tile can cut a square, and the room around a place there.
pub const NAME_REACH: f64 = if TILE % SIDE == 0.0 { 3.0 } else { 4.0 } * SIDE + MOST_ROOM;
/// More room than this around a place does not make it better.
const MOST_ROOM: f64 = 128.0;
/// The least room of a place that only fills a gap between others.
const GAP_ROOM: f64 = 32.0;

const TILE: f64 = 512.0;
/// The side of the squares by which large things are seen.
const CELL: f64 = 16.0;
/// The side of the squares by which it is decided what is one thing.
const BLOCK: f64 = 64.0;
const BLOCKS: i64 = (TILE / BLOCK) as i64;
/// Pieces whose blocks are at most this far apart are one thing: all that are less than 256 pixels apart.
const JOINED: u32 = 4;
/// A thing of at most this many blocks each way is small.
const SMALL: u32 = (REPEAT / BLOCK) as u32;
/// The blocks on each side of a tile's own that it sees.
const AROUND: i64 = (NAME_REACH / BLOCK) as i64;

/// An area or a point with a name.
#[derive(Clone, Copy, Debug)]
pub struct NamedObject<'a> {
    /// The index of the name. What has the same one is one thing where it is close together.
    pub name: usize,
    /// The index of its chart in the coverages. The charts before it are drawn over it.
    pub chart: usize,
    /// WGS-84. Only what is within [`NAME_REACH`] of the tile matters.
    pub geometry: &'a Geometry,
}

/// The place of a name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NamePlace {
    /// In whole tile pixels from the top left of the tile, within it.
    pub at: Coord,
    /// The index of the object it is on.
    pub object: usize,
    /// The distance to the nearest limit of the thing, at most 128 and 0 for a point.
    pub room: f64,
    /// How many zooms later it is for: 0, or more for a place that is too close to another one now.
    pub zooms: u32,
}

/// The places in tile `x`, `y` of zoom `z` for the names of `objects`.
///
/// `coverages` are the areas of the charts (WGS-84), the one that is drawn over all others first. `sizes` are the
/// width and height of the text of each name. `taken` are boxes in the tile, in its pixels, that names go around
/// where they can.
///
/// A thing up to some 1,024 pixels each way has one place, where it has the most room. For a larger one each tile
/// has one candidate, and those stay that beat the eight around them, and then those that beat what is left.
///
/// `later` is how many zooms deeper a client may stretch the tile, at most 3. For each there are more places, as
/// far from the others as those are now: the tile then has the names that a tile of that zoom would.
///
/// For neighboring tiles to agree, `objects` have to be in the same order for all.
pub fn place_names(
    objects: &[NamedObject],
    coverages: &[&Geometry],
    sizes: &[[f64; 2]],
    taken: &[Rect],
    later: u32,
    (x, y, z): (i64, i64, u32),
) -> Vec<NamePlace> {
    let map = Map::new(z);
    let covers: Vec<Cover> = coverages.iter().map(|g| Cover::new(g, &map)).collect();
    let around = squares_around(x, y);
    let owners = owners(&covers, &map.grid(around.divided(CELL), CELL));
    let mut by_name: Vec<Vec<usize>> = vec![Vec::new(); sizes.len()];
    for (i, object) in objects.iter().enumerate() {
        by_name[object.name].push(i);
    }
    let world = World {
        map,
        objects,
        covers,
        around,
        owners,
        later,
        tile: (x, y),
    };
    let found = by_name
        .iter()
        .enumerate()
        .flat_map(|(name, members)| world.places(members).into_iter().map(move |f| (name, f)));
    let found: Vec<(usize, Found)> = found.collect();
    go_around(found, sizes, taken, &world)
}

/// Which of `coverages` (WGS-84, the one that is drawn over all others first) are seen within [`NAME_REACH`] of a
/// tile, but for slivers. The charts of the others have no part in [`place_names`].
pub fn seen_around(coverages: &[&Geometry], (x, y, z): (i64, i64, u32)) -> Vec<bool> {
    let map = Map::new(z);
    let covers: Vec<Cover> = coverages.iter().map(|g| Cover::new(g, &map)).collect();
    let mut is_seen = vec![false; covers.len()];
    for owner in owners(&covers, &map.grid(squares_around(x, y).divided(CELL), CELL)) {
        if owner > 0 {
            is_seen[usize::from(owner) - 1] = true;
        }
    }
    is_seen
}

/// The blocks that tile `x`, `y` sees.
fn squares_around(x: i64, y: i64) -> Squares {
    Squares {
        column: x * BLOCKS - AROUND,
        row: y * BLOCKS - AROUND,
        columns: (BLOCKS + 2 * AROUND) as usize,
        rows: (BLOCKS + 2 * AROUND) as usize,
    }
}

/// The map of one zoom, in screen pixels from its top left.
#[derive(Clone, Copy)]
struct Map {
    size: f64,
}

impl Map {
    fn new(z: u32) -> Map {
        Map {
            size: TILE * f64::from(z).exp2(),
        }
    }

    fn x(&self, longitude: f64) -> f64 {
        (longitude + 180.0) / 360.0 * self.size
    }

    fn y(&self, latitude: f64) -> f64 {
        let sin = latitude.clamp(-89.0, 89.0).to_radians().sin();
        (0.5 - ((1.0 + sin) / (1.0 - sin)).ln() / (4.0 * std::f64::consts::PI)) * self.size
    }

    fn latitude(&self, y: f64) -> f64 {
        let angle = std::f64::consts::PI * (1.0 - 2.0 * y / self.size);
        angle.sinh().atan().to_degrees()
    }

    fn at(&self, c: Coord) -> Coord {
        coord! { x: self.x(c.x), y: self.y(c.y) }
    }

    fn grid(&self, squares: Squares, side: f64) -> Grid {
        let rows = (0..squares.rows as i64)
            .map(|r| self.latitude(((squares.row + r) as f64 + Grid::MIDDLE) * side));
        Grid {
            squares,
            side,
            per_degree: self.size / 360.0 / side,
            latitudes: rows.collect(),
        }
    }
}

/// A rectangle of squares of the map, by the column and row on the whole map of its first.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Squares {
    column: i64,
    row: i64,
    columns: usize,
    rows: usize,
}

impl Squares {
    /// The same rectangle of blocks in squares of `side`.
    fn divided(self, side: f64) -> Squares {
        let per_block = (BLOCK / side) as i64;
        Squares {
            column: self.column * per_block,
            row: self.row * per_block,
            columns: self.columns * per_block as usize,
            rows: self.rows * per_block as usize,
        }
    }

    /// The part of this rectangle that `bounds` (pixels of the map) reaches, in squares of `side`.
    fn within(self, bounds: Rect, side: f64) -> Option<Squares> {
        let part = |low: f64, high: f64, first: i64, count: usize| {
            let from = ((low / side).floor() as i64).max(first);
            let to = ((high / side).floor() as i64).min(first + count as i64 - 1);
            (from <= to).then_some((from, (to - from + 1) as usize))
        };
        let (min, max) = (bounds.min(), bounds.max());
        let (column, columns) = part(min.x, max.x, self.column, self.columns)?;
        let (row, rows) = part(min.y, max.y, self.row, self.rows)?;
        Some(Squares {
            column,
            row,
            columns,
            rows,
        })
    }

    /// The index of a square in this rectangle, by its column and row on the map.
    fn index(&self, column: i64, row: i64) -> Option<usize> {
        let (c, r) = (column - self.column, row - self.row);
        let held = (0..self.columns as i64).contains(&c) && (0..self.rows as i64).contains(&r);
        held.then(|| r as usize * self.columns + c as usize)
    }

    fn count(&self) -> usize {
        self.columns * self.rows
    }
}

/// Squares with the latitude of each row, so that areas can be filled without projecting them: an area has many
/// more vertices than there are rows.
struct Grid {
    squares: Squares,
    side: f64,
    /// Squares to a degree of longitude.
    per_degree: f64,
    /// Of the middle of each row, from the north.
    latitudes: Vec<f64>,
}

/// The number of `latitudes`, from the north, that are at `latitude` or north of it. The search starts at `near`, as the
/// next vertex of an area is seldom far.
fn north_of(latitudes: &[f64], latitude: f64, near: usize) -> usize {
    let mut row = near;
    while row < latitudes.len() && latitudes[row] >= latitude {
        row += 1;
    }
    while row > 0 && latitudes[row - 1] < latitude {
        row -= 1;
    }
    row
}

impl Grid {
    /// The place in a square that decides whether it is in an area. It is a little beside the middle, because
    /// charts often end on a round degree, and so may the middle of a square.
    const MIDDLE: f64 = 0.4937;

    /// Calls `mark` with the index of each square whose middle is in `geometry`.
    fn fill(&self, geometry: &Geometry, mut mark: impl FnMut(usize)) {
        let columns = self.squares.columns;
        // Whether the inside of the area changes between a square and the one before it.
        let mut turns = vec![false; (columns + 1) * self.squares.rows];
        let (mut first, mut last) = (usize::MAX, 0);
        for ring in rings(geometry) {
            let mut row = 0;
            let mut before: Option<(Coord, usize)> = None;
            for &c in &ring.0 {
                row = north_of(&self.latitudes, c.y, row);
                if let Some((from, from_row)) = before {
                    for r in from_row.min(row)..from_row.max(row) {
                        let along = (self.latitudes[r] - from.y) / (c.y - from.y);
                        let longitude = from.x + (c.x - from.x) * along;
                        let column = (longitude + 180.0) * self.per_degree - Self::MIDDLE;
                        let column = column.ceil() as i64 - self.squares.column;
                        let column = column.clamp(0, columns as i64) as usize;
                        turns[r * (columns + 1) + column] ^= true;
                        first = first.min(r);
                        last = last.max(r + 1);
                    }
                }
                before = Some((c, row));
            }
        }
        for r in first..last.max(first) {
            let mut inside = false;
            for c in 0..columns {
                inside ^= turns[r * (columns + 1) + c];
                if inside {
                    mark(r * columns + c);
                }
            }
        }
    }

    /// The middle of a square, in pixels of the map.
    fn middle(&self, index: usize) -> Coord {
        let at = |first: i64, i: usize| ((first + i as i64) as f64 + 0.5) * self.side;
        coord! {
            x: at(self.squares.column, index % self.squares.columns),
            y: at(self.squares.row, index / self.squares.columns),
        }
    }
}

fn polygons(geometry: &Geometry) -> &[Polygon] {
    match geometry {
        Geometry::Polygon(p) => std::slice::from_ref(p),
        Geometry::MultiPolygon(mp) => &mp.0,
        _ => &[],
    }
}

fn rings(geometry: &Geometry) -> impl Iterator<Item = &LineString> {
    polygons(geometry)
        .iter()
        .flat_map(|p| std::iter::once(p.exterior()).chain(p.interiors()))
}

/// The bounds of a WGS-84 geometry in pixels of the map.
fn bounds(geometry: &Geometry, map: &Map) -> Option<Rect> {
    let bounds = geometry.bounding_rect()?;
    Some(Rect::new(map.at(bounds.min()), map.at(bounds.max())))
}

/// The area of a chart.
struct Cover<'a> {
    geometry: &'a Geometry,
    bounds: Option<Rect>,
}

impl<'a> Cover<'a> {
    fn new(geometry: &'a Geometry, map: &Map) -> Cover<'a> {
        Cover {
            geometry,
            bounds: bounds(geometry, map),
        }
    }
}

/// For each square of `grid` one more than the index of the chart that is drawn there, 0 where none is.
fn owners(covers: &[Cover], grid: &Grid) -> Vec<u16> {
    let mut owners = vec![0; grid.squares.count()];
    for (i, cover) in covers.iter().enumerate() {
        let reaches = |b: Rect| grid.squares.within(b, grid.side).is_some();
        if cover.bounds.is_some_and(reaches) {
            grid.fill(cover.geometry, |at| {
                if owners[at] == 0 {
                    owners[at] = i as u16 + 1;
                }
            });
        }
    }
    owners
}

/// Whether an object of the chart with the index `chart` is seen where `owner` is drawn.
fn is_seen(owner: u16, chart: usize) -> bool {
    owner == 0 || usize::from(owner) > chart
}

/// The squares of one thing, or of all with one name.
struct Shape {
    grid: Grid,
    /// For each square one more than the index of the object there, 0 where there is none.
    objects: Vec<u32>,
    /// How far each square is from one without the name, at most [`MOST_ROOM`].
    room: Vec<f32>,
}

impl Shape {
    fn new(grid: Grid, objects: Vec<u32>) -> Shape {
        let room = room(&objects, grid.squares.columns, grid.side);
        Shape {
            grid,
            objects,
            room,
        }
    }

    /// The square with the most room of those with an object in `squares`, and of several the nearest to
    /// `middle`. Rooms count as equal within `step`, and from `most` on.
    fn best(
        &self,
        squares: impl Iterator<Item = usize>,
        middle: Coord,
        step: f64,
        most: f64,
    ) -> Option<usize> {
        let key = |i: usize| {
            let at = self.grid.middle(i) - middle;
            let room = f64::from(self.room[i]).min(most);
            ((room / step) as i64, at.x * at.x + at.y * at.y)
        };
        squares
            .filter(|i| self.objects[*i] > 0)
            .map(|i| (key(i), i))
            // The first of equals, which is the most northern and then western.
            .reduce(|a, b| {
                let ((room, away), (other, nearer)) = (a.0, b.0);
                let is_better = other > room || (other == room && nearer < away);
                if is_better { b } else { a }
            })
            .map(|(_, i)| i)
    }
}

/// How far the middle of each square of `side` with an object is from the nearest square without one, at most
/// [`MOST_ROOM`]. There is none beyond the last column and row.
fn room(objects: &[u32], columns: usize, side: f64) -> Vec<f32> {
    let rows = objects.len() / columns;
    let most = (MOST_ROOM / side) as u32 + 1;
    // First along each column, then along each row over what the columns found.
    let mut along = vec![0_u32; objects.len()];
    for i in 0..objects.len() {
        if objects[i] > 0 {
            let north = if i < columns { 0 } else { along[i - columns] };
            along[i] = (north + 1).min(most);
        }
    }
    for i in (0..objects.len()).rev() {
        if objects[i] > 0 {
            let south = if i + columns < objects.len() {
                along[i + columns]
            } else {
                0
            };
            along[i] = along[i].min(south + 1);
        }
    }
    let mut room = vec![0.0; objects.len()];
    for r in 0..rows {
        let row = &along[r * columns..(r + 1) * columns];
        for c in 0..columns {
            let mut nearest = row[c] * row[c];
            let mut away = 1;
            while away * away < nearest {
                let a = away as usize;
                let west = if a <= c { row[c - a] } else { 0 };
                let east = row.get(c + a).copied().unwrap_or(0);
                let least = west.min(east);
                nearest = nearest.min(away * away + least * least);
                away += 1;
            }
            if nearest > 0 {
                let distance = (f64::from(nearest).sqrt() - 0.5) * side;
                room[r * columns + c] = distance.min(MOST_ROOM) as f32;
            }
        }
    }
    room
}

/// The blocks around a tile, a row of 60 in each number.
#[derive(Clone, PartialEq)]
struct Blocks([u64; (BLOCKS + 2 * AROUND) as usize]);

impl Blocks {
    const NONE: Blocks = Blocks([0; (BLOCKS + 2 * AROUND) as usize]);

    fn has(&self, column: usize, row: usize) -> bool {
        self.0[row] >> column & 1 == 1
    }

    /// The first column, the last, the first row and the last.
    fn extent(&self) -> Option<[u32; 4]> {
        let all = self.0.iter().fold(0, |a, b| a | b);
        let first = self.0.iter().position(|r| *r != 0)? as u32;
        let last = self.0.iter().rposition(|r| *r != 0)? as u32;
        Some([all.trailing_zeros(), 63 - all.leading_zeros(), first, last])
    }

    fn is_small(&self) -> bool {
        self.extent()
            .is_some_and(|[west, east, north, south]| east - west < SMALL && south - north < SMALL)
    }

    /// These blocks and those of `all` that are one thing with them; only part of it when it is large.
    fn grown(mut self, all: &Blocks) -> Blocks {
        loop {
            let wide = self
                .0
                .map(|r| (1..=JOINED).fold(r, |w, by| w | r << by | r >> by));
            let mut next = Blocks::NONE;
            for (row, blocks) in next.0.iter_mut().enumerate() {
                let near = row.saturating_sub(JOINED as usize)..=row + JOINED as usize;
                let near = near.filter_map(|r| wide.get(r));
                *blocks = near.fold(0, |a, b| a | b) & all.0[row];
            }
            if next == self || !next.is_small() {
                return next;
            }
            self = next;
        }
    }
}

/// A place of a name, and where else it can go.
struct Found {
    /// In pixels of the map.
    at: Coord,
    object: usize,
    room: f64,
    zooms: u32,
    /// The squares of the thing, by `None` for a point.
    shape: Option<Rc<Shape>>,
}

/// All that is around a tile.
struct World<'a> {
    map: Map,
    objects: &'a [NamedObject<'a>],
    covers: Vec<Cover<'a>>,
    /// In blocks.
    around: Squares,
    /// The chart in each square of [`CELL`] around the tile.
    owners: Vec<u16>,
    /// How many zooms deeper there are places for.
    later: u32,
    tile: (i64, i64),
}

impl World<'_> {
    fn holds(&self, at: Coord) -> bool {
        let tile = |v: f64| (v / TILE).floor() as i64;
        (tile(at.x), tile(at.y)) == self.tile
    }

    /// To whole tile pixels, so that exactly one tile holds the place.
    fn rounded(&self, at: Coord) -> Coord {
        let per_pixel = f64::from(TILE_SYSTEM.tile_size() as u32) / TILE;
        coord! { x: (at.x * per_pixel).round() / per_pixel, y: (at.y * per_pixel).round() / per_pixel }
    }

    /// The places in the tile of one name, whose objects are `members`.
    fn places(&self, members: &[usize]) -> Vec<Found> {
        let reached = members
            .iter()
            .filter_map(|i| bounds(self.objects[*i].geometry, &self.map))
            .reduce(|a, b| {
                Rect::new(
                    coord! { x: a.min().x.min(b.min().x), y: a.min().y.min(b.min().y) },
                    coord! { x: a.max().x.max(b.max().x), y: a.max().y.max(b.max().y) },
                )
            });
        let Some(squares) = reached.and_then(|b| self.around.within(b, BLOCK)) else {
            return Vec::new();
        };
        let grid = self.map.grid(squares.divided(CELL), CELL);
        let (objects, blocks) = self.seen(members, &grid);
        let (first, own) = (AROUND as usize, BLOCKS as usize);
        let mut left = Blocks::NONE;
        for row in first..first + own {
            left.0[row] = blocks.0[row] & (((1 << own) - 1) << first);
        }
        let mut found = Vec::new();
        let mut small = Blocks::NONE;
        let mut is_large = false;
        while let Some(row) = left.0.iter().position(|r| *r != 0) {
            let mut one = Blocks::NONE;
            one.0[row] = 1 << left.0[row].trailing_zeros();
            let thing = one.grown(&blocks);
            for (l, t) in left.0.iter_mut().zip(&thing.0) {
                *l &= !t;
            }
            if thing.is_small() {
                for (s, t) in small.0.iter_mut().zip(&thing.0) {
                    *s |= t;
                }
                found.extend(self.small_place(members, &thing));
            } else {
                is_large = true;
            }
        }
        let shape = Rc::new(Shape::new(grid, objects));
        let mut contest = Contest {
            shape: &shape,
            // Those of small things are known in every tile that these reach.
            shown: found.iter().map(|f: &Found| f.at).collect(),
            candidates: HashMap::new(),
        };
        let mut add = |of: Candidate, zooms: u32| {
            found.push(Found {
                at: self.rounded(of.at),
                object: shape.objects[of.cell] as usize - 1,
                room: of.room,
                zooms,
                shape: Some(shape.clone()),
            });
        };
        let mut has_name: Vec<Square> = Vec::new();
        for square in Square::all_in(self.tile, 1).filter(|_| is_large) {
            let Some(own) = contest.candidate(square) else {
                continue;
            };
            let block = |v: f64, first: i64| ((v / BLOCK).floor() as i64 - first) as usize;
            let is_on_small = small.has(
                block(own.at.x, self.around.column),
                block(own.at.y, self.around.row),
            );
            if !is_on_small && contest.is_shown(square) {
                has_name.push(square);
                add(own, 0);
            }
        }
        for square in &has_name {
            let place = contest.candidate(*square).map(|c| c.at);
            contest.shown.extend(place);
        }
        for level in 1..=self.later {
            for square in Square::all_in(self.tile, level) {
                if !has_name.contains(&square)
                    && let Some(own) = contest.candidate(square)
                    && contest.is_kept(square)
                {
                    add(own, level);
                }
            }
        }
        found.retain(|f| self.holds(f.at));
        found
    }

    /// The object in each square of `grid`, one more than its index, and the blocks in which any is seen.
    ///
    /// A narrow or small area can miss the middle of every square, so the blocks of its vertices count too.
    fn seen(&self, members: &[usize], grid: &Grid) -> (Vec<u32>, Blocks) {
        let mut objects = vec![0; grid.squares.count()];
        let mut blocks = Blocks::NONE;
        let per_block = (BLOCK / CELL) as i64;
        let cells = self.around.divided(CELL);
        let mut mark = |column: i64, row: i64, is_seen: &dyn Fn(u16) -> bool| -> bool {
            let owner = cells.index(column, row).map(|i| self.owners[i]);
            let seen = owner.is_some_and(is_seen);
            if seen {
                let row = (row.div_euclid(per_block) - self.around.row) as usize;
                blocks.0[row] |= 1 << (column.div_euclid(per_block) - self.around.column);
            }
            seen
        };
        let columns = grid.squares.columns;
        let north = self.map.latitude(self.around.row as f64 * BLOCK);
        let south = (self.around.row + self.around.rows as i64) as f64 * BLOCK;
        let south = self.map.latitude(south);
        let tops: Vec<f64> = (0..grid.squares.rows as i64)
            .map(|r| self.map.latitude((grid.squares.row + r) as f64 * CELL))
            .collect();
        for i in members {
            let NamedObject {
                chart, geometry, ..
            } = self.objects[*i];
            let of_chart = |owner: u16| is_seen(owner, chart);
            let mut has_any = false;
            grid.fill(geometry, |at| {
                let column = grid.squares.column + (at % columns) as i64;
                let row = grid.squares.row + (at / columns) as i64;
                if objects[at] == 0 && mark(column, row, &of_chart) {
                    objects[at] = *i as u32 + 1;
                    has_any = true;
                }
            });
            for ring in rings(geometry) {
                let mut near = 0;
                for c in &ring.0 {
                    if (south..=north).contains(&c.y) {
                        let column = ((c.x + 180.0) * grid.per_degree).floor() as i64;
                        near = north_of(&tops, c.y, near);
                        let row = grid.squares.row + near as i64 - 1;
                        has_any |= mark(column, row, &of_chart);
                    }
                }
            }
            // At the edge of a larger-scale chart a square can be of that and what is in it not.
            let is_tiny = || {
                bounds(geometry, &self.map).is_some_and(|b| b.width() < BLOCK && b.height() < BLOCK)
            };
            if !has_any
                && is_tiny()
                && let Some(at) = self.free_point(*i, |_| true)
            {
                let square = |v: f64| (v / CELL).floor() as i64;
                mark(square(at.x), square(at.y), &|_| true);
            }
        }
        (objects, blocks)
    }

    /// The place of a small thing, which can be in another tile.
    fn small_place(&self, members: &[usize], thing: &Blocks) -> Option<Found> {
        let [west, east, north, south] = thing.extent()?;
        let squares = Squares {
            column: self.around.column + i64::from(west),
            row: self.around.row + i64::from(north),
            columns: (east - west + 1) as usize,
            rows: (south - north + 1) as usize,
        };
        let side = match squares.columns.max(squares.rows) {
            1 => 1.0,
            2 => 2.0,
            3..=4 => 4.0,
            _ => 8.0,
        };
        let grid = self.map.grid(squares.divided(side), side);
        let per_block = (BLOCK / side) as usize;
        let is_here = |i: usize| {
            let (column, row) = (i % grid.squares.columns, i / grid.squares.columns);
            thing.has(
                west as usize + column / per_block,
                north as usize + row / per_block,
            )
        };
        let own: Vec<usize> = members
            .iter()
            .copied()
            .filter(|i| {
                bounds(self.objects[*i].geometry, &self.map)
                    .is_some_and(|b| squares.within(b, BLOCK).is_some())
            })
            .collect();
        let last = own.iter().map(|i| self.objects[*i].chart).max()?;
        let owners = owners(&self.covers[..last], &grid);
        let mut objects = vec![0; grid.squares.count()];
        for i in &own {
            grid.fill(self.objects[*i].geometry, |at| {
                let is_free = objects[at] == 0 && is_seen(owners[at], self.objects[*i].chart);
                if is_free && is_here(at) {
                    objects[at] = *i as u32 + 1;
                }
            });
        }
        let (count, sum) = (0..objects.len())
            .filter(|i| objects[*i] > 0)
            .fold((0, coord! { x: 0.0, y: 0.0 }), |(count, sum), i| {
                (count + 1, sum + grid.middle(i))
            });
        Some(if count > 0 {
            let shape = Shape::new(grid, objects);
            let step = CELL.min(4.0 * side);
            let middle = sum / f64::from(count);
            let best = shape.best(0..shape.objects.len(), middle, step, MOST_ROOM)?;
            Found {
                at: self.rounded(shape.grid.middle(best)),
                object: shape.objects[best] as usize - 1,
                room: f64::from(shape.room[best]),
                zooms: 0,
                shape: Some(Rc::new(shape)),
            }
        } else {
            let (object, at) = own
                .iter()
                .find_map(|i| Some((*i, self.point(*i, thing)?)))?;
            Found {
                at: self.rounded(at),
                object,
                room: 0.0,
                zooms: 0,
                shape: None,
            }
        })
    }

    /// A place in the blocks of `thing` on an object that is a point, or an area too small or narrow for a square.
    fn point(&self, index: usize, thing: &Blocks) -> Option<Coord> {
        self.free_point(index, |at| {
            let block = |v: f64, first: i64| usize::try_from((v / BLOCK).floor() as i64 - first);
            let column = block(at.x, self.around.column);
            let row = block(at.y, self.around.row);
            matches!((column, row), (Ok(c), Ok(r)) if c < thing.0.len() && r < thing.0.len()
                && thing.has(c, r))
        })
    }

    /// A place on an object that no chart over it hides and `is_good`: inside of an area, else one of its corners.
    fn free_point(&self, index: usize, is_good: impl Fn(Coord) -> bool) -> Option<Coord> {
        let object = &self.objects[index];
        let is_free = |at: &Point| {
            let over = &self.covers[..object.chart];
            !over.iter().any(|c| c.geometry.intersects(at))
        };
        let inside = match object.geometry {
            Geometry::Point(at) => Some(*at),
            Geometry::Polygon(p) => p.interior_point(),
            Geometry::MultiPolygon(mp) => mp.interior_point(),
            _ => None,
        };
        let corners = rings(object.geometry).flat_map(|r| r.0.iter().map(|c| Point(*c)));
        inside
            .into_iter()
            .chain(corners)
            .find(|at| is_good(self.map.at(at.0)) && is_free(at))
            .map(|at| self.map.at(at.0))
    }
}

/// A square of the map that has one candidate: of [`SIDE`] at level 1, a quarter of that at level 2 and so on, which
/// is as large on a map that is stretched by one zoom less than the level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Square {
    level: u32,
    x: i64,
    y: i64,
}

impl Square {
    /// Those of a level that are in a tile, wholly or in part.
    fn all_in((x, y): (i64, i64), level: u32) -> impl Iterator<Item = Square> {
        let per_tile = TILE / Square { level, x, y }.side();
        let along = move |tile: i64| {
            let from = (tile as f64 * per_tile).floor() as i64;
            from..((tile + 1) as f64 * per_tile).ceil() as i64
        };
        along(y).flat_map(move |y| along(x).map(move |x| Square { level, x, y }))
    }

    /// How many times it fits along one of level 1.
    fn across(&self) -> f64 {
        f64::from(1_u32 << (self.level - 1))
    }

    fn side(&self) -> f64 {
        SIDE / self.across()
    }

    /// The squares up to `far` from this one, without it.
    fn around(self, far: i64) -> impl Iterator<Item = Square> {
        around((self.x, self.y), far).map(move |(x, y)| Square { x, y, ..self })
    }

    /// The square of `level` that holds this one's middle.
    fn at_level(&self, level: u32) -> Square {
        let by = self.level - level;
        Square {
            level,
            x: self.x >> by,
            y: self.y >> by,
        }
    }
}

/// The best place in a square.
#[derive(Clone, Copy)]
struct Candidate {
    /// The index in the shape's grid.
    cell: usize,
    at: Coord,
    room: f64,
    square: Square,
}

impl Candidate {
    /// What decides between two: the room, then the position of the square, so that where all have room every
    /// other one wins.
    fn rank(&self) -> (i64, u8, i64, i64) {
        let Square { x, y, .. } = self.square;
        let position = match (x.rem_euclid(2), y.rem_euclid(2)) {
            (0, 0) => 2,
            (1, 1) => 1,
            _ => 0,
        };
        let room = self.room.min(MOST_ROOM / self.square.across());
        ((room / CELL) as i64, position, x, y)
    }

    fn is_near(&self, at: Coord, distance: f64) -> bool {
        (self.at.x - at.x).hypot(self.at.y - at.y) < distance
    }
}

/// Decides which squares show the name of one or more things.
struct Contest<'a> {
    shape: &'a Shape,
    /// Places that are decided already.
    shown: Vec<Coord>,
    candidates: HashMap<Square, Option<Candidate>>,
}

impl Contest<'_> {
    fn candidate(&mut self, square: Square) -> Option<Candidate> {
        let shape = self.shape;
        *self.candidates.entry(square).or_insert_with(|| {
            let side = (square.side() / CELL) as i64;
            let held = (0..side * side).filter_map(|i| {
                let (column, row) = (i % side, i / side);
                let squares = &shape.grid.squares;
                squares.index(square.x * side + column, square.y * side + row)
            });
            let middle = coord! { x: square.x as f64 + 0.5, y: square.y as f64 + 0.5 };
            let most = MOST_ROOM / square.across();
            let cell = shape.best(held, middle * square.side(), CELL, most)?;
            Some(Candidate {
                cell,
                at: shape.grid.middle(cell),
                room: f64::from(shape.room[cell]),
                square,
            })
        })
    }

    fn wins_first(&mut self, square: Square) -> bool {
        let Some(own) = self.candidate(square) else {
            return false;
        };
        !square
            .around(1)
            .any(|s| self.candidate(s).is_some_and(|c| c.rank() > own.rank()))
    }

    /// Whether a square is still in the contest after the first winners.
    fn is_left(&mut self, square: Square) -> bool {
        let has_room = self.candidate(square).is_some_and(|c| c.room >= GAP_ROOM);
        has_room && !self.wins_first(square) && !square.around(1).any(|s| self.wins_first(s))
    }

    /// Whether a square of level 1 shows the name of a large thing at the tile's own zoom.
    ///
    /// First those do whose place beats the places of the eight tiles around them. Then, of the squares that have no
    /// such winner in them or next to them, those that beat what is left around them. So whether a square wins
    /// depends on the squares up to three away: on its neighbors, on the winners next to those, and on what these
    /// beat.
    fn is_shown(&mut self, square: Square) -> bool {
        let Some(own) = self.candidate(square) else {
            return false;
        };
        let is_first = self.wins_first(square);
        let wins = is_first
            || (self.is_left(square)
                && !square.around(1).any(|s| {
                    let is_better = self.candidate(s).is_some_and(|c| c.rank() > own.rank());
                    is_better && self.is_left(s)
                }));
        // Two winners can have a square between them and still be close, on either side of it.
        wins && !square.around(2).any(|s| {
            self.candidate(s).is_some_and(|c| {
                let is_over = !is_first || c.rank() > own.rank();
                is_over && c.is_near(own.at, SPACING)
            }) && self.wins_first(s)
        })
    }

    /// Whether the place of a square is kept for a map that is stretched by as many zooms as its level: when it is
    /// then far enough from every place of the levels before, and from the better ones of its own.
    fn is_kept(&mut self, square: Square) -> bool {
        let stretched = f64::from(1_u32 << square.level);
        let near = SPACING / stretched;
        let Some(own) = self.candidate(square) else {
            return false;
        };
        if own.room < GAP_ROOM / stretched || self.shown.iter().any(|at| own.is_near(*at, near)) {
            return false;
        }
        let is_beaten = square.around(1).any(|s| {
            self.candidate(s)
                .is_some_and(|c| c.rank() > own.rank() && c.is_near(own.at, near))
        });
        !is_beaten
            && !(1..square.level).any(|level| {
                let before = square.at_level(level);
                std::iter::once(before).chain(before.around(1)).any(|s| {
                    self.candidate(s).is_some_and(|c| c.is_near(own.at, near)) && self.is_kept(s)
                })
            })
    }
}

/// The squares up to `far` from one, without it.
fn around((x, y): (i64, i64), far: i64) -> impl Iterator<Item = (i64, i64)> {
    (-far..=far)
        .flat_map(move |dy| (-far..=far).map(move |dx| (dx, dy)))
        .filter(|by| *by != (0, 0))
        .map(move |(dx, dy)| (x + dx, y + dy))
}

/// Moves the names of one tile apart, and off the boxes that are `taken`.
///
/// The names with the least room choose first. One that has no free place with at least half of its room stays
/// where it is. Which tile has the name has been decided before, so the neighbors need not know.
///
/// A name for a later zoom is left out when a move has brought it close to an earlier one: closer than three quarters
/// of [`SPACING`], as each step a name moves is long on a stretched tile.
fn go_around(
    mut found: Vec<(usize, Found)>,
    sizes: &[[f64; 2]],
    taken: &[Rect],
    world: &World,
) -> Vec<NamePlace> {
    let per_pixel = f64::from(TILE_SYSTEM.tile_size() as u32) / TILE;
    let corner = coord! { x: world.tile.0 as f64, y: world.tile.1 as f64 } * TILE;
    let mut boxes: Vec<Rect> = taken
        .iter()
        .map(|r| Rect::new(corner + r.min() / per_pixel, corner + r.max() / per_pixel))
        .collect();
    let around = |at: Coord, name: usize, zooms: u32| {
        // A place that is shown later has more room there.
        let half = coord! { x: sizes[name][0], y: sizes[name][1] } / 2.0_f64.powi(1 + zooms as i32);
        Rect::new(at - half, at + half)
    };
    let is_free = |boxes: &[Rect], own: Rect| {
        !boxes.iter().any(|b| {
            own.min().x < b.max().x
                && b.min().x < own.max().x
                && own.min().y < b.max().y
                && b.min().y < own.max().y
        })
    };
    found.sort_by(|(_, a), (_, b)| {
        (a.zooms, a.room)
            .partial_cmp(&(b.zooms, b.room))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut places = Vec::new();
    let mut before: Vec<(usize, Coord)> = Vec::new();
    for (name, mut f) in found {
        let own = around(f.at, name, f.zooms);
        if let Some(shape) = f.shape.as_ref().filter(|_| !is_free(&boxes, own)) {
            let reach = |i: usize| {
                let at = shape.grid.middle(i) - f.at;
                at.x.hypot(at.y)
            };
            let value = |i: usize| f64::from(shape.room[i]) - reach(i) / 2.0;
            let better = (0..shape.objects.len())
                .filter(|i| shape.objects[*i] > 0 && f64::from(shape.room[*i]) >= f.room / 2.0)
                .filter(|i| world.holds(world.rounded(shape.grid.middle(*i))))
                .filter(|i| is_free(&boxes, around(shape.grid.middle(*i), name, f.zooms)))
                .reduce(|a, b| if value(b) > value(a) { b } else { a });
            if let Some(i) = better {
                f.at = world.rounded(shape.grid.middle(i));
                f.object = shape.objects[i] as usize - 1;
                f.room = f64::from(shape.room[i]);
            }
        }
        let near = 0.75 * SPACING / f64::from(1_u32 << f.zooms);
        let is_near =
            |(of, at): &(usize, Coord)| *of == name && (at.x - f.at.x).hypot(at.y - f.at.y) < near;
        if f.zooms > 0 && before.iter().any(is_near) {
            continue;
        }
        before.push((name, f.at));
        boxes.push(around(f.at, name, f.zooms));
        places.push(NamePlace {
            at: ((f.at - corner) * per_pixel),
            object: f.object,
            room: f.room,
            zooms: f.zooms,
        });
    }
    places
}

#[cfg(test)]
mod tests {
    use super::*;
    use geo_types::{Line, polygon};

    const Z: u32 = 10;
    /// The tile whose corner is the origin of the places in these tests.
    const ORIGIN: (i64, i64) = (500, 400);
    const TEXT: [f64; 2] = [100.0, 17.0];

    /// WGS-84 of a place in screen pixels from the origin.
    fn wgs84(x: f64, y: f64) -> Coord {
        let map = Map::new(Z);
        let x = ORIGIN.0 as f64 * TILE + x;
        coord! { x: x / map.size * 360.0 - 180.0, y: map.latitude(ORIGIN.1 as f64 * TILE + y) }
    }

    fn area(x0: f64, y0: f64, x1: f64, y1: f64) -> Geometry {
        Rect::new(wgs84(x0, y0), wgs84(x1, y1)).to_polygon().into()
    }

    fn point(x: f64, y: f64) -> Geometry {
        Geometry::Point(wgs84(x, y).into())
    }

    /// The places of one name in the tiles from `from` to `to` each way, in screen pixels from the origin. Each
    /// object is with the index of its chart.
    fn places(
        objects: &[(usize, Geometry)],
        charts: &[Geometry],
        (from, to): (i64, i64),
        later: u32,
    ) -> Vec<NamePlace> {
        let objects: Vec<NamedObject> = objects
            .iter()
            .map(|(chart, geometry)| NamedObject {
                name: 0,
                chart: *chart,
                geometry,
            })
            .collect();
        let charts: Vec<&Geometry> = charts.iter().collect();
        let mut found = Vec::new();
        for (x, y) in (from..=to).flat_map(|y| (from..=to).map(move |x| (x, y))) {
            let tile = (ORIGIN.0 + x, ORIGIN.1 + y, Z);
            for place in place_names(&objects, &charts, &[TEXT], &[], later, tile) {
                let on_tile = 0.0..4096.0;
                assert!(on_tile.contains(&place.at.x) && on_tile.contains(&place.at.y));
                let corner = coord! { x: x as f64, y: y as f64 } * TILE;
                found.push(NamePlace {
                    at: corner + place.at / 8.0,
                    ..place
                });
            }
        }
        found
    }

    fn at(places: &[NamePlace]) -> Vec<(f64, f64)> {
        places.iter().map(|p| (p.at.x, p.at.y)).collect()
    }

    fn apart(a: &NamePlace, b: &NamePlace) -> f64 {
        (a.at.x - b.at.x).hypot(a.at.y - b.at.y)
    }

    /// The least distance between two of `places`.
    fn closest(places: &[NamePlace]) -> f64 {
        let others = |i: usize| places[i + 1..].iter();
        let distances = places
            .iter()
            .enumerate()
            .flat_map(|(i, a)| others(i).map(move |b| apart(a, b)));
        distances.fold(f64::INFINITY, f64::min)
    }

    /// The tile it is cut by, or how many it reaches, does not matter.
    #[test]
    fn a_small_thing_has_one_place_in_its_middle() {
        for (x, y) in [(100.0, 200.0), (430.0, 450.0), (-90.0, 500.0), (511.0, 3.0)] {
            for size in [20.0, 150.0, 700.0] {
                let island = [(0, area(x, y, x + size, y + size))];
                let found = places(&island, &[], (-2, 3), 0);
                assert_eq!(found.len(), 1, "{x} {y} {size}");
                let off = apart(
                    &found[0],
                    &NamePlace {
                        at: coord! { x: x + size / 2.0, y: y + size / 2.0 },
                        ..found[0]
                    },
                );
                assert!(off <= 8.0, "{x} {y} {size}: {off}");
            }
        }
    }

    #[test]
    fn a_name_goes_to_the_roomiest_part() {
        // A lake on a long narrow river.
        let river = [
            (0, area(0.0, 100.0, 600.0, 110.0)),
            (0, area(480.0, 60.0, 580.0, 160.0)),
        ];
        let found = places(&river, &[], (-1, 2), 0);
        assert_eq!(found.len(), 1);
        assert!(
            apart(
                &found[0],
                &NamePlace {
                    at: coord! { x: 530.0, y: 110.0 },
                    ..found[0]
                }
            ) < 20.0
        );
        assert!((32.0..=56.0).contains(&found[0].room), "{}", found[0].room);
    }

    #[test]
    fn pieces_that_are_close_are_one_thing() {
        let two = |gap: f64| {
            [
                (0, area(100.0, 100.0, 200.0, 200.0)),
                (0, area(200.0 + gap, 100.0, 260.0 + gap, 160.0)),
            ]
        };
        for gap in [0.0, 100.0, 255.0] {
            let found = places(&two(gap), &[], (-1, 2), 0);
            assert_eq!(found.len(), 1, "{gap}");
            assert_eq!(found[0].object, 0, "{gap}");
        }
        assert_eq!(places(&two(400.0), &[], (-1, 2), 0).len(), 2);
    }

    #[test]
    fn a_point_has_the_name_only_without_an_area() {
        let islet = (0, point(300.0, 40.0));
        let found = places(std::slice::from_ref(&islet), &[], (-1, 1), 0);
        assert_eq!((at(&found), found[0].room), (vec![(300.0, 40.0)], 0.0));
        let both = [islet, (0, area(400.0, 20.0, 480.0, 100.0))];
        let found = places(&both, &[], (-1, 1), 0);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].object, 1);
        // An islet at the lower edge of the squares it is in.
        for y in [58.0, 122.0, 250.0, 509.0] {
            let islet = [(0, area(300.0, y, 304.0, y + 2.0))];
            assert_eq!(places(&islet, &[], (-1, 1), 0).len(), 1, "{y}");
        }
        // An area too narrow for any square, across the edge of two tiles.
        let narrow = [(0, area(490.2, 40.0, 530.4, 40.3))];
        assert_eq!(places(&narrow, &[], (-1, 1), 0).len(), 1);
    }

    /// What a larger-scale chart hides has no name, and what is left beside that chart has, however little it is.
    #[test]
    fn hidden_parts_have_no_place() {
        let charts = [
            area(0.0, 0.0, 300.0, 512.0),
            area(-900.0, -900.0, 900.0, 900.0),
        ];
        let bay = [(1, area(200.0, 100.0, 400.0, 200.0))];
        let found = places(&bay, &charts, (-1, 1), 3);
        assert!(found.iter().all(|p| p.at.x > 300.0), "{found:?}");
        assert_eq!(found.iter().filter(|p| p.zooms == 0).count(), 1);
        assert_eq!(
            places(
                &[(1, area(100.0, 100.0, 200.0, 200.0))],
                &charts,
                (-1, 1),
                3
            ),
            []
        );
        assert_eq!(places(&[(1, point(299.0, 90.0))], &charts, (0, 0), 0), []);
        // The middle of the square around it is on the other chart.
        assert_eq!(
            at(&places(&[(1, point(301.0, 90.0))], &charts, (0, 0), 0)),
            [(301.0, 90.0)]
        );
        // The same on the chart itself.
        assert_eq!(
            places(&[(0, point(299.0, 90.0))], &charts, (0, 0), 0).len(),
            1
        );
    }

    /// Of a large thing every tile decides for itself, and together they have a name at least every other tile, and
    /// none close to another.
    #[test]
    fn a_large_thing_has_places_far_apart() {
        let found = places(
            &[(0, area(-9000.0, -9000.0, 9000.0, 9000.0))],
            &[],
            (-6, 6),
            0,
        );
        assert!(closest(&found) >= 0.97 * REPEAT, "{}", closest(&found));
        for (x, y) in (-5..=5).flat_map(|y| (-5..=5).map(move |x| (x, y))) {
            let middle = coord! { x: f64::from(x) + 0.5, y: f64::from(y) + 0.5 } * TILE;
            let near = found
                .iter()
                .any(|p| (p.at.x - middle.x).hypot(p.at.y - middle.y) < 800.0);
            assert!(near, "{x} {y}");
        }
    }

    /// A river that winds through many tiles, in places too narrow for a name, made of pieces of two charts.
    #[test]
    fn the_places_of_a_winding_thing_agree() {
        let mut river = Vec::new();
        let mut from = coord! { x: -3000.0, y: -2000.0 };
        for i in 0..60 {
            let turn = f64::from(i) * 0.7;
            let to = from + coord! { x: 110.0 + 60.0 * turn.sin(), y: 75.0 + 160.0 * turn.cos() };
            let wide = 30.0 + 50.0 * (f64::from(i) * 1.3).sin().abs();
            let side = coord! { x: 0.0, y: wide };
            let corners = [from - side, to - side, to + side, from + side];
            let [a, b, c, d] = corners.map(|c| wgs84(c.x, c.y));
            river.push((i as usize % 2, polygon![a, b, c, d].into()));
            from = to;
        }
        let found = places(&river, &[], (-7, 8), 0);
        assert!(found.len() >= 6, "{found:?}");
        // Two that fill gaps may be closer than others.
        assert!(closest(&found) >= SIDE, "{}", closest(&found));
        let mut longest: f64 = 0.0;
        for (_, piece) in &river {
            let middle = piece.bounding_rect().unwrap().center();
            let away = |p: &NamePlace| {
                let at = wgs84(p.at.x, p.at.y);
                Map::new(Z).at(at) - Map::new(Z).at(middle)
            };
            let nearest = found.iter().map(|p| away(p).x.hypot(away(p).y));
            longest = longest.max(nearest.fold(f64::INFINITY, f64::min));
        }
        assert!(longest <= 1300.0, "{longest}");
    }

    /// At each zoom to which a tile is stretched, the places of that zoom and those before are as far apart as the
    /// first are now, and no part of a thing is much farther from one. A small thing has more than one when it is
    /// large on the screen.
    #[test]
    fn a_stretched_tile_has_more_places() {
        for (size, tiles) in [([9000.0, 9000.0], (-3, 3)), ([400.0, 350.0], (-1, 1))] {
            let [w, h] = size;
            let thing = [(0, area(100.0 - w, 250.0 - h, 100.0 + w, 250.0 + h))];
            let found = places(&thing, &[], tiles, 3);
            for zooms in 1..=3 {
                let shown: Vec<NamePlace> =
                    found.iter().filter(|p| p.zooms <= zooms).copied().collect();
                let stretched = f64::from(1 << zooms);
                assert!(closest(&shown) * stretched >= SPACING * 0.999, "{zooms}");
                let mut longest: f64 = 0.0;
                for (x, y) in (0..=20).flat_map(|y| (0..=20).map(move |x| (x, y))) {
                    let part =
                        |i: i32, half: f64| (f64::from(i) / 10.0 - 1.0) * half.min(900.0) * 0.9;
                    let at = coord! { x: 100.0 + part(x, w), y: 250.0 + part(y, h) };
                    let away = shown.iter().map(|p| (p.at.x - at.x).hypot(p.at.y - at.y));
                    longest = longest.max(away.fold(f64::INFINITY, f64::min) * stretched);
                }
                assert!(longest <= 1500.0, "{size:?} {zooms}: {longest}");
            }
        }
    }

    /// A name goes around what is there already and around one with less room, and stays where nothing is free.
    #[test]
    fn names_go_around_each_other() {
        let one = |name, geometry| NamedObject {
            name,
            chart: 0,
            geometry,
        };
        let sound = area(56.0, 56.0, 456.0, 456.0);
        let shoal = area(236.0, 236.0, 276.0, 276.0);
        let tile = (ORIGIN.0, ORIGIN.1, Z);
        let find = |objects: &[NamedObject], taken: &[Rect]| {
            let mut found = place_names(objects, &[], &[TEXT, TEXT], taken, 0, tile);
            found.sort_by_key(|p| p.object);
            found
        };
        let middle = coord! { x: 256.0, y: 256.0 } * 8.0;
        let is_free = |p: &NamePlace, of: Coord, size: [f64; 2]| {
            let away = (p.at - of) / 8.0;
            away.x.abs() >= (size[0] + TEXT[0]) / 2.0 || away.y.abs() >= (size[1] + TEXT[1]) / 2.0
        };
        let both = find(&[one(0, &sound), one(1, &shoal)], &[]);
        assert!((both[1].at - middle).x.hypot((both[1].at - middle).y) <= 64.0);
        assert!(is_free(&both[0], both[1].at, TEXT), "{both:?}");
        assert!(both[0].room >= 64.0);

        let half = coord! { x: 25.0, y: 25.0 } * 8.0;
        let sign = Rect::new(middle - half, middle + half);
        let moved = find(&[one(0, &sound)], &[sign])[0];
        assert!(is_free(&moved, middle, [50.0, 50.0]), "{moved:?}");
        let everywhere = Rect::new((0.0, 0.0), (4096.0, 4096.0));
        let stays = find(&[one(0, &sound)], &[everywhere])[0];
        assert_eq!(stays, find(&[one(0, &sound)], &[])[0]);
    }

    /// Three names of one water, on a stretched tile, are apart from each other and from themselves.
    #[test]
    fn names_of_one_place_stay_apart_when_stretched() {
        let sound = area(-2000.0, -2000.0, 2000.0, 2000.0);
        let objects = [0, 1, 2].map(|name| NamedObject {
            name,
            chart: 0,
            geometry: &sound,
        });
        let tile = (ORIGIN.0, ORIGIN.1, Z);
        let found = place_names(&objects, &[], &[TEXT; 3], &[], 3, tile);
        for zooms in 0..=3 {
            let shown = found.iter().filter(|p| p.zooms <= zooms);
            let shown: Vec<NamePlace> = shown
                .map(|p| NamePlace {
                    at: p.at / 8.0 * f64::from(1 << zooms),
                    ..*p
                })
                .collect();
            for (i, a) in shown.iter().enumerate() {
                for b in &shown[i + 1..] {
                    let away = a.at - b.at;
                    if a.object == b.object {
                        assert!(apart(a, b) >= 0.75 * SPACING, "{zooms}: {a:?} {b:?}");
                    } else {
                        let is_apart = away.x.abs() >= TEXT[0] || away.y.abs() >= TEXT[1];
                        assert!(is_apart, "{zooms}: {a:?} {b:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn charts_under_others_are_not_seen() {
        let charts = [
            area(-2000.0, -2000.0, 0.0, 3000.0),
            area(0.0, -2000.0, 3000.0, 3000.0),
            area(-500.0, 0.0, 900.0, 512.0),
            area(-9000.0, -9000.0, 9000.0, 9000.0),
        ];
        let charts: Vec<&Geometry> = charts.iter().collect();
        let tile = (ORIGIN.0, ORIGIN.1, Z);
        assert_eq!(seen_around(&charts, tile), [true, true, false, false]);
        let line = Geometry::Line(Line::new(wgs84(0.0, 0.0), wgs84(9.0, 9.0)));
        assert_eq!(seen_around(&[&line], tile), [false]);
    }
}
