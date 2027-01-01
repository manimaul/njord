//! The symbology golden fixtures under `testdata/symbology/`, each case checked and every failure
//! reported together. (The sprite fixtures are checked in `njord-model`'s `tests/testdata.rs`.)
//!
//! To check only some layers in [`pre_tile_encode`] and [`pre_tile_encode_cell`], set `NJORD_LAYER` to their keys
//! (comma-separated):
//!
//! ```text
//! NJORD_LAYER=BOYLAT cargo test -p njord-symbology -- --nocapture
//! ```

use std::collections::BTreeSet;

use njord_model::{Colors, CustomTheme, Depth, JsonObject, Theme, ThemeMode};
use njord_symbology::feature::CURRENT_SYMBOL;
use njord_symbology::layers::attributehelpers::*;
use njord_symbology::layers::light_description::{self, LightDescription};
use njord_symbology::layers::sbdare;
use njord_symbology::layers::soundg::GIVES_WAY;
use njord_symbology::validity::{self, Day};
use njord_symbology::{
    ChartFeature, ColorLibrary, Colour, Context, GeometryType, LayerFactory, Layerable,
    SymbologyConfig, WaterBelow, add_sounding_conversions, build_sector_svg, style,
};
use njord_testdata::{
    Failures, cases, first_difference, json_files, load, port_expected, testdata,
};
use serde_json::{Value, json};

fn colors() -> ColorLibrary {
    let path = njord_testdata::repo_root().join("crates/njord-server/resources/colors.json");
    let colors: Colors = serde_json::from_value(load(&path)).expect("colors.json");
    ColorLibrary::new(colors)
}

/// The factory the goldens were recorded with: shipped thresholds (3 / 6 / 9 m) and `colors.json`.
fn factory() -> LayerFactory {
    LayerFactory::new(SymbologyConfig::default(), colors())
}

/// `NJORD_LAYER`, when set: only these keys are checked.
fn selected(key: &str) -> bool {
    match std::env::var("NJORD_LAYER") {
        Ok(keys) if !keys.is_empty() => keys.split(',').any(|k| k.trim() == key),
        _ => true,
    }
}

/// A fixture input (`{props, geometry_type, assoc}`) as the feature of `layer`.
fn feature(layer: &str, input: &Value) -> ChartFeature {
    ChartFeature {
        layer: layer.to_owned(),
        geometry_type: input["geometry_type"]
            .as_str()
            .and_then(GeometryType::from_fixture_name),
        props: input["props"].as_object().cloned().unwrap_or_default(),
        associated_layer_names: input
            .get("assoc")
            .and_then(Value::as_array)
            .map(|a| a.iter().map(|s| s.as_str().unwrap().to_owned()).collect())
            .unwrap_or_default(),
        ..Default::default()
    }
}

/// [`first_difference`] of a case's props against the expected output.
fn props_difference(case: &Value, props: njord_model::JsonObject) -> Result<(), String> {
    diff(port_expected(case), &Value::Object(props))
}

/// Runs one [`Layerable::pre_tile_encode`] case and compares the props, key order included.
fn check_encode(
    layerable: &dyn Layerable,
    cx: &Context,
    key: &str,
    case: &Value,
) -> Result<(), String> {
    let mut f = feature(key, &case["input"]);
    layerable.pre_tile_encode(&mut f, cx);
    props_difference(case, f.props)
}

/// Every `symbology/pre_tile_encode/<KEY>.json` (non-uppercase keys under `custom_key/`).
///
/// The goldens only hold a file for a layerable whose output ever differs from its input, so a
/// layerable without one must leave a minimal feature of every geometry type unchanged.
#[test]
fn pre_tile_encode() {
    let factory = factory();
    let mut failures = Failures::default();
    let mut checked = 0;
    let dir = testdata().join("symbology/pre_tile_encode");
    let mut files = json_files(&dir);
    files.extend(json_files(&dir.join("custom_key")));
    let mut with_fixture = BTreeSet::new();
    for path in files {
        let key = path.file_stem().unwrap().to_string_lossy().into_owned();
        with_fixture.insert(key.clone());
        if !selected(&key) {
            continue;
        }
        let Some(entry) = factory.get(&key) else {
            failures.push(format!("{key}: fixture for an unregistered layerable"));
            continue;
        };
        let cases = load(&path)["cases"].as_array().unwrap().clone();
        for (i, case) in cases.iter().enumerate() {
            checked += 1;
            failures.check(
                format!("{key}[{i}] {}", case["input"]),
                check_encode(entry.layerable.as_ref(), &factory.cx, &key, case),
            );
        }
    }
    for entry in factory.entries() {
        if with_fixture.contains(&entry.key) || !selected(&entry.key) {
            continue;
        }
        for geometry in ["POINT", "LINESTRING", "POLYGON"] {
            checked += 1;
            let case = json!({
                "input": {"props": {}, "geometry_type": geometry, "assoc": []},
                "expected": {},
            });
            failures.check(
                format!("{} (no fixture: identity) {geometry}", entry.key),
                check_encode(entry.layerable.as_ref(), &factory.cx, &entry.key, &case),
            );
        }
    }
    println!("pre_tile_encode: {checked} cases checked");
    failures.assert_none(checked);
}

