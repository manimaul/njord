//! Draws chart objects into tiles of the routing grid.
//!
//! The input is every object of the [`LAYERS`] in an area, from every unrestricted chart there. In
//! each cell the most detailed chart that covers it wins, as in Njord's tiles, and every rule that
//! rounds does so to the unsafe side: a cell on the border of two depth areas has the shallower
//! depth, and land that touches a cell fills it.
//!
//! The grid holds what is charted. What a vessel makes of it is [`crate::cost`]'s.

use std::collections::HashMap;

use geo::{BoundingRect, Intersects};
use geo_types::{Coord, Geometry, LineString, Polygon, Rect};
use njord_model::JsonObject;
use serde_json::Value;

use crate::cell::{
    LAND, MAX_LEVEL, NO_HAZARD, NO_LIMIT, NO_OVERHEAD, SOLID_HAZARD, TILE_AREA, TILE_CELLS, TileId,
    UNKNOWN, UNKNOWN_OVERHEAD, cell_meters, depth_code, flag, native_level, overhead_code,
    to_cells, to_degrees,
};
use crate::pack::{Plane, Tile};

/// How many cells around a tile are drawn with it, and so the farthest distance a cell knows.
pub const PAD: i32 = 40;

/// How far outside a traffic lane its edge reaches ([`flag::LANE_EDGE`]), in meters (judgment).
const LANE_EDGE_METERS: f64 = 200.0;

/// A chart of this compilation scale (as its denominator) or a larger one is trusted when it says
/// that water is too shallow (judgment). On a smaller scale a depth area takes in the deeper water
/// inside it.
pub const LARGE_SCALE: i32 = 50_000;

/// The object classes the grid is drawn from.
pub const LAYERS: &[&str] = &[
    "DEPARE", "DRGARE", "SWPARE", "LNDARE", "UNSARE", "SLCONS", "PONTON", "HULKES", "FLODOC",
    "DAMCON", "CAUSWY", "DYKCON", "OBSTRN", "WRECKS", "UWTROC", "MARCUL", "FSHFAC", "LOGPON",
    "OILBAR", "OFSPLF", "PILPNT", "PYLONS", "MORFAC", "LIGHTS", "LITFLT", "LITVES", "BOYCAR",
    "BOYINB", "BOYISD", "BOYLAT", "BOYSAW", "BOYSPP", "BCNCAR", "BCNISD", "BCNLAT", "BCNSAW",
    "BCNSPP", "BRIDGE", "CBLOHD", "PIPOHD", "CONVYR", "TSSLPT", "TSSRON", "DWRTPT", "TSEZNE",
    "FAIRWY", "RESARE", "MIPARE", "DMPGRD", "PRCARE", "OSPARE", "SPLARE", "ICNARE",
];

/// The attributes [`ChartObject::props`] needs of an object. Others are ignored.
pub const ATTRIBUTES: &[&str] = &[
    "DRVAL1", "DRVAL2", "VALSOU", "WATLEV", "CATOBS", "CATWRK", "CATBRG", "VERCLR", "VERCCL",
    "VERCOP", "RESTRN", "CATOFP",
];

/// A chart, as far as it decides which objects count where.
#[derive(Clone, Debug)]
pub struct ChartOutline {
    pub name: String,
    /// The compilation scale denominator: the smaller, the more detailed.
    pub scale: i32,
    /// The area the chart covers, in degrees.
    pub coverage: Geometry,
}

/// An object of one of the [`LAYERS`].
#[derive(Clone, Debug)]
pub struct ChartObject {
    /// The [`ChartOutline::name`] of its chart.
    pub chart: String,
    /// The S-57 object class.
    pub layer: String,
    /// In degrees. May be cut off outside the area being drawn.
    pub geometry: Geometry,
    /// At least the [`ATTRIBUTES`] it has.
    pub props: JsonObject,
}

/// What an object does to the cells it touches.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Effect {
    /// Water at least this deep, in a depth or dredged area, and the most it may be.
    Depth {
        code: u8,
        deepest: u8,
        dredged: bool,
    },
    /// Water swept clear to this depth, whatever the depth area under it says.
    Swept(u8),
    /// Water of unknown depth.
    Unsurveyed,
    /// Land, or a structure as solid.
    Solid,
    /// A hazard at this depth, which reaches this many meters around itself.
    Hazard { code: u8, standoff: f64 },
    /// Something over the water with this clearance under it.
    Overhead(u8),
    /// The area's flags.
    Flags(u8),
}

fn number(props: &JsonObject, key: &str) -> Option<f64> {
    match props.get(key)? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
    .filter(|n: &f64| n.is_finite())
}

fn integer(props: &JsonObject, key: &str) -> Option<i64> {
    number(props, key).map(|n| n as i64)
}

/// The integers of a list attribute, whether it is stored as a list or as one value.
fn integers(props: &JsonObject, key: &str) -> Vec<i64> {
    let one = |v: &Value| match v {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    };
    match props.get(key) {
        Some(Value::Array(items)) => items.iter().filter_map(one).collect(),
        Some(value) => one(value).into_iter().collect(),
        None => Vec::new(),
    }
}

/// How far a vessel keeps from a danger under the water, in meters (judgment).
const DANGER_STANDOFF: f64 = 40.0;
/// How far a vessel keeps from a mark, a pile or a light, in meters (judgment). Marks stand at the
/// edges of narrow channels, which a wider standoff would close.
const MARK_STANDOFF: f64 = 15.0;
/// How far a vessel keeps from an oil or gas platform, in meters (judgment).
const PLATFORM_STANDOFF: f64 = 200.0;

