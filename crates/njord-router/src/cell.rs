//! The geometry of the routing grid, and how the values of a cell are coded in one byte each.
//!
//! The grid is a pyramid of Web Mercator tiles, as map tiles are: [`TILE_CELLS`] cells to a tile
//! side, each level halving the cell. A level exists only where a chart is detailed enough for it
//! ([`native_level`]), and a finer level is then read from the finest tile there is.

use std::f64::consts::PI;

/// Cells along one side of a tile.
pub const TILE_CELLS: i32 = 256;
/// Cells in a tile.
pub const TILE_AREA: usize = (TILE_CELLS * TILE_CELLS) as usize;
/// The coarsest level: cells of 611 m at the equator.
pub const MIN_LEVEL: u8 = 8;
/// The finest level: cells of 9.6 m at the equator, 6.5 m at 47° N.
pub const MAX_LEVEL: u8 = 14;

/// Meters around the equator of the Web Mercator sphere.
const EARTH_CIRCUMFERENCE: f64 = 40_075_016.686;
/// The mean radius of the earth in meters, for great circle distances.
const EARTH_RADIUS: f64 = 6_371_008.8;

/// The address of a grid tile: `x` counts east and `y` south, as XYZ map tiles do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TileId {
    pub level: u8,
    pub x: i32,
    pub y: i32,
}

impl TileId {
    pub fn new(level: u8, x: i32, y: i32) -> TileId {
        TileId { level, x, y }
    }

    /// The tile of `level`, no finer than this one, that this tile lies in.
    pub fn ancestor(self, level: u8) -> TileId {
        let shift = self.level - level;
        TileId::new(level, self.x >> shift, self.y >> shift)
    }

    /// The four tiles of the next finer level, in the order northwest, northeast, southwest,
    /// southeast.
    pub fn children(self) -> [TileId; 4] {
        let (level, x, y) = (self.level + 1, self.x * 2, self.y * 2);
        [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dy)| TileId::new(level, x + dx, y + dy))
    }

    /// The first cell of the tile: its northwest corner, in the cells of its level.
    pub fn origin(self) -> (i32, i32) {
        (self.x * TILE_CELLS, self.y * TILE_CELLS)
    }
}

/// How many cells of `level` go around the world.
pub fn world_cells(level: u8) -> f64 {
    f64::from(TILE_CELLS) * f64::from(1u32 << level)
}

/// The position in cells of `level`, east and south from the northwest corner of the world. The
/// integer part is the cell, the fraction the place in it.
pub fn to_cells(level: u8, longitude: f64, latitude: f64) -> (f64, f64) {
    let world = world_cells(level);
    let sin = latitude.clamp(-85.0, 85.0).to_radians().sin();
    (
        (longitude + 180.0) / 360.0 * world,
        (0.5 - ((1.0 + sin) / (1.0 - sin)).ln() / (4.0 * PI)) * world,
    )
}

/// The `(longitude, latitude)` of a position in cells of `level`: the inverse of [`to_cells`].
pub fn to_degrees(level: u8, x: f64, y: f64) -> (f64, f64) {
    let world = world_cells(level);
    (
        x / world * 360.0 - 180.0,
        (PI * (1.0 - 2.0 * y / world)).sinh().atan().to_degrees(),
    )
}

/// The side of a cell of `level` on the ground at `latitude`, in meters.
pub fn cell_meters(level: u8, latitude: f64) -> f64 {
    EARTH_CIRCUMFERENCE / world_cells(level) * latitude.to_radians().cos()
}

/// The great circle distance in meters between two `(longitude, latitude)` positions.
pub fn distance_meters(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (lat1, lat2) = (a.1.to_radians(), b.1.to_radians());
    let sin_lat = ((lat2 - lat1) / 2.0).sin();
    let sin_lon = ((b.0 - a.0).to_radians() / 2.0).sin();
    let h = sin_lat * sin_lat + lat1.cos() * lat2.cos() * sin_lon * sin_lon;
    2.0 * EARTH_RADIUS * h.sqrt().min(1.0).asin()
}

/// The levels finer than [`MIN_LEVEL`], the finest first, each with the smallest compilation scale
/// (as its denominator) of the charts drawn at it. The cell is about 0.5 mm on such a chart, and a
/// finer one would only repeat it.
pub const LEVEL_SCALES: [(u8, i32); 6] = [
    (14, 25_000),
    (13, 50_000),
    (12, 100_000),
    (11, 200_000),
    (10, 400_000),
    (9, 800_000),
];

/// The finest level a chart of compilation scale 1:`scale` is drawn at ([`LEVEL_SCALES`]).
pub fn native_level(scale: i32) -> u8 {
    LEVEL_SCALES
        .iter()
        .find(|(_, smallest)| scale <= *smallest)
        .map_or(MIN_LEVEL, |(level, _)| *level)
}

/// The depth code of land and of anything as solid.
pub const LAND: u8 = 0;
/// The depth code of water no chart gives a depth for.
pub const UNKNOWN: u8 = 1;
/// The depth code of an area that dries, or is charted from 0 m.
const DRYING: u8 = 2;