/// Every real feature of US5WA22M, through the factory's dispatch by layer.
///
/// The goldens were recorded without TOPMAR associations, so none are passed. A layer with no registered layerable passes through
/// unchanged.
#[test]
fn pre_tile_encode_cell() {
    let factory = factory();
    let mut failures = Failures::default();
    let mut checked = 0;
    for path in json_files(&testdata().join("symbology/pre_tile_encode_cell")) {
        let layer = path.file_stem().unwrap().to_string_lossy().into_owned();
        if !selected(&layer) {
            continue;
        }
        let cases = load(&path)["cases"].as_array().unwrap().clone();
        for (i, case) in cases.iter().enumerate() {
            checked += 1;
            let mut f = feature(&layer, &case["input"]);
            f.associated_layer_names.clear();
            factory.pre_tile_encode(&mut f);
            failures.check(format!("{layer}[{i}]"), props_difference(case, f.props));
        }
    }
    println!("pre_tile_encode_cell: {checked} cases checked");
    if checked == 0 && std::env::var_os("NJORD_LAYER").is_some() {
        return; // the selected layers have no features in the cell
    }
    failures.assert_none(checked);
}

/// DEPARE colour bands with thresholds 2 / 5 / 20 m.
#[test]
fn depth_bands() {
    let config = SymbologyConfig {
        shallow_depth: 2.0,
        safety_depth: 5.0,
        deep_depth: 20.0,
        ..Default::default()
    };
    let cx = Context::new(config, colors());
    let depare = njord_symbology::layers::depare::Depare;
    let mut failures = Failures::default();
    let cases = cases("symbology/depth_bands.json");
    for (i, case) in cases.iter().enumerate() {
        failures.check(
            format!("[{i}] {}", case["input"]),
            check_encode(&depare, &cx, "DEPARE", case),
        );
    }
    failures.assert_none(cases.len());
}

/// [`add_sounding_conversions`] for 0.0…31.0 m, drying heights and edge values.
#[test]
fn display_depths() {
    let mut failures = Failures::default();
    let cases = cases("symbology/display_depths.json");
    for case in &cases {
        let mut props = serde_json::Map::new();
        add_sounding_conversions(&mut props, case["input"].as_f64().unwrap());
        failures.check(
            &case["input"],
            diff(port_expected(case), &Value::Object(props)),
        );
    }
    failures.assert_none(cases.len());
}

/// [`LightDescription::from`] (`None` without LITCHR) and its number format.
#[test]
fn light_description() {
    let mut failures = Failures::default();
    let descriptions = cases("symbology/light_description.json");
    for case in &descriptions {
        let actual = LightDescription::from(case["input"].as_object().unwrap())
            .map(|d| json!({"head": d.head, "tail": d.tail}))
            .unwrap_or(Value::Null);
        failures.check(&case["input"], diff(port_expected(case), &actual));
    }
    let numbers = cases("symbology/light_number_format.json");
    for case in &numbers {
        let actual = json!(light_description::format(case["input"].as_f64().unwrap()));
        failures.check(&case["input"], diff(port_expected(case), &actual));
    }
    failures.assert_none(descriptions.len() + numbers.len());
}

/// Decodes `{attribute: value}` with the named helper: an enum name or `null` for a
/// single-valued attribute, a list of names for a list attribute.
fn decode_helper(helper: &str, props: &njord_model::JsonObject) -> Option<Value> {
    macro_rules! single {
        ($t:ty) => {
            json!(<$t>::of(props).map(|v| v.name()))
        };
    }
    macro_rules! list {
        ($t:ty) => {
            json!(<$t>::of(props).iter().map(|v| v.name()).collect::<Vec<_>>())
        };
    }
    Some(match helper {
        "Bcnshp" => single!(Bcnshp),
        "Boyshp" => single!(Boyshp),
        "Catbrg" => list!(Catbrg),
        "Catcam" => single!(Catcam),
        "Catdam" => single!(Catdam),
        "Catfif" => single!(Catfif),
        "Catgat" => single!(Catgat),
        "Catlam" => single!(Catlam),
        "Catlmk" => list!(Catlmk),
        "Catlnd" => list!(Catlnd),
        "Catmor" => single!(Catmor),
        "Catobs" => single!(Catobs),
        "Catpip" => list!(Catpip),
        "Catpra" => single!(Catpra),
        "Catrea" => list!(Catrea),
        "Catsea" => single!(Catsea),
        "Catsil" => single!(Catsil),
        "Catspm" => list!(Catspm),
        "Cattrk" => single!(Cattrk),
        "Catwrk" => single!(Catwrk),
        "Conrad" => single!(Conrad),
        "Convis" => single!(Convis),
        "Functn" => list!(Functn),
        "Prodct" => list!(Prodct),
        "Quasou" => list!(Quasou),
        "Restrn" => list!(Restrn),
        "Topshp" => single!(Topshp),
        "Trafic" => single!(Trafic),
        "Watlev" => single!(Watlev),
        "Colour" => list!(Colour),
        _ => return None,
    })
}

/// Every attribute helper over 0 … max+1, plus [`sbdare::natsur`].
#[test]
fn attribute_helpers() {
    let mut failures = Failures::default();
    let helpers = cases("symbology/attribute_helpers.json");
    for case in &helpers {
        let input = &case["input"];
        let mut props = serde_json::Map::new();
        props.insert(
            input["attribute"].as_str().unwrap().to_owned(),
            input["value"].clone(),
        );
        let result = decode_helper(input["helper"].as_str().unwrap(), &props)
            .ok_or_else(|| "unknown helper".to_owned())
            .and_then(|actual| diff(port_expected(case), &actual));
        failures.check(input, result);
    }
    let natsur = cases("symbology/natsur.json");
    for case in &natsur {
        let values: Vec<i32> = case["input"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap() as i32)
            .collect();
        failures.check(
            &case["input"],
            diff(port_expected(case), &json!(sbdare::natsur(&values))),
        );
    }
    failures.assert_none(helpers.len() + natsur.len());
}

