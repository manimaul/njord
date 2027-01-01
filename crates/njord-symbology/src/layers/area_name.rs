//! The names of seas and lands: SEAARE, LNDARE and LNDRGN.
//!
//! A client that names these areas itself does so in every tile, on every piece of an area and for every chart that
//! has it. The tile encoder finds the places instead, one for an island and some far apart for a sound, and adds
//! each as a point of the tile layer [`label::LAYER`]. The areas and points in the layers of their own classes
//! have the marker of [`label`], and this style leaves them to these points. In a region archive from before
//! them nothing is marked, and the client names the areas as it did.
//!
//! A chart must stay readable under its names, so they yield to all that a mariner steers by: of the soundings
//! only the deep ones give way, and only to a name with much room, whose area has more of them.
//!
//! The symbols of dangers are the exception that MapLibre cannot make: what is placed before the names is placed before
//! the deep soundings too, and would hide many of these. So the encoder keeps the names off the dangers, and off the
//! piles and dolphins in the water ([`sides`]).
//! That holds for a map with north up. On a turned one a name can be over a danger's symbol, never over its depth.

use njord_model::JsonObject;

use crate::layers::label::{self, FROM_ZOOM, LATE_ZOOMS, TextBox};
use crate::layers::prelude::*;
use crate::validity;

/// The classes whose names are placed.
pub const CLASSES: [&str; 3] = ["SEAARE", "LNDARE", "LNDRGN"];

/// The prop of a name's point: how far it is from the nearest limit of its area, in screen pixels, up to 128.
const ROOM: &str = "_RM";
/// The prop of a name's point that cannot have every side: the numbers of one or two that it can have, as in
/// [`Label::prop`](label::Label::prop), the second in the tens. A late one has one side only.
const ONLY_SIDES: &str = "_SD";
/// The room from which a name goes before the deep soundings.
const MUCH_ROOM: f64 = 48.0;
const TEXT_SIZE: f32 = 14.0;
/// How far a name beside its place is from it, in ems.
const AWAY: f32 = 0.6;

/// What an area or point is named and what it has in common with others of that name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AreaName {
    /// Seas are named apart from lands: an island and the bay beside it can have one name.
    is_sea: bool,
    /// The days it is there. The style hides a name with its object.
    dates: String,
    /// The text as the style writes it.
    pub text: String,
}

impl AreaName {
    /// `None` for an object of another class, or without a name.
    pub fn of(class: &str, props: &JsonObject) -> Option<AreaName> {
        let name = props.get("OBJNAM").and_then(Value::as_str)?;
        let text = Self::text(name);
        (CLASSES.contains(&class) && !text.is_empty()).then(|| AreaName {
            is_sea: class == "SEAARE",
            dates: validity::key(props),
            text,
        })
    }

    /// A name without what charts write differently: capitals, spaces and punctuation, all of ASCII only, as a
    /// database can do the same.
    fn text(name: &str) -> String {
        name.chars()
            .filter(|c| !c.is_ascii_punctuation() && *c != ' ')
            .map(|c| c.to_ascii_lowercase())
            .collect()
    }
}

/// The width and height in screen pixels that a name takes up, about.
pub fn size(name: &str) -> [f64; 2] {
    // MapLibre breaks a text after 10 ems.
    let em = f64::from(TEXT_SIZE);
    let width = name.chars().map(ems).sum::<f64>() * em;
    let lines = (width / (10.0 * em)).ceil().max(1.0);
    [width.min(10.0 * em), lines * 1.2 * em]
}

/// The width in ems of a character of a name in Roboto Bold, about.
fn ems(character: char) -> f64 {
    match character {
        ' ' | '.' | ',' | '\'' | 'i' | 'j' | 'l' | 'I' => 0.29,
        'f' | 'r' | 't' | '-' | '(' | ')' => 0.38,
        'm' | 'M' | 'W' => 0.88,
        'w' => 0.75,
        'A'..='Z' => 0.65,
        _ => 0.56,
    }
}

/// The sides of a place where a name can go, by whether the style tries them itself: the others only when the point
/// says so.
#[derive(Clone, Debug)]
pub struct NameSides {
    pub own: Vec<(Anchor, TextBox)>,
    pub others: Vec<(Anchor, TextBox)>,
}

