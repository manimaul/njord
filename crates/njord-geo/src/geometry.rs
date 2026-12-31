//! The geometry operations the tile path uses, over `geo-types` with the pure-Rust `geo` crate.
//!
//! They have the semantics of the GDAL/GEOS operations the golden tiles were produced with, and are
//! checked against the golden fixture `testdata/geo/ogr_geometry.json` on a best-effort basis: the
//! test lists every op where `geo` and GEOS legitimately differ.
//!
//! Results follow GEOS's choice of output type where the MVT encoder's behaviour depends on it:
//! an intersection with one part comes back as the single-part type (`Point`, `LineString`,
//! `Polygon`), several parts as the multi type, and an empty result as an empty multi type of the
//! same dimension. Lines are cut where GEOS cuts them, and a line that only touches the mask
//! gives the touching points ([`intersection`]).
//!
//! Boolean operations run on `geo`'s `i_overlay` backend, which snaps coordinates to an integer
//! grid scaled to the inputs' bounding box. Output vertices therefore agree with GEOS to roughly
//! `extent × 1e-9`, far below a tile pixel, but not bit for bit.

use std::collections::{HashMap, HashSet};

use geo::coordinate_position::CoordPos;
use geo::dimensions::Dimensions;
use geo::{
    Area, BooleanOps, BoundingRect, Centroid, HasDimensions, Intersects, MakeValid, MapCoords,
    PreparedGeometry, Relate, RemoveRepeatedPoints, Validation,
};
use geo_types::{
    Coord, Geometry, GeometryCollection, Line, LineString, MultiLineString, MultiPoint,
    MultiPolygon, Point, Polygon, Rect,
};

use crate::tile_system::TileSystem;

/// How far, relative to the extent of a boolean op's inputs, an output vertex may lie from the
/// input vertex it was copied from (`i_overlay` grid snapping) and still count as that vertex.
const SNAP_TOLERANCE: f64 = 1e-9;

/// True when the geometry has no coordinates (`OGR_G_IsEmpty`).
pub fn is_empty(geometry: &Geometry) -> bool {
    match geometry {
        Geometry::Point(p) => p.x().is_nan() && p.y().is_nan(),
        Geometry::Line(_) | Geometry::Rect(_) | Geometry::Triangle(_) => false,
        Geometry::LineString(ls) => ls.0.is_empty(),
        Geometry::Polygon(p) => p.exterior().0.is_empty(),
        Geometry::MultiPoint(mp) => mp.0.is_empty(),
        Geometry::MultiLineString(mls) => mls.iter().all(|ls| ls.0.is_empty()),
        Geometry::MultiPolygon(mp) => mp.iter().all(|p| p.exterior().0.is_empty()),
        Geometry::GeometryCollection(gc) => gc.iter().all(is_empty),
    }
}

/// Planar area (`OGR_G_GetArea`): holes subtracted, parts and collection members summed, zero
/// for points and lines. Always non-negative.
pub fn area(geometry: &Geometry) -> f64 {
    geometry.unsigned_area()
}

fn path_length(coords: &[Coord]) -> f64 {
    coords
        .windows(2)
        .map(|w| {
            let (dx, dy) = (w[1].x - w[0].x, w[1].y - w[0].y);
            (dx * dx + dy * dy).sqrt()
        })
        .sum()
}

/// Planar length (`OGR_G_Length`): line lengths, polygon perimeters including holes, collection
/// members summed, zero for points.
pub fn length(geometry: &Geometry) -> f64 {
    let polygon = |p: &Polygon| -> f64 {
        path_length(&p.exterior().0) + p.interiors().iter().map(|r| path_length(&r.0)).sum::<f64>()
    };
    match geometry {
        Geometry::Point(_) | Geometry::MultiPoint(_) => 0.0,
        Geometry::Line(l) => path_length(&[l.start, l.end]),
        Geometry::LineString(ls) => path_length(&ls.0),
        Geometry::MultiLineString(mls) => mls.iter().map(|ls| path_length(&ls.0)).sum(),
        Geometry::Polygon(p) => polygon(p),
        Geometry::MultiPolygon(mp) => mp.iter().map(polygon).sum(),
        Geometry::Rect(r) => polygon(&r.to_polygon()),
        Geometry::Triangle(t) => polygon(&t.to_polygon()),
        Geometry::GeometryCollection(gc) => gc.iter().map(length).sum(),
    }
}

