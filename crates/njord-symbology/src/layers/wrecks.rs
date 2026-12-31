//! Geometry Primitives: Point, Area
//!
//! Object: Wreck
//!
//! Acronym: WRECKS
//!
//! Code: 159

use crate::isolated_danger::is_isolated_danger;
use crate::layers::prelude::*;

#[derive(Clone, Copy, Debug, Default)]
pub struct Wrecks;

impl Layerable for Wrecks {
    /// ISODGR01 (magenta "screw head") an isolated danger ([`is_isolated_danger`]), whatever its
    /// category, except distributed remains, which S-52 treats as foul ground. For any other wreck:
    /// WRECKS01 (hull showing above water) visible above the surface; WRECKS05 (fishbone with
    /// dotted circle) dangerous, submerged, depth unknown; WRECKS04 (fishbone) non-dangerous;
    /// DANGER01 (hazard symbol with depth text) depth known, at or under the safety depth;
    /// FOULGND1 distributed remains that are not submerged.
    fn pre_tile_encode(&self, feature: &mut ChartFeature, cx: &Context) {
        let category = Catwrk::of(&feature.props);
        if category != Some(Catwrk::DISTRIBUTED_REMAINS_OF_WRECK) && is_isolated_danger(feature, cx)
        {
            feature.point_symbol(Sprite::ISODGR01);
            return;
        }
        match category {
            Some(Catwrk::DANGEROUS_WRECK) => feature.point_symbol(Sprite::WRECKS05),
            Some(
                Catwrk::WRECK_SHOWING_MAST_MASTS
                | Catwrk::WRECK_SHOWING_ANY_PORTION_OF_HULL_OR_SUPERSTRUCTURE,
            ) => feature.point_symbol(Sprite::WRECKS01),
            Some(Catwrk::DISTRIBUTED_REMAINS_OF_WRECK | Catwrk::NON_DANGEROUS_WRECK) | None => {
                // Despite the name, true means *deeper* than the safety depth.
                let under_safety =
                    float_value(&feature.props, "VALSOU").map(|v| v > cx.config.safety_depth);
                let water_level = Watlev::of(&feature.props);
                if (water_level == Some(Watlev::ALWAYS_UNDER_WATER_SUBMERGED)
                    && under_safety.is_none())
                    || under_safety == Some(true)
                {
                    feature.point_symbol(Sprite::WRECKS04);
                } else if under_safety == Some(false) {
                    feature.point_symbol(Sprite::DANGER01);
                } else if category == Some(Catwrk::DISTRIBUTED_REMAINS_OF_WRECK) {
                    feature.point_symbol(Sprite::FOULGND1);
                } else if matches!(
                    water_level,
                    Some(
                        Watlev::PARTLY_SUBMERGED_AT_HIGH_WATER
                            | Watlev::ALWAYS_DRY
                            | Watlev::COVERS_AND_UNCOVERS
                    )
                ) {
                    feature.point_symbol(Sprite::WRECKS01);
                } else {
                    feature.point_symbol(Sprite::WRECKS05);
                }
            }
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
