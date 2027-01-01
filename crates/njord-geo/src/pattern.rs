//! Whether the fill pattern of an area can be recognized in it: a marine farm of a few pixels shows no more of
//! its pattern than some stray lines.

use geo::{BoundingRect, LinesIter, MapCoords};
use geo_types::{Geometry, Line, MultiPolygon};

use crate::TILE_SYSTEM;

/// Tile pixels per screen pixel. MapLibre shows a vector tile 512 screen pixels wide at its own zoom.
const PER_SCREEN_PIXEL: f64 = TILE_SYSTEM.tile_size() as f64 / 512.0;

/// How many positions of the pattern are tried in each direction.
const POSITIONS: usize = 8;
/// The most rows of motifs that are looked at. Only an area that is very long and nowhere wide has more.
const MAX_ROWS: usize = 512;

/// A fill pattern: one motif, repeated in rows. Lengths are in screen pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FillPattern {
    /// The width and height of the motif, without the empty space around it.
    pub motif: [f64; 2],
    /// From a motif to the next in its row.
    pub column: f64,
    /// From a row to the next.
    pub row: f64,
    /// How far each row is shifted from the one above it. Half a `column` in a staggered pattern.
    pub shift: f64,
}

impl FillPattern {
    /// Whether an area (WGS-84) shows at least one whole motif at zoom `z`, wherever the pattern falls in it.
    ///
    /// The answer depends on the area alone, so tiles that each hold a part of it agree if they ask with the
    /// whole area. It ignores where the client anchors its patterns, which moves with the zoom. A
    /// geometry that is no area shows none.
    pub fn shows_in(&self, area: &Geometry, z: u32) -> bool {
        let area = match area {
            Geometry::Polygon(area) => MultiPolygon(vec![area.clone()]),
            Geometry::MultiPolygon(areas) => areas.clone(),
            _ => return false,
        }
        .map_coords(|c| {
            TILE_SYSTEM.lat_lng_to_tile_bounded_xy(c.x, c.y, 0, 0, z) / PER_SCREEN_PIXEL
        });
        let Some(bounds) = area.bounding_rect() else {
            return false;
        };
        let [width, height] = self.motif;
        if bounds.width() < width || bounds.height() < height {
            return false;
        }
        let edges: Vec<Line> = area.lines_iter().collect();
        let step = self.row / POSITIONS as f64;
        let rows = ((bounds.height() - height) / step) as usize + 1;
        // Odd, so that the rows left still have every position.
        let stride = (rows / MAX_ROWS) | 1;
        let mut found = [[false; POSITIONS]; POSITIONS];
        for i in (0..rows).step_by(stride) {
            let top = bounds.min().y + i as f64 * step;
            let first = bounds.min().x + (i / POSITIONS) as f64 * self.shift;
            for (left, right) in free_spans(&edges, top, top + height) {
                for (j, found) in found[i % POSITIONS].iter_mut().enumerate() {
                    let start = first + j as f64 * self.column / POSITIONS as f64;
                    let motif = start + ((left - start) / self.column).ceil() * self.column;
                    *found |= motif + width <= right;
                }
            }
            if found.iter().flatten().all(|found| *found) {
                return true;
            }
        }
        false
    }
}

