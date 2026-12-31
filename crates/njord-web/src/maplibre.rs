//! The MapLibre GL calls the UI makes.
//!
//! MapLibre is an ES module vendored under `vendor/`; a module script in `index.html` imports it
//! and publishes it as the global `maplibregl` these bindings use. Option objects and GeoJSON are
//! passed as JSON built with serde.

use serde::Serialize;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = maplibregl)]
    #[derive(Clone)]
    pub type Map;

    #[wasm_bindgen(constructor, js_namespace = maplibregl)]
    pub fn new(options: &JsValue) -> Map;

    #[wasm_bindgen(method)]
    pub fn on(this: &Map, kind: &str, listener: &js_sys::Function);

    #[wasm_bindgen(method, js_name = on)]
    pub fn on_layer(this: &Map, kind: &str, layer_id: &str, listener: &js_sys::Function);

    #[wasm_bindgen(method, js_name = queryRenderedFeatures)]
    pub fn query_rendered_features(this: &Map, geometry: &JsValue) -> JsValue;

    #[wasm_bindgen(method, js_name = setStyle)]
    pub fn set_style(this: &Map, style: &str, options: &JsValue);

    /// The style being shown, `undefined` until the first one has loaded.
    #[wasm_bindgen(method, js_name = getStyle)]
    pub fn get_style(this: &Map) -> JsValue;

    #[wasm_bindgen(method)]
    pub fn remove(this: &Map);

    #[wasm_bindgen(method, js_name = jumpTo)]
    pub fn jump_to(this: &Map, options: &JsValue);

    #[wasm_bindgen(method, js_name = fitBounds)]
    pub fn fit_bounds(this: &Map, bounds: &JsValue);

    #[wasm_bindgen(method, js_name = addLayer)]
    pub fn add_layer(this: &Map, layer: &JsValue);

    #[wasm_bindgen(method, js_name = removeLayer)]
    pub fn remove_layer(this: &Map, id: &str);

    #[wasm_bindgen(method, js_name = setPaintProperty)]
    pub fn set_paint_property(this: &Map, layer_id: &str, name: &str, value: &JsValue);

    #[wasm_bindgen(method, js_name = addSource)]
    pub fn add_source(this: &Map, id: &str, source: &JsValue);

    #[wasm_bindgen(method, js_name = removeSource)]
    pub fn remove_source(this: &Map, id: &str);

    #[wasm_bindgen(method, js_name = getSource)]
    pub fn get_source(this: &Map, id: &str) -> Option<GeoJsonSource>;

    #[wasm_bindgen(method, js_name = addImage)]
    pub fn add_image(this: &Map, id: &str, image: &JsValue);

    /// Installs the function MapLibre calls with the id of an image the style names and does
    /// not have. The function registers the image with [`Map::add_image`]; MapLibre waits for
    /// the promise it returns, if any, and treats the image as missing if it is still absent.
    #[wasm_bindgen(method, js_name = setMissingStyleImageResolver)]
    pub fn set_missing_style_image_resolver(this: &Map, resolver: &js_sys::Function);

    #[wasm_bindgen(method, js_name = hasImage)]
    pub fn has_image(this: &Map, id: &str) -> bool;

    #[wasm_bindgen(method, js_name = removeImage)]
    pub fn remove_image(this: &Map, id: &str);

    #[wasm_bindgen(method, js_name = listImages)]
    pub fn list_images(this: &Map) -> js_sys::Array;

    #[wasm_bindgen(method)]
    pub fn project(this: &Map, lng_lat: &JsValue) -> JsValue;

    #[wasm_bindgen(method, js_name = addControl)]
    pub fn add_control(this: &Map, control: &JsValue, position: &str);

    #[wasm_bindgen(method, js_name = removeControl)]
    pub fn remove_control(this: &Map, control: &JsValue);

    #[wasm_bindgen(method, js_name = getCenter)]
    pub fn get_center(this: &Map) -> JsValue;

    #[wasm_bindgen(method, js_name = getZoom)]
    pub fn get_zoom(this: &Map) -> f64;

    #[wasm_bindgen(method, getter = dragPan)]
    pub fn drag_pan(this: &Map) -> Handler;

    #[derive(Clone)]
    pub type Handler;

    #[wasm_bindgen(method)]
    pub fn enable(this: &Handler);

    #[wasm_bindgen(method)]
    pub fn disable(this: &Handler);

    #[derive(Clone)]
    pub type GeoJsonSource;

    #[wasm_bindgen(method, js_name = setData)]
    pub fn set_data(this: &GeoJsonSource, data: &JsValue);

    #[wasm_bindgen(js_namespace = maplibregl, js_name = NavigationControl)]
    #[derive(Clone)]
    pub type NavigationControl;

    #[wasm_bindgen(constructor, js_namespace = maplibregl, js_class = "NavigationControl")]
    pub fn new() -> NavigationControl;

    #[wasm_bindgen(js_namespace = maplibregl, js_name = ScaleControl)]
    #[derive(Clone)]
    pub type ScaleControl;

    #[wasm_bindgen(constructor, js_namespace = maplibregl, js_class = "ScaleControl")]
    pub fn new(options: &JsValue) -> ScaleControl;
}

/// A serde value as a plain JS object (`JSON.parse` of its JSON).
pub fn to_js<T: Serialize + ?Sized>(value: &T) -> JsValue {
    let text = serde_json::to_string(value).expect("serialisable");
    js_sys::JSON::parse(&text).expect("valid JSON")
}

/// A member of a JS object, `undefined` when absent.
pub fn get(target: &JsValue, key: &str) -> JsValue {
    js_sys::Reflect::get(target, &JsValue::from_str(key)).unwrap_or(JsValue::UNDEFINED)
}

pub fn get_f64(target: &JsValue, key: &str) -> Option<f64> {
    get(target, key).as_f64()
}