/// The full style per depth × theme mode × colour library, compared as one document
/// (keys in order, every layer and expression).
///
/// Layer ids are numbered per style generation, from 1 for each layerable, which is what the
/// goldens record, so ids are compared as is (no masking).
#[test]
fn styles() {
    let factory = factory();
    let mut failures = Failures::default();
    let mut checked = 0;
    for path in json_files(&testdata().join("symbology/style")) {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        for case in load(&path)["cases"].as_array().unwrap() {
            checked += 1;
            let input = &case["input"];
            let depth: Depth = input["depth"].as_str().unwrap().parse().unwrap();
            let mode: ThemeMode = input["theme"]
                .as_str()
                .unwrap()
                .to_uppercase()
                .parse()
                .unwrap();
            let theme = match input.get("custom").and_then(Value::as_str) {
                Some(custom) => Theme::Custom(CustomTheme {
                    mode,
                    name: custom.to_owned(),
                }),
                None => Theme::Mode(mode),
            };
            let sprite_name = format!("{}_simplified", mode.path_name());
            let style = style(
                &factory,
                input["baseUrl"].as_str().unwrap(),
                &sprite_name,
                depth,
                &theme,
                None,
            );
            let actual: Value =
                serde_json::from_str(&serde_json::to_string(&style).unwrap()).unwrap();
            failures.check(&name, diff(port_expected(case), &actual));
        }
    }
    assert_eq!(checked, 27, "one style per depth × theme × custom theme");
    failures.assert_none(checked);
}

/// [`build_sector_svg`] over a grid of bearings, colours and radii.
#[test]
fn svg_sector() {
    let mut failures = Failures::default();
    let cases = cases("symbology/svg_sector.json");
    for case in &cases {
        let i = &case["input"];
        let svg = build_sector_svg(
            i["sectr1"].as_f64().unwrap(),
            i["sectr2"].as_f64().unwrap(),
            i["fillColor"].as_str().unwrap(),
            i["lineColor"].as_str().unwrap(),
            i["radius"].as_f64().unwrap(),
        );
        failures.check(i, diff(port_expected(case), &json!(svg)));
    }
    failures.assert_none(cases.len());
}

fn diff(expected: &Value, actual: &Value) -> Result<(), String> {
    match first_difference(expected, actual, "") {
        None => Ok(()),
        Some(d) => Err(d),
    }
}

/// Whether a legacy `["all", …]` filter of comparisons on METERS passes for a point of that depth, which is flagged
/// as giving way to a swept depth or not.
fn passes(filter: &Value, meters: f64, gives_way: bool) -> bool {
    filter.as_array().unwrap()[1..].iter().all(|f| {
        if f[0] == "all" {
            return passes(f, meters, gives_way);
        }
        if f[1] == GIVES_WAY {
            return gives_way == (f[0] == "has");
        }
        if f[1] == "$type" {
            // What the band is drawn on, not a depth.
            return f == &json!(["==", "$type", "Point"])
                || f == &json!(["!=", "$type", "LineString"])
                || f == &json!(["==", "$type", "LineString"]);
        }
        assert_eq!(f[1], "METERS", "{f}");
        let limit = f[2].as_f64().unwrap();
        match f[0].as_str().unwrap() {
            "<" => meters < limit,
            "<=" => meters <= limit,
            ">" => meters > limit,
            ">=" => meters >= limit,
            other => panic!("unexpected operator {other}"),
        }
    })
}

/// Every depth of a sounding or a hazard is drawn by exactly one layer per kind of geometry, a depth at or below the safety
/// depth by the shallow one, in every unit and also when the deep depth is configured below the
/// safety depth.
#[test]
fn each_depth_is_in_one_band() {
    for (safety_depth, deep_depth) in [(6.0, 9.0), (9.0, 6.0), (2.4, 2.4)] {
        let config = SymbologyConfig {
            safety_depth,
            deep_depth,
            ..Default::default()
        };
        let factory = LayerFactory::new(config, colors());
        for depth in [Depth::Meters, Depth::Feet, Depth::Fathoms] {
            let layers = factory.layers(depth, &Theme::Mode(ThemeMode::Day));
            // Obstructions have a second set of layers, for lines, and the soundings that give way to a swept
            // depth, which are never shallow, have layers of their own.
            for (class, per_band, more) in [
                ("SOUNDG", 1, 2),
                ("OBSTRN", 2, 0),
                ("UWTROC", 1, 0),
                ("WRECKS", 1, 0),
            ] {
                let labels: Vec<_> = layers
                    .iter()
                    .filter(|l| l.source_layer.as_deref() == Some(class))
                    .filter(|l| l.layout.as_ref().is_some_and(|l| l.text_field.is_some()))
                    .collect();
                assert_eq!(labels.len(), 3 * per_band + more, "{class}");
                for tenths in -50..1000 {
                    let meters = f64::from(tenths) / 10.0;
                    let ids: Vec<_> = labels
                        .iter()
                        .filter(|l| passes(l.filter.as_ref().unwrap(), meters, false))
                        .map(|l| l.id.as_str())
                        .collect();
                    assert_eq!(ids.len(), per_band, "{class} {meters} m: {ids:?}");
                    let shallow = meters <= f64::from(safety_depth) + 1e-6;
                    let giving_way = labels
                        .iter()
                        .filter(|l| passes(l.filter.as_ref().unwrap(), meters, true));
                    if class == "SOUNDG" && !shallow {
                        assert_eq!(giving_way.count(), 1, "{meters} m");
                    }
                    for id in ids {
                        assert_eq!(id.contains("_shallow"), shallow, "{id} {meters} m");
                    }
                }
            }
        }
    }
}