/// What `object`, of a chart of compilation scale 1:`scale`, does to the grid; `None` when it does
/// not matter to a route.
fn effect(object: &ChartObject, scale: i32) -> Option<Effect> {
    let props = &object.props;
    let hazard = |standoff| {
        Some(Effect::Hazard {
            code: SOLID_HAZARD,
            standoff,
        })
    };
    match object.layer.as_str() {
        "DEPARE" | "DRGARE" => {
            let code = number(props, "DRVAL1").map_or(UNKNOWN, depth_code);
            let deepest = number(props, "DRVAL2")
                .filter(|_| scale <= LARGE_SCALE)
                .map_or(NO_LIMIT, |d| depth_code(d).max(code));
            Some(Effect::Depth {
                code,
                deepest,
                dredged: object.layer == "DRGARE",
            })
        }
        "SWPARE" => number(props, "DRVAL1").map(|d| Effect::Swept(depth_code(d))),
        "UNSARE" => Some(Effect::Unsurveyed),
        "LNDARE" | "SLCONS" | "PONTON" | "HULKES" | "FLODOC" | "DAMCON" | "CAUSWY" | "DYKCON" => {
            Some(Effect::Solid)
        }
        "OBSTRN" | "WRECKS" | "UWTROC" => danger(object),
        "MARCUL" | "FSHFAC" | "OILBAR" => hazard(DANGER_STANDOFF),
        // Charts have floats, swimming platforms and the like in this class too.
        "OFSPLF" => {
            const OIL_OR_GAS: [i64; 2] = [1, 2];
            let kinds = integers(props, "CATOFP");
            hazard(if kinds.iter().any(|kind| OIL_OR_GAS.contains(kind)) {
                PLATFORM_STANDOFF
            } else {
                DANGER_STANDOFF
            })
        }
        "BRIDGE" | "CBLOHD" | "PIPOHD" | "CONVYR" => overhead(object).map(Effect::Overhead),
        "TSSLPT" | "TSSRON" | "DWRTPT" => Some(Effect::Flags(flag::LANE | restriction(props))),
        "TSEZNE" => Some(Effect::Flags(flag::SEPARATION)),
        "FAIRWY" => Some(Effect::Flags(flag::CHANNEL | restriction(props))),
        "RESARE" | "MIPARE" | "DMPGRD" | "PRCARE" | "OSPARE" | "SPLARE" | "ICNARE" => {
            Some(restriction(props))
                .filter(|&flags| flags != 0)
                .map(Effect::Flags)
        }
        // What is left of the layers are marks, piles and lights, and the log storage areas that
        // boats are kept beside.
        layer if LAYERS.contains(&layer) => hazard(MARK_STANDOFF),
        _ => None,
    }
}

/// The hazard an obstruction, a wreck or a rock is: at its charted depth where it has one.
fn danger(object: &ChartObject) -> Option<Effect> {
    const FOUL_GROUND: i64 = 7;
    const NOT_DANGEROUS: i64 = 1;
    /// The depth of a wreck charted as not dangerous to surface navigation, in meters.
    const NOT_DANGEROUS_DEPTH: f64 = 20.0;
    let props = &object.props;
    let depth = number(props, "VALSOU");
    // Foul ground is only a danger to anchors and nets.
    if object.layer == "OBSTRN" && depth.is_none() && integer(props, "CATOBS") == Some(FOUL_GROUND)
    {
        return None;
    }
    let depth = depth.or_else(|| {
        (object.layer == "WRECKS" && integer(props, "CATWRK") == Some(NOT_DANGEROUS))
            .then_some(NOT_DANGEROUS_DEPTH)
    });
    Some(Effect::Hazard {
        code: depth.map_or(SOLID_HAZARD, depth_code),
        standoff: DANGER_STANDOFF,
    })
}

/// The clearance code under a bridge, cable, pipe or conveyor. `None` for one that opens and has no
/// limit when open. One charted without a clearance has [`UNKNOWN_OVERHEAD`].
fn overhead(object: &ChartObject) -> Option<u8> {
    /// `CATBRG`: opening, swing, lifting, bascule and draw bridges.
    const OPENING: [i64; 5] = [2, 3, 4, 5, 7];
    let props = &object.props;
    let opens = object.layer == "BRIDGE"
        && integers(props, "CATBRG")
            .iter()
            .any(|c| OPENING.contains(c));
    if opens {
        return number(props, "VERCOP").map(overhead_code);
    }
    let clearance = number(props, "VERCLR").or_else(|| number(props, "VERCCL"));
    Some(clearance.map_or(UNKNOWN_OVERHEAD, overhead_code))
}

/// The flags of an area's restrictions (`RESTRN`).
fn restriction(props: &JsonObject) -> u8 {
    const ENTRY_PROHIBITED: i64 = 7;
    const ENTRY_RESTRICTED: i64 = 8;
    const TO_BE_AVOIDED: i64 = 14;
    integers(props, "RESTRN")
        .into_iter()
        .fold(0, |flags, value| match value {
            ENTRY_PROHIBITED => flags | flag::NO_ENTRY,
            ENTRY_RESTRICTED => flags | flag::RESTRICTED,
            TO_BE_AVOIDED => flags | flag::AVOID,
            _ => flags,
        })
}