/// The box that `name` takes up at each side of its place, in the order to try them. `room` is as for [`point`].
pub fn sides(name: &str, room: f64) -> NameSides {
    let away = f64::from(AWAY * TEXT_SIZE);
    let of = |sides: &[Anchor]| {
        let of_side = |side: &Anchor| (*side, TextBox::at(*side, size(name), [away, away]));
        sides.iter().map(of_side).collect()
    };
    NameSides {
        own: of(if room.round() > 0.0 { &AROUND } else { &BESIDE }),
        others: of(&CORNERS),
    }
}

/// Makes the props of an object those of a point with its name in a tile of zoom `z`. `room` is that around the
/// point, `only` the one or two sides the name has to be on when it cannot have every one, and `zooms` how many
/// zooms later than the tile's own it is for. Answers `None` when that is a zoom at which no name is shown late.
pub fn point(
    class: &str,
    props: JsonObject,
    room: f64,
    only: &[Anchor],
    z: u32,
    zooms: u32,
) -> Option<JsonObject> {
    let mut props = label::point(class, props, []);
    props.insert(ROOM.into(), (room.round() as i64).into());
    if !only.is_empty() {
        let most = only.len().min(if zooms > 0 { 1 } else { 2 });
        props.insert(ONLY_SIDES.into(), number_of(&only[..most]).into());
    }
    if zooms > 0 {
        let from = z + zooms;
        if !LATE_ZOOMS.contains(&from) {
            return None;
        }
        props.insert(FROM_ZOOM.into(), from.into());
    }
    Some(props)
}

/// The value of [`ONLY_SIDES`] for one or two sides.
fn number_of(sides: &[Anchor]) -> usize {
    let digits = sides.iter().rev();
    digits.fold(0, |number, side| {
        10 * number + label::number_of(Some(*side))
    })
}

/// Draws the names that yield to every sounding, and before them those for a stretched tile.
#[derive(Clone, Copy, Debug, Default)]
pub struct AreaNames;

/// Draws the names with much room, registered after the deep soundings and before every other one and every mark.
#[derive(Clone, Copy, Debug, Default)]
pub struct RoomyAreaNames;

impl Layerable for AreaNames {
    fn source_layer(&self) -> Option<&str> {
        Some(label::LAYER)
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        let own = ["!has", FROM_ZOOM];
        let late = LATE_ZOOMS.map(|zoom| {
            let is_late = json!([filters::ALL, ["has", ROOM], ["==", FROM_ZOOM, zoom]]);
            let layer = names(b, format!("{}_from_{zoom}", b.key), is_late, &AROUND, true);
            label::waiting(layer, zoom)
        });
        let at_point = json!([filters::ALL, ["==", ROOM, 0], own]);
        let in_area = json!([
            filters::ALL,
            [">", ROOM, 0],
            ["<", ROOM, MUCH_ROOM as i64],
            own
        ]);
        late.chain([
            names(b, format!("{}_point", b.key), at_point, &BESIDE, false),
            names(b, format!("{}_area", b.key), in_area, &AROUND, false),
        ])
        .collect()
    }
}

impl Layerable for RoomyAreaNames {
    fn source_layer(&self) -> Option<&str> {
        Some(label::LAYER)
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        let filter = json!([
            filters::ALL,
            [">=", ROOM, MUCH_ROOM as i64],
            ["!has", FROM_ZOOM]
        ]);
        vec![names(b, b.key.to_owned(), filter, &AROUND, false)]
    }
}

/// Where the name of an area can go: on its place, or with a side to it.
const AROUND: [Anchor; 5] = [
    Anchor::Center,
    Anchor::Top,
    Anchor::Bottom,
    Anchor::Left,
    Anchor::Right,
];
/// As [`AROUND`] for a point, which can have a symbol, and for an area no larger than one.
const BESIDE: [Anchor; 5] = [
    Anchor::Left,
    Anchor::Right,
    Anchor::Top,
    Anchor::Bottom,
    Anchor::Center,
];

/// More sides for a name that has a danger at each of the others.
const CORNERS: [Anchor; 4] = [
    Anchor::TopLeft,
    Anchor::TopRight,
    Anchor::BottomLeft,
    Anchor::BottomRight,
];