/// MapLibre places the last layer's labels first: a shallow sounding gives way to clearances alone,
/// and deeper bands to shallower ones. In the deeper bands a wreck's depth wins over a sounding. No
/// depth label may overlap.
#[test]
fn shallow_depths_win_placement() {
    let layers = factory().layers(Depth::Meters, &Theme::Mode(ThemeMode::Day));
    let at = |id: &str| layers.iter().position(|l| l.id == id).expect(id);
    let order = [
        "SOUNDG_meters_deep",
        "SOUNDG_meters_medium",
        "WRECKS_meters_deep",
        "WRECKS_meters_medium",
        "LIGHTS_description",
        "BRIDGE_NAME",
        "OBSTRN_meters_shallow",
        "WRECKS_meters_shallow",
        "SOUNDG_meters_shallow",
        "BRIDGE_CLEARANCE_vertical",
    ];
    assert!(order.is_sorted_by_key(|id| at(id)), "{order:?}");
    for id in order.iter().filter(|id| id.contains("_meters_")) {
        let layout = layers[at(id)].layout.as_ref().unwrap();
        assert_eq!(layout.text_allow_overlap, Some(false), "{id}");
        assert_eq!(
            layout.symbol_sort_key,
            Some(json!(["get", "METERS"])),
            "{id}"
        );
    }
}

/// The font holds the lowered digits the tenths are drawn with; without them 5.4 m reads as 5.
#[test]
fn the_font_has_the_subscript_digits() {
    let path = njord_testdata::repo_root()
        .join("crates/njord-server/resources/www/fonts/Roboto Bold/8192-8447.pbf");
    let font = std::fs::read(path).unwrap();
    for digit in 0..10u8 {
        // Field 1 (the glyph's id) as a varint: U+2080 + digit.
        let id = [0x08, 0x80 | digit, 0x41];
        assert!(font.windows(3).any(|w| w == id), "no U+208{digit}");
    }
}

/// ISODGR01 goes to a hazard no deeper than the safety depth (6 m) that lies in water at least that
/// deep, and to no other. The last column is the symbol each case gets.
#[test]
fn isolated_dangers() {
    let factory = factory();
    let deep: &[f32] = &[10.0];
    let shallow: &[f32] = &[0.0];
    let danger = "ISODGR01";
    let cases: &[(&str, Value, &[f32], &str)] = &[
        // The water decides, for every class.
        ("OBSTRN", json!({"CATOBS": 1, "WATLEV": 3}), deep, danger),
        (
            "OBSTRN",
            json!({"CATOBS": 1, "WATLEV": 3}),
            shallow,
            "OBSTRN01",
        ),
        ("OBSTRN", json!({"CATOBS": 1, "WATLEV": 3}), &[], "OBSTRN01"),
        (
            "OBSTRN",
            json!({"CATOBS": 1, "WATLEV": 4}),
            shallow,
            "OBSTRN03",
        ),
        ("OBSTRN", json!({}), deep, danger),
        ("OBSTRN", json!({}), shallow, "OBSTRN01"),
        ("OBSTRN", json!({"WATLEV": 5}), shallow, "OBSTRN03"),
        ("UWTROC", json!({"WATLEV": 4}), deep, danger),
        ("UWTROC", json!({"WATLEV": 3}), shallow, "UWTROC03"),
        ("UWTROC", json!({"WATLEV": 4}), shallow, "UWTROC04"),
        ("UWTROC", json!({"WATLEV": 5}), shallow, "UWTROC04"),
        ("UWTROC", json!({}), shallow, "UWTROC04"),
        ("WRECKS", json!({"CATWRK": 2, "WATLEV": 3}), deep, danger),
        (
            "WRECKS",
            json!({"CATWRK": 2, "WATLEV": 3}),
            shallow,
            "WRECKS05",
        ),
        ("WRECKS", json!({}), shallow, "WRECKS05"),
        ("WRECKS", json!({"WATLEV": 4}), shallow, "WRECKS01"),
        // The threshold itself is deep enough water, and shallow enough for the hazard.
        (
            "WRECKS",
            json!({"CATWRK": 2, "VALSOU": 6.0}),
            &[6.0],
            danger,
        ),
        (
            "WRECKS",
            json!({"CATWRK": 2, "VALSOU": 6.1}),
            &[6.0],
            "DANGER02",
        ),
        (
            "WRECKS",
            json!({"CATWRK": 2, "VALSOU": 6.0}),
            &[5.9],
            "DANGER01",
        ),
        // On the edge of two depth areas, the deeper one counts.
        ("UWTROC", json!({"WATLEV": 3}), &[0.0, 9.0], danger),
        // Above water it is seen, not hit.
        ("OBSTRN", json!({"WATLEV": 1}), deep, "OBSTRN11"),
        ("OBSTRN", json!({"WATLEV": 2}), deep, "OBSTRN11"),
        (
            "WRECKS",
            json!({"CATWRK": 5, "WATLEV": 2}),
            deep,
            "WRECKS01",
        ),
        // Without a depth, EXPSOU 1 and 3 make a submerged hazard as deep as the water; 2 does not.
        (
            "UWTROC",
            json!({"WATLEV": 3, "EXPSOU": 1}),
            deep,
            "UWTROC03",
        ),
        (
            "UWTROC",
            json!({"WATLEV": 3, "EXPSOU": 3}),
            deep,
            "UWTROC03",
        ),
        ("UWTROC", json!({"WATLEV": 3, "EXPSOU": 2}), deep, danger),
        ("UWTROC", json!({"WATLEV": 4, "EXPSOU": 1}), deep, danger),
        // A non-dangerous wreck of unknown depth is taken to be 20.1 m down.
        (
            "WRECKS",
            json!({"CATWRK": 1, "WATLEV": 3}),
            deep,
            "WRECKS04",
        ),
        ("WRECKS", json!({"CATWRK": 1, "VALSOU": 3.0}), deep, danger),
        // These have a symbol of their own wherever they lie.
        (
            "OBSTRN",
            json!({"CATOBS": 7, "WATLEV": 3}),
            deep,
            "FOULGND1",
        ),
        ("OBSTRN", json!({"CATOBS": 9}), deep, "ACHARE02"),
        ("OBSTRN", json!({"CATOBS": 10}), deep, "FLTHAZ02"),
        ("OBSTRN", json!({"WATLEV": 7}), deep, "FLTHAZ02"),
        ("WRECKS", json!({"CATWRK": 3}), deep, "FOULGND1"),
    ];
    let mut failures = Failures::default();
    for (layer, props, water, expected) in cases {
        let mut f = feature(layer, &json!({"props": props, "geometry_type": "POINT"}));
        f.water_below.shallowest_depths = water.to_vec();
        factory.pre_tile_encode(&mut f);
        let actual = current_symbol(&f.props);
        failures.check(
            format!("{layer} {props} over {water:?}"),
            if actual == *expected {
                Ok(())
            } else {
                Err(format!("{actual}, not {expected}"))
            },
        );
    }
    failures.assert_none(cases.len());

    // Over unsurveyed water nothing vouches for the depth EXPSOU refers to.
    let mut f = feature("UWTROC", &json!({"props": {"WATLEV": 3, "EXPSOU": 1}}));
    f.water_below = WaterBelow {
        shallowest_depths: deep.to_vec(),
        unsurveyed: true,
    };
    factory.pre_tile_encode(&mut f);
    assert_eq!(f.props["SY"], danger);
}

