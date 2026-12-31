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
//! The arrow is drawn at points that the tile encoder adds to the layer, where it fits between the limits of
//! the lane. A lane too narrow for it at some zoom has none there.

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
            b.point_layer_from_symbol(PointSymbolOpts {
                anchor: Anchor::Center,
                icon_rotate: Some(IconRot::Property("ORIENT".into())),
                icon_rotation_alignment: Some(IconRotationAlignment::Map),
                ..Default::default()
            }),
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