/// Bounding box, or `None` for an empty geometry (where `OGR_G_GetEnvelope` reports all zeros).
pub fn envelope(geometry: &Geometry) -> Option<Rect> {
    geometry.bounding_rect()
}

/// The envelope as a polygon grown by `expand` on every side.
///
/// The ring runs min/min, max/min, max/max, min/max; an empty geometry gives the all-zero envelope
/// GDAL reports.
pub fn envelope_polygon(geometry: &Geometry, expand: f64) -> Polygon {
    let (min, max) = envelope(geometry)
        .map(|r| (r.min(), r.max()))
        .unwrap_or_default();
    let (x0, y0, x1, y1) = (
        min.x - expand,
        min.y - expand,
        max.x + expand,
        max.y + expand,
    );
    Polygon::new(
        LineString::from(vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)]),
        vec![],
    )
}

/// `geo`'s `Validation::is_valid`, with the same answer for every geometry, but fast on large
/// polygons.
///
/// `geo` 0.33 finds a ring's self-intersections by testing every pair of its segments, which is
/// quadratic in the ring's size: on a tile whose features have rings of tens of thousands of
/// vertices this check took most of the encoding time. Here only segments whose bounding boxes
/// overlap are tested (a sort-and-sweep along x), with `geo`'s own predicate, so the result is the
/// same. Every other check is `geo`'s. `geo`'s unreleased `main` replaces the pairwise test with a
/// sweep of its own (and also tightens what counts as valid); once that ships, this function can
/// go back to `geometry.is_valid()`.
pub fn is_valid(geometry: &Geometry) -> bool {
    match geometry {
        Geometry::Polygon(p) => polygon_is_valid(p),
        Geometry::MultiPolygon(mp) => multi_polygon_is_valid(mp),
        Geometry::GeometryCollection(gc) => gc.iter().all(is_valid),
        other => other.is_valid(),
    }
}

/// `Validation::is_valid` for a polygon (`geo` 0.33 `algorithm/validation/polygon.rs`).
fn polygon_is_valid(polygon: &Polygon) -> bool {
    if polygon.is_empty() {
        return true;
    }
    let rings = std::iter::once(polygon.exterior()).chain(polygon.interiors());
    for ring in rings.filter(|ring| !ring.0.is_empty()) {
        if ring.remove_repeated_points().0.len() < 4
            || ring_has_self_intersection(ring)
            || ring.0.iter().any(|c| !(c.x.is_finite() && c.y.is_finite()))
        {
            return false;
        }
    }
    if polygon.interiors().iter().all(|ring| ring.0.is_empty()) {
        return true;
    }
    let exterior = Polygon::new(polygon.exterior().clone(), vec![]);
    let exterior = PreparedGeometry::from(&exterior);
    let interiors = polygon.interiors();
    for (i, interior) in interiors.iter().enumerate() {
        if interior.0.is_empty() {
            continue;
        }
        let interior = Polygon::new(interior.clone(), vec![]);
        let interior = PreparedGeometry::from(&interior);
        let matrix = exterior.relate(&interior);
        if !matrix.is_contains()
            || matrix.get(CoordPos::OnBoundary, CoordPos::OnBoundary) == Dimensions::OneDimensional
        {
            return false;
        }
        for other in interiors[i + 1..].iter().filter(|ring| !ring.0.is_empty()) {
            let matrix = interior.relate(&Polygon::new(other.clone(), vec![]));
            if matrix.get(CoordPos::Inside, CoordPos::Inside) == Dimensions::TwoDimensional
                || matrix.get(CoordPos::OnBoundary, CoordPos::OnBoundary)
                    == Dimensions::OneDimensional
            {
                return false;
            }
        }
    }
    true
}