/// The code for the greatest depth of water no large scale chart sets a limit to: it may be as deep
/// as any vessel needs.
pub const NO_LIMIT: u8 = 255;

/// The hazard code of a cell no hazard is near.
pub const NO_HAZARD: u8 = 255;
/// The hazard code of a hazard every vessel keeps clear of: a mark, or a danger of unknown depth.
pub const SOLID_HAZARD: u8 = 0;

/// The overhead code of a cell nothing crosses over.
pub const NO_OVERHEAD: u8 = 255;
/// The overhead code of a cell something crosses over that is charted without its clearance. Below
/// [`NO_OVERHEAD`] and above every clearance, so the least of several codes is a clearance if one
/// is known.
pub const UNKNOWN_OVERHEAD: u8 = 254;

/// Codes a depth in meters in one byte, rounded to the shallower side: steps of 0.1 m to 12 m, of
/// 0.5 m to 40 m, and of 5 m beyond. A deeper depth never has a lower code, so codes compare as
/// depths do.
pub fn depth_code(meters: f64) -> u8 {
    // The charted decimeters are not exact in binary: without this 5.4 m would read as 5.3 m.
    let d = meters + 1e-6;
    let code = if d <= 0.1 {
        f64::from(DRYING)
    } else if d < 12.0 {
        2.0 + (d * 10.0).floor()
    } else if d < 40.0 {
        122.0 + ((d - 12.0) * 2.0).floor()
    } else {
        178.0 + ((d - 40.0) / 5.0).floor()
    };
    code.min(254.0) as u8
}

/// The depth in meters a [`depth_code`] stands for, the shallow end of its step. Land and unknown
/// water are negative infinity, so no vessel fits; [`NO_HAZARD`] is infinity.
pub fn code_depth(code: u8) -> f64 {
    match code {
        LAND | UNKNOWN => f64::NEG_INFINITY,
        2..=122 => f64::from(code - 2) / 10.0,
        123..=178 => 12.0 + f64::from(code - 122) / 2.0,
        179..=254 => 40.0 + f64::from(code - 178) * 5.0,
        NO_HAZARD => f64::INFINITY,
    }
}

/// Codes an overhead clearance in meters in one byte, in steps of a third of a meter rounded down.
pub fn overhead_code(meters: f64) -> u8 {
    ((meters + 1e-6) * 3.0).floor().clamp(0.0, 253.0) as u8
}

/// The clearance in meters an [`overhead_code`] stands for; [`NO_OVERHEAD`] and
/// [`UNKNOWN_OVERHEAD`], which set no known limit, are infinity.
pub fn code_overhead(code: u8) -> f64 {
    if code >= UNKNOWN_OVERHEAD {
        f64::INFINITY
    } else {
        f64::from(code) / 3.0
    }
}

/// The bits of a cell's flags: the areas it lies in.
pub mod flag {
    /// In a traffic lane, a roundabout or a deep water route.
    pub const LANE: u8 = 1;
    /// Outside a traffic lane, and near its edge.
    pub const LANE_EDGE: u8 = 2;
    /// In a traffic separation zone.
    pub const SEPARATION: u8 = 4;
    /// Where entry is prohibited.
    pub const NO_ENTRY: u8 = 8;
    /// In an area that is to be avoided.
    pub const AVOID: u8 = 16;
    /// In a dredged channel or a fairway.
    pub const CHANNEL: u8 = 32;
    /// Where entry is restricted: allowed under conditions.
    pub const RESTRICTED: u8 = 64;
    /// Where a hazard itself is, and not only its standoff.
    pub const HAZARD: u8 = 128;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_survive_the_round_trip() {
        for (lon, lat) in [(-122.45, 47.6), (0.0, 0.0), (179.9, -60.0)] {
            let (x, y) = to_cells(MAX_LEVEL, lon, lat);
            let back = to_degrees(MAX_LEVEL, x, y);
            assert!((back.0 - lon).abs() < 1e-9 && (back.1 - lat).abs() < 1e-9);
        }
    }

    #[test]
    fn a_depth_is_never_coded_deeper_than_it_is() {
        for dm in -50..6000 {
            let depth = f64::from(dm) / 10.0;
            let coded = code_depth(depth_code(depth));
            assert!(coded <= depth.max(0.0) + 1e-9, "{depth} coded as {coded}");
            assert!(depth_code(depth) <= depth_code(depth + 0.1));
        }
        // The contours of charts drawn in feet and fathoms keep their depth.
        for depth in [1.8, 3.6, 5.4, 9.1, 0.5, 12.0, 18.0] {
            assert!((code_depth(depth_code(depth)) - depth).abs() < 1e-9);
        }
    }

    #[test]
    fn a_clearance_is_never_coded_higher_than_it_is() {
        for dm in 0..800 {
            let height = f64::from(dm) / 10.0;
            assert!(code_overhead(overhead_code(height)) <= height + 1e-6);
        }
    }

    #[test]
    fn a_tile_is_the_ancestor_of_its_children() {
        let tile = TileId::new(10, 163, 357);
        for child in tile.children() {
            assert_eq!(child.ancestor(10), tile);
        }
    }
}