/// The symbol that the current style draws for a wreck, rock or obstruction.
fn current_symbol(props: &JsonObject) -> &str {
    let symbol = props.get(CURRENT_SYMBOL).unwrap_or(&props["SY"]);
    symbol.as_str().unwrap()
}

/// Whether the current style leaves the symbol of an obstruction out when that is an area or a line.
fn is_symbol_hidden(props: &JsonObject) -> bool {
    props.contains_key("EA") || props.contains_key(CURRENT_SYMBOL)
}

/// The released apps read `SY` alone and write no depth into the symbol of a wreck or rock, nor into an area. For
/// a danger that the current style shows by its depth or pattern, `SY` is therefore the symbol of what it is, and
/// `_SY` the current one. The safety depth is 6 m.
#[test]
fn released_apps_keep_their_symbols() {
    let factory = factory();
    let (point, area, line) = ("POINT", "POLYGON", "LINESTRING");
    // Class, props, geometry; SY, _SY and whether an area without a symbol there has EA.
    let cases = [
        (
            "WRECKS",
            json!({"CATWRK": 2, "VALSOU": 3.0}),
            point,
            "WRECKS05",
            Some("DANGER01"),
            true,
        ),
        (
            "WRECKS",
            json!({"CATWRK": 2, "VALSOU": 7.0}),
            point,
            "WRECKS05",
            Some("DANGER02"),
            true,
        ),
        (
            "WRECKS",
            json!({"CATWRK": 5, "VALSOU": 7.0}),
            point,
            "WRECKS01",
            Some("DANGER02"),
            true,
        ),
        (
            "WRECKS",
            json!({"VALSOU": 7.0}),
            point,
            "WRECKS04",
            Some("DANGER02"),
            true,
        ),
        (
            "WRECKS",
            json!({"VALSOU": 3.0}),
            point,
            "DANGER01",
            None,
            true,
        ),
        (
            "WRECKS",
            json!({"CATWRK": 2}),
            point,
            "WRECKS05",
            None,
            true,
        ),
        (
            "UWTROC",
            json!({"WATLEV": 3, "VALSOU": 3.0}),
            point,
            "UWTROC03",
            Some("DANGER01"),
            false,
        ),
        (
            "UWTROC",
            json!({"WATLEV": 4, "VALSOU": 7.0}),
            point,
            "UWTROC04",
            Some("DANGER02"),
            false,
        ),
        (
            "UWTROC",
            json!({"WATLEV": 4, "VALSOU": 0.5}),
            point,
            "UWTROC04",
            None,
            false,
        ),
        (
            "UWTROC",
            json!({"WATLEV": 3}),
            point,
            "UWTROC03",
            None,
            false,
        ),
        (
            "OBSTRN",
            json!({"CATOBS": 5, "VALSOU": 9.1}),
            area,
            "FSHHAV01",
            Some("DANGER02"),
            false,
        ),
        (
            "OBSTRN",
            json!({"CATOBS": 5}),
            area,
            "FSHHAV01",
            None,
            false,
        ),
        (
            "OBSTRN",
            json!({"CATOBS": 6}),
            area,
            "ISODGR01",
            Some("OBSTRN01"),
            false,
        ),
        (
            "OBSTRN",
            json!({"CATOBS": 1, "WATLEV": 4}),
            area,
            "ISODGR01",
            Some("OBSTRN03"),
            false,
        ),
        (
            "OBSTRN",
            json!({"CATOBS": 1, "WATLEV": 3, "VALSOU": 7.0, "QUASOU": ["6"]}),
            area,
            "DANGER02",
            None,
            true,
        ),
        (
            "OBSTRN",
            json!({"WATLEV": 3, "VALSOU": 7.0}),
            area,
            "DANGER02",
            None,
            true,
        ),
        // A point shows its depth in the apps too, and they draw no symbol on a line.
        (
            "OBSTRN",
            json!({"CATOBS": 5, "VALSOU": 9.1}),
            point,
            "DANGER02",
            None,
            true,
        ),
        (
            "OBSTRN",
            json!({"CATOBS": 5, "VALSOU": 9.1}),
            line,
            "DANGER02",
            None,
            true,
        ),
    ];
    let mut failures = Failures::default();
    for (class, props, geometry, released, current, excluded) in &cases {
        let mut f = feature(class, &json!({"props": props, "geometry_type": geometry}));
        factory.pre_tile_encode(&mut f);
        let actual = json!([
            f.props["SY"],
            f.props.get(CURRENT_SYMBOL),
            f.props.contains_key("EA")
        ]);
        let expected = json!([released, current, excluded]);
        failures.check(
            format!("{class} {props} {geometry}"),
            diff(&expected, &actual),
        );
    }
    failures.assert_none(cases.len());
}

