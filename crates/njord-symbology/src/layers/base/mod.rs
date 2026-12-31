//! Natural Earth base layers (`layers/base/*`), drawn where no chart is.
//!
//! None of it is chart data, so its water never takes a color of the depth palette, which would say
//! that somebody surveyed it ([`no_data_fill`]). For the same reason the tile layer `bathymetry` is
//! not drawn: its polygons are depths fit for an atlas.

pub mod antarctic_ice_shelves;
pub mod coastline;
pub mod glaciated_areas;
pub mod lakes;
pub mod land;
pub mod minor_islands;
pub mod ocean;
pub mod playas;
pub mod reefs;
pub mod rivers_lake_centerlines;

use crate::layers::prelude::*;

/// The two fills of an area without chart data: NODTA under the NODATA03 pattern (S-52 Presentation
/// Library 4.0, Part I, §10.1.8).
pub(crate) fn no_data_fill(b: &mut LayerBuilder) -> Vec<Layer> {
    vec![
        b.area_layer_with_fill_color(Color::NODTA, None),
        b.area_layer_with_fill_pattern(Some(Sprite::NODATA03P)),
    ]
}
