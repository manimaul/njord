//! Geometry Primitives: Point, Area
//!
//! Object: Wreck
//!
//! Acronym: WRECKS
//!
//! Code: 159
//!
//! The rules are S-52's `WRECKS05` (Presentation Library 4.0, Part I, §13.2.20) and, for
//! distributed remains, its look-up tables. Four layerables read the WRECKS source layer:
//! [`WrecksArea`] draws an area's fill and outline, [`Wrecks`] the symbol, [`WrecksDepth`] and
//! [`WrecksShallow`] the depth labels.

use crate::isolated_danger::is_isolated_danger;
use crate::layers::prelude::*;
use crate::layers::soundg::{self, DepthBand};

/// The prop that says how a wreck area is outlined, one of the values below. It is a prop because a
/// MapLibre layer has one dash pattern, so each pattern is a layer that filters on it. Its values are
/// S-52's names for the styles of a simple line (`LS`).
const OUTLINE: &str = "LS";
const SOLID: &str = "SOLD";
const DASHED: &str = "DASH";
const DOTTED: &str = "DOTT";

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
        for (outline, style) in [
            (SOLID, LineStyle::Solid),
            (DASHED, LineStyle::CustomDash(6.0, 3.0)),
            (DOTTED, LineStyle::CustomDash(1.0, 2.0)),
        ] {
            layers.push(b.line_layer_with_colors(
                &[Color::CHBLK, Color::CSTLN],
                LineColorsOpts {
                    style,
                    filter: Some(json!([
                        filters::ALL,
                        filters::eq_type_polygon(),
                        [filters::EQ, OUTLINE, outline]
                    ])),
                    ..Default::default()
                },
            ));
        }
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
    /// - Without a depth, WATLEV and CATWRK decide (`symbol_without_depth`), and an area is filled.
    fn pre_tile_encode(&self, feature: &mut ChartFeature, cx: &Context) {
        if Catwrk::of(&feature.props) == Some(Catwrk::DISTRIBUTED_REMAINS_OF_WRECK) {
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
                outline(feature, style, Color::CHBLK);
                add_sounding_conversions(&mut feature.props, meters as f64);
            }
            None => {
                feature.point_symbol(symbol_without_depth(
                    Catwrk::of(&feature.props),
                    water_level,
                ));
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

/// The depths over wrecks deeper than the safety depth, registered after the soundings of such depths
/// so that a wreck's depth hides a sounding beside it and not the other way around: a vessel that draws
/// more than the safety depth has to see which wreck is in its way.
#[derive(Clone, Copy, Debug, Default)]
pub struct WrecksDepth;

impl Layerable for WrecksDepth {
    fn source_layer(&self) -> Option<&str> {
        Some("WRECKS")
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        [DepthBand::Deep, DepthBand::Medium]
            .map(|band| soundg::text_layer(b, band, filters::eq_type_point_or_polygon(), None))
            .into()
    }
}

/// The depths over wrecks at or below the safety depth, registered apart from [`WrecksDepth`] for the
/// reason [`SoundgShallow`](soundg::SoundgShallow) is.
#[derive(Clone, Copy, Debug, Default)]
pub struct WrecksShallow;

impl Layerable for WrecksShallow {
    fn source_layer(&self) -> Option<&str> {
        Some("WRECKS")
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![soundg::text_layer(
            b,
            DepthBand::Shallow,
            filters::eq_type_point_or_polygon(),
            None,
        )]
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

/// Sets how the feature is outlined when it is an area.
fn outline(feature: &mut ChartFeature, style: &str, color: Color) {
    feature.props.insert(OUTLINE.into(), style.into());
    feature.line_color(color);
}
