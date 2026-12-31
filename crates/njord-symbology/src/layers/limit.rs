//! The limits of areas that a chart's edge cuts.
//!
//! An area that goes on in the next chart ends at the edge of this one, and one of a smaller-scale chart ends
//! where a larger-scale chart begins. Neither edge is a limit of the area, and S-52 does not draw it
//! (Presentation Library 4.0, Part I, §8.6.2). MapLibre outlines a whole polygon or none of it. The tile encoder
//! therefore marks such a polygon with [`mark`], and adds its real limits as lines of the tile layer [`LAYER`].
//! [`split`] makes the style outline the marked polygons by those lines alone.
//!
//! The lines are not in the layer of the area's own class, because the MX Mariner apps bundle a style, and
//! those released before this layer would draw them over the outline of the polygon.

use njord_model::JsonObject;
use njord_model::style::LayerType;

use crate::layers::prelude::*;

/// The tile layer of the limits. It is no S-57 class.
pub const LAYER: &str = "LIMIT";

/// The prop of a polygon whose limits are in [`LAYER`].
const CUT: &str = "_CUT";
/// The prop of a line in [`LAYER`]: the tile layer of its area.
const CLASS: &str = "_CL";

/// The classes with outlined areas that a chart's edge can cut. Structures too small to reach it are left out,
/// because each class adds layers to the style.
pub const CLASSES: [&str; 52] = [
    "ACHARE", "ACHBRT", "AIRARE", "BRIDGE", "BUAARE", "BUISGL", "CANALS", "CBLARE", "CTNARE",
    "CTSARE", "DAMCON", "DEPARE", "DMPGRD", "DRGARE", "DWRTPT", "FAIRWY", "FERYRT", "FSHGRD",
    "ICNARE", "ISTZNE", "LAKARE", "LNDARE", "LOGPON", "MARCUL", "MIPARE", "OBSTRN", "OFSPLF",
    "OSPARE", "PILBOP", "PIPARE", "PONTON", "PRCARE", "PRDARE", "RADRNG", "RECTRC", "RESARE",
    "RIVERS", "RUNWAY", "SBDARE", "SILTNK", "SLCONS", "SLOGRD", "SNDWAV", "SPLARE", "SUBTLN",
    "SWPARE", "TSSCRS", "TSSRON", "TUNNEL", "TWRTPT", "UNSARE", "WEDKLP",
];

/// Marks the props of a polygon of the tile layer `class` as cut, and returns those of its limits.
pub fn mark(class: &str, props: &mut JsonObject) -> JsonObject {
    let mut limits = props.clone();
    limits.insert(CLASS.into(), class.into());
    props.insert(CUT.into(), true.into());
    limits
}

/// Makes the `layers` that outline areas of the tile layer `class` leave out cut ones, and adds after each one
/// that draws the limits of those. Layers of classes that are not in [`CLASSES`], and layers that outline
/// nothing, are returned as they are.
pub fn split(class: &str, layers: Vec<Layer>) -> Vec<Layer> {
    if !CLASSES.contains(&class) {
        return layers;
    }
    layers
        .into_iter()
        .flat_map(|mut layer| {
            let Some(conditions) = outlines(&layer).then(|| conditions(&layer)) else {
                return vec![layer];
            };
            let mut limits = layer.clone();
            limits.id = format!("{}_limit", layer.id);
            limits.source_layer = Some(LAYER.into());
            let mut of_lines = vec![json!(filters::ALL), json!(["==", CLASS, class])];
            of_lines.extend(conditions.iter().filter(|c| c[1] != "$type").cloned());
            limits.filter = Some(Value::Array(of_lines));

            let mut of_areas = vec![json!(filters::ALL)];
            of_areas.extend(conditions);
            of_areas.push(json!(["!has", CUT]));
            layer.filter = Some(Value::Array(of_areas));
            vec![layer, limits]
        })
        .collect()
}

/// Whether a layer draws something along the edge of polygons.
fn outlines(layer: &Layer) -> bool {
    let along_lines = layer.kind == LayerType::Line
        || layer
            .layout
            .as_ref()
            .is_some_and(|l| l.symbol_placement == Some(Placement::Line));
    let lines_only = filters::eq_type_line_string();
    along_lines && !conditions(layer).contains(&lines_only)
}

/// The conditions a layer's filter puts on a feature, all of which have to hold.
fn conditions(layer: &Layer) -> Vec<Value> {
    match &layer.filter {
        Some(Value::Array(all)) if all.first() == Some(&json!(filters::ALL)) => all[1..].to_vec(),
        Some(one) => vec![one.clone()],
        None => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ColorLibrary, LayerFactory, SymbologyConfig};

    fn style() -> Vec<Value> {
        let colors = njord_testdata::repo_root().join("crates/njord-server/resources/colors.json");
        let colors = serde_json::from_value(njord_testdata::load(&colors)).unwrap();
        let factory = LayerFactory::new(SymbologyConfig::default(), ColorLibrary::new(colors));
        let theme = njord_model::Theme::Mode(njord_model::ThemeMode::Day);
        let layers = factory.layers(njord_model::Depth::Meters, &theme);
        layers.into_iter().map(|l| json!(l)).collect()
    }

    /// An area is outlined by its own layer or by the one for its limits, never by both.
    #[test]
    fn a_cut_area_is_outlined_by_its_limits() {
        let style = style();
        let find = |id: &str| style.iter().find(|l| l["id"] == id).unwrap();
        assert_eq!(
            find("CBLARE_line_1")["filter"],
            json!(["all", ["!=", "$type", "Point"], ["!has", "_CUT"]])
        );
        let limits = find("CBLARE_line_1_limit");
        assert_eq!(limits["source-layer"], "LIMIT");
        assert_eq!(limits["filter"], json!(["all", ["==", "_CL", "CBLARE"]]));
        assert_eq!(limits["paint"], find("CBLARE_line_1")["paint"]);
    }

    /// The limits are lines, so a condition that asks for a polygon would hide them, but the others hold.
    #[test]
    fn the_other_conditions_of_a_layer_stay() {
        let style = style();
        let find = |id: &str| style.iter().find(|l| l["id"] == id).unwrap();
        // The areas of OBSTRN have an entry of their own, which reads the class's tile layer.
        assert_eq!(
            find("OBSTRNAREA_line_4_limit")["filter"],
            json!(["all", ["==", "_CL", "OBSTRN"], ["==", "LS", "DASH"]])
        );
        assert_eq!(
            find("SBDARE_line_2_limit")["filter"],
            json!(["all", ["==", "_CL", "SBDARE"], ["has", "_DO"]])
        );
    }

    #[test]
    fn a_class_of_lines_has_no_limits() {
        let style = style();
        assert!(!style.iter().any(|l| {
            let id = l["id"].as_str().unwrap();
            id.starts_with("DEPCNT") && id.ends_with("_limit")
        }));
    }

    #[test]
    fn mark_keeps_the_props_on_both() {
        let mut props = json!({"LC": "CHMGD"}).as_object().unwrap().clone();
        let limits = mark("CBLARE", &mut props);
        assert_eq!(json!(props), json!({"LC": "CHMGD", "_CUT": true}));
        assert_eq!(json!(limits), json!({"LC": "CHMGD", "_CL": "CBLARE"}));
    }
}
