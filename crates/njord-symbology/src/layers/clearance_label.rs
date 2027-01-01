//! Vertical and horizontal clearance labels — CHBLK on a CHWHT halo, per
//! the S-52 presentation library's `TE('clr %4.1lf','VERCLR',3,1,2,'15110',1,1,CHBLK,11)`.
//!
//! Split out of the object-class layerables (as `LndareLabel` is from `Lndare`) so the labels
//! can be registered separately, late in the draw order — clearance is text group 11 and
//! display-base in S-52, so it has to sit above the buoys, obstructions and area symbology that
//! the bridge itself is drawn among. One instance is registered per object class whose
//! presentation library lookup carries a `clr` instruction (BRIDGE, CBLOHD, CONVYR, CRANES,
//! GATCON), plus PIPOHD, under the key `<CLASS>_CLEARANCE`.
//!
//! The label text is composed by style expressions off the raw S-57 attributes, which reach the
//! tile as doubles, rather than being pre-rendered into the tile as strings. That keeps tiles
//! unit-agnostic — the same tile serves feet and metres — and keeps four strings per feature out
//! of every tile.
//!
//! Units follow the depth preference; fathoms are meaningless for a height, and fathom charts are
//! imperial anyway, so anything but metres renders feet.
//!
//! The labels of lines and areas are drawn at the points the tile encoder places for them
//! ([`label`](mod@crate::layers::label)). The layers here draw those of point objects, and of lines and
//! areas in a region archive from before those points.

use crate::layers::label::unplaced;
use crate::layers::prelude::*;

/// The classes with a clearance, each of which has a [`ClearanceLabel`].
pub const CLASSES: [&str; 6] = ["BRIDGE", "CBLOHD", "PIPOHD", "CONVYR", "CRANES", "GATCON"];

/// Marks a BRIDGE whose CATBRG is an opening type, so the style knows to read VERCCL/VERCOP rather
/// than VERCLR. S-52 makes that choice through the presentation library's lookup table, which is
/// keyed on CATBRG; the style can't make it itself because CATBRG is a list attribute and GDAL
/// flattens it to the literal string `["5"]` on the way into the tile.
pub const OPENING_BRIDGE: &str = "_OPBR";

/// `ChartFeature.openingBridge()`.
pub fn opening_bridge(feature: &mut ChartFeature) {
    feature.props.insert(OPENING_BRIDGE.into(), true.into());
}

const FEET_PER_METER: f64 = 3.28084;
pub(crate) const TEXT_SIZE: f32 = 14.0;

#[derive(Clone, Debug)]
pub struct ClearanceLabel {
    pub object_class: String,
}

impl ClearanceLabel {
    pub fn new(object_class: impl Into<String>) -> Self {
        ClearanceLabel {
            object_class: object_class.into(),
        }
    }

    /// The registration key, `<CLASS>_CLEARANCE`.
    pub fn key(&self) -> String {
        format!("{}_CLEARANCE", self.object_class)
    }
}

impl Layerable for ClearanceLabel {
    fn source_layer(&self) -> Option<&str> {
        Some(&self.object_class)
    }

    /// Unfiltered by geometry type and placed as a point, so the text is upright, as the
    /// presentation library's screen-aligned `TE()` is. For a line or area that the encoder has not
    /// labeled this is only an approximation: MapLibre puts the text at the first point of a line in
    /// each tile, and in the roomiest spot of an area in each tile.
    ///
    /// The two labels anchor away from each other vertically rather than using fixed offsets, so
    /// an opening bridge's two-line `clr cl` / `clr op` label grows upward without running into
    /// `hor clr` below it. The x offset mirrors the presentation library's `XOFFS=1` — one text
    /// body right of the symbol.
    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        let one = |id: &str, text: Value, text_anchor: Anchor, y: f32| {
            let layer = label(b, format!("{}_{id}", b.key), text);
            unplaced(Layer {
                layout: layer.layout.map(|layout| Layout {
                    text_anchor: Some(text_anchor),
                    text_justify: Some(TextJustify::Left),
                    text_offset: Some(Offset::Coord(1.2, y).property()),
                    ..layout
                }),
                ..layer
            })
        };
        vec![
            one("vertical", vertical_text(b.depth), Anchor::BottomLeft, -0.3),
            one("horizontal", horizontal_text(b.depth), Anchor::TopLeft, 0.3),
        ]
    }
}

