//! Geometry Primitives: Point, Line, Area
//!
//! Object: Marine farm/culture
//!
//! Acronym: MARCUL
//!
//! Code: 82
//!
//! An area is filled with a pattern (S-52 `MARCUL02`) if it is [large enough](crate::layers::area_pattern), and
//! has the symbol in its middle if not. [`MarculArea`] draws the pattern, [`Marcul`] everything else.

use crate::layers::prelude::*;
use crate::layers::{area_pattern, restriction};

const LINE_COLOR: Color = Color::CHGRD;
const SYMBOL: Sprite = Sprite::MARCUL02;
/// What [`MarculArea`] draws. The `AP` prop is [`SYMBOL`], and no style reads it.
const PATTERN: Sprite = Sprite::MARCUL02P;

/// The pattern or the symbol of marine farm areas, registered with the water areas, so that every line, sounding and
/// other symbol is drawn over it.
#[derive(Clone, Copy, Debug, Default)]
pub struct MarculArea;

impl Layerable for MarculArea {
    fn source_layer(&self) -> Option<&str> {
        Some("MARCUL")
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![
            Layer {
                filter: Some(area_pattern::filled()),
                ..b.area_layer_with_fill_pattern(Some(PATTERN))
            },
            Layer {
                filter: Some(area_pattern::with_symbol()),
                ..b.area_layer_with_point_symbol(AreaPointSymbolOpts {
                    symbol: Some(SYMBOL),
                    ..Default::default()
                })
            },
        ]
    }
}

/// The outline of marine farms, the symbol of those charted as a point, and the props of all.
#[derive(Clone, Copy, Debug, Default)]
pub struct Marcul;

impl Layerable for Marcul {
    fn pre_tile_encode(&self, feature: &mut ChartFeature, _cx: &Context) {
        restriction::mark(feature);
        feature.line_color(LINE_COLOR);
        feature.area_pattern(SYMBOL);
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![
            b.line_layer_with_color(
                LINE_COLOR,
                LineColorOpts {
                    style: LineStyle::DashLine,
                    width: 2.0,
                    ..Default::default()
                },
            ),
            b.point_layer_from_symbol(PointSymbolOpts {
                symbol: Symbol::Sprite(SYMBOL),
                ..Default::default()
            }),
        ]
    }
}
