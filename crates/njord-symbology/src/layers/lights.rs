//! Geometry Primitives: Point
//!
//! Object: Light
//!
//! Acronym: LIGHTS
//!
//! Code: 75

use crate::layers::light_description::LightDescription;
use crate::layers::prelude::*;

/// The rotation of a directional light's flare, in degrees from true north.
const FLARE_ROTATION: &str = "FR";
/// The bearing of a directional light as text, `045 deg`.
const BEARING_LABEL: &str = "_LB";
/// The light description text before the height (see [`LightDescription`]).
pub const DESCRIPTION_HEAD: &str = "_LDH";
/// The light description text after the height.
pub const DESCRIPTION_TAIL: &str = "_LDT";
const FEET_PER_METER: f64 = 3.28084;

#[derive(Clone, Copy, Debug, Default)]
pub struct Lights;

impl Layerable for Lights {
    /// Follows S-52's `LIGHTS06` (Presentation Library 4.0, Part I, §13.2.4). `SY` and `LC` are the flare
    /// and its color, and `SI` the name of the sector icon that clients draw on demand
    /// ([`build_sector_svg`](crate::build_sector_svg)): it carries the bearings and every theme's colors.
    ///
    /// - Floodlights, strip lights and spotlights have a symbol of their own and nothing else.
    /// - A light with a sector has its arc. Where the light is obscured or faint (LITVIS) the arc has the
    ///   color of the sector's legs, which tells the client to dash it.
    /// - A light without a sector has its description, and an arc all around when it is a major light.
    ///   The lights that are no aid to navigation at sea (aero and air obstruction), and Morse lights, never
    ///   get that arc.
    /// - The flare of a directional light points to where the light is seen, with its bearing. S-52 also
    ///   draws a dashed line as long as the light's range, and a question mark for one without a bearing,
    ///   which here keeps the ordinary flare.
    fn pre_tile_encode(&self, feature: &mut ChartFeature, cx: &Context) {
        let categories = int_values(&feature.props, "CATLIT");
        let is = |values: &[i32]| categories.iter().any(|c| values.contains(c));
        if is(&[FLOODLIGHT, SPOTLIGHT]) {
            feature.point_symbol(Sprite::LIGHTS82);
            return;
        }
        if is(&[STRIP_LIGHT]) {
            feature.point_symbol(Sprite::LIGHTS81);
            return;
        }
        let (flare, light_color) = flare(&Colour::of(&feature.props));
        feature.point_symbol(flare);
        feature.line_color(light_color);

        // ORIENT is the bearing from seaward, so the light is seen in the opposite direction.
        let bearing =
            double_value(&feature.props, "ORIENT").filter(|_| is(&[DIRECTIONAL, MOIRE_EFFECT]));
        if let Some(bearing) = bearing {
            feature
                .props
                .insert(BEARING_LABEL.into(), format!("{bearing:03.0} deg").into());
        }

        let radius = match light_color {
            Color::LITRD => 68,
            Color::LITGN => 74,
            _ => 80,
        };
        if let Some((sectr1, sectr2)) = sector(&feature.props) {
            let obscured = int_values(&feature.props, "LITVIS")
                .iter()
                .any(|v| matches!(v, 3 | 7 | 8));
            let color = if obscured { Color::CHBLK } else { light_color };
            let icon = sector_icon(cx, sectr1, sectr2, color, radius);
            feature.props.insert("SI".into(), icon.into());
            // "The LITDSN text string is not used for sector lights because it would cause clatter".
            return;
        }
        let major = double_value(&feature.props, "VALNMR").is_some_and(|v| v >= 10.0)
            && !is(&[AERO_LIGHT, AIR_OBSTRUCTION_LIGHT])
            && int_value(&feature.props, "LITCHR") != Some(MORSE);
        if major {
            let icon = sector_icon(cx, 0.0, 0.0, light_color, radius);
            feature.props.insert("SI".into(), icon.into());
        }
        if let Some(bearing) = bearing {
            let seen_towards = (bearing + 180.0) % 360.0;
            feature
                .props
                .insert(FLARE_ROTATION.into(), seen_towards.into());
        }
        if let Some(d) = LightDescription::from(&feature.props) {
            feature.props.insert(DESCRIPTION_HEAD.into(), d.head.into());
            feature.props.insert(DESCRIPTION_TAIL.into(), d.tail.into());
        }
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        let own_symbols = [Sprite::LIGHTS81.as_str(), Sprite::LIGHTS82.as_str()];
        vec![
            b.point_layer_from_symbol(PointSymbolOpts {
                anchor: Anchor::Bottom,
                icon_allow_overlap: true,
                icon_rotate: Some(IconRot::Degrees(135.0)),
                filter: Some(json!([
                    filters::ALL,
                    filters::eq_type_point(),
                    ["!has", "SI"],
                    ["!has", FLARE_ROTATION],
                    ["!in", "SY", own_symbols[0], own_symbols[1]]
                ])),
                ..Default::default()
            }),
            b.point_layer_from_symbol(PointSymbolOpts {
                anchor: Anchor::Bottom,
                icon_rotate: Some(IconRot::Property(FLARE_ROTATION.into())),
                icon_rotation_alignment: Some(IconRotationAlignment::Map),
                filter: Some(json!([
                    filters::ALL,
                    filters::eq_type_point(),
                    ["has", FLARE_ROTATION]
                ])),
                ..Default::default()
            }),
            b.point_layer_from_symbol(PointSymbolOpts {
                anchor: Anchor::Center,
                // The sprites' pivot points.
                icon_offset: Some(Offset::EvalEq {
                    key: "SY".into(),
                    value: own_symbols[1].into(),
                    eq: (-13.9, -7.2),
                    neq: (0.0, 0.0),
                }),
                filter: Some(json!([
                    filters::ALL,
                    filters::eq_type_point(),
                    ["in", "SY", own_symbols[0], own_symbols[1]]
                ])),
                ..Default::default()
            }),
            Layer {
                filter: Some(json!([
                    filters::ALL,
                    filters::eq_type_point(),
                    ["has", "SI"]
                ])),
                layout: Some(Layout {
                    symbol_placement: Some(Placement::Point),
                    icon_image: Some(json!(["get", "SI"])),
                    icon_anchor: Some(Anchor::Center),
                    icon_allow_overlap: Some(true),
                    icon_ignore_placement: Some(true),
                    icon_size: Some(1.0),
                    icon_rotation_alignment: Some(IconRotationAlignment::Map),
                    ..Default::default()
                }),
                ..b.layer("LIGHTS_sector", LayerType::Symbol)
            },
            b.text_layer(
                json!(["get", BEARING_LABEL]),
                TextLayerOpts {
                    text_anchor: Anchor::Top,
                    text_offset: Some(Offset::Coord(0.0, 1.0)),
                    filter: Some(json!([
                        filters::ALL,
                        filters::eq_type_point(),
                        ["has", BEARING_LABEL]
                    ])),
                    ..Default::default()
                },
            ),
            description(b),
        ]
    }
}

