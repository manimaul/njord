//! Geometry Primitives: Point, Line, Area
//!
//! Object: Land area
//!
//! Acronym: LNDARE
//!
//! Code: 71
//!
//! The land area names, split out of `Lndare` so they are registered with the low-priority
//! labels, late in the draw order. They are drawn here only for a region archive from before the tile
//! encoder placed them ([`area_name`](crate::layers::area_name)).

use crate::layers::label;
use crate::layers::prelude::*;

#[derive(Clone, Copy, Debug, Default)]
pub struct LndareLabel;

impl Layerable for LndareLabel {
    fn source_layer(&self) -> Option<&str> {
        Some("LNDARE")
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![label::unplaced(b.area_layer_with_text(
            &Label::Property("OBJNAM".into()),
            AreaTextOpts {
                halo_color: Color::LANDA,
                text_optional: Some(true),
                ..Default::default()
            },
        ))]
    }
}