/// A chart object with its geometry in cells of [`MAX_LEVEL`], and the box it reaches.
struct Shape<'a> {
    chart: usize,
    effect: Effect,
    geometry: &'a Geometry,
    bounds: Rect,
}

/// What a tile is drawn from: the charts of an area, the least detailed first, and their objects.
pub struct Source<'a> {
    charts: Vec<&'a ChartOutline>,
    chart_bounds: Vec<Option<Rect>>,
    shapes: Vec<Shape<'a>>,
}

impl<'a> Source<'a> {
    /// The source of `objects`. An object whose chart is not among `charts` is left out.
    pub fn new(charts: &'a [ChartOutline], objects: &'a [ChartObject]) -> Source<'a> {
        let mut sorted: Vec<&ChartOutline> = charts.iter().collect();
        sorted.sort_by(|a, b| b.scale.cmp(&a.scale).then_with(|| a.name.cmp(&b.name)));
        let index: HashMap<&str, usize> = sorted
            .iter()
            .enumerate()
            .map(|(i, c)| (c.name.as_str(), i))
            .collect();
        let mut shapes: Vec<Shape> = objects
            .iter()
            .filter_map(|object| {
                let chart = *index.get(object.chart.as_str())?;
                Some(Shape {
                    chart,
                    effect: effect(object, sorted[chart].scale)?,
                    geometry: &object.geometry,
                    bounds: object.geometry.bounding_rect()?,
                })
            })
            .collect();
        shapes.sort_by_key(|s| s.chart);
        Source {
            chart_bounds: sorted.iter().map(|c| c.coverage.bounding_rect()).collect(),
            charts: sorted,
            shapes,
        }
    }

    /// Whether a chart detailed enough for its level covers part of `tile`, which is whether the
    /// grid has the tile.
    pub fn has_tile(&self, tile: TileId) -> bool {
        has_tile(self.charts.iter().copied(), tile)
    }

    /// Draws `tile` and every tile below it, and returns them encoded, with `tile` itself also as
    /// drawn. Empty and `None` when the grid does not have the tile.
    ///
    /// The source must hold the objects of the tile's [`padded_bounds`].
    pub fn subtree(&self, tile: TileId) -> (Vec<(TileId, Vec<u8>)>, Option<Tile>) {
        let mut encoded = Vec::new();
        let drawn = self.draw_below(tile, &mut encoded);
        (encoded, drawn)
    }

    fn draw_below(&self, id: TileId, encoded: &mut Vec<(TileId, Vec<u8>)>) -> Option<Tile> {
        if !self.has_tile(id) {
            return None;
        }
        let children = if id.level < MAX_LEVEL {
            id.children().map(|child| self.draw_below(child, encoded))
        } else {
            [const { None }; 4]
        };
        let tile = self.tile(id, &children.each_ref().map(Option::as_ref));
        encoded.push((id, tile.encode()));
        Some(tile)
    }

    /// The tile `id`, whose quarters are summarized from the `children` there are
    /// ([`TileId::children`]'s order) and drawn from the charts where there is none.
    ///
    /// The source must hold the objects of the [`padded_bounds`] of the tile when it has a quarter
    /// to draw.
    pub fn tile(&self, id: TileId, children: &[Option<&Tile>; 4]) -> Tile {
        let mut planes: [Vec<u8>; 9] = std::array::from_fn(|_| vec![0; TILE_AREA]);
        let (x0, y0) = id.origin();
        let half = TILE_CELLS / 2;
        if children.iter().all(Option::is_none) {
            self.draw(id.level, (x0, y0), TILE_CELLS)
                .copy_into(&mut planes, 0, 0);
        } else {
            for (quarter, child) in children.iter().enumerate() {
                let (dx, dy) = ((quarter as i32 % 2) * half, (quarter as i32 / 2) * half);
                match child {
                    Some(child) => summarize(child, &mut planes, dx, dy),
                    None => {
                        self.draw(id.level, (x0 + dx, y0 + dy), half)
                            .copy_into(&mut planes, dx, dy)
                    }
                }
            }
        }
        let [
            depth,
            best,
            deepest,
            best_deepest,
            hazard,
            land,
            overhead,
            flags,
            edge,
        ] = planes.map(Plane::from_cells);
        Tile {
            depth,
            best,
            deepest,
            best_deepest,
            hazard,
            land,
            overhead,
            flags,
            edge,
        }
    }

    /// Draws the square of `side` cells of `level` whose first cell is `origin`.
    fn draw(&self, level: u8, origin: (i32, i32), side: i32) -> Drawing {
        let mut canvas = Canvas::new(level, (origin.0 - PAD, origin.1 - PAD), side + 2 * PAD);
        for (i, chart) in self.charts.iter().enumerate() {
            if self.chart_bounds[i].is_some_and(|b| canvas.touches(&b)) {
                canvas.cover(i as u16 + 1, &chart.coverage);
            }
        }
        let shapes: Vec<&Shape> = self
            .shapes
            .iter()
            .filter(|s| canvas.touches(&s.bounds))
            .collect();
        // Depths, then what overrides them. Within a pass the more detailed chart comes later,
        // which matters only for hazards reaching over the edge of their chart.
        for shape in &shapes {
            match shape.effect {
                Effect::Depth {
                    code,
                    deepest,
                    dredged,
                } => canvas.depth(shape, code, deepest, dredged),
                Effect::Unsurveyed => canvas.depth(shape, UNKNOWN, NO_LIMIT, false),
                _ => {}
            }
        }
        canvas.close_seams();
        for shape in &shapes {
            if let Effect::Depth { code, deepest, .. } = shape.effect {
                canvas.shallow_border(shape, code, deepest);
            }
        }
        for shape in &shapes {
            match shape.effect {
                Effect::Swept(code) => canvas.sweep(shape, code),
                Effect::Hazard { code, standoff } => canvas.hazard(shape, code, standoff),
                Effect::Overhead(code) => canvas.overhead(shape, code),
                Effect::Flags(flags) => canvas.flag(shape, flags),
                _ => {}
            }
        }
        for shape in &shapes {
            if shape.effect == Effect::Solid {
                canvas.solid(shape);
            }
        }
        canvas.finish(side)
    }
}

