//! Objects of a class that S-57 does not define, which GDAL puts in the layer `Generic`.
//!
//! S-52 has them drawn as a question mark, so that the mariner knows there is something the chart cannot
//! name (Presentation Library 4.0, Part I, §10.1.1; the rows `######` of its look-up tables). A class that
//! S-57 does define and njord has no rule for is not drawn.

use crate::layers::prelude::*;

const SYMBOL: Sprite = Sprite::QUESMRK1;

#[derive(Clone, Copy, Debug, Default)]
pub struct Generic;

impl Layerable for Generic {
    fn pre_tile_encode(&self, feature: &mut ChartFeature, _cx: &Context) {
        feature.point_symbol(SYMBOL);
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![
            b.line_layer_with_color(
                Color::CHMGD,
                LineColorOpts {
                    width: 1.0,
                    style: LineStyle::CustomDash(6.0, 3.0),
                    ..Default::default()
                },
            ),
            b.line_layer_with_point_symbol(),
            b.point_layer_from_symbol(PointSymbolOpts {
                symbol: Symbol::Sprite(SYMBOL),
                anchor: Anchor::Center,
                ..Default::default()
            }),
            b.area_layer_with_point_symbol(AreaPointSymbolOpts {
                symbol: Some(SYMBOL),
                ..Default::default()
            }),
        ]
    }
}