/// S-57 `CATLIT` values, a list attribute.
const DIRECTIONAL: i32 = 1;
const AERO_LIGHT: i32 = 5;
const AIR_OBSTRUCTION_LIGHT: i32 = 6;
const FLOODLIGHT: i32 = 8;
const STRIP_LIGHT: i32 = 9;
const SPOTLIGHT: i32 = 11;
/// A light whose pattern shows a vessel whether it is on the light's bearing.
const MOIRE_EFFECT: i32 = 16;
/// The `LITCHR` of a Morse code light.
const MORSE: i32 = 12;

/// The flare of a light by its colors, and the color of its arc. A combination that S-52 does not list, or
/// no color at all, gets the magenta of a light of unknown color.
fn flare(colors: &[Colour]) -> (Sprite, Color) {
    match colors {
        [Colour::Red] | [Colour::White, Colour::Red] | [Colour::Red, Colour::White] => {
            (Sprite::LIGHTS11, Color::LITRD)
        }
        [Colour::Green] | [Colour::White, Colour::Green] | [Colour::Green, Colour::White] => {
            (Sprite::LIGHTS12, Color::LITGN)
        }
        [Colour::White | Colour::Yellow | Colour::Orange]
        | [Colour::Blue, Colour::Yellow]
        | [Colour::Yellow, Colour::Blue] => (Sprite::LIGHTS13, Color::LITYW),
        _ => (Sprite::LITDEF11, Color::CHMGD),
    }
}