/// Whether one of `charts` is detailed enough for the level of `tile` and covers part of it. At the
/// coarsest level every chart is.
pub fn has_tile<'c>(charts: impl IntoIterator<Item = &'c ChartOutline>, tile: TileId) -> bool {
    let [west, south, east, north] = bounds(tile, 0);
    let square = Rect::new((west, south), (east, north));
    charts.into_iter().any(|c| {
        native_level(c.scale) >= tile.level
            && c.coverage
                .bounding_rect()
                .is_some_and(|b| b.intersects(&square))
            && c.coverage.intersects(&square)
    })
}

/// The box `[west, south, east, north]` in degrees of `tile` with everything around it that its
/// drawing, and that of every tile below it, needs.
pub fn padded_bounds(tile: TileId) -> [f64; 4] {
    // Two cells more than the canvas: the database cuts geometries off at the box, and a cut must
    // not be drawn as a border.
    bounds(tile, PAD + 2)
}

fn bounds(tile: TileId, pad: i32) -> [f64; 4] {
    let (x, y) = tile.origin();
    let (west, north) = to_degrees(tile.level, f64::from(x - pad), f64::from(y - pad));
    let far = TILE_CELLS + pad;
    let (east, south) = to_degrees(tile.level, f64::from(x + far), f64::from(y + far));
    [west, south, east, north]
}

/// Writes the quarter of a tile at `(dx, dy)` that `child` covers: each cell from the four it
/// covers, as the planes of [`Tile`] say.
fn summarize(child: &Tile, planes: &mut [Vec<u8>; 9], dx: i32, dy: i32) {
    let half = TILE_CELLS / 2;
    for y in 0..half {
        for x in 0..half {
            let first = (2 * y * TILE_CELLS + 2 * x) as usize;
            let of = |plane: &Plane| {
                [0, 1, TILE_CELLS as usize, TILE_CELLS as usize + 1].map(|i| plane.get(first + i))
            };
            let least = |plane: &Plane| of(plane).into_iter().min().expect("four cells");
            let flags = of(&child.flags);
            let mut common = 0;
            for bit in 0..8 {
                let mask = 1u8 << bit;
                if flags.iter().filter(|&&f| f & mask != 0).count() >= 2 {
                    common |= mask;
                }
            }
            if flags.iter().any(|&f| f & flag::HAZARD != 0) {
                common |= flag::HAZARD;
            }
            let edge = of(&child.edge).into_iter().max().expect("four cells");
            let to = ((y + dy) * TILE_CELLS + x + dx) as usize;
            planes[0][to] = least(&child.depth);
            planes[1][to] = of(&child.best).into_iter().max().expect("four cells");
            planes[2][to] = least(&child.deepest);
            planes[3][to] = of(&child.best_deepest)
                .into_iter()
                .max()
                .expect("four cells");
            planes[4][to] = least(&child.hazard);
            planes[5][to] = least(&child.land) / 2;
            planes[6][to] = least(&child.overhead);
            planes[7][to] = common;
            planes[8][to] = if common & flag::CHANNEL != 0 {
                (edge / 2).max(1)
            } else {
                0
            };
        }
    }
}

/// The finished planes of a square of cells.
struct Drawing {
    side: i32,
    planes: [Vec<u8>; 9],
}

impl Drawing {
    fn copy_into(&self, planes: &mut [Vec<u8>; 9], dx: i32, dy: i32) {
        for (from, to) in self.planes.iter().zip(planes) {
            for y in 0..self.side {
                let source = (y * self.side) as usize;
                let target = ((y + dy) * TILE_CELLS + dx) as usize;
                let side = self.side as usize;
                to[target..target + side].copy_from_slice(&from[source..source + side]);
            }
        }
    }
}

/// The square being drawn, with its padding.
struct Canvas {
    level: u8,
    origin: (i32, i32),
    side: i32,
    /// The side of a cell in meters at the canvas's middle.
    meters: f64,
    /// The box of the canvas in degrees.
    square: Rect,
    /// The number of the chart that decides each cell, one more than its index; 0 without one.
    owner: Vec<u16>,
    depth: Vec<u8>,
    deepest: Vec<u8>,
    /// Cells some object gave a depth or declared unknown.
    drawn: Vec<bool>,
    hazard: Vec<u8>,
    overhead: Vec<u8>,
    flags: Vec<u8>,
}

