//! Geometry Primitives: Point
//!
//! Object: Buoy, special purpose/general
//!
//! Acronym: BOYSPP
//!
//! Code: 19

use crate::layers::prelude::*;

#[derive(Clone, Copy, Debug, Default)]
pub struct Boyspp;

impl Layerable for Boyspp {
    /// BOYSUP02 (superbuoy) for an ODAS buoy or a LANBY, else the special purpose symbol of the
    /// BOYSHP, BOYSPP11 without one. This is S-52's look-up table (Presentation Library 4.0, Part I,
    /// Appendix F). The color plays no part: a red or green buoy of this class is not a lateral mark.
    fn pre_tile_encode(&self, feature: &mut ChartFeature, _cx: &Context) {
        let superbuoy = Catspm::of(&feature.props).iter().any(|c| {
            matches!(
                c,
                Catspm::ODAS_OCEAN_DATA_ACQUISITION_SYSTEM
                    | Catspm::LANBY_LARGE_AUTOMATIC_NAVIGATIONAL_BUOY
            )
        });
        feature.point_symbol(match Boyshp::of(&feature.props) {
            _ if superbuoy => Sprite::BOYSUP02,
            Some(Boyshp::CONICAL) => Sprite::BOYSPP15,
            Some(Boyshp::CAN) => Sprite::BOYSPP25,
            Some(Boyshp::PILLAR | Boyshp::SPAR | Boyshp::ICEBUOY) => Sprite::BOYSPP35,
            Some(Boyshp::SUPERBUOY) => Sprite::BOYSUP02,
            Some(Boyshp::SPHERICAL | Boyshp::BARREL) | None => Sprite::BOYSPP11,
        });
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![b.point_layer_from_symbol(PointSymbolOpts::default())]
    }
}