/// `Validation::is_valid` for a multipolygon (`geo` 0.33 `algorithm/validation/multi_polygon.rs`):
/// every part valid, no two parts overlapping or touching along a line.
fn multi_polygon_is_valid(multi_polygon: &MultiPolygon) -> bool {
    let parts = &multi_polygon.0;
    parts.iter().enumerate().all(|(i, polygon)| {
        polygon_is_valid(polygon)
            && parts[i + 1..].iter().all(|other| {
                let matrix = polygon.relate(other);
                matrix.get(CoordPos::Inside, CoordPos::Inside) != Dimensions::TwoDimensional
                    && matrix.get(CoordPos::OnBoundary, CoordPos::OnBoundary)
                        != Dimensions::OneDimensional
            })
    })
}

/// `geo` 0.33's `linestring_has_self_intersection`: two distinct segments intersect, other than a
/// segment's end meeting the next one's start. Segments are sorted by their smallest x and each is
/// tested only against those that start before it ends, which skips no intersecting pair, since
/// intersecting segments have overlapping bounding boxes.
fn ring_has_self_intersection(ring: &LineString) -> bool {
    let lines: Vec<Line> = ring.lines().collect();
    let min_x = |l: &Line| l.start.x.min(l.end.x);
    let mut order: Vec<usize> = (0..lines.len()).collect();
    order.sort_by(|&a, &b| min_x(&lines[a]).total_cmp(&min_x(&lines[b])));
    for (k, &i) in order.iter().enumerate() {
        let a = lines[i];
        let a_max_x = a.start.x.max(a.end.x);
        let (a_min_y, a_max_y) = (a.start.y.min(a.end.y), a.start.y.max(a.end.y));
        for &j in &order[k + 1..] {
            let b = lines[j];
            if min_x(&b) > a_max_x {
                break;
            }
            if b.start.y.max(b.end.y) < a_min_y || b.start.y.min(b.end.y) > a_max_y {
                continue;
            }
            // `geo` tests both orders of the pair; the condition is the same either way.
            if a.intersects(&b) && a.start != b.end && a.end != b.start {
                return true;
            }
        }
    }
    false
}

/// The geometry made valid, or `None` when it has no repair.
///
/// A valid geometry is returned unchanged; an invalid polygon or multipolygon is repaired with
/// `geo`'s odd-even triangulation repair, whose result is always a `MultiPolygon`. GEOS's
/// `MakeValid` instead keeps collapsed parts as lines (a `GeometryCollection` result), and picks
/// different ring start vertices. Any other invalid geometry (non-finite
/// coordinates, a line with a single distinct vertex) has no repair and gives `None`, as a failed
/// `OGR_G_MakeValid` does.
///
/// The repair is made deterministic: every ring is rotated to start at its smallest vertex and
/// rings and polygons are sorted by that vertex. `geo` traces its output rings by iterating a
/// `HashSet` with a randomly seeded hasher, so its ring start vertices and the order of rings and
/// polygons change from call to call (and with them what Douglas–Peucker keeps downstream, e.g.
/// LAKARE `02260A82E9560782` in the golden tile 14/2616/5742).
pub fn make_valid(geometry: &Geometry) -> Option<Geometry> {
    if is_valid(geometry) {
        return Some(geometry.clone());
    }
    let repaired = match geometry {
        Geometry::Polygon(p) => p.make_valid().ok()?,
        Geometry::MultiPolygon(mp) => mp.make_valid().ok()?,
        _ => return None,
    };
    Some(Geometry::MultiPolygon(canonical_polygons(repaired)))
}