/// A layer that draws a clearance as `text`, wherever the caller puts it beside its place.
pub(crate) fn label(b: &LayerBuilder, id: String, text: Value) -> Layer {
    Layer {
        layout: Some(Layout {
            text_font: Some(vec![Font::RobotoBold]),
            text_field: Some(text),
            text_size: Some(TEXT_SIZE),
            // Zeroed so the default 2px collision buffer doesn't bridge the intentional gap
            // between the vertical and horizontal labels and drop one of the pair.
            text_padding: Some(0.0),
            symbol_placement: Some(Placement::Point),
            ..Default::default()
        }),
        paint: Some(b.label_paint(Color::SNDG2, Color::DEPDW)),
        ..b.layer(id, LayerType::Symbol)
    }
}

/// The vertical clearances that [`vertical_text`] writes for an object, the same string for the same
/// text; `None` when it writes nothing.
pub fn vertical(props: &JsonObject) -> Option<String> {
    let opening = props.contains_key(OPENING_BRIDGE);
    clearances(props, &["VERCCL", "VERCOP"])
        .filter(|_| opening)
        .or_else(|| clearances(props, &["VERCLR", "VERCSA"]))
}

/// The lowest number in [`vertical_text`], in meters, by which the clearances are put in order. An opening bridge goes
/// by its closed clearance, and one that states only its open clearance is after all the others.
pub(crate) fn lowest() -> Value {
    let opening = json!(["has", OPENING_BRIDGE]);
    json!([
        "case",
        ["all", opening, present("VERCCL")],
        ["get", "VERCCL"],
        ["all", opening, present("VERCOP")],
        ["+", 10_000, ["get", "VERCOP"]],
        ["all", present("VERCLR"), present("VERCSA")],
        ["min", ["get", "VERCLR"], ["get", "VERCSA"]],
        present("VERCLR"),
        ["get", "VERCLR"],
        present("VERCSA"),
        ["get", "VERCSA"],
        20_000,
    ])
}

/// As [`vertical`], for [`horizontal_text`].
pub fn horizontal(props: &JsonObject) -> Option<String> {
    clearances(props, &["HORCLR"])
}

fn clearances(props: &JsonObject, keys: &[&str]) -> Option<String> {
    let stated: Vec<String> = keys
        .iter()
        .filter_map(|key| Some((key, stated(props, key)?)))
        .map(|(key, value)| format!("{key} {value}"))
        .collect();
    (!stated.is_empty()).then(|| stated.join(" "))
}

fn stated(props: &JsonObject, key: &str) -> Option<f64> {
    double_value(props, key).filter(|v| *v > 0.0)
}

