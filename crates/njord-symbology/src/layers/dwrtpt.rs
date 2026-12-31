//! Geometry Primitives: Area
//!
//! Object: Deep water route part
//!
//! Acronym: DWRTPT
//!
//! Code: 41
//!
//! S-52's look-up table (Presentation Library 4.0, Part I, Appendix B): the letters "DW", an arrow for the
//! direction of the traffic or `TSLDEF51` when it is not known, and the boundary.

use crate::layers::prelude::*;
use crate::layers::restriction;

#[derive(Clone, Copy, Debug, Default)]
pub struct Dwrtpt;

impl Layerable for Dwrtpt {
    fn pre_tile_encode(&self, feature: &mut ChartFeature, _cx: &Context) {
        restriction::mark(feature);
        if float_value(&feature.props, "ORIENT").is_some() {
            match Trafic::of(&feature.props) {
                Some(Trafic::INBOUND | Trafic::OUTBOUND | Trafic::ONE_WAY) => {
                    feature.point_symbol(Sprite::TSSLPT51)
                }
                Some(Trafic::TWO_WAY) => feature.point_symbol(Sprite::DWRUTE51),
                None => {}
            }
        }
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![
            b.line_layer_with_color(
                Color::TRFCD,
                LineColorOpts {
                    width: 3.0,
                    style: LineStyle::CustomDash(4.0, 2.0),
                    ..Default::default()
                },
            ),
            b.area_layer_with_point_symbol(AreaPointSymbolOpts {
                icon_rotate: Some(IconRot::Property("ORIENT".into())),
                icon_rotation_alignment: Some(IconRotationAlignment::Map),
                filter: Some(json!(["has", "SY"])),
                ..Default::default()
            }),
            b.area_layer_with_point_symbol(AreaPointSymbolOpts {
                symbol: Some(Sprite::TSLDEF51),
                filter: Some(json!(["!has", "SY"])),
                ..Default::default()
            }),
            b.area_layer_with_point_symbol(AreaPointSymbolOpts {
                symbol: Some(Sprite::DWRTPT51),
                // The sprite's pivot point, which puts the letters above the arrow.
                icon_offset: Some(vec![2.2, -32.8]),
                ..Default::default()
            }),
        ]
    }
}
