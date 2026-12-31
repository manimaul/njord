//! Geometry Primitives: Point
//!
//! Object: Buoy, lateral
//!
//! Acronym: BOYLAT
//!
//! Code: 17

use crate::layers::prelude::*;

/// Lateral buoys, the one buoy class whose symbol goes by color.
#[derive(Clone, Copy, Debug, Default)]
pub struct Boylat;

fn half_triangle(feature: &mut ChartFeature) {
    feature.point_symbol(match Colour::first(&feature.props) {
        Some(Colour::Red) => Sprite::BOYLAT14,
        Some(Colour::Green) => Sprite::BOYLAT13,
        _ => Sprite::BOYSPP15,
    });
}

fn rhomboid(feature: &mut ChartFeature) {
    feature.point_symbol(match Colour::first(&feature.props) {
        Some(Colour::Red) => Sprite::BOYLAT24,
        Some(Colour::Green) => Sprite::BOYLAT23,
        _ => Sprite::BOYSPP25,
    });
}

/// The symbol of a buoy whose category is not given: S-52's look-up table (Presentation Library 4.0,
/// Part I, Appendix F) names one for a red or green cone or can. Any other shape or color is BOYDEF03, the
/// default buoy, because a symbol that looks like a lateral mark would tell the vessel which side to pass.
fn by_shape(feature: &mut ChartFeature) {
    let color = Colour::first(&feature.props);
    feature.point_symbol(match (Boyshp::of(&feature.props), color) {
        (Some(Boyshp::CONICAL), Some(Colour::Red)) => Sprite::BOYLAT14,
        (Some(Boyshp::CONICAL), Some(Colour::Green)) => Sprite::BOYLAT13,
        (Some(Boyshp::CAN), Some(Colour::Red)) => Sprite::BOYLAT24,
        (Some(Boyshp::CAN), Some(Colour::Green)) => Sprite::BOYLAT23,
        _ => Sprite::BOYDEF03,
    });
}

impl Layerable for Boylat {
    fn pre_tile_encode(&self, feature: &mut ChartFeature, _cx: &Context) {
        match Catlam::of(&feature.props) {
            Some(Catlam::PORT_HAND_LATERAL_MARK) => rhomboid(feature),
            Some(Catlam::STARBOARD_HAND_LATERAL_MARK) => half_triangle(feature),
            Some(Catlam::PREFERRED_CHANNEL_TO_STARBOARD_LATERAL_MARK) => rhomboid(feature),
            Some(Catlam::PREFERRED_CHANNEL_TO_PORT_LATERAL_MARK) => half_triangle(feature),
            None => by_shape(feature),
        }
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![b.point_layer_from_symbol(PointSymbolOpts::default())]
    }
}
