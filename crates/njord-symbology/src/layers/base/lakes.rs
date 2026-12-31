//! Natural Earth base layer: lakes.

use crate::layers::base::no_data_fill;
use crate::layers::prelude::*;

/// The lakes outside every chart, as areas without data ([`no_data_fill`]) with a shore line. Some,
/// such as the Great Lakes, are navigable and charted in part.
#[derive(Clone, Copy, Debug, Default)]
pub struct Lakes;

impl Layerable for Lakes {
    fn source_layer(&self) -> Option<&str> {
        Some("lakes")
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        let mut layers = no_data_fill(b);
        layers.push(b.line_layer_with_color(
            Color::CSTLN,
            LineColorOpts {
                width: 1.0,
                ..Default::default()
            },
        ));
        layers
    }
}
