//! The texts and symbols that lines and areas have once each: clearances, names, the mark of an opening bridge or
//! of a log pond.
//!
//! A tile holds only a cut of an object, and a client that labels it puts the text on each cut, and at the first
//! point of a line. The tile encoder finds the place from the whole object instead, and adds it as a point of
//! the tile layer [`LAYER`], with the props of the object and one more for each [`Label`] that goes there. A label
//! may cross the limits of its object, unlike a sign ([`sign`](crate::layers::sign)), because most bridges are
//! narrower than any text.
//!
//! The points are not in the layer of the object's own class, because the MX Mariner apps bundle a style, and
//! those released before this layer would draw every text twice. The objects have the prop `_PT` ([`mark`]),
//! by which this style leaves them to the points ([`unplaced`]). A region archive from before them has neither,
//! and its lines and areas are labeled by the client as they were.

use njord_model::JsonObject;

use crate::layers::clearance_label::{self, OPENING_BRIDGE};
use crate::layers::name_label::NamePlacement;
use crate::layers::prelude::*;
pub use crate::layers::sign::{FROM_ZOOM, LATE_ZOOMS};
use crate::layers::{area_name, tunnel};
use crate::validity;

/// The tile layer of the labels. It is no S-57 class.
pub const LAYER: &str = "LABEL";

/// The classes whose lines and areas can have a label.
pub const CLASSES: [&str; 9] = [
    "BRIDGE", "CBLOHD", "CONVYR", "CRANES", "GATCON", "LOGPON", "OFSPLF", "PIPOHD", "TUNNEL",
];

/// The prop of an object whose labels are in [`LAYER`].
const PLACED: &str = "_PT";
/// The prop of a point in [`LAYER`]: the tile layer of its object.
pub(crate) const CLASS: &str = "_CL";

/// The prop of a clearance of the kind that has to stay on its object: a [`Sides`] as a number.
fn sides_left(label: Label) -> &'static str {
    match label {
        Label::Horizontal => "_OH",
        _ => "_ON",
    }
}

/// Where a clearance can be about its place so that nobody reads it as that of another object.
///
/// It depends only on how far the other object is, whatever the direction: a map can be turned, and the text
/// stays upright.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Sides {
    /// On its object: in the middle of the text, or of its upper or lower edge.
    On,
    /// As that, and with any other edge or corner on the object.
    Touching,
    /// Beside its object too.
    Beside,
}

impl Sides {
    /// All sides that `label` can have when the nearest object with another clearance is `away` screen pixels from
    /// its place; `None` when it could cover that object from every one. `props` are those of its own object.
    pub fn at(label: Label, props: &JsonObject, away: f64) -> Option<Sides> {
        let needed = |s: &Sides| s.needs(label, props) <= away;
        [Sides::Beside, Sides::Touching, Sides::On]
            .into_iter()
            .find(needed)
    }

    /// How far, in screen pixels, another object has to be for a text to be on any of these sides. Nothing of
    /// it then meets the other object, and its middle is closer to its own.
    pub fn needs(self, label: Label, props: &JsonObject) -> f64 {
        /// Between a text and what it must not touch.
        const MARGIN: f64 = 4.0;
        let [width, height] = match label {
            Label::Horizontal => clearance_label::horizontal_size(props),
            _ => clearance_label::vertical_size(props),
        };
        let away = match self {
            Sides::On => (width / 2.0).hypot(height),
            Sides::Touching => width.hypot(height),
            Sides::Beside => {
                let em = f64::from(clearance_label::TEXT_SIZE);
                let [x, y] = [f64::from(BESIDE[0]) * em, f64::from(BESIDE[1]) * em];
                let farthest = (x + width).hypot(y + height);
                farthest.max(2.0 * (x + width / 2.0).hypot(y + height / 2.0))
            }
        };
        away + MARGIN
    }

    /// The box that `label` takes up at each of these sides, in the order in which the style tries them. With
    /// `has_both` the point has a vertical and a horizontal clearance. `props` are those of the object.
    pub fn boxes(self, label: Label, props: &JsonObject, has_both: bool) -> Vec<(Anchor, TextBox)> {
        let size = match label {
            Label::Horizontal => clearance_label::horizontal_size(props),
            _ => clearance_label::vertical_size(props),
        };
        let beside = match self {
            Sides::Beside => f64::from(BESIDE[0] * clearance_label::TEXT_SIZE),
            _ => 0.0,
        };
        let order = clearance_order(label, self, has_both).into_iter();
        order
            .map(|side| (side, TextBox::at(side, size, [beside, 0.0])))
            .collect()
    }

