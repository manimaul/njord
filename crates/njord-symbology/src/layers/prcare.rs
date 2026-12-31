//! Geometry Primitives: Point, Area
//!
//! Object: Precautionary area
//!
//! Acronym: PRCARE
//!
//! Code: 96
//!
//! The symbol in the middle of an area is a [`sign`](crate::layers::sign).

use crate::layers::prelude::*;
use crate::layers::restriction;

#[derive(Clone, Copy, Debug, Default)]
pub struct Prcare;

const LINE_COLOR: Color = Color::TRFCF;
const SYMBOL: Sprite = Sprite::PRCARE12;

impl Layerable for Prcare {
    fn pre_tile_encode(&self, feature: &mut ChartFeature, _cx: &Context) {
        restriction::mark(feature);
        feature.point_symbol(SYMBOL);
        feature.line_color(LINE_COLOR);
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![
            b.point_layer_from_symbol(PointSymbolOpts {
                symbol: Symbol::Sprite(SYMBOL),
                ..Default::default()
            }),
            b.line_layer_with_color(
                LINE_COLOR,
                LineColorOpts {
                    width: 2.0,
                    style: LineStyle::CustomDash(3.0, 2.0),
                    ..Default::default()
                },
            ),
        ]
    }
}
