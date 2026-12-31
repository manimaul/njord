//! The signs of areas: the arrow of a route, the symbol of what is restricted, the mark of a caution or of
//! information.
//!
//! S-52 centers these symbols in their area (Presentation Library 4.0, Part I, Appendix B). A tile holds only
//! a cut of an area, and neighboring charts each hold a piece of it, so a client that centers them draws
//! several, over the limits and each other. The tile encoder places them instead, and adds each as a point of
//! the tile layer [`LAYER`], which only this module's style layers read. [`of`] says which signs an area has.
//!
//! The points are not in the layer of the area's own class, because the MX Mariner apps bundle a style, and
//! those released before this layer draw other symbols at the points of several of these classes. For them the
//! areas keep their `SY` prop too.

use std::ops::RangeInclusive;

use njord_model::JsonObject;

use crate::layers::prelude::*;
use crate::layers::restriction;
use crate::validity;

/// The tile layer of the signs. It is no S-57 class.
pub const LAYER: &str = "SIGN";

/// The classes whose areas can have a sign: the routes, those that can carry a restriction, and those that
/// say something.
pub const CLASSES: [&str; 22] = [
    "TSSLPT", "RCTLPT", "TWRTPT", "DWRTPT", "TSSRON", "TSSCRS", "PRCARE", "RESARE", "ACHARE",
    "CBLARE", "DMPGRD", "DRGARE", "FAIRWY", "ICNARE", "ISTZNE", "MARCUL", "MIPARE", "OSPARE",
    "PIPARE", "SPLARE", "SUBTLN", "CTNARE",
];

/// The prop of a sign that has no room at its tile's own zoom: the zoom from which it is shown.
///
/// A client that has no deeper tile stretches the one it has, as the MX Mariner apps do past the last zoom of
/// a region archive, so a sign that never fits in a tile would be missing for good.
const FROM_ZOOM: &str = "_SZ";

/// The zooms from which a sign can be shown late. The first is that of the least detailed chart that is worth
/// stretching, the last the deepest of the apps.
const LATE_ZOOMS: RangeInclusive<u32> = 11..=18;

/// How a sign is drawn.
struct Look {
    sprite: Sprite,
    /// The size in screen pixels of what is drawn in the sprite, which can have an empty part.
    size: [f32; 2],
    /// What moves the middle of the drawing onto the sign's place.
    offset: [f32; 2],
    /// Whether it is turned to the area's `ORIENT`.
    turned: bool,
}

const fn arrow(sprite: Sprite, size: [f32; 2]) -> Look {
    Look {
        sprite,
        size,
        offset: [0.0, 0.0],
        turned: true,
    }
}

const fn upright(sprite: Sprite, size: [f32; 2], offset: [f32; 2]) -> Look {
    Look {
        sprite,
        size,
        offset,
        turned: false,
    }
}

/// Every sign, in order of precedence: the routes, whose lanes leave the least choice of place, then the
/// restrictions from the gravest, then the small marks of cautions and information. The letters of a deep water
/// route yield to all.
const LOOKS: [Look; 29] = [
    arrow(Sprite::TSSLPT51, [24.0, 52.0]),
    arrow(Sprite::RCTLPT52, [26.0, 56.0]),
    arrow(Sprite::TWRTPT53, [26.0, 56.0]),
    arrow(Sprite::TWRTPT52, [26.5, 56.5]),
    arrow(Sprite::DWRUTE51, [24.5, 58.0]),
    upright(Sprite::TSLDEF51, [47.0, 52.0], [0.0, 0.0]),
    upright(Sprite::RTLDEF51, [46.0, 56.0], [0.0, 0.0]),
    upright(Sprite::TWRDEF51, [53.0, 56.5], [0.0, 0.0]),
    upright(Sprite::TSSRON51, [36.0, 37.0], [0.0, 0.0]),
    upright(Sprite::TSSCRS51, [40.0, 40.5], [15.25, -11.25]),
    upright(Sprite::PRCARE12, [15.0, 20.0], [0.0, 0.0]),
    upright(Sprite::ENTRES61, [46.5, 40.5], [15.75, 0.25]),
    upright(Sprite::ENTRES71, [49.0, 40.0], [18.5, 0.0]),
    upright(Sprite::ENTRES51, [40.5, 40.0], [18.75, 0.0]),
    upright(Sprite::ACHRES61, [55.5, 51.0], [-12.0, -9.5]),
    upright(Sprite::ACHRES71, [56.0, 51.0], [-8.0, -9.5]),
    upright(Sprite::ACHRES51, [48.0, 51.0], [-12.0, -9.5]),
    upright(Sprite::FSHRES61, [45.5, 26.0], [-19.5, 7.5]),
    upright(Sprite::FSHRES71, [50.5, 26.0], [-15.0, 7.5]),
    upright(Sprite::FSHRES51, [41.0, 26.0], [-19.75, 7.5]),
    upright(Sprite::CTYARE71, [49.0, 40.5], [14.5, -11.25]),
    upright(Sprite::CTYARE51, [40.5, 40.5], [14.75, -11.25]),
    upright(Sprite::RSRDEF51, [52.0, 40.0], [12.75, 0.0]),
    upright(Sprite::INFARE51, [33.0, 33.0], [-26.25, 0.0]),
    upright(Sprite::ESSARE01, [50.5, 21.5], [0.0, -4.75]),
    upright(Sprite::PSSARE01, [50.5, 21.5], [0.0, -4.75]),
    upright(Sprite::CHINFO06, [21.0, 21.0], [0.0, 0.0]),
    upright(Sprite::CHINFO07, [20.0, 20.0], [0.0, 0.0]),
    upright(Sprite::DWRTPT51, [62.0, 38.0], [0.0, 15.0]),
];