/// The lines of [`vertical_text`]: the words of each and the attribute after them.
fn vertical_lines(props: &JsonObject) -> Vec<(&'static str, f64)> {
    let lines = |of: [(&'static str, &str); 2]| -> Vec<(&'static str, f64)> {
        let stated = |(words, key): (&'static str, &str)| Some((words, stated(props, key)?));
        of.into_iter().filter_map(stated).collect()
    };
    let opening = lines([("clr cl ", "VERCCL"), ("clr op ", "VERCOP")]);
    if props.contains_key(OPENING_BRIDGE) && !opening.is_empty() {
        return opening;
    }
    lines([("clr ", "VERCLR"), ("sf clr ", "VERCSA")])
}

/// The vertical clearance in meters by which the one of two objects is lower: what [`lowest`] answers in a style.
pub fn vertical_order(props: &JsonObject) -> Option<f64> {
    let lines = vertical_lines(props);
    let of = |(words, value): &(&str, f64)| match *words {
        "clr op " => 10_000.0 + value,
        _ => *value,
    };
    lines.iter().map(of).min_by(f64::total_cmp)
}

/// As [`vertical_order`], for a horizontal clearance.
pub fn horizontal_order(props: &JsonObject) -> Option<f64> {
    stated(props, "HORCLR")
}

/// The width and height in screen pixels of [`vertical_text`], in the wider of the two units; about, as the encoder
/// has no font.
pub fn vertical_size(props: &JsonObject) -> [f64; 2] {
    size(&vertical_lines(props))
}

/// As [`vertical_size`], for [`horizontal_text`].
pub fn horizontal_size(props: &JsonObject) -> [f64; 2] {
    let line = stated(props, "HORCLR").map(|v| ("hor clr ", v));
    size(line.as_slice())
}

fn size(lines: &[(&str, f64)]) -> [f64; 2] {
    let em = f64::from(TEXT_SIZE);
    let width = |text: &str| text.chars().map(ems).sum::<f64>();
    let widest = lines.iter().map(|(words, value)| {
        let feet = width(&format!("{:.0}ft", value * FEET_PER_METER));
        width(words) + feet.max(width(&format!("{value:.1}m")))
    });
    let widest = widest.fold(0.0, f64::max);
    [widest * em, lines.len() as f64 * 1.2 * em]
}

/// The width in ems of a character of a clearance in Roboto Bold, rounded up.
fn ems(character: char) -> f64 {
    match character {
        'l' | ' ' => 0.27,
        '.' => 0.3,
        'f' | 't' | 'r' => 0.37,
        'c' | 's' => 0.53,
        'm' => 0.88,
        _ => 0.58,
    }
}

/// An opening bridge carries a closed and/or an open clearance; everything else carries a
/// VERCLR and/or a VERCSA (safe clearance, `TE('sf clr %4.1lf','VERCSA',...)` - S-52 has lookups
/// for it on CBLOHD, and lists it for BRIDGE in text group 11). An opening bridge encoding
/// neither (which happens in real NOAA data) falls through to the VERCLR/VERCSA branches.
pub(crate) fn vertical_text(depth: Depth) -> Value {
    let opening = json!(["has", OPENING_BRIDGE]);
    json!([
        "case",
        ["all", opening, present("VERCCL"), present("VERCOP")],
        [
            "concat",
            "clr cl ",
            clearance("VERCCL", depth),
            "\n",
            "clr op ",
            clearance("VERCOP", depth)
        ],
        ["all", opening, present("VERCCL")],
        ["concat", "clr cl ", clearance("VERCCL", depth)],
        ["all", opening, present("VERCOP")],
        ["concat", "clr op ", clearance("VERCOP", depth)],
        ["all", present("VERCLR"), present("VERCSA")],
        [
            "concat",
            "clr ",
            clearance("VERCLR", depth),
            "\n",
            "sf clr ",
            clearance("VERCSA", depth)
        ],
        present("VERCLR"),
        ["concat", "clr ", clearance("VERCLR", depth)],
        present("VERCSA"),
        ["concat", "sf clr ", clearance("VERCSA", depth)],
        "",
    ])
}

/// Not rendered by S-52 at all — horizontal clearance is a njord addition.
pub(crate) fn horizontal_text(depth: Depth) -> Value {
    json!([
        "case",
        present("HORCLR"),
        ["concat", "hor clr ", clearance("HORCLR", depth)],
        "",
    ])
}

/// `has` alone isn't enough — the tile encoder only drops a "0" for enumerated attributes, and
/// these are floats, so a zero clearance would reach the tile and render as `clr 0.0m`. `all`
/// short-circuits, so `>` never sees a missing property.
fn present(key: &str) -> Value {
    json!(["all", ["has", key], [">", ["get", key], 0]])
}

/// Metres keep S-52's `%4.1lf` — one fraction digit, so 17 reads as `17.0`, which needs
/// `number-format`'s min-fraction-digits. Feet are whole and use `round`/`to-string` instead,
/// specifically to dodge `number-format`'s digit grouping: horizontal clearances routinely run
/// past 1000 ft (the Tacoma Narrows is 2737) and `hor clr 2,737ft` is not wanted.
///
/// That leaves one asymmetry: a horizontal clearance of 1000 m or more would group, as
/// `hor clr 1,234.5m`. There is no way to turn grouping off in the style spec, and no span in
/// NOAA's data comes close, so it is left rather than hand-rolling decimal assembly out of
/// floor/%/concat.
fn clearance(key: &str, depth: Depth) -> Value {
    match depth {
        Depth::Meters => json!([
            "concat",
            [
                "number-format",
                ["get", key],
                {"locale": "en-US", "min-fraction-digits": 1, "max-fraction-digits": 1}
            ],
            "m",
        ]),
        Depth::Feet | Depth::Fathoms => json!([
            "concat",
            ["to-string", ["round", ["*", ["get", key], FEET_PER_METER]]],
            "ft",
        ]),
    }
}