/// An isolated danger is drawn as the symbol alone: no depth label beside it, an area's symbol is
/// not suppressed. In other water the area shows its depth, however doubtful, in place of a symbol.
#[test]
fn an_isolated_danger_stands_alone() {
    let props = json!({"VALSOU": 4.2, "QUASOU": ["6", "3"], "WATLEV": 3});
    let encode = |depth: f32| {
        let mut f = feature(
            "OBSTRN",
            &json!({"props": props, "geometry_type": "POLYGON"}),
        );
        f.water_below.shallowest_depths = vec![depth];
        factory().pre_tile_encode(&mut f);
        f.props
    };
    let danger = encode(10.0);
    assert_eq!(danger["SY"], "ISODGR01");
    assert!(!danger.contains_key("METERS") && !danger.contains_key("EA"));
    let shown = encode(0.0);
    assert_eq!(current_symbol(&shown), "DANGER01");
    assert!(shown.contains_key("METERS") && is_symbol_hidden(&shown));
}

/// What an obstruction draws as a line and as an area, over water that makes none of them an isolated
/// danger: its symbol, whether that is for points alone (`EA`), fill, pattern, outline and depth. The safety
/// depth is 6 m.
#[test]
fn obstruction_lines_and_areas() {
    let factory = factory();
    let mut failures = Failures::default();
    let (line, area) = ("LINESTRING", "POLYGON");
    let boom = ("FLTHAZ02", true, None, None, "DASH", "CSTLN", None);
    let foul = Some("FOULAR01P");
    let cases = [
        (
            json!({}),
            line,
            ("OBSTRN01", true, None, None, "DOTT", "CHBLK", None),
        ),
        (
            json!({"VALSOU": 6.0}),
            line,
            ("DANGER01", true, None, None, "DOTT", "CHBLK", Some(6.0)),
        ),
        (
            json!({"VALSOU": 6.1}),
            line,
            ("DANGER02", true, None, None, "DASH", "CHBLK", Some(6.1)),
        ),
        // A line of these has no symbol, an area does.
        (json!({"CATOBS": 10}), line, boom),
        (
            json!({"CATOBS": 10}),
            area,
            (boom.0, false, None, None, boom.4, boom.5, None),
        ),
        (
            json!({"VALSOU": 6.0}),
            area,
            ("DANGER01", true, None, None, "DOTT", "CHBLK", Some(6.0)),
        ),
        (
            json!({"VALSOU": 6.1}),
            area,
            ("DANGER02", true, None, None, "DASH", "CHGRD", Some(6.1)),
        ),
        // Without a depth, how the water covers it.
        (
            json!({"CATOBS": 6}),
            area,
            ("OBSTRN01", true, None, foul, "DOTT", "CHBLK", None),
        ),
        (
            json!({"WATLEV": 2}),
            area,
            ("OBSTRN11", true, Some("CHBRN"), None, "SOLD", "CSTLN", None),
        ),
        (
            json!({"WATLEV": 4}),
            area,
            ("OBSTRN03", true, Some("DEPIT"), None, "DASH", "CSTLN", None),
        ),
        (
            json!({"WATLEV": 3}),
            area,
            ("OBSTRN01", true, Some("DEPVS"), None, "DOTT", "CHBLK", None),
        ),
        (
            json!({}),
            area,
            ("OBSTRN01", true, Some("DEPVS"), None, "DOTT", "CHBLK", None),
        ),
        (
            json!({"CATOBS": 5}),
            area,
            (
                "FSHHAV01",
                false,
                Some("DEPVS"),
                None,
                "DOTT",
                "CHBLK",
                None,
            ),
        ),
    ];
    for (props, geometry, expected) in &cases {
        let mut f = feature(
            "OBSTRN",
            &json!({"props": props, "geometry_type": geometry}),
        );
        factory.pre_tile_encode(&mut f);
        let text = |key: &str| f.props.get(key).and_then(Value::as_str);
        let depth = f.props.get("METERS").and_then(Value::as_f64);
        let actual = (
            current_symbol(&f.props),
            is_symbol_hidden(&f.props),
            text("AC"),
            text("AP"),
            text("LS").unwrap_or_default(),
            text("LC").unwrap_or_default(),
            depth.map(|m| (m * 10.0).round() / 10.0),
        );
        failures.check(
            format!("{props} {geometry}"),
            if actual == *expected {
                Ok(())
            } else {
                Err(format!("{actual:?}, not {expected:?}"))
            },
        );
    }
    failures.assert_none(cases.len());
}