/// A sign of an area. Signs are ordered by precedence: where there is no room for two, the lesser one stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Sign(usize);

impl Sign {
    /// The sign that is drawn with a sprite, if there is one.
    fn named(sprite: &str) -> Option<Sign> {
        LOOKS
            .iter()
            .position(|look| look.sprite.as_str() == sprite)
            .map(Sign)
    }

    /// Every sign, in order of precedence.
    pub fn all() -> impl Iterator<Item = Sign> {
        (0..LOOKS.len()).map(Sign)
    }

    pub fn sprite(self) -> Sprite {
        LOOKS[self.0].sprite
    }

    /// The width and height in screen pixels of what is drawn, before it is turned.
    pub fn size(self) -> [f32; 2] {
        LOOKS[self.0].size
    }

    /// How far, in screen pixels, the middle of the sprite is from the sign's place, so that the middle of
    /// what is drawn in it is there.
    pub fn offset(self) -> [f32; 2] {
        LOOKS[self.0].offset
    }

    /// Whether the sign is turned to the direction of the area, its `ORIENT`. The others are upright on the
    /// screen.
    pub fn is_turned(self) -> bool {
        LOOKS[self.0].turned
    }

    /// What areas have in common that can share this sign where they meet, whatever their chart. They are there
    /// on the same days, because the style hides a sign with its area. Any two with the same restriction can, but
    /// two cautions only when they say the same.
    pub fn group(self, layer: &str, props: &JsonObject) -> String {
        let mut group = validity::key(props);
        if matches!(self.sprite(), Sprite::CHINFO06 | Sprite::CHINFO07) {
            group.push_str(layer);
            for key in ["OBJNAM", "INFORM", "TXTDSC"] {
                let text = props.get(key).and_then(Value::as_str).unwrap_or_default();
                // The same text is spaced differently from chart to chart.
                let words: Vec<&str> = text.split_whitespace().collect();
                group.push('\n');
                group.push_str(&words.join(" "));
            }
        }
        group
    }

    /// Makes the props of an area those of this sign's point, whose symbol is `SY`, in a tile of zoom `z` where
    /// it has room `zooms` later. False when no zoom shows it.
    pub fn mark(self, props: &mut JsonObject, z: u32, zooms: u32) -> bool {
        props.shift_remove(restriction::SYMBOL);
        props.insert("SY".into(), self.sprite().as_str().into());
        if zooms > 0 {
            let from = (z + zooms).max(*LATE_ZOOMS.start());
            props.insert(FROM_ZOOM.into(), from.into());
            return LATE_ZOOMS.contains(&from);
        }
        true
    }
}