/// Every ring rotated to start at its smallest vertex (by x, then y), holes and polygons ordered
/// by that vertex.
///
/// This is [`make_valid`]'s deterministic output, and the ring starts of [`intersection`]
/// (`i_overlay` starts rings elsewhere; this start agrees more often with GEOS's after
/// Douglas–Peucker in the golden tiles).
fn canonical_polygons(polygons: MultiPolygon) -> MultiPolygon {
    let smallest = |a: &Coord, b: &Coord| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y));
    let rotate = |ring: &mut LineString| {
        let cs = &mut ring.0;
        if cs.len() < 2 || cs.first() != cs.last() {
            return;
        }
        cs.pop();
        let start = (0..cs.len())
            .min_by(|&a, &b| smallest(&cs[a], &cs[b]))
            .unwrap_or(0);
        cs.rotate_left(start);
        cs.push(cs[0]);
    };
    let by_start = |a: &LineString, b: &LineString| match (a.0.first(), b.0.first()) {
        (Some(a), Some(b)) => smallest(a, b),
        (a, b) => a.is_some().cmp(&b.is_some()),
    };
    let mut polygons: Vec<Polygon> = polygons
        .0
        .into_iter()
        .map(|p| {
            let (mut exterior, mut interiors) = p.into_inner();
            rotate(&mut exterior);
            interiors.iter_mut().for_each(rotate);
            interiors.sort_by(by_start);
            Polygon::new(exterior, interiors)
        })
        .collect();
    polygons.sort_by(|a, b| by_start(a.exterior(), b.exterior()));
    MultiPolygon(polygons)
}

fn single_or_multi_points(points: Vec<Point>) -> Geometry {
    match <[Point; 1]>::try_from(points) {
        Ok([p]) => Geometry::Point(p),
        Err(points) => Geometry::MultiPoint(MultiPoint(points)),
    }
}

fn single_or_multi_lines(mls: MultiLineString) -> Geometry {
    match <[LineString; 1]>::try_from(mls.0) {
        Ok([ls]) => Geometry::LineString(ls),
        Err(lines) => Geometry::MultiLineString(MultiLineString(lines)),
    }
}

fn single_or_multi_polygons(mp: MultiPolygon) -> Geometry {
    match <[Polygon; 1]>::try_from(mp.0) {
        Ok([p]) => Geometry::Polygon(p),
        Err(polygons) => Geometry::MultiPolygon(MultiPolygon(polygons)),
    }
}

/// The share of an area that must lie in another for [`lies_in`] to count it. It is far above what
/// clipping both to a tile can make of a shared edge, and far below an overlap that matters.
const MIN_OVERLAP: f64 = 1e-3;

/// Whether `geometry` lies in the polygon `area`, wholly or in part.
///
/// A point or line on the edge of `area` does. An area that only shares an edge with it does not:
/// neighboring chart areas do that everywhere without lying in each other. False when `area` is
/// not a polygon.
pub fn lies_in(geometry: &Geometry, area: &Geometry) -> bool {
    let mask = match area {
        Geometry::Polygon(p) => MultiPolygon(vec![p.clone()]),
        Geometry::MultiPolygon(mp) => mp.clone(),
        _ => return false,
    };
    match geometry {
        Geometry::Polygon(_) | Geometry::MultiPolygon(_) => {
            let shared = self::area(&intersection(geometry, &mask));
            shared > self::area(geometry) * MIN_OVERLAP
        }
        _ => mask.intersects(geometry),
    }
}

/// Two vertices of neighboring areas closer than this, in degrees (about 0.1 mm), are one vertex to
/// [`shared_edges`].
const SAME_VERTEX: f64 = 1e-9;

/// An edge by its ends, whichever way it is followed.
type EdgeKey = ((i64, i64), (i64, i64));

fn edge_key(edge: Line) -> EdgeKey {
    let vertex = |c: Coord| {
        let snap = |v: f64| (v / SAME_VERTEX).round() as i64;
        (snap(c.x), snap(c.y))
    };
    let (p, q) = (vertex(edge.start), vertex(edge.end));
    (p.min(q), p.max(q))
}

/// The edges that more than one of the polygons in `areas` has, each once.
///
/// It is for areas of one chart, as [`shared_edges`] is, and finds the borders between any two of them.
/// Geometries that are not polygons are ignored.
pub fn borders(areas: &[&Geometry]) -> MultiLineString {
    if areas.len() < 2 {
        return MultiLineString(Vec::new());
    }
    let mut seen: HashMap<EdgeKey, usize> = HashMap::new();
    let mut found = Vec::new();
    for edge in areas.iter().flat_map(|a| rings(a)).flat_map(|r| r.lines()) {
        let count = seen.entry(edge_key(edge)).or_default();
        *count += 1;
        if *count == 2 {
            found.push(LineString(vec![edge.start, edge.end]));
        }
    }
    MultiLineString(found)
}

