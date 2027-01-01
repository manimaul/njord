//! Geometry Primitives: Point, Area
//!
//! Object: Wreck
//!
//! Acronym: WRECKS
//!
//! Code: 159
//!
//! The rules are S-52's `WRECKS05` (Presentation Library 4.0, Part I, §13.2.20) and, for
//! distributed remains, its look-up tables. [`WrecksArea`] draws
//! an area's fill and outline, [`Wrecks`] the symbol, and
//! [`HazardDepth`](crate::layers::hazard::HazardDepth) the depth labels.

use crate::isolated_danger::is_isolated_danger;
use crate::layers::hazard::{self, DASHED, DOTTED, SOLID, outline};
use crate::layers::prelude::*;

/// The fill and outline of wreck areas, registered with the water areas.
#[derive(Clone, Copy, Debug, Default)]
pub struct WrecksArea;

impl Layerable for WrecksArea {
    fn source_layer(&self) -> Option<&str> {
        Some("WRECKS")
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        let mut layers =
            vec![b.area_layer_with_fill_colors(&[Color::CHBRN, Color::DEPIT, Color::DEPVS])];
        layers.extend(hazard::outline_layers(
            b,
            &[Color::CHBLK, Color::CSTLN],
            filters::eq_type_polygon(),
        ));
        layers
    }
}

/// The symbol of every wreck, and the props that all of the WRECKS layers read.
#[derive(Clone, Copy, Debug, Default)]
pub struct Wrecks;

impl Layerable for Wrecks {
    /// Sets what a point draws and what an area draws, since the rule does not know which it has:
    /// `SY` for a point, `AC`, `LC` and `LS` (the outline's style) for an area, and the depth parts
    /// for both. Only an isolated danger's symbol is drawn on an area too; `EA` keeps the others off.
    ///
    /// - Distributed remains are foul ground: FOULGND1, or a dashed outline without a fill (as wide as
    ///   the other outlines, where S-52 has it half that).
    /// - An isolated danger ([`is_isolated_danger`]) is ISODGR01 alone, without its depth.
    /// - Any other wreck of known depth (VALSOU) shows it, a point in DANGER01 when it is no deeper
    ///   than the safety depth and in DANGER02 when it is.
    ///   The released apps, which would draw that circle empty, keep the symbol for its category.
    /// - Without a depth, WATLEV and CATWRK decide (`symbol_without_depth`), and an area is filled.
    fn pre_tile_encode(&self, feature: &mut ChartFeature, cx: &Context) {
        let category = Catwrk::of(&feature.props);
        if category == Some(Catwrk::DISTRIBUTED_REMAINS_OF_WRECK) {
            feature.point_symbol(Sprite::FOULGND1);
            feature.exclude_area_point_symbol();
            outline(feature, DASHED, Color::CHBLK);
            return;
        }
        let depth = float_value(&feature.props, "VALSOU");
        let water_level = Watlev::of(&feature.props);
        if depth.is_none() {
            feature.area_color(match water_level {
                Some(Watlev::PARTLY_SUBMERGED_AT_HIGH_WATER | Watlev::ALWAYS_DRY) => Color::CHBRN,
                Some(Watlev::COVERS_AND_UNCOVERS) => Color::DEPIT,
                _ => Color::DEPVS,
            });
        }
        if is_isolated_danger(feature, cx) {
            feature.point_symbol(Sprite::ISODGR01);
            outline(feature, DOTTED, Color::CHBLK);
            return;
        }
        feature.exclude_area_point_symbol();
        match depth {
            Some(meters) => {
                let (symbol, style) = if meters <= cx.config.safety_depth {
                    (Sprite::DANGER01, DOTTED)
                } else {
                    (Sprite::DANGER02, DASHED)
                };
                feature.point_symbol(symbol);
                feature.symbol_of_released_apps(released_symbol(category, symbol));
                outline(feature, style, Color::CHBLK);
                add_sounding_conversions(&mut feature.props, meters as f64);
            }
            None => {
                feature.point_symbol(symbol_without_depth(category, water_level));
                let style = match water_level {
                    Some(Watlev::PARTLY_SUBMERGED_AT_HIGH_WATER | Watlev::ALWAYS_DRY) => SOLID,
                    Some(Watlev::COVERS_AND_UNCOVERS) => DASHED,
                    _ => DOTTED,
                };
                outline(feature, style, Color::CSTLN);
            }
        }
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![
            b.point_layer_from_symbol(PointSymbolOpts {
                symbol: Symbol::Current,
                anchor: Anchor::Center,
                icon_rotation_alignment: Some(IconRotationAlignment::Map),
                ..Default::default()
            }),
            b.area_layer_with_point_symbol(AreaPointSymbolOpts {
                icon_rotation_alignment: Some(IconRotationAlignment::Map),
                ..Default::default()
            }),
        ]
    }
}

/// The symbol in the released apps of a wreck of known depth, for which `symbol` is the current one. A wreck of no
/// special category and no deeper than the safety depth has always been DANGER01 there.
fn released_symbol(category: Option<Catwrk>, symbol: Sprite) -> Sprite {
    match category {
        Some(Catwrk::DANGEROUS_WRECK) => Sprite::WRECKS05,
        Some(
            Catwrk::WRECK_SHOWING_MAST_MASTS
            | Catwrk::WRECK_SHOWING_ANY_PORTION_OF_HULL_OR_SUPERSTRUCTURE,
        ) => Sprite::WRECKS01,
        _ if symbol == Sprite::DANGER02 => Sprite::WRECKS04,
        _ => symbol,
    }
}

/// The symbol of a wreck whose depth is unknown and that is no isolated danger.
///
/// WRECKS04 (a fishbone) is for the one wreck that is known not to be dangerous, WRECKS01 (a hull) for
/// one that shows above the water at some state of the tide. Every other is WRECKS05 (a fishbone in a
/// dotted circle), dangerous.
///
/// The table of `WRECKS05` gives WATLEV 3, always under water, the hull and leaves out WATLEV 5,
/// awash. That is taken for a misprint of one for the other: the hull says that a wreck is visible.
fn symbol_without_depth(category: Option<Catwrk>, water_level: Option<Watlev>) -> Sprite {
    match (category, water_level) {
        (
            Some(
                Catwrk::WRECK_SHOWING_MAST_MASTS
                | Catwrk::WRECK_SHOWING_ANY_PORTION_OF_HULL_OR_SUPERSTRUCTURE,
            ),
            _,
        )
        | (
            _,
            Some(
                Watlev::PARTLY_SUBMERGED_AT_HIGH_WATER
                | Watlev::ALWAYS_DRY
                | Watlev::COVERS_AND_UNCOVERS
                | Watlev::AWASH,
            ),
        ) => Sprite::WRECKS01,
        (Some(Catwrk::NON_DANGEROUS_WRECK), Some(Watlev::ALWAYS_UNDER_WATER_SUBMERGED)) => {
            Sprite::WRECKS04
        }
        _ => Sprite::WRECKS05,
    }
}
