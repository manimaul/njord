//! Geometry Primitives: Area
//!
//! Object: Spoil area
//!
//! Acronym: SPLARE
//!
//! Code: 131
//!
//! The symbol in the middle of an area is a [`sign`](crate::layers::sign).

use crate::layers::prelude::*;
use crate::layers::restriction;

const LINE_COLOR: Color = Color::CHMGD;

#[derive(Clone, Copy, Debug, Default)]
pub struct Splare;

impl Layerable for Splare {
    fn pre_tile_encode(&self, feature: &mut ChartFeature, _cx: &Context) {
        restriction::mark(feature);
        feature.point_symbol(Sprite::CHINFO07);
        feature.line_color(LINE_COLOR);
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![b.line_layer_with_color(
            LINE_COLOR,
            LineColorOpts {
                style: LineStyle::DashLine,
                ..Default::default()
            },
        )]
    }
}
