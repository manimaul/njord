//! Geometry Primitives: Point, Line, Area
//!
//! Object: Obstruction
//!
//! Acronym: OBSTRN
//!
//! Code: 86
//!
//! The rules are S-52's `OBSTRN07` (Presentation Library 4.0, Part I, §13.2.5) and, for foul ground,
//! booms, ground tackle and floating hazards, its look-up tables. [`ObstrnArea`] draws the fill, the
//! pattern and the outline of areas, and lines; [`Obstrn`] the symbol;
//! [`HazardDepth`](crate::layers::hazard::HazardDepth) the depth labels.

use crate::feature::{CURRENT_SYMBOL, GeometryType};
use crate::isolated_danger::is_isolated_danger;
use crate::layers::hazard::{self, DASHED, DOTTED, SOLID, outline};
use crate::layers::prelude::*;

/// The fills [`encode_area`] sets.
const AREA_COLORS: [Color; 3] = [Color::CHBRN, Color::DEPIT, Color::DEPVS];

/// The fill and outline of obstruction areas, and obstruction lines, registered with the water areas.
#[derive(Clone, Copy, Debug, Default)]
pub struct ObstrnArea;

impl Layerable for ObstrnArea {
    fn source_layer(&self) -> Option<&str> {
        Some("OBSTRN")
    }

    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        let mut layers = vec![
            b.area_layer_with_fill_colors(&AREA_COLORS),
            b.area_layer_with_fill_pattern(None),
        ];
        layers.extend(hazard::outline_layers(
            b,
            &[Color::CHBLK, Color::CHGRD, Color::CHMGD, Color::CSTLN],
            filters::eq_type_line_string_or_polygon(),
        ));
        layers
    }
}

/// The symbol of every obstruction, and the props that all of the OBSTRN layers read.
#[derive(Clone, Copy, Debug, Default)]
pub struct Obstrn;

impl Layerable for Obstrn {
    fn layers(&self, b: &mut LayerBuilder) -> Vec<Layer> {
        vec![
            b.point_layer_from_symbol(PointSymbolOpts {
                anchor: Anchor::Center,
                icon_rotation_alignment: Some(IconRotationAlignment::Map),
                ..Default::default()
            }),
            b.area_layer_with_point_symbol(AreaPointSymbolOpts {
                filter: Some(json!([
                    filters::ALL,
                    ["!=", "EA", true],
                    ["!has", CURRENT_SYMBOL]
                ])),
                icon_rotation_alignment: Some(IconRotationAlignment::Map),
                ..Default::default()
            }),
            b.line_layer_with_point_symbol(),
        ]
    }

    /// The symbol, the outline and the depth, by the first of these that applies:
    ///
    /// - Foul ground, a boom, ground tackle or a floating hazard has a symbol of its own.
    /// - An isolated danger ([`is_isolated_danger`]) is ISODGR01 alone, without its depth.
    /// - A known depth (VALSOU) is shown whatever QUASOU says of its quality.
    /// - Otherwise CATOBS and WATLEV decide.
    ///
    /// An area that shows its depth or pattern alone keeps a symbol for the released apps, which have no text for
    /// that depth ([`released_area_symbol`]). It then has [`CURRENT_SYMBOL`], and the layer here leaves it out.
    ///
    /// Depths are compared with the safety depth, which stands for S-52's safety contour too.
    fn pre_tile_encode(&self, feature: &mut ChartFeature, cx: &Context) {
        let category = Catobs::of(&feature.props);
        let water_level = Watlev::of(&feature.props);
        let is_line = feature.geometry_type.is_some_and(GeometryType::is_line);
        if let Some((symbol, color)) = own_symbol(category, water_level) {
            feature.point_symbol(symbol);
            // S-52 draws a line of these as a line alone.
            if is_line {
                feature.exclude_area_point_symbol();
            }
            outline(feature, DASHED, color);
            return;
        }
        let depth = float_value(&feature.props, "VALSOU");
        let isolated = is_isolated_danger(feature, cx);
        match feature.geometry_type {
            Some(g) if g.is_point() => {}
            _ if is_line => {
                let deep = depth.is_some_and(|m| m > cx.config.safety_depth);
                outline(feature, if deep { DASHED } else { DOTTED }, Color::CHBLK);
            }
            _ => encode_area(feature, isolated, category, water_level, depth, cx),
        }
        if isolated {
            feature.point_symbol(Sprite::ISODGR01);
            return;
        }
        let symbol = point_symbol(category, water_level, depth, cx);
        feature.point_symbol(symbol);
        // Areas and lines show the depth instead. A fish haven of unknown depth has neither depth nor
        // danger symbol, and its own says what it is.
        if symbol != Sprite::FSHHAV01 {
            let is_area = feature.geometry_type.is_some_and(|g| !g.is_point()) && !is_line;
            match released_area_symbol(feature, category, water_level).filter(|_| is_area) {
                Some(released) => feature.symbol_of_released_apps(released),
                None => feature.exclude_area_point_symbol(),
            }
        }
        // OBSTRN11 stands for something that is always above water.
        if let Some(meters) = depth.filter(|_| symbol != Sprite::OBSTRN11) {
            add_sounding_conversions(&mut feature.props, meters as f64);
        }
    }
}