impl Canvas {
    fn new(level: u8, origin: (i32, i32), side: i32) -> Canvas {
        let (west, north) = to_degrees(level, f64::from(origin.0), f64::from(origin.1));
        let (east, south) = to_degrees(
            level,
            f64::from(origin.0 + side),
            f64::from(origin.1 + side),
        );
        let area = (side * side) as usize;
        Canvas {
            level,
            origin,
            side,
            meters: cell_meters(level, (north + south) / 2.0),
            square: Rect::new((west, south), (east, north)),
            owner: vec![0; area],
            depth: vec![UNKNOWN; area],
            deepest: vec![NO_LIMIT; area],
            drawn: vec![false; area],
            hazard: vec![NO_HAZARD; area],
            overhead: vec![NO_OVERHEAD; area],
            flags: vec![0; area],
        }
    }

    /// Whether something in `bounds` can reach a cell, with the widest standoff around it.
    fn touches(&self, bounds: &Rect) -> bool {
        // A degree of latitude is at least 110 km; one of longitude is wider in degrees by the
        // cosine of the latitude, which the factor covers to 75°.
        let reach = (PLATFORM_STANDOFF + 2.0 * self.meters) / 110_000.0;
        let grown = Rect::new(
            (bounds.min().x - 4.0 * reach, bounds.min().y - reach),
            (bounds.max().x + 4.0 * reach, bounds.max().y + reach),
        );
        grown.intersects(&self.square)
    }

    /// `coord` in cells from the canvas's first.
    fn place(&self, coord: Coord) -> (f64, f64) {
        let (x, y) = to_cells(self.level, coord.x, coord.y);
        (x - f64::from(self.origin.0), y - f64::from(self.origin.1))
    }

    fn index(&self, x: i32, y: i32) -> Option<usize> {
        let inside = (0..self.side).contains(&x) && (0..self.side).contains(&y);
        inside.then(|| (y * self.side + x) as usize)
    }

    /// Calls `f` with every cell whose center `geometry`'s areas contain.
    fn fill(&self, geometry: &Geometry, f: &mut impl FnMut(usize)) {
        match geometry {
            Geometry::Polygon(p) => self.fill_polygon(p, f),
            Geometry::MultiPolygon(mp) => mp.iter().for_each(|p| self.fill_polygon(p, f)),
            Geometry::GeometryCollection(gc) => gc.iter().for_each(|g| self.fill(g, f)),
            _ => {}
        }
    }

    fn fill_polygon(&self, polygon: &Polygon, f: &mut impl FnMut(usize)) {
        let mut crossings: Vec<Vec<f64>> = vec![Vec::new(); self.side as usize];
        for ring in std::iter::once(polygon.exterior()).chain(polygon.interiors()) {
            for edge in ring.0.windows(2) {
                let (a, b) = (self.place(edge[0]), self.place(edge[1]));
                let (top, bottom) = if a.1 <= b.1 { (a, b) } else { (b, a) };
                // The rows whose center line the edge crosses, its lower end excluded.
                let first = (top.1 - 0.5).ceil().max(0.0) as i32;
                let last = ((bottom.1 - 0.5).ceil() - 1.0).min(f64::from(self.side - 1)) as i32;
                for row in first..=last {
                    let t = (f64::from(row) + 0.5 - top.1) / (bottom.1 - top.1);
                    crossings[row as usize].push(top.0 + t * (bottom.0 - top.0));
                }
            }
        }
        for (row, xs) in crossings.iter_mut().enumerate() {
            xs.sort_by(f64::total_cmp);
            for span in xs.as_chunks::<2>().0 {
                let first = (span[0] - 0.5).ceil().max(0.0) as i32;
                let last = ((span[1] - 0.5).ceil() - 1.0).min(f64::from(self.side - 1)) as i32;
                for x in first..=last {
                    f((row as i32 * self.side + x) as usize);
                }
            }
        }
    }

    /// Calls `f` with every cell `geometry`'s points, lines and borders touch, by its place on the
    /// canvas. The cells may lie up to `reach` cells outside of it.
    fn trace(&self, geometry: &Geometry, reach: f64, f: &mut impl FnMut(i32, i32)) {
        let mut line = |l: &LineString| {
            for edge in l.0.windows(2) {
                let (a, b) = (self.place(edge[0]), self.place(edge[1]));
                if let Some((a, b)) = clip(a, b, -reach, f64::from(self.side) + reach) {
                    walk(a, b, &mut |x, y, _| {
                        f(x, y);
                        true
                    });
                }
            }
        };
        match geometry {
            Geometry::Point(p) => {
                let (x, y) = self.place(p.0);
                f(x.floor() as i32, y.floor() as i32);
            }
            Geometry::MultiPoint(mp) => {
                for p in mp {
                    let (x, y) = self.place(p.0);
                    f(x.floor() as i32, y.floor() as i32);
                }
            }
            Geometry::LineString(l) => line(l),
            Geometry::MultiLineString(ml) => ml.iter().for_each(line),
            Geometry::Polygon(p) => {
                line(p.exterior());
                p.interiors().iter().for_each(line);
            }
            Geometry::MultiPolygon(mp) => {
                for p in mp {
                    line(p.exterior());
                    p.interiors().iter().for_each(&mut line);
                }
            }
            Geometry::GeometryCollection(gc) => gc.iter().for_each(|g| self.trace(g, reach, f)),
            _ => {}
        }
    }

