//! The dangers around a tile: the symbols and depths that the encoder keeps clearances and names off.
//!
//! The client places the clearances before all else and does not know what they hide, and it draws a name over the symbol
//! of a danger. So [`read`] gets the obstructions, wrecks and rocks, the piles and dolphins, and the soundings at or
//! above the safety depth, and [`Seen::under`] tells what a text would hide.
//!
//! That is decided for a map with north up, as the text stays upright when the map is turned.

use geo::Contains;
use geo_types::{Coord, Geometry, MultiPolygon, Point, Rect, coord};
use njord_db::{Danger, Db, WholeFeatureQuery};
use njord_geo::geometry::envelope;
use njord_geo::{TILE_SYSTEM, to_world};
use njord_symbology::layers::label::TextBox;

use crate::tile_encoder::{TileError, TileXyz};

/// The classes of dangers with a symbol: first those that can have a depth, then piles, dolphins and mooring posts.
const SYMBOLS: [&str; 5] = ["OBSTRN", "UWTROC", "WRECKS", "PILPNT", "MORFAC"];
const SYMBOLS_AND_SOUNDINGS: [&str; 6] =
    ["OBSTRN", "UWTROC", "WRECKS", "PILPNT", "MORFAC", "SOUNDG"];
/// Tile pixels to a screen pixel.
const PIXELS: f64 = 8.0;
/// Half the width and height in screen pixels that the depth of a danger takes up, with the padding around it.
pub(crate) const DEPTH: [f64; 2] = [12.0, 12.0];
/// The same for its symbol. A name yields to a depth anyway.
pub(crate) const SYMBOL: [f64; 2] = [8.0, 7.0];
/// The largest area with a danger, in screen pixels each way, whose symbol or depth is taken to be in its middle.
/// That of a larger one is wherever the client finds the most room in the tile.
const LARGEST: f64 = 64.0;
/// How far the map is stretched until the tiles of the next zoom are shown: at first, half way and at last.
pub(crate) const SCALES: [f64; 3] = [1.0, 1.4, 2.0];

/// What a danger is to a text that would hide it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// An obstruction, wreck or rock, with its symbol or depth.
    Hazard,
    Sounding,
    /// A pile, dolphin or mooring post.
    Pile,
}

impl Kind {
    /// The kind of what is in the tile layer `class`; `None` when a text may cover it, or the client sees to that.
    pub(crate) fn of(class: &str) -> Option<Kind> {
        match class {
            "OBSTRN" | "UWTROC" | "WRECKS" => Some(Kind::Hazard),
            "SOUNDG" => Some(Kind::Sounding),
            "PILPNT" | "MORFAC" => Some(Kind::Pile),
            _ => None,
        }
    }
}

/// How many dangers a text hides, by their weight: the fewer the better.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Hidden {
    pub(crate) hazards: usize,
    pub(crate) soundings: usize,
    pub(crate) piles: usize,
}

/// The dangers around a tile, each with its chart and its place in the pixels of the world.
#[derive(Default)]
pub(crate) struct Dangers(Vec<(Danger, Coord)>);

/// Reads the dangers up to `reach` screen pixels around tile `t`. `deepest` is the depth in meters down to which the
/// soundings are among them; without it there are none.
///
/// # Errors
///
/// Returns [`TileError`] when the query fails.
pub(crate) async fn read(
    db: &Db,
    t: TileXyz,
    reach: f64,
    deepest: Option<f64>,
    include_restricted: bool,
) -> Result<Dangers, TileError> {
    let reach = (reach * PIXELS) as i32;
    let around = TILE_SYSTEM.create_tile_clip_polygon(t.x, t.y, t.z, reach);
    let Some(window) = envelope(&Geometry::Polygon(around)) else {
        return Ok(Dangers::default());
    };
    let query = WholeFeatureQuery {
        layers: match deepest {
            Some(_) => &SYMBOLS_AND_SOUNDINGS,
            None => &SYMBOLS,
        },
        zoom: t.z as i32,
        include_restricted,
    };
    let found = db
        .find_dangers(window, query, deepest.unwrap_or_default())
        .await?;
    Ok(Dangers::new(found, t.z))
}

impl Dangers {
    pub(crate) fn new(found: Vec<Danger>, z: u32) -> Dangers {
        let middle = |danger: &Danger| {
            let bounds = envelope(&to_world(&danger.bounds.to_polygon().into(), z))?;
            let size = bounds.width().max(bounds.height()) / PIXELS;
            (size <= LARGEST).then(|| bounds.center())
        };
        let placed = |danger: Danger| middle(&danger).map(|at| (danger, at));
        Dangers(found.into_iter().filter_map(placed).collect())
    }

    /// Leaves out those that a chart over their own covers. `charts` are the names of the charts with their areas, the
    /// one that is drawn over all others first.
    pub(crate) fn seen(&self, charts: &[(&str, Option<&(Rect, MultiPolygon)>)]) -> Seen {
        let is_seen = |danger: &Danger| {
            let at = Point(danger.bounds.center());
            let over = charts.iter().take_while(|(name, _)| *name != danger.chart);
            over.filter_map(|(_, area)| *area)
                .all(|(bounds, area)| !bounds.contains(&at) || !area.contains(&at))
        };
        let seen = self.0.iter().filter(|(danger, _)| is_seen(danger));
        Seen(
            seen.filter_map(|(d, at)| Some((*at, Kind::of(&d.layer)?)))
                .collect(),
        )
    }
}

/// The dangers that are drawn, in the pixels of the world.
#[derive(Default)]
pub(crate) struct Seen(Vec<(Coord, Kind)>);