/// The symbol and outline color of the obstructions that S-52's look-up tables draw without asking
/// how deep they are.
fn own_symbol(category: Option<Catobs>, water_level: Option<Watlev>) -> Option<(Sprite, Color)> {
    match category {
        Some(Catobs::FOUL_GROUND) => Some((Sprite::FOULGND1, Color::CHGRD)),
        Some(Catobs::ICE_BOOM | Catobs::BOOM) => Some((Sprite::FLTHAZ02, Color::CSTLN)),
        Some(Catobs::GROUND_TACKLE) => Some((Sprite::ACHARE02, Color::CHMGD)),
        _ if water_level == Some(Watlev::FLOATING) => Some((Sprite::FLTHAZ02, Color::CSTLN)),
        _ => None,
    }
}

/// The symbol of an obstruction point that is no isolated danger.
fn point_symbol(
    category: Option<Catobs>,
    water_level: Option<Watlev>,
    depth: Option<f32>,
    cx: &Context,
) -> Sprite {
    let foul = category == Some(Catobs::FOUL_AREA);
    match (depth, water_level) {
        (Some(meters), _) if meters > cx.config.safety_depth => Sprite::DANGER02,
        (Some(_), _) if foul => Sprite::DANGER01,
        (None, _) if foul => Sprite::OBSTRN01,
        (_, Some(Watlev::PARTLY_SUBMERGED_AT_HIGH_WATER | Watlev::ALWAYS_DRY)) => Sprite::OBSTRN11,
        (Some(_), Some(Watlev::COVERS_AND_UNCOVERS | Watlev::AWASH)) => Sprite::DANGER03,
        (Some(_), _) => Sprite::DANGER01,
        (None, Some(Watlev::COVERS_AND_UNCOVERS | Watlev::AWASH)) => Sprite::OBSTRN03,
        (None, _) if category == Some(Catobs::FISH_HAVEN) => Sprite::FSHHAV01,
        (None, _) => Sprite::OBSTRN01,
    }
}

/// The symbol the released apps draw in an area that is no isolated danger: that of a fish haven, and ISODGR01 when
/// the depth of a snag, wellhead, diffuser or crib, or how the water covers another obstruction, is not known for
/// certain. `None` when they draw the area alone.
fn released_area_symbol(
    feature: &ChartFeature,
    category: Option<Catobs>,
    water_level: Option<Watlev>,
) -> Option<Sprite> {
    let is_depth_certain = || {
        matches!(
            Quasou::of(&feature.props).first(),
            Some(
                Quasou::DEPTH_KNOWN
                    | Quasou::NO_BOTTOM_FOUND_AT_VALUE_SHOWN
                    | Quasou::LEAST_DEPTH_KNOWN
                    | Quasou::LEAST_DEPTH_UNKNOWN_SAFE_CLEARANCE_AT_VALUE_SHOWN
                    | Quasou::MAINTAINED_DEPTH
            )
        )
    };
    match (category, water_level) {
        (Some(Catobs::FISH_HAVEN), _) => Some(Sprite::FSHHAV01),
        (Some(Catobs::SNAG_STUMP | Catobs::WELLHEAD | Catobs::DIFFUSER | Catobs::CRIB), _)
            if !is_depth_certain() =>
        {
            Some(Sprite::ISODGR01)
        }
        (
            _,
            None
            | Some(
                Watlev::PARTLY_SUBMERGED_AT_HIGH_WATER
                | Watlev::AWASH
                | Watlev::SUBJECT_TO_INUNDATION_OR_FLOODING,
            ),
        ) => Some(Sprite::ISODGR01),
        _ => None,
    }
}

/// Sets the fill, the pattern and the outline of an obstruction area.
///
/// An area of known depth has no fill, so that the depth shade of the water shows through.
fn encode_area(
    feature: &mut ChartFeature,
    isolated: bool,
    category: Option<Catobs>,
    water_level: Option<Watlev>,
    depth: Option<f32>,
    cx: &Context,
) {
    if isolated {
        feature.area_color(Color::DEPVS);
        feature.area_pattern(Sprite::FOULAR01P);
        outline(feature, DOTTED, Color::CHBLK);
        return;
    }
    if let Some(meters) = depth {
        if meters > cx.config.safety_depth {
            outline(feature, DASHED, Color::CHGRD);
        } else {
            outline(feature, DOTTED, Color::CHBLK);
        }
        return;
    }
    if category == Some(Catobs::FOUL_AREA) {
        feature.area_pattern(Sprite::FOULAR01P);
        outline(feature, DOTTED, Color::CHBLK);
        return;
    }
    let (fill, style, color) = match water_level {
        Some(Watlev::PARTLY_SUBMERGED_AT_HIGH_WATER | Watlev::ALWAYS_DRY) => {
            (Color::CHBRN, SOLID, Color::CSTLN)
        }
        Some(Watlev::COVERS_AND_UNCOVERS) => (Color::DEPIT, DASHED, Color::CSTLN),
        _ => (Color::DEPVS, DOTTED, Color::CHBLK),
    };
    feature.area_color(fill);
    outline(feature, style, color);
}