    /// The cells `shape` fills or touches, where its own chart decides.
    fn touched(&self, shape: &Shape) -> Vec<usize> {
        let owner = shape.chart as u16 + 1;
        let mut cells = Vec::new();
        self.fill(shape.geometry, &mut |i| cells.push(i));
        self.trace(shape.geometry, 0.0, &mut |x, y| {
            cells.extend(self.index(x, y))
        });
        cells.retain(|&i| self.owner[i] == owner);
        cells
    }

    /// The cells whose center `shape` contains, where its own chart decides.
    fn filled(&self, shape: &Shape) -> Vec<usize> {
        let owner = shape.chart as u16 + 1;
        let mut cells = Vec::new();
        self.fill(shape.geometry, &mut |i| cells.push(i));
        cells.retain(|&i| self.owner[i] == owner);
        cells
    }

    fn cover(&mut self, owner: u16, coverage: &Geometry) {
        let mut cells = Vec::new();
        self.fill(coverage, &mut |i| cells.push(i));
        for i in cells {
            self.owner[i] = owner;
        }
    }

    fn depth(&mut self, shape: &Shape, code: u8, deepest: u8, dredged: bool) {
        for i in self.filled(shape) {
            // Depth areas of one chart do not overlap. If they do, the deeper claim wins, as in
            // the apps' own search.
            if self.drawn[i] {
                self.depth[i] = self.depth[i].max(code);
                self.deepest[i] = self.deepest[i].max(deepest);
            } else {
                self.depth[i] = code;
                self.deepest[i] = deepest;
            }
            self.drawn[i] = true;
            if dredged {
                self.flags[i] |= flag::CHANNEL;
            }
        }
    }

    /// Gives a cell that nothing was drawn in the shallower depth of its two neighbors across it.
    ///
    /// Two charts that meet do not always meet to the last digit, and a row of cells whose centers
    /// fall in the crack would be a wall in open water.
    fn close_seams(&mut self) {
        let side = self.side;
        let mut found = Vec::new();
        for y in 1..side - 1 {
            for x in 1..side - 1 {
                let i = (y * side + x) as usize;
                if self.drawn[i] {
                    continue;
                }
                for step in [1, side as usize] {
                    let (a, b) = (i - step, i + step);
                    if self.drawn[a] && self.drawn[b] {
                        let deepest = self.deepest[a].min(self.deepest[b]);
                        found.push((i, self.depth[a].min(self.depth[b]), deepest));
                        break;
                    }
                }
            }
        }
        for (i, code, deepest) in found {
            self.depth[i] = code;
            self.deepest[i] = deepest;
            self.drawn[i] = true;
        }
    }

    /// Gives the cells on the border of a depth area the shallower of the depths that meet there.
    fn shallow_border(&mut self, shape: &Shape, code: u8, deepest: u8) {
        let owner = shape.chart as u16 + 1;
        let mut cells = Vec::new();
        self.trace(shape.geometry, 0.0, &mut |x, y| {
            cells.extend(self.index(x, y))
        });
        for i in cells {
            if self.owner[i] == owner {
                self.depth[i] = self.depth[i].min(code);
                self.deepest[i] = self.deepest[i].min(deepest);
            }
        }
    }

    fn sweep(&mut self, shape: &Shape, code: u8) {
        for i in self.filled(shape) {
            self.depth[i] = self.depth[i].max(code);
            self.deepest[i] = self.deepest[i].max(code);
        }
    }

    fn overhead(&mut self, shape: &Shape, code: u8) {
        for i in self.touched(shape) {
            self.overhead[i] = self.overhead[i].min(code);
        }
    }

    fn flag(&mut self, shape: &Shape, flags: u8) {
        // An area that blocks also blocks the cells on its border.
        let cells = if flags & flag::NO_ENTRY != 0 {
            self.touched(shape)
        } else {
            self.filled(shape)
        };
        for i in cells {
            self.flags[i] |= flags;
        }
    }

    fn solid(&mut self, shape: &Shape) {
        for i in self.touched(shape) {
            self.depth[i] = LAND;
            self.deepest[i] = LAND;
        }
    }

    /// Draws a hazard and its standoff. The hazard counts where its chart decides, and its standoff
    /// then reaches into the charts around.
    fn hazard(&mut self, shape: &Shape, code: u8, standoff: f64) {
        let owner = shape.chart as u16 + 1;
        let radius = standoff / self.meters;
        let reach = radius.ceil() as i32;
        let mut centers = Vec::new();
        self.trace(shape.geometry, f64::from(reach), &mut |x, y| {
            // Outside the canvas the owner is not known, and the standoff is drawn to be safe.
            if self.index(x, y).is_none_or(|i| self.owner[i] == owner) {
                centers.push((x, y));
            }
        });
        centers.sort_unstable();
        centers.dedup();
        // The cells the standoff touches, not only those whose center it contains.
        let limit = (radius + 0.5).powi(2);
        let disc: Vec<(i32, i32)> = (-reach..=reach)
            .flat_map(|dy| (-reach..=reach).map(move |dx| (dx, dy)))
            .filter(|(dx, dy)| f64::from(dx * dx + dy * dy) <= limit)
            .collect();
        for (cx, cy) in centers {
            if let Some(i) = self.index(cx, cy) {
                self.flags[i] |= flag::HAZARD;
            }
            for (dx, dy) in &disc {
                if let Some(i) = self.index(cx + dx, cy + dy) {
                    self.hazard[i] = self.hazard[i].min(code);
                }
            }
        }
        for i in self.filled(shape) {
            self.hazard[i] = self.hazard[i].min(code);
            self.flags[i] |= flag::HAZARD;
        }
    }

