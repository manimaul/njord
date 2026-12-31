//! Geometry Primitives: Area
//!
//! Object: Traffic Separation Scheme Lane part
//!
//! Acronym: TSSLPT
//!
//! Code: 148
//!
//! A lane has the arrow of its direction, S-52's `TSSLPT51`, or, when the chart states none, the sign of a
//! caution area with the note that explains it (Presentation Library 4.0, Part I, Appendix B). The limits of
//! the lane are other objects.
//!
//! The arrow is a [`sign`](crate::layers::sign), and only for the released apps the `SY` of the lane too.

use crate::layers::prelude::*;
use crate::layers::restriction;

#[derive(Clone, Copy, Debug, Default)]
pub struct Tsslpt;

impl Layerable for Tsslpt {
    fn pre_tile_encode(&self, feature: &mut ChartFeature, _cx: &Context) {
        restriction::mark(feature);
        if float_value(&feature.props, "ORIENT").is_some() {
            feature.point_symbol(Sprite::TSSLPT51);
        }
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        let undirected = json!(["!has", "ORIENT"]);
        vec![
            b.area_layer_with_point_symbol(AreaPointSymbolOpts {
                symbol: Some(Sprite::CTNARE51),
                // The sprite's pivot point.
                icon_offset: Some(vec![-33.7, 30.1]),
                filter: Some(undirected.clone()),
                ..Default::default()
            }),
            b.text_layer(
                json!(["get", "INFORM"]),
                TextLayerOpts {
                    text_anchor: Anchor::Bottom,
                    text_offset: Some(Offset::Coord(0.0, -1.0)),
                    filter: Some(json!([
                        filters::ALL,
                        filters::eq_type_polygon(),
                        undirected,
                        ["has", "INFORM"]
                    ])),
                    ..Default::default()
                },
            ),
        ]
    }
}