/// The signs of an area of the class `layer`, from the props its rule gave it.
pub fn of(layer: &str, props: &JsonObject) -> Vec<Sign> {
    let prop = |key: &str| props.get(key).and_then(Value::as_str);
    let directed = float_value(props, "ORIENT").is_some();
    // An arrow without a direction would point north.
    let route = |undirected: Sprite| {
        prop("SY")
            .filter(|_| directed)
            .or(Some(undirected.as_str()))
    };
    let (own, letters) = match layer {
        "TSSLPT" if directed => (Some(Sprite::TSSLPT51.as_str()), None),
        "RCTLPT" => (route(Sprite::RTLDEF51), None),
        "TWRTPT" => (route(Sprite::TWRDEF51), None),
        "DWRTPT" => (route(Sprite::TSLDEF51), Some(Sprite::DWRTPT51.as_str())),
        "TSSRON" => (Some(Sprite::TSSRON51.as_str()), None),
        "TSSCRS" => (Some(Sprite::TSSCRS51.as_str()), None),
        "PRCARE" => (Some(Sprite::PRCARE12.as_str()), None),
        "CTNARE" | "MIPARE" => (Some(Sprite::CHINFO06.as_str()), None),
        "ICNARE" | "SPLARE" => (Some(Sprite::CHINFO07.as_str()), None),
        _ => (None, None),
    };
    let restricted = prop(restriction::SYMBOL).filter(|_| CLASSES.contains(&layer));
    [own, letters, restricted]
        .into_iter()
        .flatten()
        .filter_map(Sign::named)
        .collect()
}

/// Draws the signs, over every water area and its limits.
#[derive(Clone, Copy, Debug, Default)]
pub struct Signs;

impl Signs {
    /// The arrows and the upright signs among those that are shown `from` a zoom, or at once.
    fn shown(b: &mut LayerBuilder, from: Option<u32>) -> [Layer; 2] {
        let filter = |operator: &str| {
            let turned = Sign::all().filter(|s| s.is_turned());
            let mut symbols = vec![json!(operator), json!("SY")];
            symbols.extend(turned.map(|s| json!(s.sprite().as_str())));
            let when = match from {
                Some(zoom) => json!(["==", FROM_ZOOM, zoom]),
                None => json!(["!has", FROM_ZOOM]),
            };
            Some(json!([filters::ALL, symbols, when]))
        };
        let arrows = b.point_layer_from_symbol(PointSymbolOpts {
            anchor: Anchor::Center,
            icon_rotate: Some(IconRot::Property("ORIENT".into())),
            icon_rotation_alignment: Some(IconRotationAlignment::Map),
            filter: filter("in"),
            ..Default::default()
        });
        let mut upright = b.point_layer_from_symbol(PointSymbolOpts {
            anchor: Anchor::Center,
            filter: filter("!in"),
            ..Default::default()
        });
        let mut offset = vec![json!("match"), json!(["get", "SY"])];
        for sign in Sign::all().filter(|s| s.offset() != [0.0, 0.0]) {
            let [x, y] = sign.offset();
            offset.push(json!(sign.sprite().as_str()));
            offset.push(json!(["literal", Offset::Coord(x, y).property()]));
        }
        offset.push(json!(["literal", [0, 0]]));
        if let Some(layout) = &mut upright.layout {
            layout.icon_offset = Some(Value::Array(offset));
        }
        let mut layers = [arrows, upright];
        if let Some(zoom) = from {
            for layer in &mut layers {
                // Not `minzoom`: MapLibre leaves a layer out of a tile that is of a lesser zoom, also when it
                // stretches that tile. Opacity goes by the zoom of the map.
                layer.paint = Some(Paint {
                    icon_opacity: Some(json!(["step", ["zoom"], 0, zoom, 1])),
                    ..Default::default()
                });
                // Before that zoom the sign must not hide what it would cover.
                if let Some(layout) = &mut layer.layout {
                    layout.icon_ignore_placement = Some(true);
                }
            }
        }
        layers
    }
}

