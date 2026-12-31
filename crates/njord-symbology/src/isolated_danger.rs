//! Which hazards get the isolated danger symbol, `ISODGR01`: S-52's conditional symbology
//! procedure `UDWHAZ` (Presentation Library 4.0, Part I), with the default depths of `DEPVAL`,
//! `OBSTRN` and `WRECKS`.
//!
//! S-52 keeps the symbol for a hazard a vessel could hit where the chart otherwise shows safe
//! water: no deeper than the safety contour, and lying in water that is. The same hazard in
//! shallower water gets its ordinary symbol, because the depth shades already say to keep out.
//!
//! `safetyDepth` stands for the safety contour, which njord has no setting for. S-52's option to
//! mark the hazards in shallow water too is off, as it is by default there.

use crate::feature::ChartFeature;
use crate::layerable::Context;
use crate::layers::attributehelpers::{Catwrk, Watlev};
use crate::props::{float_value, int_value};

/// The depth S-52 gives a non-dangerous wreck of unknown depth, in meters.
const NON_DANGEROUS_WRECK_DEPTH: f32 = 20.1;

/// Whether `feature`, an OBSTRN, UWTROC or WRECKS, is an isolated danger.
///
/// The caller leaves out the categories S-52 symbolizes without asking, such as foul ground.
pub fn is_isolated_danger(feature: &ChartFeature, cx: &Context) -> bool {
    let contour = cx.config.safety_depth;
    let above_water = matches!(
        Watlev::of(&feature.props),
        Some(Watlev::PARTLY_SUBMERGED_AT_HIGH_WATER | Watlev::ALWAYS_DRY)
    );
    let in_safe_water = feature
        .water_below
        .shallowest_depths
        .iter()
        .any(|&depth| depth >= contour);
    !above_water && in_safe_water && hazard_depth(feature) <= contour
}

/// The depth over a hazard in meters: VALSOU, else the best that can be assumed.
///
/// A submerged hazard that EXPSOU says does not rise above its surroundings is as deep as the
/// shallowest water it lies in. Any other is taken to reach the surface. (S-52 assumes 0.01, 0 or
/// -15 m for those, and all three mean shallower than the safety contour.)
fn hazard_depth(feature: &ChartFeature) -> f32 {
    let props = &feature.props;
    if let Some(depth) = float_value(props, "VALSOU") {
        return depth;
    }
    let water = &feature.water_below;
    let seabed = water
        .shallowest_depths
        .iter()
        .copied()
        .reduce(f32::min)
        .filter(|_| !water.unsurveyed);
    // EXPSOU 1: within the range of depth of the surrounding area; 3: deeper than it.
    let no_shoaler = Watlev::of(props) == Some(Watlev::ALWAYS_UNDER_WATER_SUBMERGED)
        && matches!(int_value(props, "EXPSOU"), Some(1 | 3));
    match seabed {
        Some(depth) if no_shoaler => depth,
        _ if feature.layer == "WRECKS"
            && Catwrk::of(props) == Some(Catwrk::NON_DANGEROUS_WRECK) =>
        {
            NON_DANGEROUS_WRECK_DEPTH
        }
        _ => 0.0,
    }
}
