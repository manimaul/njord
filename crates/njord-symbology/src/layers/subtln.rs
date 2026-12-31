//! Geometry Primitives: Area
//!
//! Object: Submarine transit lane
//!
//! Acronym: SUBTLN
//!
//! Code: 136

use crate::layers::prelude::*;
use crate::layers::restriction;

const LINE_COLOR: Color = Color::TRFCF;

#[derive(Clone, Copy, Debug, Default)]
pub struct Subtln;

impl Layerable for Subtln {
    fn pre_tile_encode(&self, feature: &mut ChartFeature, _cx: &Context) {
        restriction::mark(feature);
        feature.line_color(LINE_COLOR);
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![b.line_layer_with_color(
            LINE_COLOR,
            LineColorOpts {
                style: LineStyle::CustomDash(3.0, 2.0),
                ..Default::default()
            },
        )]
    }
}
