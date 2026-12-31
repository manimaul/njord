//! Geometry Primitives: Area
//!
//! Object: Restricted area
//!
//! Acronym: RESARE
//!
//! Code: 112
//!
//! Only the boundary is drawn here. The symbol, which says what is restricted, is
//! [`restriction`](crate::layers::restriction)'s.

use crate::layers::prelude::*;
use crate::layers::restriction;

const LINE_COLOR: Color = Color::CHMGD;

#[derive(Clone, Copy, Debug, Default)]
pub struct Resare;

impl Layerable for Resare {
    fn pre_tile_encode(&self, feature: &mut ChartFeature, _cx: &Context) {
        restriction::mark_restricted_area(feature);
        feature.line_color(LINE_COLOR);
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![b.line_layer_with_color(
            LINE_COLOR,
            LineColorOpts {
                style: LineStyle::CustomDash(3.0, 2.0),
                ..Default::default()
            },
        )]
    }
}
