//! The `PLY` source layer ([`extra_layers`](crate::layer_factory::extra_layers)): each chart's
//! coverage outline at zooms 0–9, in CHRED for a restricted chart and CURSR for any other.
//!
//! The color follows the feature's `restricted` prop, which is the chart's own flag and never
//! what the viewer may see (`docs/CHART_ACCESS_CONTROL.md`). An outline without the prop, from a
//! tile encoded before the prop existed, is drawn as an unrestricted chart's.

use crate::layers::prelude::*;

#[derive(Clone, Copy, Debug, Default)]
pub struct Ply;

impl Layerable for Ply {
    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![Layer {
            filter: Some(json!([filters::ANY, filters::eq_type_line_string()])),
            paint: Some(Paint {
                line_color: Some(json!([
                    "case",
                    ["==", ["get", "restricted"], true],
                    b.color(Color::CHRED),
                    b.color(Color::CURSR),
                ])),
                line_width: Some(2.0),
                ..Default::default()
            }),
            min_zoom: Some(0),
            max_zoom_exclusive: Some(10),
            ..b.layer(format!("{}_line", b.key), LayerType::Line)
        }]
    }
}