    fn number(self) -> Option<i64> {
        match self {
            Sides::On => Some(1),
            Sides::Touching => Some(2),
            Sides::Beside => None,
        }
    }
}

/// The box that a text takes up at a place, in screen pixels from it, down and to the right.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextBox {
    pub from: [f64; 2],
    pub to: [f64; 2],
}

impl TextBox {
    /// The box of a text of `size` that has its corner or edge `side` at a place, and `away` from it to the side and
    /// up or down.
    pub(crate) fn at(side: Anchor, size: [f64; 2], away: [f64; 2]) -> TextBox {
        let [x, y] = shift(side, 1.0, 1.0).map(f64::from);
        let along = |toward: f64, size: f64, away: f64| {
            let middle = toward * (away + size / 2.0);
            (middle - size / 2.0, middle + size / 2.0)
        };
        let (left, right) = along(x, size[0], away[0]);
        let (top, bottom) = along(y, size[1], away[1]);
        TextBox {
            from: [left, top],
            to: [right, bottom],
        }
    }
}

/// What a point of [`LAYER`] draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Label {
    /// The vertical clearance.
    Vertical,
    Horizontal,
    Name,
    /// The object's `SY`.
    Symbol,
}

impl Label {
    pub const ALL: [Label; 4] = [
        Label::Vertical,
        Label::Horizontal,
        Label::Name,
        Label::Symbol,
    ];

    /// The prop of a point that draws this label. Its value is the number of the side to try first, of
    /// [`NUMBERED`], or 0 for the style's own order. Only at that side covers the label nothing that it must not.
    pub const fn prop(self) -> &'static str {
        match self {
            Label::Vertical => "_TV",
            Label::Horizontal => "_TH",
            Label::Name => "_TN",
            Label::Symbol => "_TS",
        }
    }

    /// What objects have in common that can share this label where they meet, from the props that the rule of
    /// their class `layer` gave them. `None` for an object without this label.
    ///
    /// They are there on the same days, because the style hides a label with its object. Clearances are shared
    /// only when they read the same, so that no other or lower one is lost, and then by any classes: a cable and a
    /// pipe on the same poles have one.
    pub fn shared_by(self, layer: &str, props: &JsonObject) -> Option<String> {
        let has_clearance = clearance_label::CLASSES.contains(&layer);
        let name = props.get("OBJNAM").and_then(Value::as_str);
        let own = match (self, layer) {
            (Label::Vertical, _) if has_clearance => clearance_label::vertical(props),
            (Label::Horizontal, _) if has_clearance => clearance_label::horizontal(props),
            (Label::Name, "BRIDGE" | "OFSPLF") => name.map(|name| format!("{layer} {name}")),
            (Label::Name, "TUNNEL") => props
                .get(tunnel::NAME)
                .and_then(Value::as_str)
                .map(|name| format!("{layer} {name}")),
            // Two bridges beside each other open each.
            (Label::Symbol, "BRIDGE") => props
                .get(OPENING_BRIDGE)
                .map(|_| format!("{layer} {}", name.unwrap_or_default())),
            (Label::Symbol, "LOGPON") => Some(layer.to_owned()),
            _ => None,
        };
        own.map(|own| validity::key(props) + &own)
    }
}

/// Marks the props of an area or point whose name is for the encoder to place ([`area_name`]), and answers that name.
pub fn mark_named(class: &str, props: &mut JsonObject) -> Option<area_name::AreaName> {
    let name = area_name::AreaName::of(class, props)?;
    props.insert(PLACED.into(), true.into());
    Some(name)
}

/// Marks the props of a line or area of the tile layer `class` when it has labels, which are then for the
/// encoder to place. Answers whether it has.
pub fn mark(class: &str, props: &mut JsonObject) -> bool {
    let has_labels = CLASSES.contains(&class)
        && Label::ALL
            .iter()
            .any(|l| l.shared_by(class, props).is_some());
    if has_labels {
        props.insert(PLACED.into(), true.into());
    }
    has_labels
}

/// Makes the props of an object of the tile layer `class` those of a point that draws `labels`, each with the side
/// to try first where it matters.
pub fn point(
    class: &str,
    mut props: JsonObject,
    labels: impl IntoIterator<Item = (Label, Option<Anchor>)>,
) -> JsonObject {
    props.insert(CLASS.into(), class.into());
    for (label, first) in labels {
        props.insert(label.prop().into(), number_of(first).into());
    }
    props
}