impl Layerable for Signs {
    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        std::iter::once(None)
            .chain(LATE_ZOOMS.map(Some))
            .flat_map(|from| Self::shown(b, from))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ColorLibrary, LayerFactory, SymbologyConfig};

    fn signs(layer: &str, props: &Value) -> Vec<&'static str> {
        let mut feature = ChartFeature {
            layer: layer.into(),
            props: props.as_object().unwrap().clone(),
            ..Default::default()
        };
        LayerFactory::new(SymbologyConfig::default(), ColorLibrary::default())
            .pre_tile_encode(&mut feature);
        let signs = of(layer, &feature.props);
        signs.iter().map(|s| s.sprite().as_str()).collect()
    }

    #[test]
    fn routes_and_restrictions_have_signs() {
        for (layer, props, expected) in [
            ("TSSLPT", json!({"ORIENT": 45}), &["TSSLPT51"][..]),
            (
                "TSSLPT",
                json!({"ORIENT": 45, "RESTRN": [1]}),
                &["TSSLPT51", "ACHRES51"],
            ),
            ("TSSLPT", json!({}), &[]),
            ("RCTLPT", json!({"ORIENT": 45}), &["RCTLPT52"]),
            ("RCTLPT", json!({}), &["RTLDEF51"]),
            ("TWRTPT", json!({"ORIENT": 0, "TRAFIC": 4}), &["TWRTPT52"]),
            ("TWRTPT", json!({"ORIENT": 0, "TRAFIC": 3}), &["TWRTPT53"]),
            ("TWRTPT", json!({"TRAFIC": 4}), &["TWRDEF51"]),
            (
                "DWRTPT",
                json!({"ORIENT": 0, "TRAFIC": 4}),
                &["DWRUTE51", "DWRTPT51"],
            ),
            ("DWRTPT", json!({}), &["TSLDEF51", "DWRTPT51"]),
            ("PRCARE", json!({"RESTRN": [7]}), &["PRCARE12", "ENTRES51"]),
            ("CBLARE", json!({"RESTRN": [1, 24]}), &["ACHRES61"]),
            ("CBLARE", json!({}), &[]),
            ("RESARE", json!({"CATREA": [9]}), &["CTYARE51"]),
            ("CTNARE", json!({}), &["CHINFO06"]),
            ("MIPARE", json!({"RESTRN": [7]}), &["CHINFO06", "ENTRES51"]),
            ("ICNARE", json!({}), &["CHINFO07"]),
            ("SPLARE", json!({}), &["CHINFO07"]),
            ("DEPARE", json!({"RS": "ENTRES51"}), &[]),
        ] {
            assert_eq!(signs(layer, &props), expected, "{layer} {props}");
        }
    }

    /// Neighboring cautions that say different things are two, and one that two charts share is one.
    #[test]
    fn cautions_share_a_sign_when_they_say_the_same() {
        let group = |sprite: &str, layer: &str, props: Value| {
            let sign = Sign::named(sprite).unwrap();
            sign.group(layer, props.as_object().unwrap())
        };
        let shoal = group(
            "CHINFO06",
            "CTNARE",
            json!({"INFORM": "Use caution. Shoal"}),
        );
        let spaced = json!({"INFORM": "Use caution.  Shoal", "RECDAT": "2024"});
        assert_eq!(shoal, group("CHINFO06", "CTNARE", spaced));
        let traps = json!({"INFORM": "Fish traps"});
        assert_ne!(shoal, group("CHINFO06", "CTNARE", traps.clone()));
        let firing = json!({"INFORM": "Use caution. Shoal"});
        assert_ne!(shoal, group("CHINFO06", "MIPARE", firing.clone()));
        assert_eq!(
            group("ENTRES51", "CTNARE", traps),
            group("ENTRES51", "MIPARE", firing)
        );
    }

    /// The point of a sign has one symbol: a restricted lane's arrow is not its restriction as well.
    #[test]
    fn a_sign_has_one_symbol() {
        let mut props = json!({"SY": "TSSLPT51", "RS": "ENTRES51", "ORIENT": 45});
        let props = props.as_object_mut().unwrap();
        assert!(Sign::named("ENTRES51").unwrap().mark(props, 14, 0));
        assert_eq!(json!(props), json!({"SY": "ENTRES51", "ORIENT": 45}));
    }

    /// Every zoom from which a sign is late has a layer that waits for it.
    #[test]
    fn a_late_sign_has_a_layer() {
        let theme = njord_model::Theme::Mode(njord_model::ThemeMode::Day);
        let depth = njord_model::Depth::Meters;
        let layers =
            json!(crate::Entry::new(LAYER, Signs).layers(&Context::default(), depth, &theme));
        for (z, zooms, from) in [(14, 1, 15), (14, 4, 18), (6, 2, 11)] {
            let mut props = JsonObject::new();
            assert!(Sign(0).mark(&mut props, z, zooms));
            assert_eq!(props[FROM_ZOOM], from);
            let when = json!(["==", FROM_ZOOM, from]);
            let waits = layers.as_array().unwrap().iter().any(|l| {
                l["filter"][2] == when
                    && l["paint"]["icon-opacity"] == json!(["step", ["zoom"], 0, from, 1])
            });
            assert!(waits, "{from}");
        }
        assert!(!Sign(0).mark(&mut JsonObject::new(), 16, 3));
    }
}