/// A layer of names, of which that with the most room goes first where two are in each other's way. Those that are
/// `is_late` are for a later zoom.
fn names(b: &LayerBuilder, id: String, filter: Value, sides: &[Anchor], is_late: bool) -> Layer {
    let by_class = |sea: Color, land: Color, region: Color| {
        json!([
            "match",
            ["get", label::CLASS],
            "SEAARE",
            b.color_json(sea),
            "LNDARE",
            b.color_json(land),
            b.color_json(region),
        ])
    };
    Layer {
        filter: Some(filter),
        layout: Some(Layout {
            text_font: Some(vec![Font::RobotoBold]),
            text_field: Some(json!(["get", "OBJNAM"])),
            text_size: Some(TEXT_SIZE),
            text_variable_anchor_offset: Some(anchors(sides, is_late)),
            text_justify: Some(TextJustify::Auto),
            symbol_placement: Some(Placement::Point),
            symbol_sort_key: Some(json!(["-", 0, ["get", ROOM]])),
            ..Default::default()
        }),
        paint: Some(Paint {
            text_color: Some(by_class(Color::SNDG2, Color::CHBLK, Color::CHBLK)),
            text_halo_color: Some(by_class(Color::DEPDW, Color::LANDA, Color::CHWHT)),
            text_halo_width: Some(2.5),
            ..Default::default()
        }),
        ..b.layer(id, LayerType::Symbol)
    }
}

