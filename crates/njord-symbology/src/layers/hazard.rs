//! What the hazard classes (OBSTRN, UWTROC and WRECKS) share: how one is outlined, and its depth label.

use crate::layers::prelude::*;
use crate::layers::soundg::{self, DepthBand};

/// The prop that says how a hazard is outlined, one of the values below. It is a prop because a
/// MapLibre layer has one dash pattern, so each pattern is a layer that filters on it. Its values are
/// S-52's names for the styles of a simple line (`LS`).
const OUTLINE: &str = "LS";

/// An outline for something that is there at every state of the tide.
pub const SOLID: &str = "SOLD";
/// An outline for something that is no danger to a vessel of the safety depth's draft.
pub const DASHED: &str = "DASH";
/// S-52's danger line.
pub const DOTTED: &str = "DOTT";

/// Sets how the feature is outlined when it is an area, or drawn when it is a line.
pub fn outline(feature: &mut ChartFeature, style: &str, color: Color) {
    feature.props.insert(OUTLINE.into(), style.into());
    feature.line_color(color);
}

/// One line layer per outline style, in any of `colors`, on the features `geometry` lets through.
pub fn outline_layers(b: &mut LayerBuilder, colors: &[Color], geometry: Value) -> Vec<Layer> {
    [
        (SOLID, LineStyle::Solid),
        (DASHED, LineStyle::CustomDash(6.0, 3.0)),
        (DOTTED, LineStyle::CustomDash(1.0, 2.0)),
    ]
    .map(|(outline, style)| {
        b.line_layer_with_colors(
            colors,
            LineColorsOpts {
                style,
                filter: Some(json!([
                    filters::ALL,
                    geometry,
                    [filters::EQ, OUTLINE, outline]
                ])),
                ..Default::default()
            },
        )
    })
    .into()
}

/// The depths over the hazards of one class.
///
/// They are registered apart from the hazards' symbols so that they can be placed after the soundings
/// of like depth: a hazard's depth then hides a sounding beside it and not the other way around,
/// because a vessel has to see which hazard is in its way.
#[derive(Clone, Copy, Debug)]
pub struct HazardDepth {
    class: &'static str,
    bands: &'static [DepthBand],
    /// Whether the class has line features, whose depth goes on the middle of the line.
    lines: bool,
}

impl HazardDepth {
    /// The depths beyond the safety depth of `class`.
    pub const fn deep(class: &'static str) -> Self {
        HazardDepth::new(class, &[DepthBand::Deep, DepthBand::Medium])
    }

    /// The depths of `class` at or below the safety depth, for the reason
    /// [`SoundgShallow`](soundg::SoundgShallow) gives.
    pub const fn shallow(class: &'static str) -> Self {
        HazardDepth::new(class, &[DepthBand::Shallow])
    }

    const fn new(class: &'static str, bands: &'static [DepthBand]) -> Self {
        HazardDepth {
            class,
            bands,
            lines: false,
        }
    }

    /// The same depths, on lines too.
    pub const fn on_lines(self) -> Self {
        HazardDepth {
            lines: true,
            ..self
        }
    }
}

impl Layerable for HazardDepth {
    fn source_layer(&self) -> Option<&str> {
        Some(self.class)
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        let mut layers = Vec::new();
        for &band in self.bands {
            if self.lines {
                layers.push(soundg::line_text_layer(b, band));
            }
            layers.push(soundg::text_layer(
                b,
                band,
                filters::eq_type_point_or_polygon(),
                None,
            ));
        }
        layers
    }
}