/// The edges that polygons of `a` have in common with polygons of `b`, as the longest lines that can
/// be followed along the rings of `a`, or `None` when they have none.
///
/// It is for areas that come from one chart, where neighbors are made of the same edges (S-57's
/// chain-node topology) and so have equal vertices along a common border. Areas that border each other
/// without common vertices share no edge here. Clipping both to a tile keeps this true, because an edge
/// that is cut is cut in both; the cuts may differ in their last bits, which `SAME_VERTEX` absorbs.
/// Geometries that are not polygons are ignored.
pub fn shared_edges(a: &[&Geometry], b: &[&Geometry]) -> Option<Geometry> {
    let edges_of_b: HashSet<EdgeKey> = b
        .iter()
        .flat_map(|g| rings(g))
        .flat_map(|ring| ring.lines().map(edge_key))
        .collect();

    let mut lines = Vec::new();
    for ring in a.iter().flat_map(|g| rings(g)) {
        let shared: Vec<bool> = ring
            .lines()
            .map(|l| edges_of_b.contains(&edge_key(l)))
            .collect();
        lines.extend(lines_along(ring, &shared));
    }
    (!lines.is_empty()).then(|| single_or_multi_lines(MultiLineString(lines)))
}

/// The longest lines that can be followed along a closed `ring` over the edges that `chosen` names, which holds
/// one value for each edge.
fn lines_along(ring: &LineString, chosen: &[bool]) -> Vec<LineString> {
    let count = chosen.len();
    // Starting after an edge that is not chosen keeps a line whole that runs through the vertex where the ring
    // happens to start.
    let start = chosen.iter().position(|c| !c).map_or(0, |i| i + 1);
    let mut lines = Vec::new();
    let mut line: Vec<Coord> = Vec::new();
    for i in (0..count).map(|i| (start + i) % count) {
        if chosen[i] {
            if line.is_empty() {
                line.push(ring.0[i]);
            }
            line.push(ring.0[i + 1]);
        } else if !line.is_empty() {
            lines.push(LineString(std::mem::take(&mut line)));
        }
    }
    if !line.is_empty() {
        lines.push(LineString(line));
    }
    lines
}

/// The outline of a polygon without the edges that lie along one of `cuts`, or `None` when no edge does.
///
/// It is for an area that something other than its own limits ends, such as the edge of its chart. An edge lies
/// along the cuts when its ends and its middle are within `tolerance` of them. The result is empty when all of
/// the outline does. Geometries that are not polygons have no outline here.
pub fn outline_without(geometry: &Geometry, cuts: &[Line], tolerance: f64) -> Option<Geometry> {
    let bounds = envelope(geometry)?;
    let (min, max) = (bounds.min(), bounds.max());
    let cuts: Vec<(Line, Coord, Coord)> = cuts
        .iter()
        .map(|&cut| {
            let (a, b) = (cut.start, cut.end);
            let low = Coord {
                x: a.x.min(b.x) - tolerance,
                y: a.y.min(b.y) - tolerance,
            };
            let high = Coord {
                x: a.x.max(b.x) + tolerance,
                y: a.y.max(b.y) + tolerance,
            };
            (cut, low, high)
        })
        .filter(|(_, low, high)| {
            low.x <= max.x && high.x >= min.x && low.y <= max.y && high.y >= min.y
        })
        .collect();
    if cuts.is_empty() {
        return None;
    }
    let near = |c: Coord| {
        cuts.iter().any(|(cut, low, high)| {
            (low.x..=high.x).contains(&c.x)
                && (low.y..=high.y).contains(&c.y)
                && distance_to(cut, c) <= tolerance
        })
    };
    let mut is_cut = false;
    let mut lines = Vec::new();
    for ring in rings(geometry) {
        let vertices: Vec<bool> = ring.0.iter().map(|c| near(*c)).collect();
        let limits: Vec<bool> = ring
            .0
            .windows(2)
            .zip(vertices.windows(2))
            .map(|(edge, ends)| !(ends[0] && ends[1] && near((edge[0] + edge[1]) / 2.0)))
            .collect();
        is_cut |= limits.contains(&false);
        lines.extend(lines_along(ring, &limits));
    }
    is_cut.then_some(Geometry::MultiLineString(MultiLineString(lines)))
}

