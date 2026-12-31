//! Geometry Primitives: Point
//!
//! Object: Buoy, safe water
//!
//! Acronym: BOYSAW
//!
//! Code: 18

use crate::layers::prelude::*;

#[derive(Clone, Copy, Debug, Default)]
pub struct Boysaw;

impl Layerable for Boysaw {
    /// BOYSAW12 whatever the shape and color, as S-52 has it (Presentation Library 4.0, Part I,
    /// Appendix F).
    fn pre_tile_encode(&self, feature: &mut ChartFeature, _cx: &Context) {
        feature.point_symbol(Sprite::BOYSAW12);
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![b.point_layer_from_symbol(PointSymbolOpts::default())]
    }
}