    /// Measures the distances and takes the padding off.
    fn finish(mut self, side: i32) -> Drawing {
        let full = self.side;
        let land = distances(full, |i| self.depth[i] == LAND);
        let lane = distances(full, |i| self.flags[i] & flag::LANE != 0);
        let edge = distances(full, |i| self.flags[i] & flag::CHANNEL == 0);
        let lane_edge = (LANE_EDGE_METERS / self.meters).max(1.0) as f32;
        for (flags, distance) in self.flags.iter_mut().zip(&lane) {
            if *distance > 0.0 && *distance <= lane_edge {
                *flags |= flag::LANE_EDGE;
            }
        }
        let quarters = |cells: f32| (cells.min(PAD as f32) * 4.0) as u8;
        let mut planes: [Vec<u8>; 9] =
            std::array::from_fn(|_| Vec::with_capacity((side * side) as usize));
        for y in PAD..PAD + side {
            for x in PAD..PAD + side {
                let i = (y * full + x) as usize;
                planes[0].push(self.depth[i]);
                planes[1].push(self.depth[i].min(self.hazard[i]));
                planes[2].push(self.deepest[i]);
                planes[3].push(if self.flags[i] & flag::HAZARD != 0 {
                    self.deepest[i].min(self.hazard[i])
                } else {
                    self.deepest[i]
                });
                planes[4].push(self.hazard[i]);
                planes[5].push(quarters(land[i]));
                planes[6].push(self.overhead[i]);
                planes[7].push(self.flags[i]);
                planes[8].push(quarters(edge[i]));
            }
        }
        Drawing { side, planes }
    }
}

/// The distance in cells from every cell of a square to the nearest one `seed` picks, over steps to
/// the eight neighbors, at most 8% longer than the straight line. Infinite when there is none.
pub(crate) fn distances(side: i32, seed: impl Fn(usize) -> bool) -> Vec<f32> {
    const DIAGONAL: f32 = std::f32::consts::SQRT_2;
    let n = side as usize;
    let mut d: Vec<f32> = (0..n * n)
        .map(|i| if seed(i) { 0.0 } else { f32::INFINITY })
        .collect();
    for y in 0..n {
        for x in 0..n {
            let i = y * n + x;
            let mut least = d[i];
            if x > 0 {
                least = least.min(d[i - 1] + 1.0);
            }
            if y > 0 {
                least = least.min(d[i - n] + 1.0);
                if x > 0 {
                    least = least.min(d[i - n - 1] + DIAGONAL);
                }
                if x + 1 < n {
                    least = least.min(d[i - n + 1] + DIAGONAL);
                }
            }
            d[i] = least;
        }
    }
    for y in (0..n).rev() {
        for x in (0..n).rev() {
            let i = y * n + x;
            let mut least = d[i];
            if x + 1 < n {
                least = least.min(d[i + 1] + 1.0);
            }
            if y + 1 < n {
                least = least.min(d[i + n] + 1.0);
                if x > 0 {
                    least = least.min(d[i + n - 1] + DIAGONAL);
                }
                if x + 1 < n {
                    least = least.min(d[i + n + 1] + DIAGONAL);
                }
            }
            d[i] = least;
        }
    }
    d
}

/// The part of the segment `a`–`b` inside the square from `low` to `high` on both axes.
fn clip(a: (f64, f64), b: (f64, f64), low: f64, high: f64) -> Option<((f64, f64), (f64, f64))> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (p, q) in [
        (-dx, a.0 - low),
        (dx, high - a.0),
        (-dy, a.1 - low),
        (dy, high - a.1),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else if p < 0.0 {
            t0 = t0.max(q / p);
        } else {
            t1 = t1.min(q / p);
        }
    }
    (t0 <= t1).then_some((
        (a.0 + t0 * dx, a.1 + t0 * dy),
        (a.0 + t1 * dx, a.1 + t1 * dy),
    ))
}

