//! Sounding SOUNDG
//! Geometric primitives: Point
//!
//! Set Attribute_A:     EXPSOU; NOBJNM; OBJNAM; QUASOU; (?)SOUACC; STATUS; (?)TECSOU; VERDAT;
//! Set Attribute_B:     INFORM; NINFOM; NTXTDS; SCAMAX; SCAMIN; TXTDSC;
//! Set Attribute_C:     RECDAT; RECIND; SORDAT; SORIND;
//!
//! Definition:
//! A measured water depth or spot which has been reduced to a vertical datum (may be a drying height).
//! References
//! INT 1:    II 10-15;
//! S-4:    403.1; 410; 412-412.4; 413.1; 417.3;
//! Remarks:
//! The value of the sounding is encoded in the 3-D Coordinate field of the Spatial Record Structure (see S-57 Part 3).
//! Drying heights (drying soundings) are indicated by a negative value.
//! Distinction:
//! depth area; wreck; underwater/awash rock; obstruction;
//!
//! S-52 PresLib `SNDFRM03` draws a depth at or below the safety depth in the conspicuous SNDG2 and
//! a deeper one in grey SNDG1. The labels come in three bands ([`DepthBand`]) that also decide which
//! labels a crowded chart keeps: labels never overlap, and the shallower depth wins. S-52's own
//! thinning is SCAMIN, which the tiles already honor; the rest is njord's, and hides only labels, never
//! data (`docs/SOUNDING_DECLUTTER.md`).
//!
//! Drying heights: the depth parts in the tile are negative, so every text field renders `abs` of its
//! part - the digits are drawn positive, never with a minus sign - in the shallow band, with the
//! SOUNDSA1 underline fitted to the label with icon-text-fit.
//!
//! The text layers here are `pub` because the depths over hazards
//! ([`hazard`](crate::layers::hazard)) reuse them.

use crate::SymbologyConfig;
use crate::layers::prelude::*;

const TEXT_SIZE: f32 = 16.0;

/// The size of the tenths (or feet, after fathoms) relative to the whole number.
const SUBSCRIPT_SCALE: f64 = 0.75;

/// The digits 0 to 9 lowered: glyphs `fonts/subscript_digits.py` adds to Roboto Bold. They are the
/// font's work because MapLibre Native can shrink part of a label but not lower it, and "5.4" with
/// both digits on one line reads as 54.
const SUBSCRIPT_DIGITS: [&str; 10] = ["₀", "₁", "₂", "₃", "₄", "₅", "₆", "₇", "₈", "₉"];

/// The soundings deeper than the safety depth. [`SoundgShallow`] draws the others.
#[derive(Clone, Copy, Debug, Default)]
pub struct Soundg;

impl Layerable for Soundg {
    fn pre_tile_encode(&self, feature: &mut ChartFeature, _cx: &Context) {
        if let Some(meters) = double_value(&feature.props, "METERS") {
            add_sounding_conversions(&mut feature.props, meters);
        }
    }

    /// MapLibre places the last layer's labels first, so medium depths win over deep ones.
    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![
            text_layer(b, DepthBand::Deep, filters::eq_type_point(), Some(16.0)),
            text_layer(b, DepthBand::Medium, filters::eq_type_point(), Some(8.0)),
        ]
    }
}

/// The soundings at or below the safety depth, registered apart from [`Soundg`] and late, so that
/// their labels are placed before light descriptions, names and every deeper depth. Only a shallower
/// sounding or a clearance label can hide one.
#[derive(Clone, Copy, Debug, Default)]
pub struct SoundgShallow;

impl Layerable for SoundgShallow {
    fn source_layer(&self) -> Option<&str> {
        Some("SOUNDG")
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![text_layer(
            b,
            DepthBand::Shallow,
            filters::eq_type_point(),
            None,
        )]
    }
}

/// Which depths a label layer draws. Every depth is in exactly one band.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DepthBand {
    /// At or below the safety depth, drying heights included.
    Shallow,
    /// Deeper than the safety depth and shallower than the deep depth.
    Medium,
    /// The deep depth and deeper, drawn as a whole number.
    Deep,
}

impl DepthBand {
    /// The band's depths, as a filter on the METERS prop, on features `geometry` lets through. A
    /// feature without the prop is in no band.
    fn filter(self, config: &SymbologyConfig, geometry: Value) -> Value {
        let safety = float_json(config.safety_depth);
        // A deep depth configured below the safety depth must not claim a dangerous sounding.
        let deep = float_json(config.deep_depth.max(config.safety_depth));
        match self {
            DepthBand::Shallow => json!([filters::ALL, geometry, ["<=", "METERS", safety]]),
            DepthBand::Medium => json!([
                filters::ALL,
                geometry,
                [">", "METERS", safety],
                ["<", "METERS", deep]
            ]),
            DepthBand::Deep => json!([
                filters::ALL,
                geometry,
                [">", "METERS", safety],
                [">=", "METERS", deep]
            ]),
        }
    }

