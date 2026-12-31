//! Geometry Primitives: Point
//!
//! Object: Beacon, special purpose/general
//!
//! Acronym: BCNSPP
//!
//! Code: 9

use crate::layers::prelude::*;

#[derive(Clone, Copy, Debug, Default)]
pub struct Bcnspp;

impl Layerable for Bcnspp {
    /// A conspicuous cairn is CAIRNS11. Any other beacon takes the symbol of its first CATSPM with
    /// one of its own (a notice mark or a refuge beacon), else the special purpose symbol of its
    /// BCNSHP, BCNSPP21 without one. This is S-52's look-up table (Presentation Library 4.0, Part I,
    /// Appendix F). The color plays no part: a red or green beacon of this class is not a lateral
    /// mark.
    fn pre_tile_encode(&self, feature: &mut ChartFeature, _cx: &Context) {
        let shape = Bcnshp::of(&feature.props);
        let conspicuous = Convis::of(&feature.props) == Some(Convis::VISUAL_CONSPICUOUS);
        let special = Catspm::of(&feature.props)
            .into_iter()
            .find_map(|c| match c {
                Catspm::NOTICE_MARK => Some(Sprite::NOTBRD11),
                Catspm::REFUGE_BEACON => Some(Sprite::BCNSPP13),
                _ => None,
            });
        feature.point_symbol(match (shape, special) {
            (Some(Bcnshp::CAIRN), _) if conspicuous => Sprite::CAIRNS11,
            (_, Some(sprite)) => sprite,
            (Some(Bcnshp::CAIRN), None) => Sprite::CAIRNS01,
            (Some(Bcnshp::BEACON_TOWER | Bcnshp::LATTICE_BEACON | Bcnshp::PILE_BEACON), None) => {
                Sprite::BCNSPP13
            }
            (
                Some(Bcnshp::STAKE_POLE_PERCH_POST | Bcnshp::WHITY | Bcnshp::BUOYANT_BEACON) | None,
                None,
            ) => Sprite::BCNSPP21,
        });
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![b.point_layer_from_symbol(PointSymbolOpts::default())]
    }
}