/// The bearings of a light's sector, `None` when it shines all around: without both of them, or when they
/// enclose the whole circle.
fn sector(props: &JsonObject) -> Option<(f64, f64)> {
    let sectr1 = double_value(props, "SECTR1")?;
    let sectr2 = double_value(props, "SECTR2")?;
    ((sectr2 - sectr1) % 360.0 != 0.0).then_some((sectr1, sectr2))
}

/// The name of the icon for a sector, whose format released apps parse:
/// `sector_<SECTR1>_<SECTR2>_<arc color by day, dusk, night>_<leg color by day, dusk, night>_<radius>`.
fn sector_icon(cx: &Context, sectr1: f64, sectr2: f64, arc: Color, radius: i32) -> String {
    let colors = |color: Color| {
        [ThemeMode::Day, ThemeMode::Dusk, ThemeMode::Night]
            .map(|mode| cx.colors.color_from(color, &mode.into()).to_owned())
            .join("_")
    };
    format!(
        "sector_{}_{}_{}_{}_{radius}",
        double_to_string(sectr1),
        double_to_string(sectr2),
        colors(arc),
        colors(Color::CHBLK)
    )
}

/// S-52 LIGHTS05 writes the description with `TX('LITDSN',3,2,3,'15110',2,0,CHBLK,23)` when the
/// flare is at 135° (always, here): left justified, vertically centred, two text bodies right
/// of the light. When that spot is taken, by a shallow sounding say, the label tries lower and
/// higher on the right and then the left of the light before it is hidden.
fn description(b: &LayerBuilder) -> Layer {
    Layer {
        filter: Some(json!([
            filters::ALL,
            filters::eq_type_point(),
            ["has", DESCRIPTION_HEAD]
        ])),
        layout: Some(Layout {
            text_font: Some(vec![Font::RobotoBold]),
            text_variable_anchor: Some(vec![
                Anchor::Left,
                Anchor::TopLeft,
                Anchor::BottomLeft,
                Anchor::Right,
                Anchor::TopRight,
                Anchor::BottomRight,
            ]),
            text_justify: Some(TextJustify::Auto),
            text_field: Some(description_text(b.depth)),
            text_offset: Some(Offset::Coord(2.0, 0.0).property()),
            text_size: Some(14.0),
            symbol_placement: Some(Placement::Point),
            ..Default::default()
        }),
        paint: Some(b.label_paint(Color::SNDG2, Color::DEPDW)),
        ..b.layer(format!("{}_description", b.key), LayerType::Symbol)
    }
}

/// `head + height + tail` - see [`LightDescription`] for why the height is spliced in here rather
/// than pre-rendered. A zero height is guarded for the same reason as in `clearance_label`.
fn description_text(depth: Depth) -> Value {
    json!([
        "concat",
        ["get", DESCRIPTION_HEAD],
        [
            "case",
            ["all", ["has", "HEIGHT"], [">", ["get", "HEIGHT"], 0]],
            height(depth),
            ""
        ],
        ["get", DESCRIPTION_TAIL],
    ])
}

/// Metres per the spec's numeric rule: whole, or one decimal when the fraction is non-zero.
fn height(depth: Depth) -> Value {
    match depth {
        Depth::Meters => json!([
            "concat",
            [
                "number-format",
                ["get", "HEIGHT"],
                {"locale": "en-US", "min-fraction-digits": 0, "max-fraction-digits": 1}
            ],
            "m"
        ]),
        Depth::Feet | Depth::Fathoms => json!([
            "concat",
            [
                "to-string",
                ["round", ["*", ["get", "HEIGHT"], FEET_PER_METER]]
            ],
            "ft"
        ]),
    }
}