/// Calls `visit` with every cell the segment `a`–`b` passes through, in order, with the length of
/// the segment inside it in cells, until `visit` answers `false`. Returns whether it reached `b`.
pub(crate) fn walk(
    a: (f64, f64),
    b: (f64, f64),
    visit: &mut impl FnMut(i32, i32, f64) -> bool,
) -> bool {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = dx.hypot(dy);
    let (mut x, mut y) = (a.0.floor() as i32, a.1.floor() as i32);
    let (last_x, last_y) = (b.0.floor() as i32, b.1.floor() as i32);
    // Along the segment, from 0 to 1: where it next crosses a column, and a row, and how far apart
    // two such crossings are.
    let axis = |from: f64, delta: f64| {
        if delta > 0.0 {
            ((from.floor() + 1.0 - from) / delta, 1.0 / delta, 1)
        } else if delta < 0.0 {
            ((from.floor() - from) / delta, -1.0 / delta, -1)
        } else {
            (f64::INFINITY, f64::INFINITY, 0)
        }
    };
    let (mut next_x, gap_x, step_x) = axis(a.0, dx);
    let (mut next_y, gap_y, step_y) = axis(a.1, dy);
    let mut at = 0.0;
    // Counted, so that rounding at the end cannot walk past it.
    let steps = (last_x - x).abs() + (last_y - y).abs();
    for _ in 0..steps {
        let to = next_x.min(next_y).min(1.0);
        if !visit(x, y, (to - at).max(0.0) * length) {
            return false;
        }
        at = at.max(to);
        if next_x <= next_y {
            x += step_x;
            next_x += gap_x;
        } else {
            y += step_y;
            next_y += gap_y;
        }
    }
    visit(x, y, (1.0 - at).max(0.0) * length)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn object(layer: &str, props: Value) -> ChartObject {
        ChartObject {
            chart: "A".to_owned(),
            layer: layer.to_owned(),
            geometry: Geometry::Point((0.0, 0.0).into()),
            props: serde_json::from_value(props).unwrap(),
        }
    }

    #[test]
    fn a_walk_visits_each_cell_once_and_measures_the_whole_segment() {
        for (a, b) in [
            ((0.5, 0.5), (7.2, 3.9)),
            ((7.2, 3.9), (0.5, 0.5)),
            ((2.5, 9.0), (2.5, 1.0)),
            ((3.0, 3.0), (6.0, 6.0)),
            ((1.2, 1.2), (1.4, 1.3)),
        ] {
            let mut cells = Vec::new();
            let mut length = 0.0;
            assert!(walk(a, b, &mut |x, y, l| {
                cells.push((x, y));
                length += l;
                true
            }));
            assert!((length - (b.0 - a.0).hypot(b.1 - a.1)).abs() < 1e-9);
            // Each step moves to a side neighbor, so nothing slips through a corner.
            for pair in cells.windows(2) {
                assert_eq!(
                    (pair[0].0 - pair[1].0).abs() + (pair[0].1 - pair[1].1).abs(),
                    1
                );
            }
            assert_eq!(cells[0], (a.0.floor() as i32, a.1.floor() as i32));
            assert_eq!(
                *cells.last().unwrap(),
                (b.0.floor() as i32, b.1.floor() as i32)
            );
        }
    }

    #[test]
    fn only_a_large_scale_chart_limits_the_depth() {
        let depths = |scale| {
            let area = object("DEPARE", json!({"DRVAL1": 0.0, "DRVAL2": 1.8}));
            match effect(&area, scale) {
                Some(Effect::Depth { code, deepest, .. }) => (code, deepest),
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(depths(12_000), (depth_code(0.0), depth_code(1.8)));
        assert_eq!(depths(180_000), (depth_code(0.0), NO_LIMIT));
    }

    #[test]
    fn dangers_have_the_depth_they_are_charted_at() {
        let code = |layer, props| match effect(&object(layer, props), 12_000) {
            Some(Effect::Hazard { code, .. }) => Some(code),
            None => None,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            code("UWTROC", json!({"VALSOU": 3.6, "WATLEV": 3})),
            Some(depth_code(3.6))
        );
        assert_eq!(code("UWTROC", json!({"WATLEV": 4})), Some(SOLID_HAZARD));
        assert_eq!(code("OBSTRN", json!({"CATOBS": 7})), None);
        assert_eq!(code("WRECKS", json!({"CATWRK": 1})), Some(depth_code(20.0)));
        assert_eq!(code("WRECKS", json!({"CATWRK": 2})), Some(SOLID_HAZARD));
        assert_eq!(code("BOYLAT", json!({})), Some(SOLID_HAZARD));
    }

    #[test]
    fn only_an_oil_platform_is_given_a_wide_berth() {
        let standoff = |props| match effect(&object("OFSPLF", props), 12_000) {
            Some(Effect::Hazard { standoff, .. }) => standoff,
            other => panic!("{other:?}"),
        };
        assert_eq!(standoff(json!({"CATOFP": ["1"]})), PLATFORM_STANDOFF);
        assert_eq!(standoff(json!({"INFORM": "Float"})), DANGER_STANDOFF);
    }

    #[test]
    fn a_bridge_that_opens_counts_as_open() {
        let bridge = |props| effect(&object("BRIDGE", props), 12_000);
        assert_eq!(
            bridge(json!({"CATBRG": ["1"], "VERCLR": 42.0})),
            Some(Effect::Overhead(overhead_code(42.0)))
        );
        assert_eq!(bridge(json!({"CATBRG": ["5"], "VERCCL": 9.0})), None);
        assert_eq!(
            bridge(json!({"CATBRG": ["4"], "VERCCL": 9.0, "VERCOP": 41.0})),
            Some(Effect::Overhead(overhead_code(41.0)))
        );
        // Charted without a clearance: nobody knows what fits under it.
        assert_eq!(
            bridge(json!({"CATBRG": ["1"]})),
            Some(Effect::Overhead(UNKNOWN_OVERHEAD))
        );
    }

    #[test]
    fn restrictions_on_entry_are_flags_and_others_are_nothing() {
        let area = |props| effect(&object("RESARE", props), 12_000);
        assert_eq!(
            area(json!({"RESTRN": ["7", "1"]})),
            Some(Effect::Flags(flag::NO_ENTRY))
        );
        assert_eq!(
            area(json!({"RESTRN": ["14"]})),
            Some(Effect::Flags(flag::AVOID))
        );
        assert_eq!(
            area(json!({"RESTRN": ["8"]})),
            Some(Effect::Flags(flag::RESTRICTED))
        );
        assert_eq!(area(json!({"RESTRN": ["1", "27"]})), None);
    }
}