/// A directional light's flare points to where the light is seen, unless it has a sector to say so.
#[test]
fn directional_lights() {
    let encode = |props: Value| {
        let mut f = feature("LIGHTS", &json!({"props": props, "geometry_type": "POINT"}));
        factory().pre_tile_encode(&mut f);
        f.props
    };
    let leading = encode(json!({"CATLIT": ["1"], "ORIENT": 45.5, "COLOUR": ["3"], "VALNMR": 15.0}));
    assert_eq!(leading["FR"], 225.5);
    assert_eq!(leading["_LB"], "046 deg");
    assert!(
        leading["SI"]
            .as_str()
            .unwrap()
            .starts_with("sector_0.0_0.0_")
    );

    let sector = encode(json!({"CATLIT": ["1"], "ORIENT": 45.5, "SECTR1": 40, "SECTR2": 50}));
    assert_eq!(sector["_LB"], "046 deg");
    assert!(sector.contains_key("SI") && !sector.contains_key("FR"));

    // ORIENT means nothing on a light that is not directional.
    let other = encode(json!({"CATLIT": ["4"], "ORIENT": 45.5}));
    assert!(!other.contains_key("FR") && !other.contains_key("_LB"));

    // The arc of an obscured sector has the color of its legs, which tells the client to dash it.
    let obscured = encode(json!({"SECTR1": 40, "SECTR2": 50, "LITVIS": ["7"], "COLOUR": ["3"]}));
    let icon: Vec<&str> = obscured["SI"].as_str().unwrap().split('_').collect();
    assert_eq!(icon.len(), 10, "released apps parse exactly these fields");
    assert_eq!(icon[3..6], icon[6..9]);
}

/// Whether a filter is in MapLibre's old syntax throughout. MapLibre takes a filter with an expression in it
/// for an expression as a whole, and then rejects the old operators beside it.
fn is_old_syntax(filter: &Value) -> bool {
    let f = filter.as_array().unwrap();
    match f[0].as_str().unwrap() {
        "all" | "any" | "none" => f[1..].iter().all(is_old_syntax),
        "has" | "!has" => f.len() == 2 && f[1].is_string(),
        _ => f[1..].iter().all(|v| !v.is_array() && !v.is_object()) && f[1].is_string(),
    }
}

/// A style of a day differs from the plain one in nothing but the filter for the dates, on every layer that
/// draws the chart, and stays in one filter syntax.
#[test]
fn a_day_filters_every_layer_of_the_chart() {
    let factory = factory();
    let make = |day| {
        style(
            &factory,
            "http://x",
            "day_simplified",
            Depth::Meters,
            &Theme::Mode(ThemeMode::Day),
            day,
        )
    };
    let day = Day::parse("20260704").unwrap();
    let (plain, dated) = (make(None), make(Some(day)));
    let dates = validity::filter(day);
    assert_eq!(plain.layers.len(), dated.layers.len());
    for (a, b) in plain.layers.iter().zip(dated.layers) {
        let expected = match (&a.source_layer, &a.filter) {
            (None, filter) => filter.clone(),
            (Some(_), None) => Some(dates.clone()),
            (Some(_), Some(filter)) => Some(json!(["all", filter, dates])),
        };
        assert_eq!(b.filter, expected, "{}", a.id);
        assert!(
            b.filter.as_ref().is_none_or(is_old_syntax),
            "{}: {:?}",
            b.id,
            b.filter
        );
    }
}

/// A symbol turned to a bearing of the chart is aligned to the map. Aligned to the screen, as MapLibre has it
/// for points unless told otherwise, it would point the wrong way as soon as the chart is not north up.
#[test]
fn bearings_are_turned_with_the_map() {
    let layers = factory().layers(Depth::Meters, &Theme::Mode(ThemeMode::Day));
    let mut turned = 0;
    for layer in &layers {
        let Some(layout) = &layer.layout else {
            continue;
        };
        let rotate = layout.icon_rotate.as_ref().map(Value::to_string);
        if rotate.is_some_and(|r| r.contains("\"ORIENT\"") || r.contains("\"FR\"")) {
            turned += 1;
            assert_eq!(
                serde_json::to_value(layout.icon_rotation_alignment).unwrap(),
                "map",
                "{}",
                layer.id
            );
        }
    }
    assert!(turned > 3, "{turned}");
}

