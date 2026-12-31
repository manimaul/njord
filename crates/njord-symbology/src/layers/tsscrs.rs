//! Geometry Primitives: Area
//!
//! Object: Traffic separation scheme crossing
//!
//! Acronym: TSSCRS
//!
//! Code: 147

use crate::layers::prelude::*;
use crate::layers::restriction;

const LINE_COLOR: Color = Color::TRFCF;

#[derive(Clone, Copy, Debug, Default)]
pub struct Tsscrs;

impl Layerable for Tsscrs {
    fn pre_tile_encode(&self, feature: &mut ChartFeature, _cx: &Context) {
        restriction::mark(feature);
        feature.line_color(LINE_COLOR);
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![
            b.area_layer_with_fill_pattern(Some(Sprite::TSSJCT02P)),
            b.line_layer_with_color(
                LINE_COLOR,
                LineColorOpts {
                    style: LineStyle::CustomDash(3.0, 2.0),
                    ..Default::default()
                },
            ),
            b.area_layer_with_point_symbol(AreaPointSymbolOpts {
                symbol: Some(Sprite::TSSCRS51),
                // The sprite's pivot point.
                icon_offset: Some(vec![-34.0, 30.2]),
                ..Default::default()
            }),
        ]
    }
}
