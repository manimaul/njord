//! Geometry Primitives: Point
//!
//! Object: Underwater rock / awash rock
//!
//! Acronym: UWTROC
//!
//! Code: 152
//!
//! The rules are those of S-52's `OBSTRN07` for rocks (Presentation Library 4.0, Part I, §13.2.5). The
//! depth labels are [`HazardDepth`](crate::layers::hazard::HazardDepth)'s.

use crate::isolated_danger::is_isolated_danger;
use crate::layers::prelude::*;

#[derive(Clone, Copy, Debug, Default)]
pub struct Uwtroc;

impl Layerable for Uwtroc {
    /// The symbol, and the depth when VALSOU gives one:
    ///
    /// - An isolated danger ([`is_isolated_danger`]) is ISODGR01 alone, without its depth.
    /// - A rock deeper than the safety depth is DANGER02.
    /// - One that covers and uncovers or is awash is UWTROC04, whose shape says so, without a depth.
    /// - Any other of known depth is DANGER01.
    /// - Of unknown depth it is UWTROC03 when it is always under water, else UWTROC04. The released apps, which cannot
    ///   show the depth, draw one of known depth so too.
    fn pre_tile_encode(&self, feature: &mut ChartFeature, cx: &Context) {
        if is_isolated_danger(feature, cx) {
            feature.point_symbol(Sprite::ISODGR01);
            return;
        }
        let water_level = Watlev::of(&feature.props);
        let depth = float_value(&feature.props, "VALSOU");
        let without_depth = match water_level {
            Some(Watlev::ALWAYS_UNDER_WATER_SUBMERGED) => Sprite::UWTROC03,
            _ => Sprite::UWTROC04,
        };
        let symbol = match (depth, water_level) {
            (Some(meters), _) if meters > cx.config.safety_depth => Sprite::DANGER02,
            (Some(_), Some(Watlev::COVERS_AND_UNCOVERS | Watlev::AWASH)) => Sprite::UWTROC04,
            (Some(_), _) => Sprite::DANGER01,
            (None, _) => without_depth,
        };
        feature.point_symbol(symbol);
        feature.symbol_of_released_apps(without_depth);
        if let Some(meters) = depth.filter(|_| symbol != Sprite::UWTROC04) {
            add_sounding_conversions(&mut feature.props, meters as f64);
        }
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![b.point_layer_from_symbol(PointSymbolOpts {
            symbol: Symbol::Current,
            anchor: Anchor::Center,
            icon_rotation_alignment: Some(IconRotationAlignment::Map),
            ..Default::default()
        })]
    }
}