/// The places of a name: all of `sides`, or those that its point says.
fn anchors(sides: &[Anchor], is_late: bool) -> Value {
    let literal = |sides: &[Anchor]| json!(["literal", label::places(sides, AWAY, AWAY)]);
    let mut cases = vec![json!("match"), json!(["get", ONLY_SIDES])];
    for first in label::NUMBERED {
        let others = label::NUMBERED
            .into_iter()
            .filter(|second| *second != first);
        let pairs = others.map(|second| vec![first, second]);
        let pairs = pairs.filter(|_| !is_late);
        for only in std::iter::once(vec![first]).chain(pairs) {
            cases.push(number_of(&only).into());
            cases.push(literal(&only));
        }
    }
    cases.push(literal(sides));
    Value::Array(cases)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ColorLibrary, LayerFactory, SymbologyConfig};

    fn props(props: Value) -> JsonObject {
        props.as_object().unwrap().clone()
    }

    fn style() -> Vec<Layer> {
        let colors = njord_testdata::repo_root().join("crates/njord-server/resources/colors.json");
        let colors = serde_json::from_value(njord_testdata::load(&colors)).unwrap();
        let factory = LayerFactory::new(SymbologyConfig::default(), ColorLibrary::new(colors));
        factory.layers(Depth::Fathoms, &Theme::Mode(njord_model::ThemeMode::Day))
    }

    #[test]
    fn one_name_is_written_in_several_ways() {
        let name = |class, name: &str| AreaName::of(class, &props(json!({"OBJNAM": name})));
        let one = name("LNDARE", "St. John's Island");
        assert_eq!(one.as_ref().unwrap().text, "stjohnsisland");
        assert_eq!(one, name("LNDRGN", "ST JOHNS ISLAND"));
        assert_ne!(one, name("SEAARE", "St. John's Island"));
        assert_ne!(one, name("LNDARE", "St. John's Islands"));
        assert_eq!(name("LNDARE", " - "), None);
        assert_eq!(name("BUAARE", "St. John"), None);
        assert_eq!(AreaName::of("LNDARE", &JsonObject::new()), None);
        let mut dated = props(json!({"OBJNAM": "St Johns Island", "DATEND": "20270101"}));
        validity::add_validity(&mut dated);
        assert_ne!(one, AreaName::of("LNDARE", &dated));
    }

    /// Only what has a name is marked, so that the class's own layers still draw all others as before.
    #[test]
    fn named_objects_are_marked() {
        let mut named = props(json!({"OBJNAM": "Blakely Island"}));
        assert!(label::mark_named("LNDARE", &mut named).is_some());
        assert_eq!(named["_PT"], true);
        let mut unnamed = props(json!({"CONDTN": 1}));
        assert!(label::mark_named("LNDARE", &mut unnamed).is_none());
        assert_eq!(unnamed, props(json!({"CONDTN": 1})));
    }

    #[test]
    fn a_late_name_has_the_zoom_it_is_for() {
        let named = props(json!({"OBJNAM": "Blakely Island"}));
        let now = point("LNDARE", named.clone(), 71.6, &[], 13, 0).unwrap();
        assert_eq!((&now["_RM"], &now["_CL"]), (&json!(72), &json!("LNDARE")));
        assert!(!now.contains_key("_SZ"));
        let late = point("LNDARE", named.clone(), 71.6, &[], 13, 2).unwrap();
        assert_eq!(late["_SZ"], 15);
        assert_eq!(point("LNDARE", named.clone(), 71.6, &[], 8, 2), None);
        assert_eq!(point("LNDARE", named, 71.6, &[], 17, 2), None);
    }

    /// A point can say one or two sides, corners too, and then the style tries no other.
    #[test]
    fn a_name_can_be_kept_to_some_sides() {
        let named = props(json!({"OBJNAM": "Blakely Island"}));
        let only = [Anchor::Right, Anchor::TopLeft, Anchor::Top];
        let now = point("LNDARE", named.clone(), 71.6, &only, 13, 0).unwrap();
        assert_eq!(now["_SD"], 63);
        let late = point("LNDARE", named.clone(), 71.6, &only, 13, 1).unwrap();
        assert_eq!(late["_SD"], 3);
        let all = point("LNDARE", named, 71.6, &[], 13, 0).unwrap();
        assert!(!all.contains_key("_SD"));
        let of = |number: i64, is_late| {
            let places = anchors(&AROUND, is_late);
            let cases = places.as_array().unwrap().clone();
            let mut found = cases.iter().skip_while(|c| **c != json!(number));
            let places = found.nth(1)?[1].as_array()?.clone();
            let sides = places
                .iter()
                .step_by(2)
                .map(|s| s.as_str().unwrap().to_owned());
            Some(sides.collect::<Vec<_>>())
        };
        assert_eq!(of(63, false).unwrap(), ["right", "top-left"]);
        assert_eq!(of(3, true).unwrap(), ["right"]);
        assert_eq!(of(63, true), None);
    }

    /// The last layer of a style gets its room first. Only the deep soundings come after a name, and only after one
    /// with much room.
    #[test]
    fn names_yield_to_all_but_deep_soundings() {
        let style = style();
        let index = |id: &str| {
            let found = style.iter().position(|l| l.id == id);
            found.unwrap_or_else(|| panic!("no layer {id}"))
        };
        let small = index("AREA_NAMES_area").max(index("AREA_NAMES_point"));
        assert!(index("AREA_NAMES_from_18") < index("AREA_NAMES_point"));
        assert!(small < index("SOUNDG_fathoms_deep"));
        assert!(index("SOUNDG_fathoms_deep") < index("AREA_NAMES_ROOMY"));
        // A tunnel has one place for its name, where a sea or an island has others.
        assert!(index("AREA_NAMES_ROOMY") < index("TUNNEL_NAMES_label_1"));
        for source in ["BOYLAT", "BCNLAT", "LIGHTS", "UWTROC", "OBSTRN", "WRECKS"] {
            // A hazard's symbol is drawn whatever is over it, its depth is not.
            let texts = style.iter().enumerate().filter(|(_, l)| {
                let has_text = l.layout.as_ref().is_some_and(|l| l.text_field.is_some());
                l.source_layer.as_deref() == Some(source) && has_text
            });
            for (i, layer) in texts {
                assert!(index("AREA_NAMES_ROOMY") < i, "{}", layer.id);
            }
        }
        for later in [
            "SOUNDG_fathoms_medium",
            "SOUNDG_fathoms_shallow",
            "LABEL_CLEARANCE",
        ] {
            assert!(index("AREA_NAMES_ROOMY") < index(later), "{later}");
        }
    }

    /// Each class's own layers leave a marked object out, and draw one from an old region archive.
    #[test]
    fn unmarked_names_are_still_drawn() {
        for class in CLASSES {
            let style = style();
            let texts: Vec<&Layer> = style
                .iter()
                .filter(|l| l.source_layer.as_deref() == Some(class))
                .filter(|l| l.layout.as_ref().is_some_and(|l| l.text_field.is_some()))
                .collect();
            assert_eq!(texts.len(), 1, "{class}");
            let filter = texts[0].filter.as_ref().unwrap().to_string();
            assert!(filter.contains(r#"["!has","_PT"]"#), "{filter}");
        }
    }
}