    fn id(self) -> &'static str {
        match self {
            DepthBand::Shallow => "shallow",
            DepthBand::Medium => "medium",
            DepthBand::Deep => "deep",
        }
    }

    fn color(self) -> Color {
        match self {
            DepthBand::Shallow => Color::SNDG2,
            DepthBand::Medium | DepthBand::Deep => Color::SNDG1,
        }
    }
}

/// One band's depth labels in the builder's depth unit, `<class>_<unit>_<band>`.
///
/// Labels are placed in ascending METERS, across tiles too, so within the band the shallower of two
/// that collide is the one that shows. `geometry` filters the geometry types that are labeled; an
/// area gets one label, inside it. `padding` is the clear space in pixels a label keeps around
/// it (MapLibre's default of 2 when `None`): the wider, the fewer labels.
///
/// The whole number and its fraction are one label, so that collisions can neither hide half a depth
/// nor let the fraction of a deeper one win.
pub fn text_layer(
    b: &LayerBuilder,
    band: DepthBand,
    geometry: Value,
    padding: Option<f32>,
) -> Layer {
    let (unit, whole, fraction) = match b.depth {
        Depth::Fathoms => ("fathoms", "FATHOMS", Some("FATHOMS_FT")),
        Depth::Meters => ("meters", "METERS_W", Some("METERS_T")),
        Depth::Feet => ("feet", "FEET", None),
    };
    let text = match fraction.filter(|_| band != DepthBand::Deep) {
        Some(fraction) => json!([
            "format",
            abs_text(whole),
            {},
            subscript_text(fraction),
            {"font-scale": SUBSCRIPT_SCALE},
        ]),
        None => abs_text(whole),
    };
    let layout = Layout {
        text_font: Some(vec![Font::RobotoBold]),
        text_anchor: Some(Anchor::Center),
        text_justify: Some(TextJustify::Center),
        text_field: Some(text),
        text_allow_overlap: Some(false),
        text_ignore_placement: Some(false),
        text_size: Some(TEXT_SIZE),
        text_padding: padding,
        symbol_placement: Some(Placement::Point),
        symbol_sort_key: Some(json!(["get", "METERS"])),
        ..Default::default()
    };
    Layer {
        filter: Some(band.filter(b.config(), geometry)),
        layout: Some(match band {
            DepthBand::Shallow => drying_underline(layout),
            DepthBand::Medium | DepthBand::Deep => layout,
        }),
        paint: Some(b.label_paint(band.color(), Color::DEPDW)),
        ..b.layer(
            format!("{}_{unit}_{}", b.source_layer, band.id()),
            LayerType::Symbol,
        )
    }
}

/// As [`text_layer`], in the middle of each line, `<class>_<unit>_<band>_line`.
///
/// The label is upright on the screen, whichever way the line runs. A line shorter than its label gets
/// none until the user zooms in.
pub fn line_text_layer(b: &LayerBuilder, band: DepthBand) -> Layer {
    let layer = text_layer(b, band, filters::eq_type_line_string(), None);
    Layer {
        id: format!("{}_line", layer.id),
        layout: layer.layout.map(|layout| Layout {
            symbol_placement: Some(Placement::LineCenter),
            text_rotation_alignment: Some(IconRotationAlignment::Viewport),
            icon_rotation_alignment: Some(IconRotationAlignment::Viewport),
            // Upright text does not bend with the line, so no bend may hide it.
            text_max_angle: Some(180.0),
            ..layout
        }),
        ..layer
    }
}

/// The magnitude of a depth part - drying heights are stored negative and drawn without a sign.
fn abs_text(key: &str) -> Value {
    json!(["to-string", ["abs", ["get", key]]])
}

/// The magnitude of a one-digit depth part as a lowered digit, nothing for 0.
fn subscript_text(key: &str) -> Value {
    json!([
        "case",
        ["==", ["get", key], 0],
        "",
        ["at", ["abs", ["get", key]], ["literal", SUBSCRIPT_DIGITS]],
    ])
}

/// S-52 SOUNDSA1, the drying-height underline, only for negative soundings. An empty image name
/// resolves to no icon. The sprite is stretchable (see sprites/create_sheet.py) and fitted to the
/// text box with `icon-text-fit`; the bottom padding keeps the line clear of the text halo.
///
/// The icon takes no part in collision detection (`icon-allow-overlap` and
/// `icon-ignore-placement`), so the symbol places on its text alone and the underline shows exactly
/// when the digits do.
fn drying_underline(layout: Layout) -> Layout {
    Layout {
        icon_image: Some(json!([
            "case",
            ["<", ["get", "METERS"], 0],
            Sprite::SOUNDSA1.as_str(),
            ""
        ])),
        icon_text_fit: Some(IconTextFit::Both),
        icon_text_fit_padding: Some(vec![0.0, 0.0, 3.0, 0.0]),
        icon_allow_overlap: Some(true),
        icon_ignore_placement: Some(true),
        ..layout
    }
}
