//! The symbols of restrictions: what a vessel may not do in an area.
//!
//! The rules are S-52's `RESARE04` for restricted areas and `RESTRN01`/`RESCSP02` for the other areas that
//! can carry a restriction (Presentation Library 4.0, Part I, §13.2.9 to §13.2.11). An area gets one symbol,
//! for the gravest restriction. Two more forms of each say that there are others: an exclamation mark for one
//! that matters to the vessel itself, an "i" for one that seldom does.

use crate::layers::prelude::*;

/// The prop that holds the name of an area's restriction symbol. It is apart from `SY`, which holds the
/// symbol of the area itself.
const SYMBOL: &str = "RS";

/// The classes that show a restriction beside their own symbols, those whose look-up rows call `RESTRN01`,
/// and RESARE. TESARE is one of S-52's too, but nothing draws it yet.
const CLASSES: [&str; 19] = [
    "RESARE", "ACHARE", "CBLARE", "DMPGRD", "DRGARE", "DWRTPT", "FAIRWY", "ICNARE", "ISTZNE",
    "MARCUL", "MIPARE", "OSPARE", "PIPARE", "PRCARE", "SPLARE", "SUBTLN", "TSSCRS", "TSSLPT",
    "TSSRON",
];

/// Every symbol, and where its middle lies from the middle of the area, in pixels.
///
/// S-52 gives each kind a side of its own, so that the symbols of areas that share a middle, and the
/// symbol of the area itself, do not cover each other. The offsets are those of the sprites' pivot points.
const SYMBOLS: [(Sprite, [f32; 2]); 15] = [
    (Sprite::ENTRES51, [-37.6, -14.3]),
    (Sprite::ENTRES61, [-37.6, -13.8]),
    (Sprite::ENTRES71, [-42.1, -14.3]),
    (Sprite::ACHRES51, [35.3, 34.3]),
    (Sprite::ACHRES61, [39.2, 34.3]),
    (Sprite::ACHRES71, [35.3, 34.3]),
    (Sprite::FSHRES51, [39.1, -19.2]),
    (Sprite::FSHRES61, [41.6, -19.2]),
    (Sprite::FSHRES71, [39.1, -19.2]),
    (Sprite::CTYARE51, [-33.7, 30.1]),
    (Sprite::CTYARE71, [-38.3, 30.1]),
    (Sprite::INFARE51, [41.6, 5.6]),
    (Sprite::RSRDEF51, [-37.4, -14.6]),
    (Sprite::ESSARE01, [0.0, 14.2]),
    (Sprite::PSSARE01, [0.0, 14.2]),
];

/// Whom a restriction concerns, the gravest first. S-52 symbolizes the first that applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    Entry,
    Anchoring,
    /// Fishing and trawling, and dragging, which concerns the same gear.
    Fishing,
    /// Other limits on what a vessel under way does.
    OwnShip,
    /// Limits on work that few vessels do.
    Minor,
}

fn group(restriction: Restrn) -> Group {
    match restriction {
        Restrn::ENTRY_PROHIBITED | Restrn::ENTRY_RESTRICTED | Restrn::AREA_TO_BE_AVOIDED => {
            Group::Entry
        }
        Restrn::ANCHORING_PROHIBITED | Restrn::ANCHORING_RESTRICTED => Group::Anchoring,
        Restrn::FISHING_PROHIBITED
        | Restrn::FISHING_RESTRICTED
        | Restrn::TRAWLING_PROHIBITED
        | Restrn::TRAWLING_RESTRICTED
        | Restrn::DRAGGING_PROHIBITED => Group::Fishing,
        Restrn::NO_WAKE
        | Restrn::DISCHARGING_PROHIBITED
        | Restrn::DISCHARGING_RESTRICTED
        | Restrn::CARGO_TRANSHIPMENT_PROHIBITED
        | Restrn::STOPPING_PROHIBITED
        | Restrn::LANDING_PROHIBITED
        | Restrn::SPEED_RESTRICTED => Group::OwnShip,
        Restrn::DREDGING_PROHIBITED
        | Restrn::DREDGING_RESTRICTED
        | Restrn::DIVING_PROHIBITED
        | Restrn::DIVING_RESTRICTED
        | Restrn::CONSTRUCTION_PROHIBITED
        | Restrn::DEVELOPMENT_PROHIBITED
        | Restrn::DEVELOPMENT_RESTRICTED
        | Restrn::DRILLING_PROHIBITED
        | Restrn::DRILLING_RESTRICTED
        | Restrn::REMOVAL_OF_HISTORICAL_ARTIFACTS_PROHIBITED => Group::Minor,
    }
}

