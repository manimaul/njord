//! S-52 text group 21, "names for position reporting" - `LtV`, `Prod` and `Plt` with the
//! `OBJNAM` of light vessels, offshore platforms and pilot boarding places, and a plain
//! `TX(OBJNAM,...)` / `TX(INFORM,...)` on bridges and distance marks.
//!
//! Buoys, light floats, beacons and daymarks are left out to keep the chart uncluttered, although
//! their S-52 lookups carry `TE('by %s','OBJNAM',...)` or `TE('bn %s','OBJNAM',...)`. S-52 makes
//! group 21 "Other text", which a mariner may turn off (PresLib 4.0 Part I §14.4 and §14.5). Their
//! `OBJNAM` is still in the tile, so a chart query shows it.
//!
//! Split out of the object-class layerables (as `ClearanceLabel` is) so the names can be
//! registered once, after every mark symbol. Registered under the key `<CLASS>_NAME`.
//!
//! Like `ClearanceLabel`, the text is composed by a style expression off the raw attribute, so
//! nothing is added to the tile, and the layer is unfiltered by geometry type and point placed, so
//! an area (OFSPLF, PILBOP) or line (BRIDGE) gets one upright label at its centre.

use crate::layers::prelude::*;

#[derive(Clone, Debug)]
pub struct NameLabel {
    pub object_class: String,
    /// The `TE` format's text before `%s`, or `None` for a bare `TX`.
    pub prefix: Option<String>,
    pub placement: NamePlacement,
    pub attribute: String,
}

impl NameLabel {
    pub fn new(object_class: &str, prefix: Option<&str>, placement: NamePlacement) -> Self {
        NameLabel {
            object_class: object_class.to_owned(),
            prefix: prefix.map(str::to_owned),
            placement,
            attribute: "OBJNAM".to_owned(),
        }
    }

    /// The registration key, `<CLASS>_NAME`.
    pub fn key(&self) -> String {
        format!("{}_NAME", self.object_class)
    }

    /// Registered after all of the mark symbols, see `StandardLayers`.
    pub fn all() -> Vec<NameLabel> {
        vec![
            NameLabel::new("LITVES", Some("LtV"), NamePlacement::UpperLeft),
            NameLabel::new("OFSPLF", Some("Prod"), NamePlacement::UpperRight),
            NameLabel::new("PILBOP", Some("Plt"), NamePlacement::UpperRight),
            NameLabel::new("BRIDGE", None, NamePlacement::Left),
            NameLabel {
                attribute: "INFORM".to_owned(),
                ..NameLabel::new("DISMAR", None, NamePlacement::DistanceMark)
            },
        ]
    }

    fn text(&self) -> Value {
        let attribute = &self.attribute;
        match &self.prefix {
            None => json!(["get", attribute]),
            Some(prefix) => json!([
                "case",
                ["has", attribute],
                [
                    "concat",
                    format!("{prefix} "),
                    ["to-string", ["get", attribute]]
                ],
                "",
            ]),
        }
    }
}

impl Layerable for NameLabel {
    fn source_layer(&self) -> Option<&str> {
        Some(&self.object_class)
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        let (anchor, justify, offset) = self.placement.layout();
        vec![Layer {
            layout: Some(Layout {
                text_font: Some(vec![Font::RobotoBold]),
                text_anchor: Some(anchor),
                text_justify: Some(justify),
                text_field: Some(self.text()),
                text_offset: Some(offset.property()),
                text_size: Some(14.0),
                symbol_placement: Some(Placement::Point),
                ..Default::default()
            }),
            paint: Some(b.label_paint(Color::SNDG2, Color::DEPDW)),
            ..b.layer(b.key, LayerType::Symbol)
        }]
    }
}

/// The presentation library's `TE`/`TX` justification and offset, where offsets are in text body
/// units (positive y is down, as in MapLibre). One body is taken as 1.2 em, as in `ClearanceLabel`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NamePlacement {
    /// `HJUST=2 (right), VJUST=1 (bottom), XOFFS=-1, YOFFS=-1` - LITVES.
    UpperLeft,
    /// `HJUST=3 (left), VJUST=1 (bottom), XOFFS=1, YOFFS=-1` - OFSPLF, PILBOP.
    UpperRight,
    /// BRIDGE's `TX(OBJNAM,3,1,2,'15110',1,0,...)` is the same spot as its `clr` text, which
    /// `ClearanceLabel` already occupies and grows upward from, so the name goes to the left of
    /// the bridge instead.
    Left,
    /// `HJUST=2 (right), VJUST=1 (bottom), XOFFS=2, YOFFS=0` - DISMAR.
    DistanceMark,
}

impl NamePlacement {
    fn layout(self) -> (Anchor, TextJustify, Offset) {
        match self {
            NamePlacement::UpperLeft => (
                Anchor::BottomRight,
                TextJustify::Right,
                Offset::Coord(-1.2, -1.2),
            ),
            NamePlacement::UpperRight => (
                Anchor::BottomLeft,
                TextJustify::Left,
                Offset::Coord(1.2, -1.2),
            ),
            NamePlacement::Left => (Anchor::Right, TextJustify::Right, Offset::Coord(-1.2, 0.0)),
            NamePlacement::DistanceMark => (
                Anchor::BottomRight,
                TextJustify::Right,
                Offset::Coord(2.4, 0.0),
            ),
        }
    }
}