/// What a wreck draws as a point (its symbol), and as an area (fill and outline), over water that makes
/// none of them an isolated danger. The safety depth is 6 m.
#[test]
fn wrecks_by_depth_then_category() {
    let factory = factory();
    let mut failures = Failures::default();
    // Props, SY, AC, LS and LC, and the depth shown.
    type Case = (
        Value,
        &'static str,
        Option<&'static str>,
        &'static str,
        &'static str,
        Option<f64>,
    );
    let cases: &[Case] = &[
        // A known depth is shown, whatever the category says.
        (
            json!({"VALSOU": 7.0}),
            "DANGER02",
            None,
            "DASH",
            "CHBLK",
            Some(7.0),
        ),
        (
            json!({"VALSOU": 6.0, "CATWRK": 1, "WATLEV": 3}),
            "DANGER01",
            None,
            "DOTT",
            "CHBLK",
            Some(6.0),
        ),
        (
            json!({"VALSOU": 12.5, "CATWRK": 5}),
            "DANGER02",
            None,
            "DASH",
            "CHBLK",
            Some(12.5),
        ),
        // Without one, only a wreck known not to be dangerous looks that way.
        (
            json!({"WATLEV": 3}),
            "WRECKS05",
            Some("DEPVS"),
            "DOTT",
            "CSTLN",
            None,
        ),
        (
            json!({"CATWRK": 1, "WATLEV": 3}),
            "WRECKS04",
            Some("DEPVS"),
            "DOTT",
            "CSTLN",
            None,
        ),
        (
            json!({"CATWRK": 1}),
            "WRECKS05",
            Some("DEPVS"),
            "DOTT",
            "CSTLN",
            None,
        ),
        (
            json!({"CATWRK": 2, "WATLEV": 4}),
            "WRECKS01",
            Some("DEPIT"),
            "DASH",
            "CSTLN",
            None,
        ),
        (
            json!({"CATWRK": 5, "WATLEV": 1}),
            "WRECKS01",
            Some("CHBRN"),
            "SOLD",
            "CSTLN",
            None,
        ),
        (
            json!({"WATLEV": 5}),
            "WRECKS01",
            Some("DEPVS"),
            "DOTT",
            "CSTLN",
            None,
        ),
        // Distributed remains are foul ground, with or without a depth.
        (
            json!({"CATWRK": 3, "VALSOU": 4.0}),
            "FOULGND1",
            None,
            "DASH",
            "CHBLK",
            None,
        ),
    ];
    for (props, symbol, fill, outline, color, meters) in cases {
        let mut f = feature("WRECKS", &json!({"props": props}));
        factory.pre_tile_encode(&mut f);
        let actual = json!([
            current_symbol(&f.props),
            f.props.get("AC"),
            f.props["LS"],
            f.props["LC"],
            f.props.get("METERS"),
            f.props.get("EA")
        ]);
        let expected = json!([symbol, fill, outline, color, meters, true]);
        failures.check(props, diff(&expected, &actual));
    }
    failures.assert_none(cases.len());

    // An isolated danger's symbol is drawn on an area too, over the fill of a wreck without a depth.
    let mut f = feature("WRECKS", &json!({"props": {"WATLEV": 3}}));
    f.water_below.shallowest_depths = vec![10.0];
    factory.pre_tile_encode(&mut f);
    assert_eq!(
        json!([f.props["SY"], f.props["AC"], f.props["LS"], f.props["LC"]]),
        json!(["ISODGR01", "DEPVS", "DOTT", "CHBLK"])
    );
    assert!(!f.props.contains_key("EA"));
}

/// Only a lateral mark takes a lateral symbol: the class picks the symbol family, and a red or green
/// mark of another class keeps its own.
#[test]
fn only_lateral_marks_look_lateral() {
    let factory = factory();
    for (class, shapes) in [
        ("BOYSAW", 0..=9),
        ("BOYSPP", 0..=9),
        ("BCNSAW", 0..=8),
        ("BCNSPP", 0..=8),
    ] {
        let shape_attribute = format!("{}SHP", &class[..3]);
        for shape in shapes {
            let symbol = |colour: &str| {
                let props = json!({shape_attribute.as_str(): shape, "COLOUR": [colour]});
                let mut f = feature(class, &json!({"props": props}));
                factory.pre_tile_encode(&mut f);
                f.props["SY"].as_str().unwrap().to_owned()
            };
            let red = symbol("3");
            assert!(!red.contains("LAT"), "{class} shape {shape}: {red}");
            for colour in ["1", "4", "6"] {
                assert_eq!(symbol(colour), red, "{class} shape {shape} color {colour}");
            }
        }
    }
}

/// Outside the charts no water, and nothing that floats on it, takes a color that a depth area can
/// have, in any theme. White is one of them: the day palette draws deep water in it.
#[test]
fn water_without_a_chart_never_looks_surveyed() {
    use njord_model::Color;
    let factory = factory();
    for mode in [ThemeMode::Day, ThemeMode::Dusk, ThemeMode::Night] {
        let theme = Theme::Mode(mode);
        let color = |c: Color| json!(factory.cx.colors.color_from(c, &theme));
        let depths = [
            Color::DEPIT,
            Color::DEPVS,
            Color::DEPMS,
            Color::DEPMD,
            Color::DEPDW,
        ]
        .map(color);
        let layers = factory.layers(Depth::Meters, &theme);
        for source in ["ocean", "lakes", "antarctic_ice_shelves_polys"] {
            let fills: Vec<_> = layers
                .iter()
                .filter(|l| l.source_layer.as_deref() == Some(source))
                .filter_map(|l| l.paint.as_ref()?.fill_color.clone())
                .collect();
            assert_eq!(fills, [color(Color::NODTA)], "{source}");
            assert!(!depths.contains(&fills[0]), "{source}");
        }
        assert!(
            layers
                .iter()
                .all(|l| l.source_layer.as_deref() != Some("bathymetry"))
        );
    }
}

/// The safety contour lies over every contour and water area and under the hazards, and no zoom hides
/// it.
#[test]
fn the_safety_contour_stands_out() {
    let layers = factory().layers(Depth::Meters, &Theme::Mode(ThemeMode::Day));
    let at = |id: &str| layers.iter().position(|l| l.id == id).expect(id);
    let order = [
        "DEPARE_fill_1",
        "DRGARE_fill_1",
        "DEPCNT_line_1",
        "SAFCON_line_1",
        "OBSTRN_point_1",
    ];
    assert!(order.is_sorted_by_key(|id| at(id)), "{order:?}");
    let contour = &layers[at("SAFCON_line_1")];
    assert_eq!((contour.min_zoom, contour.max_zoom_exclusive), (None, None));
    let width = |id: &str| layers[at(id)].paint.as_ref().unwrap().line_width;
    assert!(width("SAFCON_line_1") > width("DEPCNT_line_1"));
}