/// Whether a category of restricted area calls for caution whatever its restrictions are, as a minefield
/// does. The others inform, as a nature reserve does.
fn is_cautionary(category: Catrea) -> bool {
    match category {
        Catrea::OFFSHORE_SAFETY_ZONE
        | Catrea::DEGAUSSING_RANGE
        | Catrea::MILITARY_AREA
        | Catrea::NAVIGATIONAL_AID_SAFETY_ZONE
        | Catrea::MINEFIELD
        | Catrea::SWIMMING_AREA
        | Catrea::WAITING_AREA
        | Catrea::DREDGING_AREA
        | Catrea::NO_WAKE_AREA
        | Catrea::SWINGING_AREA
        | Catrea::WATER_SKIING_AREA => true,
        Catrea::NATURE_RESERVE
        | Catrea::BIRD_SANCTUARY
        | Catrea::GAME_PRESERVE
        | Catrea::SEAL_SANCTUARY
        | Catrea::HISTORIC_WRECK_AREA
        | Catrea::RESEARCH_AREA
        | Catrea::FISH_SANCTUARY
        | Catrea::ECOLOGICAL_RESERVE
        | Catrea::ENVIRONMENTALLY_SENSITIVE_SEA_AREA
        | Catrea::PARTICULARLY_SENSITIVE_SEA_AREA => false,
    }
}

/// The symbol for a set of restrictions, in an area of the given categories.
fn symbol(restrictions: &[Restrn], categories: &[Catrea]) -> Sprite {
    let has = |g: Group| restrictions.iter().any(|&r| group(r) == g);
    let caution = categories.iter().any(|&c| is_cautionary(c));
    let information = categories.iter().any(|&c| !is_cautionary(c));
    // The plain symbol, the one with an exclamation mark, and the one with an "i".
    let form = |grave: bool, [plain, exclaimed, informing]: [Sprite; 3]| {
        if grave || caution {
            exclaimed
        } else if has(Group::Minor) || information {
            informing
        } else {
            plain
        }
    };
    let own_ship = has(Group::OwnShip);
    if has(Group::Entry) {
        form(
            has(Group::Anchoring) || has(Group::Fishing) || own_ship,
            [Sprite::ENTRES51, Sprite::ENTRES61, Sprite::ENTRES71],
        )
    } else if has(Group::Anchoring) {
        form(
            has(Group::Fishing) || own_ship,
            [Sprite::ACHRES51, Sprite::ACHRES61, Sprite::ACHRES71],
        )
    } else if has(Group::Fishing) {
        form(
            own_ship,
            [Sprite::FSHRES51, Sprite::FSHRES61, Sprite::FSHRES71],
        )
    } else if own_ship || (restrictions.is_empty() && caution) {
        if has(Group::Minor) || information {
            Sprite::CTYARE71
        } else {
            Sprite::CTYARE51
        }
    } else if has(Group::Minor) || information {
        Sprite::INFARE51
    } else {
        Sprite::RSRDEF51
    }
}

/// Sets the restriction symbol of an area of any class but RESARE, when it has a restriction.
pub fn mark(feature: &mut ChartFeature) {
    if int_values(&feature.props, Restrn::ATTRIBUTE)
        .iter()
        .any(|&r| r != 0)
    {
        set(feature, symbol(&Restrn::of(&feature.props), &[]));
    }
}

