//! The signs of areas: the arrow of a route, the symbol of what is restricted, the mark of a caution or of
//! information, and the symbol of what an area is, such as an anchorage, with its name.
//!
//! S-52 centers these symbols in their area (Presentation Library 4.0, Part I, Appendix B). A tile holds only
//! a cut of an area, and neighboring charts each hold a piece of it, so a client that centers them draws
//! several, over the limits and each other. The tile encoder places them instead, and adds each as a point of
//! the tile layer [`LAYER`], which only this module's style layers read. [`of`] says which signs an area has.
//!
//! The points are not in the layer of the area's own class, because the MX Mariner apps bundle a style, and
//! those released before this layer draw other symbols at the points of several of these classes. For them the
//! areas keep their `SY` prop too.
//!
//! What a sign says in words belongs to it: the name of an anchorage, a berth or a pilot boarding place, the
//! bearing of a recommended track. [`SignTexts`] writes it at the same point. The bracket of a swept area and the
//! depth it is swept to are one symbol, which [`SweptDepths`] draws.

use std::ops::RangeInclusive;

use njord_model::JsonObject;

use crate::layers::bearing::BEARING;
use crate::layers::prelude::*;
use crate::layers::restriction;
use crate::layers::soundg;
use crate::validity;

/// The tile layer of the signs. It is no S-57 class.
pub const LAYER: &str = "SIGN";

/// The classes whose areas can have a sign: the routes, those that can carry a restriction, those that say
/// something, and those with a symbol of their own. The last two are the inland twins of `ACHARE` and `ACHBRT`.
pub const CLASSES: [&str; 31] = [
    "TSSLPT", "RCTLPT", "TWRTPT", "DWRTPT", "TSSRON", "TSSCRS", "PRCARE", "RESARE", "ACHARE",
    "CBLARE", "DMPGRD", "DRGARE", "FAIRWY", "ICNARE", "ISTZNE", "MARCUL", "MIPARE", "OSPARE",
    "PIPARE", "SPLARE", "SUBTLN", "CTNARE", "CTSARE", "RECTRC", "ACHBRT", "PILBOP", "SWPARE",
    "PRDARE", "WEDKLP", "achare", "achbrt",
];

/// The prop of a sign that has no room at its tile's own zoom: the zoom from which it is shown.
///
/// A client that has no deeper tile stretches the one it has, as the MX Mariner apps do past the last zoom of
/// a region archive, so a sign that never fits in a tile would be missing for good.
pub const FROM_ZOOM: &str = "_SZ";

/// The prop of a swept depth that meets nothing in the tile but what may give way to it: deeper soundings, the
/// names of waters and the nature of the seabed. The server sets it.
pub const CLEAR: &str = "_CR";

/// The zooms from which a sign can be shown late. The first is that of the least detailed chart that is worth
/// stretching, the last the deepest of the apps.
pub const LATE_ZOOMS: RangeInclusive<u32> = 11..=18;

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
/// restrictions from the gravest, then the small marks of cautions and information. The symbols of what an area
/// is come after them, those that are read by name first, and kelp last, because its outline tells most of it.
/// A berth is before the anchorage it is part of, which has more room. The letters of a deep water route yield
/// to all.
///
/// The bans on anchoring are there twice. Where an anchorage only restricts anchoring, as for some vessels, that
/// comes after its anchor: alone it would say that the anchorage is none.
const LOOKS: [Look; 55] = [
    arrow(Sprite::TSSLPT51, [24.0, 52.0]),
    arrow(Sprite::RCTLPT52, [26.0, 56.0]),
    arrow(Sprite::TWRTPT53, [26.0, 56.0]),
    arrow(Sprite::TWRTPT52, [26.5, 56.5]),
    arrow(Sprite::DWRUTE51, [24.5, 58.0]),
    arrow(Sprite::FAIRWY51, [24.0, 52.0]),
    arrow(Sprite::FAIRWY52, [24.0, 52.5]),
    arrow(Sprite::RECTRC55, [13.0, 66.5]),
    arrow(Sprite::RECTRC56, [13.0, 57.5]),
    arrow(Sprite::RECTRC57, [13.0, 40.0]),
    arrow(Sprite::RECTRC58, [13.0, 47.0]),
    upright(Sprite::TSLDEF51, [47.0, 52.0], [0.0, 0.0]),
    upright(Sprite::RTLDEF51, [46.0, 56.0], [0.0, 0.0]),
    upright(Sprite::TWRDEF51, [53.0, 56.5], [0.0, 0.0]),
    upright(Sprite::TSSRON51, [36.0, 37.0], [0.0, 0.0]),
    upright(Sprite::TSSCRS51, [40.0, 40.5], [15.25, -11.25]),
    upright(Sprite::PRCARE12, [15.0, 20.0], [0.0, 0.0]),
    upright(Sprite::RECDEF51, [66.5, 18.0], [0.0, 0.0]),
    upright(Sprite::ITZARE51, [46.0, 36.5], [0.0, 0.0]),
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
    upright(Sprite::PILBOP02, [21.0, 21.5], [0.0, 0.0]),
    upright(Sprite::ACHBRT07, [20.5, 20.5], [0.0, 0.0]),
    upright(Sprite::ACHARE51, [47.5, 50.5], [0.0, 0.0]),
    upright(Sprite::ACHARE02, [16.5, 20.0], [0.0, 0.0]),
    upright(Sprite::ACHRES61, [55.5, 51.0], [-12.0, -9.5]),
    upright(Sprite::ACHRES71, [56.0, 51.0], [-8.0, -9.5]),
    upright(Sprite::ACHRES51, [48.0, 51.0], [-12.0, -9.5]),
    upright(Sprite::SWPARE51, [45.0, 15.5], [0.0, 0.0]),
    upright(Sprite::CBLARE51, [18.0, 45.5], [0.0, 0.0]),
    upright(Sprite::QUARRY01, [26.5, 26.5], [0.0, 0.0]),
    upright(Sprite::RFNERY11, [28.0, 28.0], [0.0, 0.0]),
    upright(Sprite::RFNERY01, [27.0, 27.0], [0.0, 0.0]),
    upright(Sprite::TMBYRD01, [17.5, 17.5], [0.0, 0.0]),
    upright(Sprite::TNKFRM11, [31.5, 31.5], [0.0, 0.0]),
    upright(Sprite::TNKFRM01, [30.0, 30.0], [0.0, 0.0]),
    upright(Sprite::WNDFRM61, [32.0, 32.0], [0.0, 0.0]),
    upright(Sprite::WNDFRM51, [30.5, 30.5], [0.0, 0.0]),
    upright(Sprite::WEDKLP03, [39.0, 10.5], [0.0, 0.0]),
    upright(Sprite::DWRTPT51, [62.0, 38.0], [0.0, 15.0]),
];

