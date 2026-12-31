//! Geometry Primitives: Point, Line
//!
//! Object: Pipeline, submarine/on land
//!
//! Acronym: PIPSOL
//!
//! Code: 98
//!
//! S-52 draws the line styles `PIPSOL05`, for oil, gas and anything unknown, and `PIPSOL06`, for water and
//! sewage (Presentation Library 4.0, Part I, Appendix D). Both have a small circle between their dashes,
//! which is left out here: their long dashes and their colors tell them from cables. S-52 draws nothing for a
//! point.

use crate::layers::prelude::*;

#[derive(Clone, Copy, Debug, Default)]
pub struct Pipsol;

impl Layerable for Pipsol {
    fn pre_tile_encode(&self, feature: &mut ChartFeature, _cx: &Context) {
        let harmless = Prodct::of(&feature.props).contains(&Prodct::WATER)
            || Catpip::of(&feature.props).iter().any(|c| {
                matches!(
                    c,
                    Catpip::OUTFALL_PIPE
                        | Catpip::INTAKE_PIPE
                        | Catpip::SEWER
                        | Catpip::BUBBLER_SYSTEM
                )
            });
        feature.line_color(if harmless { Color::CHGRD } else { Color::CHMGD });
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![b.line_layer_with_colors(
            &[Color::CHGRD, Color::CHMGD],
            LineColorsOpts {
                width: 1.5,
                style: LineStyle::CustomDash(10.0, 5.0),
                ..Default::default()
            },
        )]
    }
}
