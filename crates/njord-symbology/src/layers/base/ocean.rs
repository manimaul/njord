//! Natural Earth base layer: ocean polygon fill.

use crate::layers::base::no_data_fill;
use crate::layers::prelude::*;

/// The sea outside every chart, as an area without data ([`no_data_fill`]).
#[derive(Clone, Copy, Debug, Default)]
pub struct Ocean;

impl Layerable for Ocean {
    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        no_data_fill(b)
    }
}
