//! Geometry Primitives: Point, Line, Area
//!
//! Object: Sand waves
//!
//! Acronym: SNDWAV
//!
//! Code: 118
//!
//! An area is filled with a pattern (S-52 `SNDWAV01`) if it is [large enough](crate::layers::area_pattern), and
//! has the symbol in its middle if not. [`SndwavArea`] draws both, [`Sndwav`] everything else.

use crate::layers::area_pattern;
use crate::layers::prelude::*;

const PATTERN: Sprite = Sprite::SNDWAV01P;

/// The pattern or the symbol of sand wave areas, registered with the water areas, so that every line, sounding and
/// other symbol is drawn over it.
#[derive(Clone, Copy, Debug, Default)]
pub struct SndwavArea;

impl Layerable for SndwavArea {
    fn source_layer(&self) -> Option<&str> {
        Some("SNDWAV")
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![
            Layer {
                filter: Some(area_pattern::filled()),
                ..b.area_layer_with_fill_pattern(Some(PATTERN))
            },
            Layer {
                filter: Some(area_pattern::with_symbol()),
                ..b.area_layer_with_point_symbol(AreaPointSymbolOpts::default())
            },
        ]
    }
}

/// The outline of sand waves, the symbol of those charted as a point, and the props of all.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sndwav;

impl Layerable for Sndwav {
    fn pre_tile_encode(&self, feature: &mut ChartFeature, _cx: &Context) {
        feature.line_color(Color::CHGRD);
        feature.area_pattern(PATTERN);
        feature.point_symbol(Sprite::SNDWAV02);
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![
            b.point_layer_from_symbol(PointSymbolOpts::default()),
            b.line_layer_with_color(
                Color::CHGRD,
                LineColorOpts {
                    style: LineStyle::DashLine,
                    ..Default::default()
                },
            ),
        ]
    }
}
