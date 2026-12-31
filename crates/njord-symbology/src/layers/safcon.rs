//! The safety contour: the line between the water a vessel may enter and the water it may not.
//!
//! No S-57 object holds it. S-52 builds it from the edges of the depth areas (`DEPARE03`,
//! Presentation Library 4.0, Part I, §13.2.1), and so does the tile encoder, which writes it to the
//! tile layer `SAFCON`, S-52's name for it (§10.5.11).

use crate::layers::prelude::*;

/// The safety contour as a DEPSC line, twice as wide as any other contour. It is Display Base in
/// S-52, so it has no minimum zoom.
#[derive(Clone, Copy, Debug, Default)]
pub struct Safcon;

impl Layerable for Safcon {
    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![b.line_layer_with_color(
            Color::DEPSC,
            LineColorOpts {
                layout: Some(Layout {
                    line_join: Some(LineJoin::Round),
                    line_cap: Some(LineCap::Round),
                    ..Default::default()
                }),
                width: 2.0,
                ..Default::default()
            },
        )]
    }
}
