//! Geometry Primitives: Line
//!
//! Object: Depth contour
//!
//! Acronym: DEPCNT
//!
//! Code: 43

use crate::layers::prelude::*;

/// Every depth contour as a thin DEPCN line, S-52's `DEPCNT03` (Presentation Library 4.0, Part I,
/// §13.2.2). The one that bounds the safe water is drawn over it by
/// [`Safcon`](crate::layers::safcon::Safcon). Contours carry no depth label, which S-52 leaves to the
/// mariner.
#[derive(Clone, Copy, Debug, Default)]
pub struct Depcnt;

impl Layerable for Depcnt {
    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![b.line_layer_with_color(
            Color::DEPCN,
            LineColorOpts {
                width: 1.0,
                ..Default::default()
            },
        )]
    }
}
