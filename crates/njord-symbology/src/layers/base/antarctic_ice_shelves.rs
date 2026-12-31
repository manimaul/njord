//! Natural Earth base layer: antarctic ice shelf polygons.

use crate::layers::prelude::*;

/// Ice shelves in S-52's colors for an ice area: NODTA under the ICEARE04 pattern. A plain white
/// would not do, because the day palette's white (CHWHT) is its color of deep water (DEPDW).
#[derive(Clone, Copy, Debug, Default)]
pub struct AntarcticIceShelves;

impl Layerable for AntarcticIceShelves {
    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![
            b.area_layer_with_fill_color(Color::NODTA, None),
            b.area_layer_with_fill_pattern(Some(Sprite::ICEARE04P)),
            b.line_layer_with_color(
                Color::CSTLN,
                LineColorOpts {
                    width: 0.5,
                    ..Default::default()
                },
            ),
        ]
    }
}