/// Sets the symbol of a restricted area. One without a known restriction or category still gets a symbol,
/// because the area itself says that there is one.
pub fn mark_restricted_area(feature: &mut ChartFeature) {
    let categories = Catrea::of(&feature.props);
    // S-52's look-up tables name these two; every other area is RESARE04's.
    let sprite = if categories.contains(&Catrea::ENVIRONMENTALLY_SENSITIVE_SEA_AREA) {
        Sprite::ESSARE01
    } else if categories.contains(&Catrea::PARTICULARLY_SENSITIVE_SEA_AREA) {
        Sprite::PSSARE01
    } else {
        symbol(&Restrn::of(&feature.props), &categories)
    };
    set(feature, sprite);
}

fn set(feature: &mut ChartFeature, sprite: Sprite) {
    feature.props.insert(SYMBOL.into(), sprite.as_str().into());
}

/// The restriction symbols of one class, over every water area and its limits.
#[derive(Clone, Copy, Debug)]
pub struct Restriction {
    class: &'static str,
}

impl Restriction {
    pub fn all() -> impl Iterator<Item = Restriction> {
        CLASSES.into_iter().map(|class| Restriction { class })
    }

    pub fn key(&self) -> String {
        format!("{}_RESTRICTION", self.class)
    }
}

impl Layerable for Restriction {
    fn source_layer(&self) -> Option<&str> {
        Some(self.class)
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        let mut offset = vec![json!("match"), json!(["get", SYMBOL])];
        for (sprite, [x, y]) in SYMBOLS {
            offset.push(json!(sprite.as_str()));
            offset.push(json!(["literal", Offset::Coord(x, y).property()]));
        }
        offset.push(json!(["literal", [0, 0]]));
        vec![Layer {
            filter: Some(json!([
                filters::ALL,
                filters::eq_type_polygon(),
                ["has", SYMBOL]
            ])),
            layout: Some(Layout {
                symbol_placement: Some(Placement::Point),
                icon_image: Some(json!(["get", SYMBOL])),
                icon_anchor: Some(Anchor::Center),
                icon_offset: Some(Value::Array(offset)),
                icon_allow_overlap: Some(true),
                ..Default::default()
            }),
            ..b.layer(b.key, LayerType::Symbol)
        }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(restrictions: &[i32], categories: &[i32]) -> &'static str {
        let r: Vec<_> = restrictions
            .iter()
            .map(|&i| Restrn::from_id(i).unwrap())
            .collect();
        let c: Vec<_> = categories
            .iter()
            .map(|&i| Catrea::from_id(i).unwrap())
            .collect();
        symbol(&r, &c).as_str()
    }

    /// Entry comes before anchoring, anchoring before fishing, and what is left over shows in the form.
    #[test]
    fn the_gravest_restriction_decides() {
        for (restrictions, categories, expected) in [
            (&[8][..], &[][..], "ENTRES51"),
            (&[1, 7], &[], "ENTRES61"),
            (&[14, 9], &[], "ENTRES71"),
            (&[7], &[14], "ENTRES61"),
            (&[7], &[4], "ENTRES71"),
            (&[2], &[], "ACHRES51"),
            (&[2, 6, 24], &[], "ACHRES61"),
            (&[1, 20], &[], "ACHRES71"),
            (&[3, 5, 24], &[], "FSHRES51"),
            (&[3, 27], &[], "FSHRES61"),
            (&[3], &[22], "FSHRES71"),
            (&[13], &[], "CTYARE51"),
            (&[13, 11], &[], "CTYARE71"),
            (&[11, 15], &[], "INFARE51"),
            (&[], &[14], "CTYARE51"),
            (&[], &[14, 5], "CTYARE71"),
            (&[], &[5], "INFARE51"),
            (&[], &[], "RSRDEF51"),
        ] {
            assert_eq!(
                of(restrictions, categories),
                expected,
                "{restrictions:?} {categories:?}"
            );
        }
    }
}