/// The distance from `c` to the nearest place on `line`.
fn distance_to(line: &Line, c: Coord) -> f64 {
    let along = line.end - line.start;
    let from_start = c - line.start;
    let length = along.x * along.x + along.y * along.y;
    let t = if length > 0.0 {
        ((from_start.x * along.x + from_start.y * along.y) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (from_start.x - along.x * t).hypot(from_start.y - along.y * t)
}

/// Every ring of a polygon or multipolygon, holes included; none for any other geometry.
fn rings(geometry: &Geometry) -> Vec<&LineString> {
    let polygons = match geometry {
        Geometry::Polygon(p) => std::slice::from_ref(p),
        Geometry::MultiPolygon(mp) => mp.0.as_slice(),
        _ => &[],
    };
    polygons
        .iter()
        .flat_map(|p| std::iter::once(p.exterior()).chain(p.interiors()))
        .collect()
}

/// The part of `geometry` inside `mask`, with GEOS's output types (see the module docs).
///
/// The mask is closed: points and lines on its boundary are kept. Lines are split as GEOS splits
/// them, and polygon rings start at their smallest vertex, holes and polygons ordered by that
/// vertex. Collection members are intersected one by one and empty results dropped.
pub fn intersection(geometry: &Geometry, mask: &MultiPolygon) -> Geometry {
    match geometry {
        Geometry::Point(p) => single_or_multi_points(
            Some(*p)
                .filter(|p| mask.intersects(p))
                .into_iter()
                .collect(),
        ),
        Geometry::MultiPoint(mp) => {
            single_or_multi_points(mp.iter().copied().filter(|p| mask.intersects(p)).collect())
        }
        Geometry::Line(l) => clip_lines(
            &MultiLineString(vec![LineString(vec![l.start, l.end])]),
            mask,
        ),
        Geometry::LineString(ls) => clip_lines(&MultiLineString(vec![ls.clone()]), mask),
        Geometry::MultiLineString(mls) => clip_lines(mls, mask),
        Geometry::Polygon(p) => single_or_multi_polygons(canonical_polygons(p.intersection(mask))),
        Geometry::MultiPolygon(mp) => {
            single_or_multi_polygons(canonical_polygons(mp.intersection(mask)))
        }
        Geometry::Rect(r) => {
            single_or_multi_polygons(canonical_polygons(r.to_polygon().intersection(mask)))
        }
        Geometry::Triangle(t) => {
            single_or_multi_polygons(canonical_polygons(t.to_polygon().intersection(mask)))
        }
        Geometry::GeometryCollection(gc) => Geometry::GeometryCollection(GeometryCollection(
            gc.iter()
                .map(|g| intersection(g, mask))
                .filter(|g| !is_empty(g))
                .collect(),
        )),
    }
}

/// Lines intersected with `mask` as GEOS's overlay returns them, one input line at a time.
///
/// The pieces come from `geo`'s line clip. GEOS's result lines are not merged: they run between
/// nodes, which are the points where a line meets the mask's boundary, where it crosses itself,
/// and its own start and end vertex. `geo` instead merges result lines at every vertex where just
/// two of them meet, and walks a closed line from its smallest vertex (in the golden tiles,
/// coastline, contour and coverage-boundary rings come back split there). So for each input line:
///
/// - two pieces that meet end to start strictly inside the mask, with no other piece ending
///   there, are joined, unless they meet at the line's own start vertex;
/// - a piece that passes through the start vertex of a closed line is split there;
/// - a closed piece (the whole ring inside the mask) is rotated back to the line's start.
///
/// A line that only touches the mask has no clipped part, but GEOS returns the touching points
/// (SLCONS `022600D606360032` in the golden tile 14/2619/5744, which after simplification ends on
/// the encoder's clip square and so is drawn as a POINT).
fn clip_lines(lines: &MultiLineString, mask: &MultiPolygon) -> Geometry {
    let mut pieces: Vec<LineString> = Vec::new();
    for line in lines.iter().filter(|l| !l.0.is_empty()) {
        pieces.extend(clip_line(line, mask));
    }
    if pieces.is_empty() {
        return single_or_multi_points(touching_points(lines, mask));
    }
    single_or_multi_lines(MultiLineString(pieces))
}

/// [`clip_lines`] for one line.
fn clip_line(line: &LineString, mask: &MultiPolygon) -> Vec<LineString> {
    use geo::Contains;
    let mut pieces: Vec<LineString> = mask
        .clip(&MultiLineString(vec![line.clone()]), false)
        .0
        .into_iter()
        .filter(|l| !l.0.is_empty())
        .collect();
    let start = line.0[0];
    let extent = |r: Option<Rect>| r.map_or(0.0, |r| r.width().max(r.height()));
    let tolerance = SNAP_TOLERANCE * extent(line.bounding_rect()).max(extent(mask.bounding_rect()));
    let is_start = |c: &Coord| (c.x - start.x).hypot(c.y - start.y) <= tolerance;
    let ends_at = |pieces: &[LineString], c: Coord| {
        pieces
            .iter()
            .map(|p| usize::from(p.0[0] == c) + usize::from(p.0[p.0.len() - 1] == c))
            .sum::<usize>()
    };
    'merge: loop {
        for i in 0..pieces.len() {
            let end = pieces[i].0[pieces[i].0.len() - 1];
            if pieces[i].is_closed()
                || is_start(&end)
                || !mask.contains(&Point(end))
                || ends_at(&pieces, end) != 2
            {
                continue;
            }
            if let Some(j) = (0..pieces.len()).find(|&j| j != i && pieces[j].0[0] == end) {
                let tail = pieces.remove(j);
                let i = if j < i { i - 1 } else { i };
                pieces[i].0.extend(tail.0.into_iter().skip(1));
                continue 'merge;
            }
        }
        break;
    }
    if !line.is_closed() {
        return pieces;
    }
    let mut out = Vec::with_capacity(pieces.len() + 1);
    for mut piece in pieces {
        let cs = &mut piece.0;
        if piece_is_ring(cs) {
            cs.pop();
            let k = (0..cs.len()).find(|&k| is_start(&cs[k])).unwrap_or(0);
            cs.rotate_left(k);
            cs.push(cs[0]);
            out.push(piece);
        } else if let Some(k) = (1..cs.len().saturating_sub(1)).find(|&k| is_start(&cs[k])) {
            let tail = cs.split_off(k);
            cs.push(tail[0]);
            out.push(piece);
            out.push(LineString(tail));
        } else {
            out.push(piece);
        }
    }
    out
}

fn piece_is_ring(cs: &[Coord]) -> bool {
    cs.len() > 2 && cs.first() == cs.last()
}

/// The points where `lines` meet the boundary of `mask`, in input order without repeats.
fn touching_points(lines: &MultiLineString, mask: &MultiPolygon) -> Vec<Point> {
    use geo::line_intersection::{LineIntersection, line_intersection};
    let edges: Vec<geo_types::Line> = mask
        .iter()
        .flat_map(|p| std::iter::once(p.exterior()).chain(p.interiors()))
        .flat_map(|r| r.lines())
        .collect();
    let mut points: Vec<Point> = Vec::new();
    for segment in lines.iter().flat_map(|l| l.lines()) {
        for edge in &edges {
            if let Some(LineIntersection::SinglePoint { intersection, .. }) =
                line_intersection(segment, *edge)
                && !points.iter().any(|p| p.0 == intersection)
            {
                points.push(Point(intersection));
            }
        }
    }
    points
}

/// `a − b`, or `None` when `b` is invalid.
///
/// An invalid mask is refused rather than guessed at, and the chart-priority masking then keeps
/// its previous include area.
pub fn difference(a: &MultiPolygon, b: &MultiPolygon) -> Option<MultiPolygon> {
    multi_polygon_is_valid(b).then(|| a.difference(b))
}

/// The topological boundary (`OGR_G_Boundary`), or `None` for a `GeometryCollection`.
///
/// Polygon rings come back as a `LineString` (one ring) or a `MultiLineString`, line endpoints as
/// a `MultiPoint` under the mod-2 rule, and points as an empty collection. GEOS does not define
/// the boundary of a `GeometryCollection`, and neither does this.
pub fn boundary(geometry: &Geometry) -> Option<Geometry> {
    let rings = |polygons: &mut dyn Iterator<Item = &Polygon>| -> Vec<LineString> {
        polygons
            .flat_map(|p| std::iter::once(p.exterior()).chain(p.interiors()))
            .filter(|r| !r.0.is_empty())
            .cloned()
            .collect()
    };
    let endpoints = |lines: &mut dyn Iterator<Item = &LineString>| -> Geometry {
        let mut counts: Vec<(Coord, usize)> = Vec::new();
        for line in lines.filter(|l| !l.is_closed()) {
            for end in [line.0[0], line.0[line.0.len() - 1]] {
                match counts.iter_mut().find(|(c, _)| *c == end) {
                    Some((_, n)) => *n += 1,
                    None => counts.push((end, 1)),
                }
            }
        }
        Geometry::MultiPoint(
            counts
                .into_iter()
                .filter(|(_, n)| n % 2 == 1)
                .map(|(c, _)| Point(c))
                .collect(),
        )
    };
    Some(match geometry {
        Geometry::Point(_) | Geometry::MultiPoint(_) => {
            Geometry::GeometryCollection(GeometryCollection(vec![]))
        }
        Geometry::Line(l) => endpoints(&mut std::iter::once(&LineString(vec![l.start, l.end]))),
        Geometry::LineString(ls) => endpoints(&mut std::iter::once(ls)),
        Geometry::MultiLineString(mls) => endpoints(&mut mls.iter()),
        Geometry::Polygon(p) => polygon_rings(rings(&mut std::iter::once(p))),
        Geometry::MultiPolygon(mp) => {
            Geometry::MultiLineString(MultiLineString(rings(&mut mp.iter())))
        }
        Geometry::Rect(r) => polygon_rings(rings(&mut std::iter::once(&r.to_polygon()))),
        Geometry::Triangle(t) => polygon_rings(rings(&mut std::iter::once(&t.to_polygon()))),
        Geometry::GeometryCollection(_) => return None,
    })
}

fn polygon_rings(rings: Vec<LineString>) -> Geometry {
    if rings.len() == 1 {
        Geometry::LineString(rings.into_iter().next().unwrap())
    } else {
        Geometry::MultiLineString(MultiLineString(rings))
    }
}

/// Centroid of the highest-dimension parts, as GEOS computes it; `None` for an empty geometry.
pub fn centroid(geometry: &Geometry) -> Option<Point> {
    geometry.centroid()
}

/// The centroid of a `MultiPolygon`'s largest part by area, or the plain [`centroid`] of anything
/// else.
///
/// On a tie the first largest part wins. A region label thus lands on the mainland rather than
/// between islands.
pub fn centroid_of_largest_part(geometry: &Geometry) -> Option<Point> {
    if let Geometry::MultiPolygon(mp) = geometry {
        let mut largest: Option<&Polygon> = None;
        for p in mp.iter() {
            if largest.is_none_or(|l| p.unsigned_area() > l.unsigned_area()) {
                largest = Some(p);
            }
        }
        if let Some(p) = largest {
            return p.centroid();
        }
    }
    centroid(geometry)
}

/// The geometry with every WGS-84 coordinate replaced by its whole-pixel position relative to the
/// top-left corner of tile `x`/`y`/`z` ([`TileSystem::lat_lng_to_tile_bounded_xy`]).
pub fn to_tile_pixels(
    geometry: &Geometry,
    x: i64,
    y: i64,
    z: u32,
    tile_system: &TileSystem,
) -> Geometry {
    geometry.map_coords(|c| tile_system.lat_lng_to_tile_bounded_xy(c.x, c.y, x, y, z))
}
