//! Geometry Primitives: Point
//!
//! Object: Beacon, safe water
//!
//! Acronym: BCNSAW
//!
//! Code: 8

use crate::layers::prelude::*;

#[derive(Clone, Copy, Debug, Default)]
pub struct Bcnsaw;

impl Layerable for Bcnsaw {
    /// BCNSAW21 (tall) for a stake, withy or buoyant beacon, BCNSAW13 (short) for any other shape
    /// or none, whatever the color. This is S-52's look-up table (Presentation Library 4.0, Part I,
    /// Appendix F).
    fn pre_tile_encode(&self, feature: &mut ChartFeature, _cx: &Context) {
        feature.point_symbol(match Bcnshp::of(&feature.props) {
            Some(Bcnshp::STAKE_POLE_PERCH_POST | Bcnshp::WHITY | Bcnshp::BUOYANT_BEACON) => {
                Sprite::BCNSAW21
            }
            Some(
                Bcnshp::BEACON_TOWER | Bcnshp::LATTICE_BEACON | Bcnshp::PILE_BEACON | Bcnshp::CAIRN,
            )
            | None => Sprite::BCNSAW13,
        });
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![b.point_layer_from_symbol(PointSymbolOpts::default())]
    }
}