/// The arrows of recommended tracks, which have their bearing beside them.
const TRACKS: [Sprite; 4] = [
    Sprite::RECTRC55,
    Sprite::RECTRC56,
    Sprite::RECTRC57,
    Sprite::RECTRC58,
];

/// The `CATACH` of an anchorage that has moorings for small craft, which S-52 gives another symbol.
const SMALL_CRAFT_MOORINGS: i32 = 8;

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

    /// The sign of a restriction in an anchorage that does not prohibit anchoring. One that is about anchoring
    /// yields to the anchor there.
    fn in_anchorage(self) -> Sign {
        LOOKS
            .iter()
            .rposition(|look| look.sprite == self.sprite())
            .map_or(self, Sign)
    }

    /// Every sign, in order of precedence, those with two places in it once.
    pub fn all() -> impl Iterator<Item = Sign> {
        (0..LOOKS.len())
            .map(Sign)
            .filter(|sign| Sign::named(sign.sprite().as_str()) == Some(*sign))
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
    /// two cautions only when they say the same, and two areas whose sign has a text only when it is the same.
    pub fn group(self, layer: &str, props: &JsonObject) -> String {
        let mut group = validity::key(props);
        let mut add = |text: &str| {
            // The same text is spaced differently from chart to chart.
            let words: Vec<&str> = text.split_whitespace().collect();
            group.push('\n');
            group.push_str(&words.join(" "));
        };
        let prop = |key: &str| string_value(props, key).unwrap_or_default();
        match self.sprite() {
            Sprite::CHINFO06 | Sprite::CHINFO07 => {
                add(layer);
                for key in ["OBJNAM", "INFORM", "TXTDSC"] {
                    add(&prop(key));
                }
            }
            Sprite::ACHARE51 | Sprite::ACHARE02 | Sprite::PILBOP02 => add(&prop("OBJNAM")),
            // A berth is for one ship, so each needs its own even without a name.
            Sprite::ACHBRT07 => {
                let name = Some(prop("OBJNAM")).filter(|name| !name.is_empty());
                add(&name.unwrap_or_else(|| prop("LNAM")));
            }
            Sprite::SWPARE51 => add(&prop("DRVAL1")),
            sprite if TRACKS.contains(&sprite) => add(&prop(BEARING)),
            _ => {}
        }
        group
    }

    /// Makes the props of an area those of this sign's point, whose symbol is `SY`, in a tile of zoom `z` where
    /// it has room `zooms` later. False when no zoom shows it.
    pub fn mark(self, props: &mut JsonObject, z: u32, zooms: u32) -> bool {
        props.shift_remove(restriction::SYMBOL);
        props.insert("SY".into(), self.sprite().as_str().into());
        if self.sprite() == Sprite::SWPARE51
            && let Some(depth) = double_value(props, "DRVAL1")
        {
            add_sounding_conversions(props, depth);
        }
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
    let conspicuous = Convis::of(props) == Some(Convis::VISUAL_CONSPICUOUS);
    // An arrow without a direction would point north.
    let route = |undirected: Sprite| {
        prop("SY")
            .filter(|_| directed)
            .or(Some(undirected.as_str()))
    };
    let own = |sprite: Sprite| (Some(sprite.as_str()), None);
    // The symbol of the area itself, and the letters beside it.
    let symbols = match layer {
        "TSSLPT" if directed => own(Sprite::TSSLPT51),
        "RCTLPT" => (route(Sprite::RTLDEF51), None),
        "TWRTPT" => (route(Sprite::TWRDEF51), None),
        "DWRTPT" => (route(Sprite::TSLDEF51), Some(Sprite::DWRTPT51.as_str())),
        "TSSRON" => own(Sprite::TSSRON51),
        "TSSCRS" => own(Sprite::TSSCRS51),
        "PRCARE" => own(Sprite::PRCARE12),
        "FAIRWY" if directed => match Trafic::of(props) {
            Some(Trafic::INBOUND | Trafic::OUTBOUND | Trafic::ONE_WAY) => own(Sprite::FAIRWY51),
            Some(Trafic::TWO_WAY) => own(Sprite::FAIRWY52),
            None => (None, None),
        },
        "RECTRC" if directed => (prop("LP"), None),
        "RECTRC" => own(Sprite::RECDEF51),
        "ISTZNE" => own(Sprite::ITZARE51),
        "OSPARE" | "SUBTLN" => own(Sprite::CTYARE51),
        "CTNARE" | "MIPARE" => own(Sprite::CHINFO06),
        "ICNARE" | "SPLARE" | "DMPGRD" | "PIPARE" | "CTSARE" => own(Sprite::CHINFO07),
        "ACHARE" | "achare" if int_values(props, "CATACH").contains(&SMALL_CRAFT_MOORINGS) => {
            own(Sprite::ACHARE02)
        }
        "ACHARE" | "achare" => own(Sprite::ACHARE51),
        "ACHBRT" | "achbrt" => own(Sprite::ACHBRT07),
        "PILBOP" => own(Sprite::PILBOP02),
        "SWPARE" => own(Sprite::SWPARE51),
        "CBLARE" => own(Sprite::CBLARE51),
        "WEDKLP" => own(Sprite::WEDKLP03),
        // The other categories have none in S-52.
        "PRDARE" => match Catpra::of(props) {
            Some(Catpra::QUARRY) => own(Sprite::QUARRY01),
            Some(Catpra::TIMBER_YARD) => own(Sprite::TMBYRD01),
            Some(Catpra::REFINERY_AREA) if conspicuous => own(Sprite::RFNERY11),
            Some(Catpra::REFINERY_AREA) => own(Sprite::RFNERY01),
            Some(Catpra::TANK_FARM) if conspicuous => own(Sprite::TNKFRM11),
            Some(Catpra::TANK_FARM) => own(Sprite::TNKFRM01),
            Some(Catpra::WIND_FARM) if conspicuous => own(Sprite::WNDFRM61),
            Some(Catpra::WIND_FARM) => own(Sprite::WNDFRM51),
            _ => (None, None),
        },
        _ => (None, None),
    };
    let restricted = prop(restriction::SYMBOL)
        .filter(|_| CLASSES.contains(&layer))
        // An offshore production area has the caution that a restriction can be drawn as.
        .filter(|symbol| symbols.0 != Some(*symbol));
    let prohibited = || Restrn::of(props).contains(&Restrn::ANCHORING_PROHIBITED);
    let restricted = restricted.and_then(Sign::named).map(|sign| match layer {
        "ACHARE" | "achare" if !prohibited() => sign.in_anchorage(),
        _ => sign,
    });
    [symbols.0, symbols.1]
        .into_iter()
        .flatten()
        .filter_map(Sign::named)
        .chain(restricted)
        .collect()
}

/// The room that a swept depth takes in screen pixels, from the middle of its bracket: left and right, up, and
/// down to the end of the text below. [`SweptDepths`] draws it so.
pub const SWEPT_ROOM: [f64; 3] = [41.0, 16.0, 33.0];

/// The depth in meters that a sign says its area is swept to, by the props of the sign. `None` for another sign
/// and for one that is shown late.
pub fn swept_depth(sign: &JsonObject) -> Option<f64> {
    let is_swept = sign.get("SY").and_then(Value::as_str) == Some(Sprite::SWPARE51.as_str());
    double_value(sign, "METERS").filter(|_| is_swept && !sign.contains_key(FROM_ZOOM))
}

/// Half the width and height in screen pixels of the sign drawn with a sprite, whichever way it is turned.
pub fn room(sprite: &str) -> [f64; 2] {
    let Some(sign) = Sign::named(sprite) else {
        return [0.0; 2];
    };
    let [x, y] = sign.offset().map(|v| f64::from(v.abs()));
    let [width, height] = sign.size().map(|v| f64::from(v) / 2.0);
    // The client keeps the empty part of a sprite clear too.
    let [width, height] = [width + x + 2.0, height + y + 2.0];
    if sign.is_turned() {
        [width.max(height); 2]
    } else {
        [width, height]
    }
}

/// Whether something would meet a swept depth: `away` is how far its middle is from the place of the sign, right
/// and down, and `half` is half its width and height, all in screen pixels.
pub fn meets_swept_depth(away: [f64; 2], half: [f64; 2]) -> bool {
    let [across, up, down] = SWEPT_ROOM;
    away[0].abs() < across + half[0] && (-up - half[1]..down + half[1]).contains(&away[1])
}

/// Selects the signs that are shown `from` a zoom, or at once, and whose symbol is in `sprites`, or is not,
/// by the `operator` `in` or `!in`.
fn shown_from(
    from: Option<u32>,
    operator: &str,
    sprites: impl IntoIterator<Item = Sprite>,
) -> Value {
    let mut symbols = vec![json!(operator), json!("SY")];
    symbols.extend(sprites.into_iter().map(|s| json!(s.as_str())));
    let when = match from {
        Some(zoom) => json!(["==", FROM_ZOOM, zoom]),
        None => json!(["!has", FROM_ZOOM]),
    };
    json!([filters::ALL, symbols, when])
}

/// The symbols that [`SweptDepths`] draws.
const SWEPT: [Sprite; 1] = [Sprite::SWPARE51];

/// Hides something before a zoom.
///
/// Not `minzoom`: MapLibre leaves a layer out of a tile that is of a lesser zoom, also when it stretches that
/// tile. Opacity goes by the zoom of the map.
fn opaque_from(zoom: u32) -> Option<Value> {
    Some(json!(["step", ["zoom"], 0, zoom, 1]))
}

/// Draws the signs, over every water area and its limits. [`SweptDepths`] draws those of swept areas.
#[derive(Clone, Copy, Debug, Default)]
pub struct Signs;

impl Signs {
    /// The arrows and the upright signs among those that are shown `from` a zoom, or at once.
    fn shown(b: &mut LayerBuilder, from: Option<u32>) -> [Layer; 2] {
        let turned = || {
            let turned = Sign::all().filter(|s| s.is_turned());
            turned.map(Sign::sprite)
        };
        let arrows = b.point_layer_from_symbol(PointSymbolOpts {
            anchor: Anchor::Center,
            icon_rotate: Some(IconRot::Property("ORIENT".into())),
            icon_rotation_alignment: Some(IconRotationAlignment::Map),
            filter: Some(shown_from(from, "in", turned())),
            ..Default::default()
        });
        let mut upright = b.point_layer_from_symbol(PointSymbolOpts {
            anchor: Anchor::Center,
            filter: Some(shown_from(from, "!in", turned().chain(SWEPT))),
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
                layer.paint = Some(Paint {
                    icon_opacity: opaque_from(zoom),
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

/// The size of the text of a sign in pixels.
const TEXT_SIZE: f32 = 14.0;

/// Where a text can be around its symbol. The further off, the more texts find room between the soundings, and
/// the more of them are in a neighboring area, whose number or depth they then seem to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Around {
    /// Berths border each other and are hardly wider than their numbers: only below and above.
    Berth,
    /// A swept depth is read with its bracket, and beside it can be a small area of another depth.
    Swept,
    /// The one place that is known to be free.
    Cleared,
    /// The names of large areas, and bearings.
    Free,
}

impl Around {
    /// The spaces between the symbol and the text in ems, in the order they are tried. With less than half an em
    /// MapLibre sees the two collide, unless they are of one layer as a swept depth is.
    fn gaps(self) -> &'static [f32] {
        match self {
            Around::Berth => &[0.5, 0.65, 0.8, 0.95],
            Around::Swept | Around::Cleared => &[0.4],
            Around::Free => &[0.5, 1.05, 1.75],
        }
    }

    /// How many of the places at each of these are tried.
    fn sides(self) -> usize {
        match self {
            Around::Berth | Around::Swept => 6,
            Around::Cleared => 1,
            Around::Free => 16,
        }
    }
}

/// Writes the texts of the signs, each at the point of its sign, and from the same zoom. A swept depth is drawn
/// here with its bracket, unless [`SweptDepths`] draws it.
///
/// A text is below its symbol, or in another place [around](Around) it when it would meet something there. It
/// can reach over the limits of the area, which its symbol cannot.
///
/// They are registered below every other symbol and label at sea. MapLibre places the labels of the upper
/// layers first, so a text hides no sounding, danger, mark, sign or name, and is itself missing when there is
/// no room on any side, until the user zooms in.
#[derive(Clone, Copy, Debug, Default)]
pub struct SignTexts;

impl SignTexts {
    /// The key it is registered under.
    pub const KEY: &'static str = "SIGN_TEXT";

    /// The signs with a text, and the text as an expression.
    ///
    /// The words are S-52's (Presentation Library 4.0, Part I, Appendix B), but for `Plt`, which it has at a
    /// boarding place that is a point.
    fn texts() -> Vec<(Vec<Sprite>, Value)> {
        let prop = |key: &str| json!(["get", key]);
        let when = |key: &str, text: Value| json!(["case", ["has", key], text, ""]);
        let name = |prefix: &str| when("OBJNAM", json!(["concat", prefix, prop("OBJNAM")]));
        vec![
            (vec![Sprite::ACHARE51, Sprite::ACHARE02], name("")),
            (vec![Sprite::ACHBRT07], name("Nr ")),
            (vec![Sprite::PILBOP02], name("Plt ")),
            (TRACKS.to_vec(), when(BEARING, prop(BEARING))),
        ]
    }

    /// The places for a text around a symbol of a size in pixels, in the order they are tried, as pairs of the
    /// side of the text that is at the symbol and its distance from the symbol's middle in ems.
    fn places([width, height]: [f32; 2], around: Around) -> Value {
        let ems = |v: f32| (v * 100.0).round() / 100.0;
        let (w, h) = (width / 2.0 / TEXT_SIZE, height / 2.0 / TEXT_SIZE);
        let mut places = Vec::new();
        for gap in around.gaps() {
            let (x, y) = (w + gap, h + gap);
            let sides = [
                // Below and above, in the middle and along the symbol's edges.
                (Anchor::Top, 0.0, y),
                (Anchor::Bottom, 0.0, -y),
                (Anchor::TopLeft, -w, y),
                (Anchor::TopRight, w, y),
                (Anchor::BottomLeft, -w, -y),
                (Anchor::BottomRight, w, -y),
                // Beside it, likewise.
                (Anchor::Left, x, 0.0),
                (Anchor::Right, -x, 0.0),
                (Anchor::TopLeft, x, -h),
                (Anchor::TopRight, -x, -h),
                (Anchor::BottomLeft, x, h),
                (Anchor::BottomRight, -x, h),
                // Off its corners.
                (Anchor::TopLeft, x, y),
                (Anchor::TopRight, -x, y),
                (Anchor::BottomLeft, x, -y),
                (Anchor::BottomRight, -x, -y),
            ];
            for (anchor, x, y) in sides.into_iter().take(around.sides()) {
                places.push(json!(anchor));
                places.push(json!([ems(x), ems(y)]));
            }
        }
        json!(["literal", places])
    }

    /// The places for the text of every sign, as an expression.
    fn all_places() -> Value {
        let size = |sprite: Sprite| Sign::named(sprite.as_str()).map_or([0.0; 2], Sign::size);
        // The longest arrow stands for all. What it takes up goes by how far it is from upright.
        let [width, height] = size(TRACKS[0]);
        let half = std::f32::consts::FRAC_1_SQRT_2 * (width + height);
        let from_upright = json!(["abs", ["-", ["%", ["+", ["get", "ORIENT"], 90], 180], 90]]);
        let track = json!([
            "step",
            from_upright,
            Self::places([width, height], Around::Free),
            22.5,
            Self::places([half, half], Around::Free),
            67.5,
            Self::places([height, width], Around::Free),
        ]);
        json!([
            "match",
            ["get", "SY"],
            Sprite::ACHARE51.as_str(),
            Self::places(size(Sprite::ACHARE51), Around::Free),
            Sprite::ACHBRT07.as_str(),
            Self::places(size(Sprite::ACHBRT07), Around::Berth),
            TRACKS.map(Sprite::as_str),
            track,
            // The others are small, and of about one size.
            Self::places(size(Sprite::PILBOP02), Around::Free),
        ])
    }

    /// The swept depths that may have no room, which yield as the texts do.
    fn swept(b: &mut LayerBuilder, from: Option<u32>) -> Layer {
        let id = match from {
            Some(zoom) => format!("{}_swept_{zoom}", Self::KEY),
            None => format!("{}_swept", Self::KEY),
        };
        let filter = json!([filters::ALL, ["!has", CLEAR], shown_from(from, "in", SWEPT)]);
        let mut layer = swept_layer(b, id, filter, Around::Swept);
        if let (Some(paint), Some(zoom)) = (&mut layer.paint, from) {
            paint.text_opacity = opaque_from(zoom);
            paint.icon_opacity = opaque_from(zoom);
        }
        layer
    }

    fn shown(b: &mut LayerBuilder, from: Option<u32>) -> Layer {
        let texts = Self::texts();
        let mut text = vec![json!("match"), json!(["get", "SY"])];
        for (sprites, of_sign) in &texts {
            let sprites: Vec<_> = sprites.iter().map(|s| s.as_str()).collect();
            text.extend([json!(sprites), of_sign.clone()]);
        }
        text.push(json!(""));
        let signs = texts
            .iter()
            .flat_map(|(sprites, _)| sprites.iter().copied());
        let filter = Some(shown_from(from, "in", signs));
        let mut layer = b.text_layer(
            Value::Array(text),
            TextLayerOpts {
                filter,
                ..Default::default()
            },
        );
        if let Some(layout) = &mut layer.layout {
            layout.text_anchor = None;
            layout.text_variable_anchor_offset = Some(Self::all_places());
            layout.text_justify = Some(TextJustify::Auto);
            layout.text_size = Some(TEXT_SIZE);
            // What it must keep clear of has a padding already.
            layout.text_padding = Some(0.0);
        }
        if let (Some(paint), Some(zoom)) = (&mut layer.paint, from) {
            paint.text_opacity = opaque_from(zoom);
        }
        layer
    }
}

impl Layerable for SignTexts {
    fn source_layer(&self) -> Option<&str> {
        Some(LAYER)
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        // The latest is lowest. One that is not shown yet takes room all the same, and there only from those
        // that are shown later still.
        let mut layers = Vec::new();
        for from in LATE_ZOOMS.rev().map(Some).chain([None]) {
            layers.push(Self::swept(b, from));
            layers.push(Self::shown(b, from));
        }
        layers
    }
}

/// The bracket of a swept area with the depth it is swept to, `swept to 42` as S-52 has it (Presentation Library
/// 4.0, Part I, Appendix B), in the unit and form of the soundings.
///
/// The two are one symbol, which is drawn whole or not at all: on a paper chart the number at a bracket is the
/// swept depth, so with an empty bracket the nearest sounding, which is deeper, would be taken for it. For the
/// same reason it is not drawn where it would meet another symbol or a sounding.
fn swept_layer(b: &mut LayerBuilder, id: String, filter: Value, around: Around) -> Layer {
    let mut text = vec![json!("format"), json!("swept to "), json!({})];
    text.extend(soundg::depth_sections(b.depth));
    let filter = json!([filters::ALL, ["has", "METERS"], filter]);
    let mut layer = b.text_layer(
        Value::Array(text),
        TextLayerOpts {
            filter: Some(filter),
            ..Default::default()
        },
    );
    layer.id = id;
    if let Some(layout) = &mut layer.layout {
        let size = Sign::named(Sprite::SWPARE51.as_str()).map_or([0.0; 2], Sign::size);
        layout.icon_image = Some(json!(["get", "SY"]));
        layout.icon_anchor = Some(Anchor::Center);
        // No number stands right over the bracket.
        layout.icon_padding = Some(8.0);
        layout.text_anchor = None;
        layout.text_variable_anchor_offset = Some(SignTexts::places(size, around));
        layout.text_justify = Some(TextJustify::Auto);
        layout.text_size = Some(TEXT_SIZE);
        layout.symbol_sort_key = Some(json!(["get", "METERS"]));
    }
    layer
}

/// Draws the swept depths that have [room](CLEAR), with their text below the bracket. [`SignTexts`] draws the
/// others.
///
/// They are registered above the names of waters and the soundings that [give way](soundg::GIVES_WAY), so that
/// nothing keeps them from being drawn.
#[derive(Clone, Copy, Debug, Default)]
pub struct SweptDepths;

impl SweptDepths {
    /// The key it is registered under.
    pub const KEY: &'static str = "SIGN_SWEPT";
}

impl Layerable for SweptDepths {
    fn source_layer(&self) -> Option<&str> {
        Some(LAYER)
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![swept_layer(
            b,
            Self::KEY.into(),
            json!(["has", CLEAR]),
            Around::Cleared,
        )]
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
            (
                "CBLARE",
                json!({"RESTRN": [1, 24]}),
                &["CBLARE51", "ACHRES61"],
            ),
            ("CBLARE", json!({}), &["CBLARE51"]),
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

    #[test]
    fn areas_have_the_symbol_of_what_they_are() {
        for (layer, props, expected) in [
            ("ACHARE", json!({"CATACH": ["1"]}), &["ACHARE51"][..]),
            ("ACHARE", json!({"CATACH": ["7", "8"]}), &["ACHARE02"]),
            ("achare", json!({}), &["ACHARE51"]),
            ("ACHBRT", json!({}), &["ACHBRT07"]),
            ("achbrt", json!({}), &["ACHBRT07"]),
            ("PILBOP", json!({}), &["PILBOP02"]),
            ("SWPARE", json!({}), &["SWPARE51"]),
            ("WEDKLP", json!({}), &["WEDKLP03"]),
            ("ISTZNE", json!({}), &["ITZARE51"]),
            ("DMPGRD", json!({}), &["CHINFO07"]),
            ("PIPARE", json!({"RESTRN": [1]}), &["CHINFO07", "ACHRES51"]),
            ("CTSARE", json!({}), &["CHINFO07"]),
            // The caution of the area and that of its restriction are the same symbol.
            ("OSPARE", json!({"RESTRN": [13]}), &["CTYARE51"]),
            ("OSPARE", json!({"RESTRN": [7]}), &["CTYARE51", "ENTRES51"]),
            ("FAIRWY", json!({"ORIENT": 9, "TRAFIC": 1}), &["FAIRWY51"]),
            ("FAIRWY", json!({"ORIENT": 9, "TRAFIC": 4}), &["FAIRWY52"]),
            ("FAIRWY", json!({"ORIENT": 9}), &[]),
            ("FAIRWY", json!({"TRAFIC": 4}), &[]),
            ("RECTRC", json!({"ORIENT": 9, "TRAFIC": 4}), &["RECTRC55"]),
            (
                "RECTRC",
                json!({"ORIENT": 9, "TRAFIC": 4, "CATTRK": 1}),
                &["RECTRC56"],
            ),
            ("RECTRC", json!({"ORIENT": 9, "TRAFIC": 3}), &["RECTRC57"]),
            (
                "RECTRC",
                json!({"ORIENT": 9, "TRAFIC": 1, "CATTRK": 1}),
                &["RECTRC58"],
            ),
            ("RECTRC", json!({"ORIENT": 9}), &["RECDEF51"]),
            ("RECTRC", json!({"TRAFIC": 4}), &["RECDEF51"]),
            ("PRDARE", json!({"CATPRA": 1}), &["QUARRY01"]),
            ("PRDARE", json!({"CATPRA": 5}), &["RFNERY01"]),
            ("PRDARE", json!({"CATPRA": 5, "CONVIS": 1}), &["RFNERY11"]),
            ("PRDARE", json!({"CATPRA": 6}), &["TMBYRD01"]),
            ("PRDARE", json!({"CATPRA": 7}), &[]),
            ("PRDARE", json!({"CATPRA": 8, "CONVIS": 2}), &["TNKFRM01"]),
            ("PRDARE", json!({"CATPRA": 8, "CONVIS": 1}), &["TNKFRM11"]),
            ("PRDARE", json!({"CATPRA": 9}), &["WNDFRM51"]),
            ("PRDARE", json!({"CATPRA": 9, "CONVIS": 1}), &["WNDFRM61"]),
        ] {
            assert_eq!(signs(layer, &props), expected, "{layer} {props}");
        }
    }

    /// Routes and restrictions come before cautions, those before information, and that before the symbols of
    /// what an area is. A berth is before the anchorage it is in. The letters of a deep water route are last.
    #[test]
    fn signs_are_in_order_of_precedence() {
        let order = [
            "TSSLPT51", "FAIRWY51", "RECTRC57", "ITZARE51", "ENTRES61", "ACHRES51", "INFARE51",
            "CHINFO06", "CHINFO07", "ACHBRT07", "ACHARE51", "CBLARE51", "WEDKLP03", "DWRTPT51",
        ]
        .map(|sprite| Sign::named(sprite).unwrap());
        assert!(order.is_sorted());
    }

    /// Where an anchorage restricts anchoring, the sign of that yields to its anchor. That of another area does
    /// not, and neither does a ban on entry or one on anchoring.
    #[test]
    fn an_anchorage_is_marked_before_a_restriction_on_anchoring() {
        let order = |layer: &str, restrictions: Value| {
            let mut feature = ChartFeature {
                layer: layer.into(),
                props: json!({"RESTRN": restrictions}).as_object().unwrap().clone(),
                ..Default::default()
            };
            LayerFactory::new(SymbologyConfig::default(), ColorLibrary::default())
                .pre_tile_encode(&mut feature);
            let mut signs = of(layer, &feature.props);
            signs.sort();
            signs
                .iter()
                .map(|s| s.sprite().as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(order("ACHARE", json!([2])), ["ACHARE51", "ACHRES51"]);
        assert_eq!(order("achare", json!(["2"])), ["ACHARE51", "ACHRES51"]);
        assert_eq!(order("ACHARE", json!([2, 4])), ["ACHARE51", "ACHRES61"]);
        assert_eq!(order("ACHARE", json!([1])), ["ACHRES51", "ACHARE51"]);
        assert_eq!(order("achare", json!(["1"])), ["ACHRES51", "ACHARE51"]);
        assert_eq!(order("ACHARE", json!([1, 2])), ["ACHRES51", "ACHARE51"]);
        assert_eq!(order("ACHARE", json!([7])), ["ENTRES51", "ACHARE51"]);
        assert_eq!(order("ACHARE", json!([2, 7]))[1], "ACHARE51");
        assert_eq!(order("CBLARE", json!([2])), ["ACHRES51", "CBLARE51"]);
        // The style names each symbol once.
        let mut sprites: Vec<_> = Sign::all().map(|s| s.sprite().as_str()).collect();
        let count = sprites.len();
        sprites.sort();
        sprites.dedup();
        assert_eq!(sprites.len(), count);
    }

    /// The name of an area is at its sign, so two that are named differently have two. The parts of one on
    /// neighboring charts have the same name.
    #[test]
    fn areas_share_a_sign_when_its_text_is_the_same() {
        let group = |sprite: &str, props: Value| {
            let props = props.as_object().unwrap();
            Sign::named(sprite).unwrap().group("", props)
        };
        for sprite in ["ACHARE51", "ACHARE02", "PILBOP02", "ACHBRT07"] {
            let named = |name: &str, id: &str| group(sprite, json!({"OBJNAM": name, "LNAM": id}));
            assert_eq!(named("Area 1", "A"), named("Area  1", "B"), "{sprite}");
            assert_ne!(named("Area 1", "A"), named("Area 2", "B"), "{sprite}");
        }
        let berth = |id: &str| group("ACHBRT07", json!({"LNAM": id}));
        assert_ne!(berth("A"), berth("B"));
        let swept = |depth: f64, id: &str| group("SWPARE51", json!({"DRVAL1": depth, "LNAM": id}));
        assert_eq!(swept(11.0, "A"), swept(11.0, "B"));
        assert_ne!(swept(11.0, "A"), swept(12.0, "B"));
        let track = |bearing: &str| group("RECTRC55", json!({"_BRG": bearing}));
        assert_ne!(track("055 deg"), track("057 deg"));
        // The sign of cables says no more than that they are there.
        let cables = |name: &str| group("CBLARE51", json!({"OBJNAM": name}));
        assert_eq!(cables("A"), cables("B"));
    }

    /// The depth an area is swept to is in the tile in every unit, as soundings are, and only at its sign.
    #[test]
    fn a_swept_area_has_its_depth_in_every_unit() {
        let area = json!({"DRVAL1": 11.2});
        let mut props = area.as_object().unwrap().clone();
        assert!(Sign::named("SWPARE51").unwrap().mark(&mut props, 14, 0));
        for (key, value) in [
            ("METERS_W", 11),
            ("METERS_T", 2),
            ("FEET", 36),
            ("FATHOMS", 6),
        ] {
            assert_eq!(props[key], value, "{key}");
        }
        let mut props = area.as_object().unwrap().clone();
        assert!(Sign::named("ENTRES51").unwrap().mark(&mut props, 14, 0));
        assert!(!props.contains_key("FEET"));
    }

    fn colored() -> LayerFactory {
        let colors = njord_testdata::load(
            &njord_testdata::repo_root().join("crates/njord-server/resources/colors.json"),
        );
        LayerFactory::new(
            SymbologyConfig::default(),
            ColorLibrary::new(serde_json::from_value(colors).unwrap()),
        )
    }

    /// The text of a sign is shown from the zoom its symbol is. Before, it can only be in the way of those that
    /// come later still, which are lower.
    #[test]
    fn a_text_waits_with_its_symbol() {
        let theme = njord_model::Theme::Mode(njord_model::ThemeMode::Day);
        for depth in [Depth::Meters, Depth::Feet, Depth::Fathoms] {
            let factory = colored();
            let entry = factory.get(SignTexts::KEY).unwrap();
            let layers = json!(entry.layers(&factory.cx, depth, &theme));
            let layers = layers.as_array().unwrap();
            assert_eq!(layers.len(), 2 * (1 + LATE_ZOOMS.count()));
            // The swept depths of a zoom, then its texts.
            let zooms = LATE_ZOOMS.rev().map(Some).chain([None]);
            for (i, (layer, from)) in layers.iter().zip(zooms.flat_map(|z| [z, z])).enumerate() {
                assert_eq!(layer["source-layer"], LAYER);
                let filter = if i % 2 == 0 {
                    assert_eq!(layer["filter"][2][1], json!(["!has", CLEAR]));
                    &layer["filter"][2][2]
                } else {
                    &layer["filter"]
                };
                assert_eq!(filter[1][0], "in");
                match from {
                    None => {
                        assert_eq!(filter[2], json!(["!has", FROM_ZOOM]));
                        assert_eq!(layer["paint"].get("text-opacity"), None);
                    }
                    Some(zoom) => {
                        assert_eq!(filter[2], json!(["==", FROM_ZOOM, zoom]));
                        let opacity = json!(["step", ["zoom"], 0, zoom, 1]);
                        if i % 2 == 0 {
                            assert_eq!(layer["paint"]["icon-opacity"], opacity);
                        }
                        assert_eq!(layer["paint"]["text-opacity"], opacity);
                    }
                }
                for free in ["text-ignore-placement", "text-allow-overlap"] {
                    assert_ne!(layer["layout"].get(free), Some(&json!(true)));
                }
            }
        }
    }

    /// The bracket of a swept area is never without the depth nor over another symbol: they are one symbol, which
    /// overlaps nothing. No other layer draws the bracket.
    #[test]
    fn a_swept_depth_and_its_bracket_are_one() {
        let theme = njord_model::Theme::Mode(njord_model::ThemeMode::Day);
        for depth in [Depth::Meters, Depth::Feet, Depth::Fathoms] {
            let factory = colored();
            let layers = |key: &str| {
                let layers = factory.get(key).unwrap().layers(&factory.cx, depth, &theme);
                json!(layers).as_array().unwrap().clone()
            };
            let texts = layers(SignTexts::KEY);
            let swept: Vec<Value> = layers(SweptDepths::KEY)
                .into_iter()
                .chain(texts.into_iter().step_by(2))
                .collect();
            assert_eq!(swept.len(), 2 + LATE_ZOOMS.count());
            for layer in &swept {
                assert_eq!(layer["filter"][1], json!(["has", "METERS"]));
                let layout = &layer["layout"];
                assert_eq!(layout["icon-image"], json!(["get", "SY"]));
                assert_eq!(layout["text-field"][1], "swept to ");
                for apart in [
                    "icon-optional",
                    "text-optional",
                    "icon-allow-overlap",
                    "text-allow-overlap",
                    "icon-ignore-placement",
                    "text-ignore-placement",
                ] {
                    assert_ne!(layout.get(apart), Some(&json!(true)), "{apart}");
                }
            }
            assert_eq!(swept[0]["filter"][2], json!(["has", CLEAR]));
            for layer in layers(LAYER) {
                let symbols = layer["filter"][1].as_array().unwrap();
                let has_it = symbols.contains(&json!("SWPARE51"));
                assert_eq!(has_it, symbols[0] == "!in", "{symbols:?}");
            }
        }
    }

    /// What is in the room of a swept depth meets it: its bracket is above its place, and the text below.
    #[test]
    fn a_swept_depth_takes_the_room_of_its_symbol_and_text() {
        let meets = |x: f64, y: f64| meets_swept_depth([x, y], [10.0, 8.0]);
        assert!(meets(0.0, 0.0) && meets(50.0, 0.0) && meets(-50.0, 0.0));
        assert!(!meets(52.0, 0.0) && !meets(-52.0, 0.0));
        assert!(meets(0.0, -23.0) && !meets(0.0, -25.0));
        assert!(meets(0.0, 40.0) && !meets(0.0, 42.0));
        let of = |props: Value| swept_depth(props.as_object().unwrap());
        assert_eq!(of(json!({"SY": "SWPARE51", "METERS": 11.9})), Some(11.9));
        assert_eq!(
            of(json!({"SY": "SWPARE51", "METERS": 11.9, "_SZ": 15})),
            None
        );
        assert_eq!(of(json!({"SY": "ACHARE51", "METERS": 11.9})), None);
    }

    /// MapLibre places the upper layers first, so these are never hidden by the text of a sign.
    #[test]
    fn a_text_yields_to_all_others() {
        let factory = colored();
        let place = |key: &str| {
            let place = factory.entries().iter().position(|e| e.key == key);
            place.unwrap_or_else(|| panic!("{key}"))
        };
        for upper in [
            LAYER,
            "SOUNDG",
            "SOUNDG_SHALLOW",
            "OBSTRN",
            "WRECKS",
            "UWTROC",
            "OBSTRN_DEPTH",
            "WRECKS_DEPTH",
            "UWTROC_DEPTH",
            "MORFAC",
            "BOYLAT",
            "BOYSPP",
            "BCNLAT",
            "LIGHTS",
            "SEAARE",
            "SOUNDG_DEEP",
            "AREA_NAMES",
            "AREA_NAMES_ROOMY",
            "LABEL_LATE_TH",
            "NAVLNE",
            "RECTRC",
            "SBDARE",
            "BERTHS",
        ] {
            assert!(place(SignTexts::KEY) < place(upper), "{upper}");
        }
        assert!(place(SignTexts::KEY) > place("DEPARE"));
        // A swept depth goes before the names of waters and what gives way to it, and after all marks.
        let swept = place(SweptDepths::KEY);
        assert_eq!(place(soundg::SoundgSwept::KEY) + 1, swept);
        for lower in ["SEAARE", "SOUNDG_DEEP", "AREA_NAMES", "AREA_NAMES_ROOMY"] {
            assert!(place(lower) < swept, "{lower}");
        }
        for upper in [
            "BOYLAT",
            "BCNLAT",
            "SOUNDG",
            "SOUNDG_SHALLOW",
            "LIGHTS",
            "LABEL_HORIZONTAL",
            "LABEL_CLEARANCE",
        ] {
            assert!(swept < place(upper), "{upper}");
        }
    }

    /// The number of a berth is only below or above its symbol, and clear of it: beside it is the next berth.
    #[test]
    fn a_text_is_around_its_symbol() {
        let size = Sign::named("ACHBRT07").unwrap().size();
        let around = |around: Around| -> Vec<(String, f64, f64)> {
            let places = SignTexts::places(size, around);
            let places = places[1].as_array().unwrap().chunks(2);
            places
                .map(|p| {
                    let ems = |i: usize| p[1][i].as_f64().unwrap();
                    (p[0].as_str().unwrap().into(), ems(0), ems(1))
                })
                .collect()
        };
        let edge = f64::from(size[1] / 2.0 / TEXT_SIZE);
        let berth = around(Around::Berth);
        assert_eq!(berth.len(), 24);
        for (anchor, _, y) in &berth {
            // The top of a text that is below is at the symbol.
            assert_eq!(anchor.starts_with("top"), *y > 0.0, "{anchor} {y}");
            assert!((edge + 0.45..edge + 1.0).contains(&y.abs()), "{anchor} {y}");
        }
        assert_eq!(berth[0].0, "top");
        let cleared = around(Around::Cleared);
        assert_eq!(cleared.len(), 1);
        assert_eq!(cleared[0], around(Around::Swept)[0]);
        assert_eq!(cleared[0].0, "top");
        assert_eq!(around(Around::Free).len(), 48);
    }

    /// The style draws the symbols and names that signs have nowhere else on an area.
    #[test]
    fn areas_have_no_symbol_but_their_sign() {
        let theme = njord_model::Theme::Mode(njord_model::ThemeMode::Day);
        let factory = colored();
        let classes = [
            "CBLARE",
            "ACHARE",
            "WEDKLP",
            "PILBOP",
            "PILBOP_NAME",
            "RECTRC",
            "PRDARE",
            "DMPGRD",
            "PIPARE",
            "CTSARE",
            "SWPARE",
            "ACHBRT",
            "FAIRWY",
            "OSPARE",
            "ISTZNE",
            "achare",
        ];
        for class in classes {
            let entry = factory.get(class).unwrap();
            for layer in entry.layers(&factory.cx, Depth::Meters, &theme) {
                if layer.kind == LayerType::Symbol {
                    let filter = json!(layer.filter).to_string();
                    let areas =
                        filter.contains("Polygon") || layer.source_layer.unwrap() == "LIMIT";
                    assert!(layer.filter.is_some() && !areas, "{}", layer.id);
                }
            }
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