/// The sides in the order of their numbers in a prop, from 1.
pub(crate) const NUMBERED: [Anchor; 9] = [
    Anchor::Center,
    Anchor::Left,
    Anchor::Right,
    Anchor::Top,
    Anchor::Bottom,
    Anchor::TopLeft,
    Anchor::TopRight,
    Anchor::BottomLeft,
    Anchor::BottomRight,
];

/// The number of a side in a prop, 0 for none.
pub(crate) fn number_of(side: Option<Anchor>) -> usize {
    let index = NUMBERED.iter().position(|s| Some(*s) == side);
    index.map_or(0, |i| i + 1)
}

/// A `text-variable-anchor-offset` that picks the places of a text by the number of a side in `prop`: `of` answers
/// those for each of `sides`, or for none.
pub(crate) fn by_side(
    prop: &str,
    sides: &[Anchor],
    of: impl Fn(Option<Anchor>) -> Vec<Value>,
) -> Value {
    let mut cases = vec![json!("match"), json!(["get", prop])];
    for side in sides {
        cases.push(number_of(Some(*side)).into());
        cases.push(json!(["literal", of(Some(*side))]));
    }
    cases.push(json!(["literal", of(None)]));
    Value::Array(cases)
}

/// The entries of a `text-variable-anchor-offset` for `sides`, each `x` ems to the side of the place and `y` above or
/// below it.
pub(crate) fn places(sides: &[Anchor], x: f32, y: f32) -> Vec<Value> {
    let of = |side: &Anchor| [json!(side), json!(shift(*side, x, y))];
    sides.iter().flat_map(of).collect()
}

/// How far a text moves to be `x` to the side of its place and `y` above or below it, with its corner or edge `side`
/// toward the place.
fn shift(side: Anchor, x: f32, y: f32) -> [f32; 2] {
    match side {
        Anchor::Center => [0.0, 0.0],
        Anchor::Left => [x, 0.0],
        Anchor::Right => [-x, 0.0],
        Anchor::Top => [0.0, y],
        Anchor::Bottom => [0.0, -y],
        Anchor::TopLeft => [x, y],
        Anchor::TopRight => [-x, y],
        Anchor::BottomLeft => [x, -y],
        Anchor::BottomRight => [-x, -y],
    }
}

/// Keeps the clearance `label` of a point to `sides`.
pub fn keep_to(props: &mut JsonObject, label: Label, sides: Sides) {
    if let Some(number) = sides.number() {
        props.insert(sides_left(label).into(), number.into());
    }
}

/// Lets the labels of a point wait for the zoom `from`. Answers whether there is such a zoom in the style.
pub fn wait_for(props: &mut JsonObject, from: u32) -> bool {
    props.insert(FROM_ZOOM.into(), from.into());
    LATE_ZOOMS.contains(&from)
}

/// Half the width and height in screen pixels around a point of [`LAYER`] that its labels can take, on whichever
/// side of it they go; `None` for one that is shown late, which yields to other symbols. `props` are those of the
/// point.
pub fn room(props: &JsonObject) -> Option<[f64; 2]> {
    if props.contains_key(FROM_ZOOM) {
        return None;
    }
    let em = f64::from(clearance_label::TEXT_SIZE);
    let beside = BESIDE.map(|v| f64::from(v) * em);
    let of = |label: &Label| match label {
        Label::Vertical | Label::Horizontal => {
            let [width, height] = match label {
                Label::Horizontal => clearance_label::horizontal_size(props),
                _ => clearance_label::vertical_size(props),
            };
            [beside[0] + width, beside[1] + height]
        }
        Label::Name => {
            let [width, height] = name_size(props);
            [beside[0] + width, 1.2 * em + height]
        }
        Label::Symbol => [16.0; 2],
    };
    let rooms = Label::ALL
        .iter()
        .filter(|l| props.contains_key(l.prop()))
        .map(of);
    rooms.reduce(|a, b| [a[0].max(b[0]), a[1].max(b[1])])
}

/// The width and height in screen pixels of the name of an object, about, with the word that can be before it.
fn name_size(props: &JsonObject) -> [f64; 2] {
    let em = f64::from(clearance_label::TEXT_SIZE);
    // MapLibre breaks a text into lines of ten ems.
    let ems = 0.6 * (string_value(props, "OBJNAM").map_or(0, |n| n.chars().count()) + 5) as f64;
    [ems.min(10.0) * em, (ems / 10.0).ceil() * 1.2 * em]
}