/// The spans of x in which the band from `top` to `bottom` lies wholly in the area with these `edges`.
fn free_spans(edges: &[Line], top: f64, bottom: f64) -> Vec<(f64, f64)> {
    let middle = (top + bottom) / 2.0;
    let mut taken = Vec::new();
    let mut crossings = Vec::new();
    for edge in edges {
        let (a, b) = if edge.start.y <= edge.end.y {
            (edge.start, edge.end)
        } else {
            (edge.end, edge.start)
        };
        if b.y <= top || a.y >= bottom {
            continue;
        }
        let x_at = |y: f64| {
            if a.y == b.y {
                a.x
            } else {
                a.x + (b.x - a.x) * (y - a.y) / (b.y - a.y)
            }
        };
        let (from, to) = if a.y == b.y {
            (a.x, b.x)
        } else {
            (x_at(a.y.max(top)), x_at(b.y.min(bottom)))
        };
        taken.push((from.min(to), from.max(to)));
        if a.y <= middle && middle < b.y {
            crossings.push(x_at(middle));
        }
    }
    taken.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut spans = Vec::new();
    let mut end = f64::INFINITY;
    for (from, to) in taken {
        // An odd number of edges to the left of a gap means that it is inside.
        if from > end && crossings.iter().filter(|x| **x <= end).count() % 2 == 1 {
            spans.push((end, from));
        }
        end = if end.is_finite() { end.max(to) } else { to };
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;
    use geo_types::{Coord, LineString, Polygon};

    const Z: u32 = 12;
    const PATTERN: FillPattern = FillPattern {
        motif: [28.0, 17.0],
        column: 154.0,
        row: 24.0,
        shift: 77.0,
    };

    /// A ring given in screen pixels from the middle of the map at zoom `Z`, as WGS-84.
    fn ring(points: &[(f64, f64)]) -> LineString {
        let degrees = 360.0 / (512.0 * f64::from(Z).exp2());
        points
            .iter()
            // Near the equator a degree of latitude is as long as one of longitude.
            .map(|(x, y)| Coord {
                x: x * degrees,
                y: -y * degrees,
            })
            .collect()
    }

    fn area(points: &[(f64, f64)]) -> Geometry {
        Geometry::Polygon(Polygon::new(ring(points), vec![]))
    }

    fn rect(width: f64, height: f64) -> Vec<(f64, f64)> {
        vec![(0.0, 0.0), (width, 0.0), (width, height), (0.0, height)]
    }

    #[test]
    fn a_large_area_shows_its_pattern() {
        assert!(PATTERN.shows_in(&area(&rect(200.0, 100.0)), Z));
    }

    /// The area has room for a motif, but not wherever the pattern falls.
    #[test]
    fn a_small_area_does_not() {
        assert!(!PATTERN.shows_in(&area(&rect(20.0, 10.0)), Z));
        assert!(!PATTERN.shows_in(&area(&rect(60.0, 30.0)), Z));
        assert!(PATTERN.shows_in(&area(&rect(60.0, 30.0)), Z + 2));
    }

    /// Its bounding box is as large as an area that shows the pattern.
    #[test]
    fn a_narrow_diagonal_area_does_not() {
        let strip = [(0.0, 0.0), (15.0, 0.0), (400.0, 300.0), (385.0, 300.0)];
        assert!(!PATTERN.shows_in(&area(&strip), Z));
        let wide = [(0.0, 0.0), (150.0, 0.0), (550.0, 300.0), (400.0, 300.0)];
        assert!(PATTERN.shows_in(&area(&wide), Z));
    }

    /// A band of 25 pixels is higher than a motif, and is longer than any gap between two, but most positions of
    /// the pattern leave none whole in it.
    #[test]
    fn a_long_low_area_does_not() {
        assert!(!PATTERN.shows_in(&area(&rect(5000.0, 25.0)), Z));
    }

    #[test]
    fn a_hole_is_not_part_of_the_area() {
        let frame = Polygon::new(
            ring(&rect(400.0, 300.0)),
            vec![ring(&[
                (10.0, 10.0),
                (390.0, 10.0),
                (390.0, 290.0),
                (10.0, 290.0),
            ])],
        );
        assert!(!PATTERN.shows_in(&Geometry::Polygon(frame), Z));
    }

    /// Two parts that show the pattern in different positions show it in all of them together.
    #[test]
    fn the_parts_of_an_area_count_together() {
        let part = |x: f64| {
            let points = rect(110.0, 50.0)
                .iter()
                .map(|p| (p.0 + x, p.1))
                .collect::<Vec<_>>();
            Polygon::new(ring(&points), vec![])
        };
        assert!(!PATTERN.shows_in(&Geometry::Polygon(part(0.0)), Z));
        let both = MultiPolygon(vec![part(0.0), part(230.0)]);
        assert!(PATTERN.shows_in(&Geometry::MultiPolygon(both), Z));
    }

    /// Not every row of a very high area is looked at.
    #[test]
    fn a_very_long_area_is_answered() {
        assert!(!PATTERN.shows_in(&area(&rect(20.0, 90_000.0)), Z));
        assert!(PATTERN.shows_in(&area(&rect(200.0, 90_000.0)), Z));
    }

    #[test]
    fn only_areas_have_a_pattern() {
        let line = Geometry::LineString(ring(&[(0.0, 0.0), (900.0, 900.0)]));
        assert!(!PATTERN.shows_in(&line, Z));
    }
}
