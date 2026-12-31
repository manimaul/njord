//! Geometry Primitives: Point
//!
//! Object: Underwater rock / awash rock
//!
//! Acronym: UWTROC
//!
//! Code: 152
//!
//! An isolated danger gets ISODGR01 ([`is_isolated_danger`]). Any other rock's symbol goes by
//! WATLEV, as in S-52's `OBSTRN` procedure: UWTROC03 (a dangerous underwater rock of uncertain depth)
//! when it is always under water, else UWTROC04 (a rock that covers and uncovers or is awash).

use crate::isolated_danger::is_isolated_danger;
use crate::layers::prelude::*;

#[derive(Clone, Copy, Debug, Default)]
pub struct Uwtroc;

impl Layerable for Uwtroc {
    fn pre_tile_encode(&self, feature: &mut ChartFeature, cx: &Context) {
        if is_isolated_danger(feature, cx) {
            feature.point_symbol(Sprite::ISODGR01);
            return;
        }
        match Watlev::of(&feature.props) {
            Some(Watlev::ALWAYS_UNDER_WATER_SUBMERGED) => feature.point_symbol(Sprite::UWTROC03),
            _ => feature.point_symbol(Sprite::UWTROC04),
        }
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![b.point_layer_from_symbol(PointSymbolOpts {
            anchor: Anchor::Center,
            icon_rotation_alignment: Some(IconRotationAlignment::Map),
            ..Default::default()
        })]
    }
}