/// The box that the name of a bridge takes up at each side of its place, in the order in which the style tries them.
pub fn name_boxes(props: &JsonObject) -> Vec<(Anchor, TextBox)> {
    let em = f64::from(clearance_label::TEXT_SIZE);
    let away = [f64::from(BESIDE[0]) * em, f64::from(NAME_RISE - EDGE) * em];
    let sides = NamePlacement::Left.sides().into_iter();
    sides
        .map(|side| (side, TextBox::at(side, name_size(props), away)))
        .collect()
}

/// Makes a layer that labels the objects of a class leave out those whose labels are in [`LAYER`].
pub fn unplaced(mut layer: Layer) -> Layer {
    let unplaced = json!(["!has", PLACED]);
    layer.filter = Some(match layer.filter.take() {
        Some(filter) => json!([filters::ALL, filter, unplaced]),
        None => unplaced,
    });
    layer
}

/// Makes `layer` draw a label at the points of [`LAYER`], those of one class when `class` is given.
pub fn placed(mut layer: Layer, label: Label, class: Option<&str>) -> Layer {
    layer.source_layer = Some(LAYER.into());
    let has = json!(["has", label.prop()]);
    layer.filter = Some(match class {
        Some(class) => json!([filters::ALL, has, ["==", CLASS, class]]),
        None => has,
    });
    layer
}

/// Draws the symbols, over each other if need be: that of a log pond marks a danger.
#[derive(Clone, Copy, Debug, Default)]
pub struct Symbols;

impl Layerable for Symbols {
    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        let symbol = b.point_layer_from_symbol(PointSymbolOpts {
            anchor: Anchor::Center,
            ..Default::default()
        });
        vec![placed(symbol, Label::Symbol, None)]
    }
}

/// Draws the vertical clearances at the points of [`LAYER`], those of every class.
///
/// Digits over digits can be misread, so no two cover each other. The lowest goes first, whatever tile each is in,
/// and one for which no side of its place is free waits until the map is closer. MapLibre finds the room as the map
/// is, so this holds for a turned map and for a stretched tile of a region archive too, whichever unit is shown.
/// The encoder leaves only the [`Sides`] on which a clearance is read as that of its own object.
/// S-52 has these texts in its Display Base: registered last, they get their room before all else on the chart.
#[derive(Clone, Copy, Debug, Default)]
pub struct Clearances;

impl Layerable for Clearances {
    fn source_layer(&self) -> Option<&str> {
        Some(LAYER)
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![clearance(b, Label::Vertical, None)]
    }
}

/// Draws the horizontal clearances at the points of [`LAYER`], under the vertical one of the same point where that
/// is at its first side.
///
/// S-52 draws none, so one without room is left out. Registered before every vertical clearance, which then has
/// its room first.
#[derive(Clone, Copy, Debug, Default)]
pub struct HorizontalClearances;

impl Layerable for HorizontalClearances {
    fn source_layer(&self) -> Option<&str> {
        Some(LAYER)
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![clearance(b, Label::Horizontal, None)]
    }
}

/// Draws the vertical or horizontal clearances that wait for a zoom deeper than their tile's, after which they matter as
/// much as those that do not wait. So they are registered right below these.
///
/// MapLibre places a text also when it is not visible. Until the zoom has come, [`waiting`] lets others have its
/// place.
#[derive(Clone, Copy, Debug)]
pub struct LateClearances(pub Label);

impl Layerable for LateClearances {
    fn source_layer(&self) -> Option<&str> {
        Some(LAYER)
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        // The latest is lowest.
        LATE_ZOOMS
            .rev()
            .map(|zoom| clearance(b, self.0, Some(zoom)))
            .collect()
    }
}

/// Makes a layer of texts wait for a zoom: before it they are invisible and keep nothing else away.
///
/// Not `minzoom`: MapLibre leaves a layer out of a tile that is of a lesser zoom, also when it stretches that tile.
/// Opacity goes by the zoom of the map. So does the other property where a stretched tile is laid out again for each
/// zoom, as in MapLibre GL JS. A client that keeps the layout of the tile's own zoom lets others over these texts for
/// good, which shows them all the same.
pub(crate) fn waiting(mut layer: Layer, zoom: u32) -> Layer {
    if let Some(paint) = &mut layer.paint {
        paint.text_opacity = Some(json!(["step", ["zoom"], 0, zoom, 1]));
    }
    if let Some(layout) = &mut layer.layout {
        layout.text_ignore_placement = Some(json!(["step", ["zoom"], true, zoom, false]));
    }
    layer
}

