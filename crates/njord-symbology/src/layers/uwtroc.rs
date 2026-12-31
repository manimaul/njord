//! Geometry Primitives: Point
//!
//! Object: Underwater rock / awash rock
//!
//! Acronym: UWTROC
//!
//! Code: 152
//!
//! An isolated danger gets ISODGR01 ([`is_isolated_danger`]). Any other rock's symbol goes by
//! WATLEV: covers and uncovers, awash or flooding is UWTROC03, everything else UWTROC04.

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
            Some(
                Watlev::AWASH
                | Watlev::SUBJECT_TO_INUNDATION_OR_FLOODING
                | Watlev::PARTLY_SUBMERGED_AT_HIGH_WATER
                | Watlev::COVERS_AND_UNCOVERS,
            ) => feature.point_symbol(Sprite::UWTROC03),
            Some(Watlev::ALWAYS_UNDER_WATER_SUBMERGED | Watlev::ALWAYS_DRY | Watlev::FLOATING)
            | None => feature.point_symbol(Sprite::UWTROC04),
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
