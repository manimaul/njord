//! Assembly of the full MapLibre style document.

use njord_model::{Depth, IndexMap, Layer, Source, SourceType, Style, StyleMetadata, Theme};
use serde_json::json;

use crate::validity::{self, Day};
use crate::{LayerFactory, filters};

/// The MapLibre style served at `GET /v1/style/{depth}/{theme}[?c=]`.
///
/// `base_url` is the external base URL (no trailing slash) and `name` the sprite sheet,
/// `<mode>_simplified`. With a `day` the chart's objects are hidden outside their dates ([`validity`]);
/// without one they are always shown.
pub fn style(
    factory: &LayerFactory,
    base_url: &str,
    name: &str,
    depth: Depth,
    theme: &Theme,
    day: Option<Day>,
) -> Style {
    let mut sources = IndexMap::new();
    sources.insert(
        Source::SENC.to_owned(),
        Source {
            kind: SourceType::Vector,
            tile_json_url: Some(format!("{base_url}/v1/tile_json")),
            promote_id: Some("LNAM".to_owned()),
            data: None,
        },
    );
    let mut layers = factory.layers(depth, theme);
    if let Some(day) = day {
        layers.iter_mut().for_each(|l| show_on(l, day));
    }
    let config = &factory.cx.config;
    Style {
        glyphs_url: format!("{base_url}/v1/content/fonts/{{fontstack}}/{{range}}.pbf"),
        layers,
        metadata: Some(StyleMetadata {
            shallow_depth: config.shallow_depth,
            safety_depth: config.safety_depth,
            deep_depth: config.deep_depth,
        }),
        name: name.to_owned(),
        sources,
        sprite_url: format!("{base_url}/v1/content/sprites/{name}"),
        version: 8,
    }
}

/// Restricts a layer that draws tile features to those that are there on `day`.
fn show_on(layer: &mut Layer, day: Day) {
    if layer.source_layer.is_none() {
        return;
    }
    let dates = validity::filter(day);
    layer.filter = Some(match layer.filter.take() {
        Some(filter) => json!([filters::ALL, filter, dates]),
        None => dates,
    });
}

/// [`style`] serialised as the server writes it, with unset fields omitted rather than `null`.
///
/// # Panics
///
/// Never in practice: a [`Style`] always serialises.
pub fn style_string(
    factory: &LayerFactory,
    base_url: &str,
    name: &str,
    depth: Depth,
    theme: &Theme,
    day: Option<Day>,
) -> String {
    serde_json::to_string(&style(factory, base_url, name, depth, theme, day))
        .expect("a style always serialises")
}