/// A layer of the vertical or horizontal clearances that are shown `from` a zoom, or at once.
fn clearance(b: &LayerBuilder, label: Label, from: Option<u32>) -> Layer {
    let (text, order) = match label {
        Label::Horizontal => (
            clearance_label::horizontal_text(b.depth),
            json!(["get", "HORCLR"]),
        ),
        _ => (
            clearance_label::vertical_text(b.depth),
            clearance_label::lowest(),
        ),
    };
    let id = match from {
        None => b.key.to_owned(),
        Some(zoom) => format!("{}_{zoom}", b.key),
    };
    let mut layer = clearance_label::label(b, id, text);
    if let Some(layout) = &mut layer.layout {
        layout.symbol_sort_key = Some(order);
        layout.text_justify = Some(TextJustify::Auto);
        layout.text_variable_anchor_offset = Some(clearance_places(label, from.is_some()));
    }
    let when = match from {
        None => json!(["!has", FROM_ZOOM]),
        Some(zoom) => json!(["==", FROM_ZOOM, zoom]),
    };
    layer.source_layer = Some(LAYER.into());
    layer.filter = Some(json!([filters::ALL, ["has", label.prop()], when]));
    match from {
        Some(zoom) => waiting(layer, zoom),
        None => layer,
    }
}

/// Lifts a text by what MapLibre lowers it at an upper or lower side, in ems.
const EDGE: f32 = 0.3;

/// The places of a clearance as an expression that picks those of its [`Sides`], and of these the one to try first by
/// the value of [`Label::prop`]. On a stretched tile, for which a clearance `is_late`, all else is so far away that
/// the first is as good as another.
fn clearance_places(label: Label, is_late: bool) -> Value {
    let of = |on: Sides, has_both: bool| {
        let order = clearance_order(label, on, has_both);
        let [x, y] = if on == Sides::Beside {
            BESIDE
        } else {
            [0.0, EDGE]
        };
        let numbered: &[Anchor] = if is_late { &[] } else { &order };
        let of_first = |first: Option<Anchor>| {
            let others = order.iter().filter(|side| Some(**side) != first);
            let sides: Vec<Anchor> = first.into_iter().chain(others.copied()).collect();
            places(&sides, x, y)
        };
        if numbered.is_empty() {
            json!(["literal", of_first(None)])
        } else {
            by_side(label.prop(), numbered, of_first)
        }
    };
    let with = |has_both: bool| {
        let sides = [Sides::On, Sides::Touching, Sides::Beside];
        let [on, touching, beside] = sides.map(|sides| of(sides, has_both));
        json!([
            "match",
            ["get", sides_left(label)],
            1,
            on,
            2,
            touching,
            beside
        ])
    };
    match label {
        Label::Horizontal => with(true),
        _ => json!([
            "case",
            ["has", Label::Horizontal.prop()],
            with(true),
            with(false),
        ]),
    }
}

/// The sides that a clearance can have, in the order in which the style tries them. With `has_both` a horizontal one
/// goes below the vertical one.
fn clearance_order(label: Label, sides: Sides, has_both: bool) -> Vec<Anchor> {
    let beside = match label {
        Label::Horizontal => LOWER_SIDES,
        _ => UPPER_SIDES,
    };
    let on = match label {
        Label::Horizontal => [Anchor::Top, Anchor::Bottom, Anchor::Center],
        _ if has_both => [Anchor::Bottom, Anchor::Top, Anchor::Center],
        _ => [Anchor::Center, Anchor::Bottom, Anchor::Top],
    };
    let others = |not: &[Anchor]| beside.into_iter().filter(|s| !not.contains(s)).collect();
    match sides {
        Sides::On => on.to_vec(),
        Sides::Touching => [on.to_vec(), others(&on)].concat(),
        Sides::Beside => [others(&[]), vec![Anchor::Center]].concat(),
    }
}

/// How far a text beside its place is from it in ems: to the side, and up or down.
const BESIDE: [f32; 2] = [1.2, 0.3];
/// How far, in ems, a name above or below its place is from it, so that a clearance has room between them.
const NAME_RISE: f32 = 1.7;