impl Seen {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn add(&mut self, at: Coord, kind: Kind) {
        self.0.push((at, kind));
    }

    /// Those within `reach` screen pixels each way of `at`.
    pub(crate) fn near(&self, at: Coord, reach: f64) -> Seen {
        let is_near = |c: Coord| {
            let away = (c - at) / PIXELS;
            away.x.abs() <= reach && away.y.abs() <= reach
        };
        let near = self.0.iter().filter(|(c, _)| is_near(*c));
        Seen(near.copied().collect())
    }

    /// What a text at `at` hides that takes up `text` from its zoom on until the next one, when it is shown `late`
    /// zooms after the tile's. `half` is that of the size of each danger: [`DEPTH`] or [`SYMBOL`].
    pub(crate) fn under(&self, text: TextBox, at: Coord, late: u32, half: [f64; 2]) -> Hidden {
        let mut hidden = Hidden::default();
        for (danger, kind) in &self.0 {
            let away = (*danger - at) / PIXELS * f64::from(1_u32 << late);
            if SCALES.iter().any(|scale| meets(text, away * *scale, half)) {
                match kind {
                    Kind::Hazard => hidden.hazards += 1,
                    Kind::Sounding => hidden.soundings += 1,
                    Kind::Pile => hidden.piles += 1,
                }
            }
        }
        hidden
    }

    /// The boxes of the dangers with a symbol, in the pixels of tile `t`.
    pub(crate) fn boxes(&self, t: TileXyz) -> Vec<Rect> {
        let half = coord! { x: SYMBOL[0], y: SYMBOL[1] } * PIXELS;
        let corner = corner(t);
        let symbols = self.0.iter().filter(|(_, kind)| *kind != Kind::Sounding);
        symbols
            .map(|(at, _)| Rect::new(*at - corner - half, *at - corner + half))
            .collect()
    }
}

/// The top left of tile `t` in the pixels of the world.
pub(crate) fn corner(t: TileXyz) -> Coord {
    let tile = coord! { x: t.x as f64, y: t.y as f64 };
    tile * TILE_SYSTEM.tile_size() as f64
}

/// Whether a danger `away` from the place of `text`, in screen pixels, that is `half` as wide and high, meets it.
fn meets(text: TextBox, away: Coord, half: [f64; 2]) -> bool {
    text.from[0] - half[0] < away.x
        && away.x < text.to[0] + half[0]
        && text.from[1] - half[1] < away.y
        && away.y < text.to[1] + half[1]
}

#[cfg(test)]
mod tests {
    use super::*;

    const Z: u32 = 14;

    fn danger(chart: &str, layer: &str, size: f64) -> Danger {
        // A screen pixel at zoom 14 and the equator.
        let half = size / 2.0 * 360.0 / 16384.0 / 512.0;
        Danger {
            chart: chart.into(),
            layer: layer.into(),
            bounds: Rect::new((-half, -half), (half, half)),
        }
    }

    #[test]
    fn a_chart_hides_the_dangers_of_those_under_it() {
        let area = |from: f64, to: f64| {
            let bounds = Rect::new((from, -1.0), (to, 1.0));
            (bounds, MultiPolygon(vec![bounds.to_polygon()]))
        };
        let (large, small) = (area(-1.0, 1.0), area(-9.0, 9.0));
        let charts = [("LARGE", Some(&large)), ("SMALL", Some(&small))];
        let count = |found: Vec<Danger>| Dangers::new(found, Z).seen(&charts).0.len();
        assert_eq!(count(vec![danger("LARGE", "OBSTRN", 0.0)]), 1);
        assert_eq!(count(vec![danger("SMALL", "OBSTRN", 0.0)]), 0);
        let away = area(2.0, 3.0);
        let charts = [("LARGE", Some(&away)), ("SMALL", Some(&small))];
        let found = Dangers::new(vec![danger("SMALL", "WRECKS", 40.0)], Z);
        assert_eq!(found.seen(&charts).0.len(), 1);
        // Nobody knows where the client puts the symbol of a large one.
        assert!(
            Dangers::new(vec![danger("SMALL", "WRECKS", 80.0)], Z)
                .0
                .is_empty()
        );
    }

    /// A text hides what it meets at any zoom until the next one, at which all is twice as far away.
    #[test]
    fn a_text_hides_what_it_covers() {
        let text = TextBox {
            from: [10.0, -8.0],
            to: [60.0, 8.0],
        };
        let origin = coord! { x: 0.0, y: 0.0 };
        let under = |x: f64, late| {
            let mut seen = Seen::default();
            seen.add(coord! { x: x * PIXELS, y: 0.0 }, Kind::Pile);
            seen.under(text, origin, late, SYMBOL).piles
        };
        assert_eq!(
            [0.0, 1.5, 30.0, 67.0, 69.0].map(|x| under(x, 0)),
            [0, 1, 1, 1, 0]
        );
        // One that the text does not meet at first, and does when the map is closer.
        assert_eq!((under(1.5, 0), under(40.0, 1)), (1, 0));
        let mut all = Seen::default();
        for class in ["UWTROC", "SOUNDG", "MORFAC", "BOYLAT"] {
            if let Some(kind) = Kind::of(class) {
                all.add(coord! { x: 30.0 * PIXELS, y: 0.0 }, kind);
            }
        }
        let expected = Hidden {
            hazards: 1,
            soundings: 1,
            piles: 1,
        };
        assert_eq!(all.under(text, origin, 0, DEPTH), expected);
        assert!(all.near(origin, 20.0).is_empty());
    }
}
