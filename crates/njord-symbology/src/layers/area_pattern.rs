//! The areas that show a pattern of symbols: marine farms, sand waves and airports.
//!
//! S-52 fills them with widely spaced symbols, and wants those closer together in a small or narrow area, so that
//! enough of them are seen (Presentation Library 4.0, Part I, §8.5.4). MapLibre does not space a pattern by its
//! area, and most marine farms are smaller than the space between two symbols. S-52 also lets a single symbol
//! in the middle stand for a pattern of symbols. So the tile encoder marks the areas that show at least one whole
//! symbol of their pattern ([`mark`]); the style fills those ([`filled`]), and draws one symbol in the
//! others ([`with_symbol`]).
//!
//! An area without the mark can also come from a region archive made before there was one, and then has the
//! symbol it had.

use njord_model::JsonObject;

use crate::layers::prelude::*;

/// The classes of these areas.
pub const CLASSES: [&str; 3] = ["AIRARE", "MARCUL", "SNDWAV"];

/// The prop of an area that is filled with its pattern.
const FILLED: &str = "_AP";

/// How the symbols of a pattern lie in its sprite, in screen pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spacing {
    /// The width and height of one symbol, without the empty space around it.
    pub symbol: [f64; 2],
    /// From a symbol to the next in its row.
    pub column: f64,
    /// From a row to the next.
    pub row: f64,
    /// How far each row is shifted from the one above it.
    pub shift: f64,
}

/// The pattern of the areas of a class, or `None` if they have none that depends on their size.
pub fn spacing(class: &str) -> Option<Spacing> {
    Some(match class {
        "AIRARE" => staggered([25.0, 22.0], 70.0, 69.0),
        "MARCUL" => staggered([28.0, 17.0], 77.0, 24.0),
        "SNDWAV" => Spacing {
            symbol: [46.0, 8.0],
            column: 92.0,
            row: 32.0,
            shift: 0.0,
        },
        _ => return None,
    })
}

/// A sprite of two by two cells, with a symbol in the first and the last.
const fn staggered(symbol: [f64; 2], cell_width: f64, cell_height: f64) -> Spacing {
    Spacing {
        symbol,
        column: 2.0 * cell_width,
        row: cell_height,
        shift: cell_width,
    }
}

/// Marks the props of an area as filled with its pattern.
pub fn mark(props: &mut JsonObject) {
    props.insert(FILLED.into(), true.into());
}

/// The filter of the layer that draws the pattern.
pub fn filled() -> Value {
    json!([filters::ALL, filters::eq_type_polygon(), ["has", FILLED]])
}

/// The filter of the layer that draws the single symbol.
pub fn with_symbol() -> Value {
    json!([filters::ALL, filters::eq_type_polygon(), ["!has", FILLED]])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ColorLibrary, LayerFactory, SymbologyConfig};

    fn resource(path: &str) -> Value {
        let resources = njord_testdata::repo_root().join("crates/njord-server/resources");
        njord_testdata::load(&resources.join(path))
    }

    /// Every area has the pattern or the symbol, and none has both.
    #[test]
    fn the_layers_of_a_class_exclude_each_other() {
        let colors = serde_json::from_value(resource("colors.json")).unwrap();
        let factory = LayerFactory::new(SymbologyConfig::default(), ColorLibrary::new(colors));
        let theme = njord_model::Theme::Mode(ThemeMode::Day);
        let layers = factory.layers(Depth::Meters, &theme);
        for class in CLASSES {
            let of_areas = |kind: LayerType, prop: fn(&Value) -> &Value| -> Vec<Value> {
                layers
                    .iter()
                    .filter(|l| l.source_layer.as_deref() == Some(class) && l.kind == kind)
                    .filter(|l| !prop(&json!(l)).is_null())
                    .filter_map(|l| l.filter.clone())
                    .filter(|f| *f != json!([filters::ANY, filters::eq_type_point()]))
                    .collect()
            };
            let patterns = of_areas(LayerType::Fill, |l| &l["paint"]["fill-pattern"]);
            let symbols = of_areas(LayerType::Symbol, |l| &l["layout"]["icon-image"]);
            assert_eq!(patterns, [filled()], "{class}");
            assert_eq!(symbols, [with_symbol()], "{class}");
        }
    }

    /// The opaque fills of obstructions and wrecks would hide what is drawn below them, and a symbol that gives way
    /// would lose to every sounding, because MapLibre places the upper layers first.
    #[test]
    fn nothing_hides_a_farm_or_sand_waves() {
        let colors = serde_json::from_value(resource("colors.json")).unwrap();
        let factory = LayerFactory::new(SymbologyConfig::default(), ColorLibrary::new(colors));
        let theme = njord_model::Theme::Mode(ThemeMode::Day);
        let layers = factory.layers(Depth::Meters, &theme);
        let danger = layers.iter().rposition(|l| {
            l.kind == LayerType::Fill
                && matches!(l.source_layer.as_deref(), Some("OBSTRN" | "WRECKS"))
        });
        for class in ["MARCUL", "SNDWAV"] {
            for filter in [filled(), with_symbol()] {
                let at = layers.iter().position(|l| {
                    l.source_layer.as_deref() == Some(class) && l.filter.as_ref() == Some(&filter)
                });
                assert!(at.unwrap() > danger.unwrap(), "{class}");
                if filter == with_symbol() {
                    let layout = json!(layers[at.unwrap()])["layout"].clone();
                    assert_eq!(layout["icon-allow-overlap"], true, "{class}");
                }
            }
        }
    }

    /// The spacing is that of the sprite the layer draws.
    #[test]
    fn the_spacing_is_that_of_the_sprite() {
        let sheet = resource("www/sprites/day_simplified.json");
        for (class, sprite) in [
            ("AIRARE", Sprite::AIRARE02P),
            ("MARCUL", Sprite::MARCUL02P),
            ("SNDWAV", Sprite::SNDWAV01P),
        ] {
            let spacing = spacing(class).unwrap();
            let rows = if spacing.shift == 0.0 { 1.0 } else { 2.0 };
            let info = &sheet[sprite.as_str()];
            assert_eq!(info["width"].as_f64(), Some(spacing.column), "{class}");
            assert_eq!(info["height"].as_f64(), Some(spacing.row * rows), "{class}");
        }
    }
}