/// Every side of a place a text can go to, by the corner or side of the text that is there: the right of the
/// place first.
pub const SIDES: [Anchor; 8] = [
    Anchor::Left,
    Anchor::Right,
    Anchor::BottomLeft,
    Anchor::TopLeft,
    Anchor::BottomRight,
    Anchor::TopRight,
    Anchor::Bottom,
    Anchor::Top,
];
/// As [`SIDES`], the upper right first.
const UPPER_SIDES: [Anchor; 8] = [
    Anchor::BottomLeft,
    Anchor::TopLeft,
    Anchor::BottomRight,
    Anchor::TopRight,
    Anchor::Left,
    Anchor::Right,
    Anchor::Bottom,
    Anchor::Top,
];
/// As [`SIDES`], the lower right first.
const LOWER_SIDES: [Anchor; 8] = [
    Anchor::TopLeft,
    Anchor::BottomLeft,
    Anchor::TopRight,
    Anchor::BottomRight,
    Anchor::Left,
    Anchor::Right,
    Anchor::Top,
    Anchor::Bottom,
];

/// Makes the name of a bridge or platform go to the first side of its place where it covers nothing, in the order of
/// `sides`, or only to the one that its point names.
pub(crate) fn name_beside(layout: Layout, sides: &[Anchor]) -> Layout {
    let of = |first: Option<Anchor>| match first {
        Some(side) => places(&[side], BESIDE[0], NAME_RISE),
        None => places(sides, BESIDE[0], NAME_RISE),
    };
    Layout {
        text_anchor: None,
        text_offset: None,
        text_variable_anchor_offset: Some(by_side(Label::Name.prop(), sides, of)),
        text_justify: Some(TextJustify::Auto),
        ..layout
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ColorLibrary, LayerFactory, SymbologyConfig};

    fn factory() -> LayerFactory {
        let colors = njord_testdata::repo_root().join("crates/njord-server/resources/colors.json");
        let colors = serde_json::from_value(njord_testdata::load(&colors)).unwrap();
        LayerFactory::new(SymbologyConfig::default(), ColorLibrary::new(colors))
    }

    fn symbolized(layer: &str, props: Value) -> JsonObject {
        let mut feature = ChartFeature::new(layer, props.as_object().unwrap().clone());
        factory().pre_tile_encode(&mut feature);
        feature.props
    }

    fn labels(layer: &str, props: Value) -> Vec<Label> {
        let props = symbolized(layer, props);
        let has = |l: &Label| l.shared_by(layer, &props).is_some();
        Label::ALL.into_iter().filter(has).collect()
    }

    /// A text can be on any side of its point, so its room reaches as far on all.
    #[test]
    fn a_label_takes_room_on_every_side() {
        let of = |props: Value| room(props.as_object().unwrap());
        assert_eq!(of(json!({"_TS": true})), Some([16.0; 2]));
        let low = of(json!({"_TV": true, "VERCLR": 9.1})).unwrap();
        assert!(
            (60.0..100.0).contains(&low[0]) && (17.0..25.0).contains(&low[1]),
            "{low:?}"
        );
        let both = json!({"_TV": true, "_TH": true, "VERCLR": 9.1, "HORCLR": 45.7});
        assert!(of(both).unwrap()[0] > low[0]);
        let name = of(json!({"_TN": true, "OBJNAM": "Galveston Causeway Bridge"})).unwrap();
        assert!(name[0] > 140.0 && name[1] > 40.0, "{name:?}");
        assert_eq!(of(json!({"_TV": true, "VERCLR": 9.1, "_SZ": 15})), None);
    }

    #[test]
    fn objects_have_the_labels_the_style_draws() {
        use Label::*;
        for (layer, props, expected) in [
            (
                "BRIDGE",
                json!({"CATBRG": ["5"], "VERCCL": 8.8, "HORCLR": 45.7, "OBJNAM": "Ballard Bridge"}),
                &[Vertical, Horizontal, Name, Symbol][..],
            ),
            ("BRIDGE", json!({"CATBRG": ["1"]}), &[]),
            // The style writes no clearance of 0, and S-52 has no closed one for a fixed bridge.
            ("BRIDGE", json!({"VERCLR": 0.0, "VERCCL": 3.0}), &[]),
            (
                "CBLOHD",
                json!({"VERCSA": 20.1, "OBJNAM": "Line 4"}),
                &[Vertical],
            ),
            ("GATCON", json!({"HORCLR": 24.3}), &[Horizontal]),
            ("LOGPON", json!({}), &[Symbol]),
            ("OFSPLF", json!({"OBJNAM": "Irene", "VERCLR": 9.0}), &[Name]),
            ("SLCONS", json!({"VERCLR": 9.0, "OBJNAM": "Pier 1"}), &[]),
        ] {
            assert_eq!(labels(layer, props.clone()), expected, "{layer} {props}");
        }
    }

    /// Only the same text is shared, and only on the same days.
    #[test]
    fn different_clearances_are_never_shared() {
        let clearance = |layer: &str, props: Value| {
            let mut props = symbolized(layer, props);
            validity::add_validity(&mut props);
            Label::Vertical.shared_by(layer, &props).unwrap()
        };
        let one = clearance("BRIDGE", json!({"VERCLR": 48.7, "HORCLR": 834.2}));
        assert_eq!(one, clearance("BRIDGE", json!({"VERCLR": 48.7})));
        assert_eq!(one, clearance("CBLOHD", json!({"VERCLR": 48.7})));
        for other in [
            json!({"VERCLR": 48.6}),
            json!({"VERCLR": 48.7, "VERCSA": 40.0}),
            json!({"VERCCL": 48.7, "CATBRG": ["3"]}),
            json!({"VERCLR": 48.7, "DATEND": "20270101"}),
        ] {
            assert_ne!(one, clearance("BRIDGE", other.clone()), "{other}");
        }
    }

    /// The farther another object is the more sides there are, and a longer text needs more room.
    #[test]
    fn a_clearance_stays_on_its_object_near_another() {
        let props = |props: Value| props.as_object().unwrap().clone();
        let one = props(json!({"VERCLR": 9.0}));
        let sides = |away| Sides::at(Label::Vertical, &one, away);
        assert_eq!(sides(20.0), None);
        assert_eq!(sides(40.0), Some(Sides::On));
        assert_eq!(sides(75.0), Some(Sides::Touching));
        assert_eq!(sides(120.0), Some(Sides::Beside));
        let two = props(json!({"VERCCL": 9.0, "VERCOP": 41.1, "_OPBR": true}));
        assert!(Sides::On.needs(Label::Vertical, &two) > Sides::On.needs(Label::Vertical, &one));
        let mut point = one.clone();
        keep_to(&mut point, Label::Vertical, Sides::On);
        keep_to(&mut point, Label::Horizontal, Sides::Beside);
        assert_eq!(json!(point), json!({"VERCLR": 9.0, "_ON": 1}));
        keep_to(&mut point, Label::Horizontal, Sides::Touching);
        assert!(wait_for(&mut point, 15));
        let expected = json!({"VERCLR": 9.0, "_ON": 1, "_OH": 2, "_SZ": 15});
        assert_eq!(json!(point), expected);
        assert!(!wait_for(&mut point, 19));
    }

    #[test]
    fn only_objects_with_labels_are_marked() {
        let mut bridge = symbolized("BRIDGE", json!({"VERCLR": 48.7}));
        assert!(mark("BRIDGE", &mut bridge));
        assert_eq!(json!(bridge), json!({"VERCLR": 48.7, "_PT": true}));
        let mut plain = symbolized("BRIDGE", json!({}));
        assert!(!mark("BRIDGE", &mut plain));
        assert_eq!(json!(plain), json!({}));
    }

    /// Whatever labels an object of a class with placed labels is drawn by the class's own layer only when it
    /// has no placed ones, and else by a layer of the points.
    #[test]
    fn a_label_is_drawn_once() {
        let theme = Theme::Mode(ThemeMode::Day);
        let layers = json!(factory().layers(Depth::Feet, &theme));
        let layers = layers.as_array().unwrap();
        let find = |id: &str| layers.iter().find(|l| l["id"] == id).unwrap();
        for id in ["BRIDGE_CLEARANCE_vertical", "CBLOHD_CLEARANCE_horizontal"] {
            assert_eq!(find(id)["filter"], json!(["!has", "_PT"]), "{id}");
        }
        assert_eq!(find("BRIDGE_NAME")["filter"], json!(["!has", "_PT"]));
        assert_eq!(
            find("BRIDGE_line_symbol_3")["filter"],
            json!([
                "all",
                ["!=", "$type", "Point"],
                ["!has", "_PT"],
                ["!has", "_CUT"]
            ])
        );
        let placed: Vec<&Value> = layers
            .iter()
            .filter(|l| l["source-layer"] == LAYER)
            .collect();
        for label in Label::ALL {
            let has = json!(["has", label.prop()]);
            let draws = |l: &&&Value| {
                let filter = l["filter"].as_array().unwrap();
                l["filter"] == has || filter.contains(&has)
            };
            assert!(placed.iter().any(|l| draws(&l)), "{label:?}");
        }
        assert_eq!(find("LABEL_point_1")["layout"]["icon-allow-overlap"], true);
    }

    /// The encoder counts on the same box as the style draws: the corner or side of the text is at the place.
    #[test]
    fn a_text_has_its_box_at_a_side_of_its_place() {
        let of = |side| {
            let text = TextBox::at(side, [40.0, 10.0], [5.0, 2.0]);
            [text.from, text.to]
        };
        assert_eq!(of(Anchor::Center), [[-20.0, -5.0], [20.0, 5.0]]);
        assert_eq!(of(Anchor::Left), [[5.0, -5.0], [45.0, 5.0]]);
        assert_eq!(of(Anchor::Bottom), [[-20.0, -12.0], [20.0, -2.0]]);
        assert_eq!(of(Anchor::TopRight), [[-45.0, 2.0], [-5.0, 12.0]]);
    }

    /// The side that a point names is tried first, and all others that the label can have after it.
    #[test]
    fn a_point_says_which_side_is_first() {
        let places = clearance_places(Label::Horizontal, false);
        // Those of a text that has to be on its object.
        let on = &places[3];
        assert_eq!(on[1], json!(["get", "_TH"]));
        let bottom = on.as_array().unwrap().iter();
        let number = json!(number_of(Some(Anchor::Bottom)));
        let bottom = bottom.skip_while(|v| **v != number).nth(1).unwrap();
        let sides: Vec<&Value> = bottom[1].as_array().unwrap().iter().step_by(2).collect();
        assert_eq!(sides, ["bottom", "top", "center"]);
        let point = point(
            "BRIDGE",
            JsonObject::new(),
            [
                (Label::Horizontal, Some(Anchor::Bottom)),
                (Label::Name, None),
            ],
        );
        assert_eq!(
            json!(point),
            json!({"_CL": "BRIDGE", "_TH": number, "_TN": 0})
        );
    }

    /// The vertical clearances get their room before all other symbols, the horizontal ones after every vertical one,
    /// and neither covers a text. Those that wait have the rank of their kind and take no room before their zoom.
    #[test]
    fn vertical_clearances_win() {
        let layers = json!(factory().layers(Depth::Feet, &Theme::Mode(ThemeMode::Day)));
        let layers = layers.as_array().unwrap();
        let at = |id: &str| layers.iter().position(|l| l["id"] == id).unwrap();
        let (vertical, horizontal) = (at("LABEL_CLEARANCE"), at("LABEL_HORIZONTAL"));
        let late = (at("LABEL_LATE_TV_18"), at("LABEL_LATE_TV_11"));
        assert!(horizontal < late.0 && late.0 < late.1 && late.1 < vertical);
        let late = (at("LABEL_LATE_TH_18"), at("LABEL_LATE_TH_11"));
        assert!(late.0 < late.1 && late.1 < horizontal);
        for lower in [
            "SOUNDG_feet_shallow",
            "BRIDGE_NAME_placed",
            "AREA_NAMES_ROOMY",
        ] {
            assert!(at(lower) < late.0, "{lower}");
        }
        for id in ["LABEL_LATE_TV_14", "LABEL_LATE_TH_14", "AREA_NAMES_from_14"] {
            let layer = &layers[at(id)];
            let opacity = &layer["paint"]["text-opacity"];
            assert_eq!(opacity, &json!(["step", ["zoom"], 0, 14, 1]), "{id}");
            let ignored = &layer["layout"]["text-ignore-placement"];
            assert_eq!(ignored, &json!(["step", ["zoom"], true, 14, false]), "{id}");
        }
        assert_eq!(
            layers[vertical + 1..]
                .iter()
                .find(|l| l["type"] == "symbol"),
            None
        );
        for class in clearance_label::CLASSES {
            assert!(horizontal < at(&format!("{class}_CLEARANCE_vertical")));
        }
        for i in [vertical, horizontal] {
            assert_eq!(layers[i]["layout"]["text-allow-overlap"], Value::Null);
        }
    }
}
