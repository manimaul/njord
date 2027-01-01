//! Chart access control at the HTTP routes and in the region export
//! (`docs/CHART_ACCESS_CONTROL.md`, all three stages): online, a restricted chart's features
//! reach the admin, and the holder of a region token in the tiles its regions lie in; they leave
//! the server in a region archive only when the region is a licensed one, whose tiles are
//! sealed.
//!
//! A chart is restricted unless its producer (`DSID_AGEN`) is in `unRestrictedProducers`, which
//! the shipped configuration and these tests set to NOAA's 550. The fixture cells are NOAA's, so
//! the restricted chart here is synthetic: written through `Db` with a producer no configuration
//! lists, over one z14 tile inside the fixture cell `US5WA22M.000` and at a larger scale, so in
//! that tile it is drawn over the fixture cell and claims its area.
//!
//! The suite owns its databases (`njord_rust_server_test_access*`): a restricted chart in the
//! shared seeded database would change the tiles, catalogs and counts the other suites pin.

mod common;

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use axum::response::Response;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use njord_db::Db;
use njord_model::{AdminSignature, ChartInsert, IndexMap, JsonObject};
use njord_server::regions::export::{ExportResult, export_next, export_region};
use njord_server::regions::seal::{ArchiveKey, SealError, is_sealed};
use njord_server::{AppState, ChartsConfig, router};
use njord_testdata::testdata;
use rusqlite::Connection;
use serde_json::{Value, json};
use tokio::sync::OnceCell;
use tower::ServiceExt;

/// The public fixture cell, producer 550.
const PUBLIC: &str = "US5WA22M.000";
/// The synthetic restricted chart.
const RESTRICTED: &str = "ZZ5RESTR.000";
/// A producer no configuration lists.
const LICENSED_PRODUCER: i32 = 9999;
/// The z14 tile the restricted chart covers, inside the fixture cell.
const TILE: (u32, i64, i64) = (14, 2619, 5744);
/// [`TILE`]'s envelope.
const TILE_RING: [[f64; 2]; 5] = [
    [-122.453_613_281_25, 47.264_320_080_254_79],
    [-122.453_613_281_25, 47.279_229_002_570_82],
    [-122.431_640_625, 47.279_229_002_570_82],
    [-122.431_640_625, 47.264_320_080_254_79],
    [-122.453_613_281_25, 47.264_320_080_254_79],
];
/// A point inside [`TILE`].
const INSIDE: [f64; 2] = [-122.4426, 47.2718];
/// The `LNAM` of the restricted chart's only BOYLAT.
const RESTRICTED_LNAM: &str = "ZZRESTRICTED0001";
/// The names of the restricted chart's water area and bridge, which the server places in the layer `LABEL`.
const RESTRICTED_WATER: &str = "Licensed Strait";
const RESTRICTED_BRIDGE: &str = "Licensed Bridge";
/// The `LNAM` of a LIGHTS feature of the fixture cell, which the restricted chart also carries.
const SHARED_LNAM: &str = "022600019FEA0001";

static ACCESS_DB: OnceCell<()> = OnceCell::const_new();
const DATABASE: &str = "njord_rust_server_test_access";

fn wkb(geometry: Value) -> Vec<u8> {
    let geometry: geojson::Geometry = serde_json::from_value(geometry).unwrap();
    njord_db::geometry::to_wkb(&geo_types::Geometry::<f64>::try_from(geometry).unwrap()).unwrap()
}

fn polygon(ring: &[[f64; 2]]) -> Value {
    json!({ "type": "Polygon", "coordinates": [ring] })
}

fn point(at: [f64; 2]) -> Value {
    json!({ "type": "Point", "coordinates": at })
}

/// A chart insert covering `ring` at scale 1:10000 (larger than the fixture cell's 1:15000),
/// with `producer` as its `DSID_AGEN` when given.
fn chart(name: &str, ring: &[[f64; 2]], producer: Option<i32>) -> ChartInsert {
    let mut dsid_props = JsonObject::new();
    dsid_props.insert("DSID_DSNM".into(), json!(name));
    if let Some(producer) = producer {
        dsid_props.insert("DSID_AGEN".into(), json!(producer));
    }
    ChartInsert {
        name: name.into(),
        scale: 10000,
        file_name: name.into(),
        updated: "20260101".into(),
        issued: "20260101".into(),
        zoom: 14,
        covr: geojson::Feature {
            geometry: Some(serde_json::from_value(polygon(ring)).unwrap()),
            properties: Some(JsonObject::new()),
            ..Default::default()
        },
        dsid_props,
        chart_txt: IndexMap::new(),
    }
}

/// Installs the restricted chart: a depth area and a named water area over its whole coverage, a bridge with a
/// clearance, a buoy and a light that shares its `LNAM` with one of the fixture cell's.
async fn install_restricted(db: &Db) {
    let props = |v: Value| v.as_object().unwrap().clone();
    let features = [
        (
            "DEPARE",
            props(json!({ "LNAM": "ZZRESTRICTED0000", "DRVAL1": 5.0, "DRVAL2": 10.0 })),
            wkb(polygon(&TILE_RING)),
        ),
        (
            "SEAARE",
            props(json!({ "LNAM": "ZZRESTRICTED0002", "OBJNAM": RESTRICTED_WATER })),
            wkb(polygon(&TILE_RING)),
        ),
        (
            "BRIDGE",
            props(json!({
                "LNAM": "ZZRESTRICTED0003", "OBJNAM": RESTRICTED_BRIDGE, "VERCLR": 5.2,
            })),
            wkb(json!({
                "type": "LineString",
                "coordinates": [[-122.446, 47.275], [-122.439, 47.275]],
            })),
        ),
        (
            "BOYLAT",
            props(json!({ "LNAM": RESTRICTED_LNAM })),
            wkb(point(INSIDE)),
        ),
        (
            "LIGHTS",
            props(json!({ "LNAM": SHARED_LNAM })),
            wkb(point(INSIDE)),
        ),
    ];
    db.install_chart(
        &chart(RESTRICTED, &TILE_RING, Some(LICENSED_PRODUCER)),
        features.iter().map(|(l, p, w)| (*l, p, w.as_slice())),
    )
    .await
    .unwrap();
}

/// The suite's database: the fixture cell, then the restricted chart. Seeded once.
async fn access_db() -> Db {
    ACCESS_DB
        .get_or_init(|| async {
            let db = common::fresh_database(DATABASE).await;
            common::ingest_cell(&db, &testdata().join("fixtures/US5WA22M/US5WA22M.000")).await;
            install_restricted(&db).await;
            db.pool().close().await;
        })
        .await;
    common::connect(DATABASE, 8)
}

async fn state(name: &str, overrides: Value) -> Arc<AppState> {
    common::state_with(name, access_db().await, &overrides.to_string())
}

async fn get(state: &Arc<AppState>, path: &str) -> Response {
    send(state, "GET", path).await
}

async fn send(state: &Arc<AppState>, method: &str, path: &str) -> Response {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, "localhost:9000")
        .body(Body::empty())
        .unwrap();
    router(state.clone()).oneshot(request).await.unwrap()
}

async fn bytes(response: Response) -> Vec<u8> {
    axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec()
}

async fn body_json(response: Response) -> Value {
    serde_json::from_slice(&bytes(response).await).unwrap()
}

fn cache_control(response: &Response) -> Option<&str> {
    response
        .headers()
        .get(header::CACHE_CONTROL)
        .map(|v| v.to_str().unwrap())
}

/// An admin signature for `http://localhost:9000`, issued `age_seconds` ago, as the `signature`
/// query parameter value.
fn signature(state: &AppState, age_seconds: i64) -> String {
    let date = jiff::Timestamp::now() - jiff::SignedDuration::from_secs(age_seconds);
    let uuid = "00000000-0000-4000-8000-000000000000".to_owned();
    let mac = njord_server::signature::hmac(
        &state.config.admin_key,
        &[
            "http://localhost:9000",
            &njord_model::instant::format(date),
            &uuid,
        ],
    );
    let sig = AdminSignature {
        date,
        signature: STANDARD.encode(mac),
        uuid,
        expiration_date: date,
    };
    let encoded = STANDARD.encode(serde_json::to_vec(&sig).unwrap());
    percent_encoding::utf8_percent_encode(&encoded, percent_encoding::NON_ALPHANUMERIC).to_string()
}

fn valid(state: &AppState) -> String {
    signature(state, 0)
}

/// A correctly signed signature older than `adminExpirationSeconds`.
fn expired(state: &AppState) -> String {
    signature(state, state.config.admin_expiration_seconds + 3600)
}

fn tile_path() -> String {
    format!("/v1/tile/{}/{}/{}", TILE.0, TILE.1, TILE.2)
}

/// The names of the charts (`NAME` prop) that have a feature in a decoded tile, and the
/// `restricted` prop of each `PLY` outline.
fn drawn(tile: &[u8]) -> (Vec<String>, Vec<bool>) {
    let view = njord_geo::mvt::view::decode_to_json(tile).unwrap();
    let mut charts = Vec::new();
    let mut outlines = Vec::new();
    for layer in view["layers"].as_array().unwrap() {
        for feature in layer["features"].as_array().unwrap() {
            if layer["name"] == "PLY" {
                outlines.push(feature["props"]["restricted"].as_bool().unwrap());
            } else if let Some(name) = feature["props"]["NAME"].as_str() {
                charts.push(name.to_owned());
            }
        }
    }
    charts.sort();
    charts.dedup();
    outlines.sort();
    (charts, outlines)
}

fn chart_names(info: &Value) -> Vec<String> {
    let mut names: Vec<String> = info
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["props"]["NAME"].as_str().map(str::to_owned))
        .collect();
    names.sort();
    names.dedup();
    names
}

#[tokio::test]
async fn an_anonymous_tile_holds_a_restricted_charts_outline_and_none_of_its_features() {
    let state = state("access_tile_anonymous", json!({})).await;
    let response = get(&state, &tile_path()).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        cache_control(&response),
        None,
        "the public tile is cacheable"
    );
    let (charts, outlines) = drawn(&bytes(response).await);
    assert_eq!(
        charts,
        [PUBLIC],
        "the public chart is drawn where the restricted one would have been"
    );
    assert_eq!(
        outlines,
        [true],
        "the restricted chart is still outlined, and the outline says it is restricted (the \
         fixture cell's own boundary lies outside this tile)"
    );

    let info = get(&state, &format!("{}?info=true", tile_path())).await;
    assert_eq!(cache_control(&info), None);
    assert_eq!(chart_names(&body_json(info).await), [PUBLIC]);
}

#[tokio::test]
async fn the_admins_tile_holds_the_restricted_chart_and_is_private() {
    let state = state("access_tile_admin", json!({})).await;
    let sig = valid(&state);
    let response = get(&state, &format!("{}?signature={sig}", tile_path())).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(cache_control(&response), Some("private"));
    let (charts, outlines) = drawn(&bytes(response).await);
    assert_eq!(
        charts,
        [PUBLIC, RESTRICTED],
        "the restricted chart is drawn, with the public chart around it in the tile's margin"
    );
    assert_eq!(
        outlines,
        [true],
        "the flag is the chart's, not the viewer's"
    );

    let info = get(
        &state,
        &format!("{}?info=true&signature={sig}", tile_path()),
    )
    .await;
    assert_eq!(cache_control(&info), Some("private"));
    assert!(chart_names(&body_json(info).await).contains(&RESTRICTED.to_owned()));
}

/// The server reads the clearances and names of whole objects and of those around a tile by itself, so the
/// restricted chart must be kept out of that too: of its own tile, those beside it and the ones above.
#[tokio::test]
async fn a_restricted_charts_names_and_clearances_are_for_the_admin_alone() {
    let state = state("access_tile_labels", json!({})).await;
    let sig = valid(&state);
    let holds = |tile: &[u8], text: &str| tile.windows(text.len()).any(|w| w == text.as_bytes());
    let label_props = |tile: &[u8]| -> Vec<Value> {
        let view = njord_geo::mvt::view::decode_to_json(tile).unwrap();
        let layers = view["layers"].as_array().unwrap().clone();
        let labels = layers.into_iter().filter(|l| l["name"] == "LABEL");
        labels
            .flat_map(|l| l["features"].as_array().unwrap().clone())
            .map(|f| f["props"].clone())
            .filter(|p| p["NAME"] == RESTRICTED)
            .collect()
    };

    let admin = bytes(get(&state, &format!("{}?signature={sig}", tile_path())).await).await;
    let labels = label_props(&admin);
    assert!(
        labels.iter().any(|p| p["OBJNAM"] == RESTRICTED_WATER),
        "{labels:?}"
    );
    assert!(
        labels.iter().any(|p| p["_CL"] == "BRIDGE"),
        "the clearance: {labels:?}"
    );

    let (z, x, y) = TILE;
    let beside = (-1..=1).flat_map(|i| (-1..=1).map(move |j| (z, x + i, y + j)));
    let above = (1..=4).map(|up| (z - up, x >> up, y >> up));
    for (z, x, y) in beside.chain(above) {
        let tile = bytes(get(&state, &format!("/v1/tile/{z}/{x}/{y}")).await).await;
        assert_eq!(label_props(&tile), [] as [Value; 0], "{z}/{x}/{y}");
        for text in [RESTRICTED_WATER, RESTRICTED_BRIDGE, RESTRICTED] {
            assert!(!holds(&tile, text), "{text} in {z}/{x}/{y}");
        }
    }
}

#[tokio::test]
async fn a_signature_that_does_not_verify_gets_the_public_tile_not_a_401() {
    let state = state("access_tile_bad_signature", json!({})).await;
    for sig in [expired(&state), "bogus".to_owned(), String::new()] {
        let response = get(&state, &format!("{}?signature={sig}", tile_path())).await;
        assert_eq!(response.status(), StatusCode::OK, "{sig}");
        assert_eq!(cache_control(&response), None, "{sig}");
        assert_eq!(drawn(&bytes(response).await).0, [PUBLIC], "{sig}");
    }
}

#[tokio::test]
async fn the_tile_cache_keeps_the_admins_tile_from_everyone_else() {
    let state = state("access_tile_cache", json!({ "useTileCache": true })).await;
    let tiles = state.config.chart_temp_data.join("tiles");
    let (z, x, y) = TILE;
    let public_file = tiles.join(format!("{z}/{x}/{y}.mvt"));
    let restricted_file = tiles.join(format!("restricted/{z}/{x}/{y}.mvt"));
    let sig = valid(&state);

    // The admin first, so a cache keyed by coordinate alone would now serve this to anyone.
    let admin = bytes(get(&state, &format!("{}?signature={sig}", tile_path())).await).await;
    assert!(restricted_file.is_file() && !public_file.exists());
    let anonymous = bytes(get(&state, &tile_path()).await).await;
    assert!(public_file.is_file());
    assert_eq!(drawn(&admin).0, [PUBLIC, RESTRICTED]);
    assert_eq!(drawn(&anonymous).0, [PUBLIC]);

    // Served from the cache, each request still gets its own variant, and the admin's is private.
    let again = get(&state, &format!("{}?signature={sig}", tile_path())).await;
    assert_eq!(cache_control(&again), Some("private"));
    assert_eq!(bytes(again).await, admin);
    assert_eq!(bytes(get(&state, &tile_path()).await).await, anonymous);
    assert_eq!(std::fs::read(&restricted_file).unwrap(), admin);
    assert_eq!(std::fs::read(&public_file).unwrap(), anonymous);

    assert_eq!(
        body_json(get(&state, "/v1/cache").await).await,
        json!({ "14": 1 }),
        "the count is of the public tiles"
    );
    let cleared = send(&state, "DELETE", &format!("/v1/cache?signature={sig}")).await;
    assert!(cleared.status().is_success(), "{}", cleared.status());
    assert!(!public_file.exists() && !restricted_file.exists());
}

#[tokio::test]
async fn geojson_is_the_admins_for_every_chart() {
    let state = state("access_geojson", json!({})).await;
    let sig = valid(&state);
    for chart in [PUBLIC, RESTRICTED] {
        let path = format!("/v1/geojson?chart_name={chart}&layer_name=BOYLAT");
        for unsigned in [
            path.clone(),
            format!("{path}&signature={}", expired(&state)),
        ] {
            let response = get(&state, &unsigned).await;
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{unsigned}");
            assert!(bytes(response).await.is_empty());
        }
        let signed = get(&state, &format!("{path}&signature={sig}")).await;
        assert_eq!(signed.status(), StatusCode::OK, "{chart}");
        assert!(
            !body_json(signed).await["features"]
                .as_array()
                .unwrap()
                .is_empty(),
            "{chart}: the admin gets the layer, restricted or not"
        );
    }
    assert_eq!(
        get(&state, "/v1/geojson").await.status(),
        StatusCode::UNAUTHORIZED,
        "the signature is checked before the parameters"
    );
}

/// Every page of BOYLAT for requests made with `query` appended: the chart of each feature, and
/// the totals and `Cache-Control` every page carried.
async fn boylat_pages(
    state: &Arc<AppState>,
    query: &str,
) -> (Vec<String>, (i64, i64), Option<String>) {
    let mut charts = Vec::new();
    let mut start = 0;
    loop {
        let response = get(
            state,
            &format!("/v1/feature/layer/BOYLAT?start_id={start}{query}"),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let cache = cache_control(&response).map(str::to_owned);
        let page = body_json(response).await;
        let totals = (
            page["totalUnrestricted"].as_i64().unwrap(),
            page["totalRestricted"].as_i64().unwrap(),
        );
        assert_eq!(
            totals,
            (3, 1),
            "the same totals on every page, whoever asks"
        );
        let items = page["items"].as_array().unwrap();
        if items.is_empty() {
            return (charts, totals, cache);
        }
        charts.extend(
            items
                .iter()
                .map(|i| i["chartName"].as_str().unwrap().to_owned()),
        );
        start = page["lastId"].as_i64().unwrap();
    }
}

#[tokio::test]
async fn the_layer_page_leaves_restricted_charts_out_and_counts_them() {
    let state = state("access_feature_layer", json!({})).await;

    let (charts, _, cache) = boylat_pages(&state, "").await;
    assert_eq!(charts, [PUBLIC, PUBLIC, PUBLIC]);
    assert_eq!(cache, None);

    let (charts, _, cache) = boylat_pages(&state, &format!("&signature={}", valid(&state))).await;
    assert_eq!(charts.len(), 4);
    assert_eq!(charts.iter().filter(|c| *c == RESTRICTED).count(), 1);
    assert_eq!(cache.as_deref(), Some("private"));

    let (charts, _, cache) = boylat_pages(&state, &format!("&signature={}", expired(&state))).await;
    assert_eq!(
        charts,
        [PUBLIC, PUBLIC, PUBLIC],
        "an expired signature is answered as none, not with a 401"
    );
    assert_eq!(cache, None);

    let unknown = body_json(get(&state, "/v1/feature/layer/NOPE?start_id=0").await).await;
    assert_eq!(
        unknown,
        json!({ "lastId": 0, "items": [], "totalUnrestricted": 0, "totalRestricted": 0 })
    );
}

#[tokio::test]
async fn a_restricted_charts_feature_is_found_by_the_admin_alone() {
    let state = state("access_feature_lnam", json!({})).await;
    let sig = valid(&state);
    let path = format!("/v1/feature/lnam/{RESTRICTED_LNAM}");

    let unsigned = get(&state, &path).await;
    assert_eq!(unsigned.status(), StatusCode::NOT_FOUND);
    assert!(bytes(unsigned).await.is_empty(), "as an unknown LNAM");
    assert_eq!(
        get(&state, &format!("{path}?signature={}", expired(&state)))
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    let signed = get(&state, &format!("{path}?signature={sig}")).await;
    assert_eq!(signed.status(), StatusCode::OK);
    assert_eq!(cache_control(&signed), Some("private"));
    assert_eq!(body_json(signed).await["chart_name"], RESTRICTED);

    let shared = get(&state, &format!("/v1/feature/lnam/{SHARED_LNAM}")).await;
    assert_eq!(cache_control(&shared), None);
    assert_eq!(
        body_json(shared).await["chart_name"],
        PUBLIC,
        "an LNAM both charts carry is the public chart's to an unsigned request"
    );
}

#[tokio::test]
async fn the_chart_route_says_which_charts_are_restricted() {
    let state = state("access_chart", json!({})).await;
    for (chart, restricted) in [(PUBLIC, false), (RESTRICTED, true)] {
        let body = body_json(get(&state, &format!("/v1/chart?name={chart}")).await).await;
        assert_eq!(body["restricted"], restricted, "{chart}");
    }
}

fn archive_of(state: &AppState, region: &str) -> std::path::PathBuf {
    std::fs::read_dir(&state.regions.dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            name.starts_with(&format!("{region}_")) && name.ends_with(".mbtiles")
        })
        .expect("an archive of the region")
}

fn texts(conn: &Connection, sql: &str) -> Vec<String> {
    let mut stmt = conn.prepare(sql).unwrap();
    stmt.query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// A region archive is a public one: the restricted chart is in none of its tiles, catalog rows
/// or tile edges, and writing or deleting a restricted chart leaves the region as it was.
#[tokio::test]
async fn a_region_archive_holds_no_restricted_chart() {
    const REGION: &str = "ACCESS";
    // A second database: this test writes and deletes charts.
    let db = common::fresh_database("njord_rust_server_test_access_export").await;
    common::ingest_cell(&db, &testdata().join("fixtures/US5WA22M/US5WA22M.000")).await;
    install_restricted(&db).await;
    let coverage =
        "POLYGON((-122.46 47.26, -122.46 47.285, -122.425 47.285, -122.425 47.26, -122.46 47.26))";
    let overrides = json!({
        "regionExports": [{ "name": REGION, "description": "access", "coverage": coverage }],
    });
    let state = common::state_with("access_export", db.clone(), &overrides.to_string());

    assert_eq!(export_next(&state).await, ExportResult::Rendered);
    let conn = Connection::open(archive_of(&state, REGION)).unwrap();
    assert_eq!(
        texts(&conn, "SELECT name FROM charts ORDER BY name"),
        [PUBLIC]
    );
    assert_eq!(
        texts(&conn, "SELECT DISTINCT chart_name FROM chart_tiles"),
        [PUBLIC]
    );
    let mut stmt = conn
        .prepare("SELECT zoom_level, tile_column, tile_row, tile_data FROM tiles")
        .unwrap();
    let stored: Vec<(u32, i64, i64, Vec<u8>)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(!stored.is_empty());
    let mut covered_tile = None;
    for (z, x, tms_row, gz) in stored {
        let y = ((1i64 << z) - 1) - tms_row;
        let mut tile = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(&gz[..]), &mut tile).unwrap();
        let (charts, _) = drawn(&tile);
        assert!(
            !charts.iter().any(|c| c == RESTRICTED),
            "archive tile {z}/{x}/{y} draws the restricted chart"
        );
        if (z, x, y) == TILE {
            covered_tile = Some(charts);
        }
    }
    assert_eq!(
        covered_tile.as_deref(),
        Some(&[PUBLIC.to_owned()][..]),
        "the tile the restricted chart covers holds the public chart beneath it"
    );

    assert_eq!(
        export_next(&state).await,
        ExportResult::NothingToDo,
        "the region is up to date"
    );
    let second = [
        [-122.40, 47.30],
        [-122.40, 47.31],
        [-122.39, 47.31],
        [-122.39, 47.30],
        [-122.40, 47.30],
    ];
    db.install_chart(
        &chart("ZZ5OTHER.000", &second, None),
        std::iter::empty::<(&str, &JsonObject, &[u8])>(),
    )
    .await
    .unwrap();
    install_restricted(&db).await;
    assert_eq!(
        export_next(&state).await,
        ExportResult::NothingToDo,
        "writing a restricted chart, with or without a producer, makes no region stale"
    );
    let deleted = send(
        &state,
        "DELETE",
        &format!("/v1/chart?name={RESTRICTED}&signature={}", valid(&state)),
    )
    .await;
    assert_eq!(deleted.status(), StatusCode::ACCEPTED);
    assert_eq!(
        export_next(&state).await,
        ExportResult::NothingToDo,
        "nor does deleting one"
    );
}

/// The master secret of the licensed-region tests: base64 of the bytes 0 to 31.
const MASTER_BASE64: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn master() -> [u8; 32] {
    std::array::from_fn(|i| i as u8)
}

/// A licensed region can be exported only with a usable master, and the check that says so
/// names the region. A configuration that exports no licensed region needs no master.
#[tokio::test]
async fn a_licensed_region_needs_a_32_byte_master() {
    let square = "POLYGON((0 0, 0 1, 1 1, 1 0, 0 0))";
    let config = |regions: Value, master: Option<&str>| {
        let mut overrides = json!({ "regionExports": regions });
        if let Some(master) = master {
            overrides["regionKeyMaster"] = json!(master);
        }
        ChartsConfig::load(&common::resources(), Some(&overrides.to_string())).unwrap()
    };
    let regions = json!([
        { "name": "OPEN", "description": "", "coverage": square },
        { "name": "LICENSED", "description": "", "coverage": square, "restricted": true },
    ]);

    let without = config(regions.clone(), None);
    assert_eq!(
        without
            .licensed_region_without_key()
            .map(|r| r.name.as_str()),
        Some("LICENSED")
    );
    let state = AppState::new(without, &common::resources(), common::connect(DATABASE, 1))
        .expect("a process that exports no region starts without a master");
    let error = state.check_region_keys().unwrap_err().to_string();
    assert!(
        error.contains("LICENSED") && !error.contains("OPEN"),
        "{error}"
    );

    for unusable in [
        "",
        "not base64",
        "AAECAwQFBgcICQoLDA0ODw==",
        "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8gIQ==",
    ] {
        let config = config(regions.clone(), Some(unusable));
        assert!(config.region_key_master().is_none(), "{unusable:?}");
        assert!(
            config.licensed_region_without_key().is_some(),
            "{unusable:?}"
        );
    }

    let with = config(regions.clone(), Some(MASTER_BASE64));
    assert_eq!(with.region_key_master(), Some(master()));
    assert!(with.licensed_region_without_key().is_none());
    assert!(
        !format!("{with:?}").contains(MASTER_BASE64),
        "the configuration's Debug never prints the master"
    );

    let open_only = config(
        json!([{ "name": "OPEN", "description": "", "coverage": square }]),
        None,
    );
    assert!(open_only.licensed_region_without_key().is_none());
    let world = config(
        json!([{ "name": "WORLD", "description": "", "coverage": square, "restricted": true }]),
        None,
    );
    assert!(
        world.licensed_region_without_key().is_none(),
        "WORLD is the base map alone and always public"
    );
}

/// Changing `unRestrictedProducers` reclassifies the charts at startup and discards what was
/// derived from the old list. With no list at all, every chart is restricted.
#[tokio::test]
async fn startup_reconciles_the_charts_with_the_configured_list() {
    const REGION: &str = "RECONCILE";
    let database = "njord_rust_server_test_access_reconcile";
    common::fresh_database(database).await;
    let coverage =
        "POLYGON((-122.46 47.26, -122.46 47.285, -122.425 47.285, -122.425 47.26, -122.46 47.26))";
    let regions = json!([{ "name": REGION, "description": "", "coverage": coverage }]);
    let state_under = async |name: &str, producers: Value| {
        let overrides = json!({
            "regionExports": regions,
            "useTileCache": true,
            "unRestrictedProducers": producers,
        });
        let config =
            ChartsConfig::load(&common::resources(), Some(&overrides.to_string())).unwrap();
        let db = njord_db::Db::connect_lazy(&common::url(database), 4)
            .unwrap()
            .with_unrestricted_producers(&config.unrestricted_producers);
        let mut config = config;
        config.chart_temp_data = common::temp_dir(name);
        AppState::new(config, &common::resources(), db).unwrap()
    };

    // Written under the shipped list: the NOAA chart is public, the other restricted.
    let shipped = state_under("access_reconcile_shipped", json!([550])).await;
    let noaa = chart("ZZ5NOAA.000", &TILE_RING, Some(550));
    let props = json!({ "LNAM": "ZZNOAA0000000001" })
        .as_object()
        .unwrap()
        .clone();
    let buoy = wkb(point(INSIDE));
    shipped
        .db
        .install_chart(&noaa, [("BOYLAT", &props, buoy.as_slice())])
        .await
        .unwrap();
    install_restricted(&shipped.db).await;
    shipped.db.mark_region_exported(REGION).await.unwrap();
    shipped.tile_cache.put(1, 0, 0, false, b"stale").await;
    njord_server::reconcile_restricted(&shipped).await.unwrap();
    assert!(
        shipped.tile_cache.get(1, 0, 0, false).await.is_some(),
        "nothing changed, so nothing derived is discarded"
    );
    assert_eq!(
        drawn(&bytes(get(&shipped, &tile_path()).await).await).0,
        ["ZZ5NOAA.000"]
    );

    // An empty list, which is also what a configuration without the key has, restricts every
    // chart.
    let closed = state_under("access_reconcile_closed", json!([])).await;
    closed.tile_cache.put(1, 0, 0, false, b"stale").await;
    njord_server::reconcile_restricted(&closed).await.unwrap();
    assert!(
        closed.tile_cache.get(1, 0, 0, false).await.is_none(),
        "the tile cache made under the old list is cleared"
    );
    assert!(
        closed
            .db
            .region_needs_rebuild(coverage, REGION, true)
            .await
            .unwrap(),
        "and the region is stale again"
    );
    let (charts, outlines) = drawn(&bytes(get(&closed, &tile_path()).await).await);
    assert!(
        charts.is_empty(),
        "no chart is drawn for an anonymous request: {charts:?}"
    );
    assert_eq!(outlines, [true, true]);

    // Listing the other producer publishes its charts.
    let open = state_under("access_reconcile_open", json!([550, LICENSED_PRODUCER])).await;
    njord_server::reconcile_restricted(&open).await.unwrap();
    let (charts, outlines) = drawn(&bytes(get(&open, &tile_path()).await).await);
    assert_eq!(outlines, [false, false]);
    assert!(charts.contains(&RESTRICTED.to_owned()), "{charts:?}");

    // A chart whose producer is not an integer stops the reconcile, and so the server.
    sqlx_exec(
        &open.db,
        r#"UPDATE charts SET dsid_props = '{"DSID_AGEN":"NOAA"}' WHERE name = 'ZZ5NOAA.000';"#,
    )
    .await;
    assert!(njord_server::reconcile_restricted(&open).await.is_err());
}

/// The shipped configuration lists NOAA, and a configuration written before the key existed
/// still loads, with no unrestricted producer at all.
#[test]
fn a_configuration_without_the_list_loads_with_every_chart_restricted() {
    let shipped = ChartsConfig::load(&common::resources(), None).unwrap();
    assert_eq!(shipped.unrestricted_producers, [550]);
    let mut json = serde_json::to_value(&shipped).unwrap();
    assert!(
        json.as_object_mut()
            .unwrap()
            .remove("unRestrictedProducers")
            .is_some()
    );
    let older: ChartsConfig = serde_json::from_value(json).unwrap();
    assert!(older.unrestricted_producers.is_empty());
}

/// Runs one of the two binaries with `overrides` as `CHART_SERVER_OPTS` and returns whether it
/// exited with success and what it logged. A process still running after a minute is killed and
/// fails the test: it started serving, or working, when it should have refused to.
fn run_binary(binary: &str, overrides: &Value) -> (bool, String) {
    let mut child = std::process::Command::new(binary)
        .arg(common::resources())
        .env("CHART_SERVER_OPTS", overrides.to_string())
        .env("NO_COLOR", "1")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let started = std::time::Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            let output = child.wait_with_output().unwrap();
            let log = String::from_utf8_lossy(&output.stdout).into_owned()
                + &String::from_utf8_lossy(&output.stderr);
            return (status.success(), log);
        }
        if started.elapsed() > std::time::Duration::from_secs(60) {
            let _ = child.kill();
            panic!("{binary} was still running after a minute");
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// Both binaries stop before they serve a request or start a worker when the charts cannot be
/// classified, and when they would export a region flagged `restricted` without a master. A
/// server that exports no region starts in that state.
#[tokio::test]
async fn both_binaries_refuse_to_start_on_what_they_cannot_serve_safely() {
    let database = "njord_rust_server_test_access_startup";
    let db = common::fresh_database(database).await;
    db.insert_chart(&chart("ZZ5NOAA.000", &TILE_RING, Some(550)), false)
        .await
        .unwrap();
    // A port nothing listens on: a server that got as far as binding it would keep running.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let options = |regions: Value| {
        json!({
            "pgConnectionInfo": common::url(database),
            "host": "127.0.0.1",
            "port": port,
            "chartTempData": common::temp_dir("access_startup"),
            "regionExports": regions,
        })
    };
    let binaries = [
        env!("CARGO_BIN_EXE_njord-server"),
        env!("CARGO_BIN_EXE_njord-ingest"),
    ];

    let flagged = options(json!([{
        "name": "LICENSED",
        "description": "",
        "coverage": "POLYGON((0 0, 0 1, 1 1, 1 0, 0 0))",
        "restricted": true,
    }]));
    for binary in binaries {
        let (success, log) = tokio::task::spawn_blocking({
            let flagged = flagged.clone();
            move || run_binary(binary, &flagged)
        })
        .await
        .unwrap();
        assert!(
            !success,
            "{binary} started the export worker for a licensed region with no master"
        );
        assert!(log.contains("LICENSED"), "{binary}: {log}");
        assert!(!log.contains("listening on"), "{binary}: {log}");
    }
    // The same configuration on a server that runs no worker: it needs no master, and serves.
    let mut serving_only = flagged.clone();
    serving_only["enableIngestion"] = json!(false);
    let listening = tokio::task::spawn_blocking(move || {
        let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_njord-server"))
            .arg(common::resources())
            .env("CHART_SERVER_OPTS", serving_only.to_string())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let started = std::time::Instant::now();
        let listening = loop {
            if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
                break true;
            }
            if child.try_wait().unwrap().is_some()
                || started.elapsed() > std::time::Duration::from_secs(60)
            {
                break false;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        };
        let _ = child.kill();
        let _ = child.wait();
        listening
    })
    .await
    .unwrap();
    assert!(
        listening,
        "a server with enableIngestion off starts with a licensed region and no master"
    );

    sqlx_exec(
        &db,
        r#"UPDATE charts SET dsid_props = '{"DSID_AGEN":"NOAA"}' WHERE name = 'ZZ5NOAA.000';"#,
    )
    .await;
    for binary in binaries {
        let unclassifiable = options(json!([]));
        let (success, log) =
            tokio::task::spawn_blocking(move || run_binary(binary, &unclassifiable))
                .await
                .unwrap();
        assert!(
            !success,
            "{binary} started with a chart it cannot classify: {log}"
        );
        assert!(!log.contains("listening on"), "{binary}: {log}");
    }
    db.pool().close().await;
}

fn gunzip(gz: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(gz), &mut bytes).unwrap();
    bytes
}

/// Every tile of an archive: `(z, x, y, blob)` in XYZ.
fn tile_blobs(conn: &Connection) -> Vec<(u32, i64, i64, Vec<u8>)> {
    let mut stmt = conn
        .prepare("SELECT zoom_level, tile_column, tile_row, tile_data FROM tiles")
        .unwrap();
    stmt.query_map([], |r| {
        let (z, x, tms_row): (u32, i64, i64) = (r.get(0)?, r.get(1)?, r.get(2)?);
        Ok((z, x, ((1i64 << z) - 1) - tms_row, r.get(3)?))
    })
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

fn metadata(conn: &Connection, name: &str) -> Option<String> {
    texts(
        conn,
        &format!("SELECT value FROM metadata WHERE name = '{name}'"),
    )
    .pop()
}

/// The files of a region directory, sorted.
fn region_files(state: &AppState) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(&state.regions.dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// A box inside [`TILE`]: `west` and `east` as fractions of the tile's width.
fn box_in_tile(west: f64, east: f64) -> Vec<[f64; 2]> {
    let (w, e) = (TILE_RING[0][0], TILE_RING[2][0]);
    let (s, n) = (TILE_RING[0][1] + 0.003, TILE_RING[1][1] - 0.003);
    let (w, e) = (w + (e - w) * west, w + (e - w) * east);
    vec![[w, s], [w, n], [e, n], [e, s], [w, s]]
}

fn wkt(ring: &[[f64; 2]]) -> String {
    let points: Vec<String> = ring.iter().map(|p| format!("{} {}", p[0], p[1])).collect();
    format!("POLYGON(({}))", points.join(", "))
}

/// A licensed region's archive holds the restricted charts and has every tile sealed under the
/// key of its own file name; a public region's over the same waters is plain and holds none.
#[tokio::test]
async fn a_licensed_region_archive_is_sealed_and_a_public_one_is_plain() {
    const OPEN: &str = "ACCESS_OPEN";
    const LICENSED: &str = "ACCESS_LICENSED";
    /// A restricted chart of another producer, inside [`TILE`] and outside both regions.
    const OUTSIDE: &str = "ZZ5OUTSD.000";
    const OUTSIDE_PRODUCER: i32 = 8888;

    let db = common::fresh_database("njord_rust_server_test_access_licensed").await;
    common::ingest_cell(&db, &testdata().join("fixtures/US5WA22M/US5WA22M.000")).await;
    install_restricted(&db).await;
    let outside_ring = box_in_tile(0.75, 0.95);
    let buoy_at = [(outside_ring[0][0] + outside_ring[2][0]) / 2.0, INSIDE[1]];
    let props = json!({ "LNAM": "ZZOUTSIDE0000001" })
        .as_object()
        .unwrap()
        .clone();
    let buoy = wkb(point(buoy_at));
    let mut outside = chart(OUTSIDE, &outside_ring, Some(OUTSIDE_PRODUCER));
    outside.scale = 5000;
    db.install_chart(&outside, [("BOYLAT", &props, buoy.as_slice())])
        .await
        .unwrap();

    // Both regions cover the west of the tile, which the outside chart does not reach.
    let coverage = wkt(&box_in_tile(0.1, 0.4));
    let overrides = json!({
        "regionExports": [
            { "name": OPEN, "description": "public", "coverage": coverage },
            { "name": LICENSED, "description": "licensed", "coverage": coverage, "restricted": true },
        ],
        "regionKeyMaster": MASTER_BASE64,
        "useTileCache": true,
    });
    let state = common::state_with("access_licensed", db.clone(), &overrides.to_string());
    state.check_region_keys().unwrap();
    let manifest = |name: &str| {
        let entries = state.regions.manifest(&state.config.region_exports);
        entries.into_iter().find(|e| e.name == name).unwrap()
    };
    assert_eq!(
        (manifest(OPEN).restricted, manifest(LICENSED).restricted),
        (false, true),
        "the manifest says which region is licensed before either is exported"
    );
    assert_eq!(manifest(LICENSED).producer_codes, None);

    assert_eq!(export_next(&state).await, ExportResult::Rendered);
    assert_eq!(export_next(&state).await, ExportResult::Rendered);
    assert_eq!(export_next(&state).await, ExportResult::NothingToDo);

    // ---- the public region: today's layout, and nothing restricted
    let open = Connection::open(archive_of(&state, OPEN)).unwrap();
    assert_eq!(
        texts(&open, "SELECT name FROM charts ORDER BY name"),
        [PUBLIC]
    );
    assert_eq!(
        metadata(&open, "njord:schema_version").as_deref(),
        Some("1")
    );
    assert_eq!(metadata(&open, "njord:encryption"), None);
    assert_eq!(metadata(&open, "njord:key_id"), None);
    let open_tiles = tile_blobs(&open);
    assert!(!open_tiles.is_empty());
    for (z, x, y, blob) in &open_tiles {
        assert!(blob.starts_with(&[0x1f, 0x8b]), "{z}/{x}/{y} is gzip");
        let (charts, _) = drawn(&gunzip(blob));
        assert_eq!(charts, [PUBLIC], "{z}/{x}/{y}");
    }
    assert_eq!(
        manifest(OPEN).producer_codes,
        Some(vec![550]),
        "a public archive draws no restricted producer, in or beyond its region"
    );

    // ---- the licensed region: the restricted charts, sealed
    let archive = archive_of(&state, LICENSED);
    let archive_name = archive.file_name().unwrap().to_string_lossy().into_owned();
    let key = ArchiveKey::derive(&master(), &archive_name);
    let licensed = Connection::open(&archive).unwrap();
    assert_eq!(
        texts(&licensed, "SELECT name FROM charts ORDER BY name"),
        [PUBLIC, RESTRICTED],
        "the catalog holds the charts of the region, restricted ones too, and not the chart \
         beyond it"
    );
    assert_eq!(
        texts(
            &licensed,
            "SELECT DISTINCT chart_name FROM chart_tiles ORDER BY 1"
        ),
        [PUBLIC, RESTRICTED]
    );
    assert_eq!(
        metadata(&licensed, "njord:schema_version").as_deref(),
        Some("2")
    );
    assert_eq!(
        metadata(&licensed, "njord:encryption").as_deref(),
        Some("MXT1")
    );
    assert_eq!(metadata(&licensed, "njord:key_id"), Some(key.id_hex()));
    let other_archive =
        ArchiveKey::derive(&master(), "ACCESS_LICENSED_2020-01-01T00-00-00.mbtiles");
    let other_master = ArchiveKey::derive(&[9u8; 32], &archive_name);
    let sealed_tiles = tile_blobs(&licensed);
    assert!(!sealed_tiles.is_empty());
    let mut covered = None;
    for (z, x, y, blob) in &sealed_tiles {
        assert!(is_sealed(blob), "{z}/{x}/{y} is an MXT1 blob");
        assert_eq!(
            other_archive.open(blob),
            Err(SealError::WrongKey),
            "{z}/{x}/{y}"
        );
        assert_eq!(
            other_master.open(blob),
            Err(SealError::Cipher),
            "{z}/{x}/{y}"
        );
        let tile = gunzip(&key.open(blob).unwrap());
        let t = njord_server::tile_encoder::TileXyz {
            z: *z,
            x: *x,
            y: *y,
        };
        let live = njord_server::tile_encoder::tile(&db, state.symbology.clone(), t, false, true)
            .await
            .unwrap();
        assert_eq!(
            tile, live,
            "{z}/{x}/{y} is the tile served to a request that may see it"
        );
        if (*z, *x, *y) == TILE {
            covered = Some(drawn(&tile).0);
        }
    }
    assert_eq!(
        covered,
        Some(vec![
            PUBLIC.to_owned(),
            OUTSIDE.to_owned(),
            RESTRICTED.to_owned()
        ]),
        "a tile draws every chart in its bounds, the one beyond the region too"
    );
    assert_eq!(
        manifest(LICENSED).producer_codes,
        Some(vec![550, OUTSIDE_PRODUCER, LICENSED_PRODUCER]),
        "so the manifest reports that chart's producer, which the catalog does not show"
    );

    // ---- around the archives
    let files = region_files(&state);
    assert!(!files.iter().any(|f| f.ends_with(".tmp")), "{files:?}");
    assert_eq!(
        files.iter().filter(|f| f.ends_with(".producers")).count(),
        2
    );
    assert!(
        state.tile_cache.counts().is_empty()
            && !state
                .config
                .chart_temp_data
                .join("tiles/restricted")
                .exists(),
        "the export neither reads nor writes the tile cache"
    );

    // ---- a restricted chart makes the licensed region stale, and only that one
    install_restricted(&db).await;
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    assert_eq!(export_next(&state).await, ExportResult::Rendered);
    assert_eq!(export_next(&state).await, ExportResult::NothingToDo);
    let files = region_files(&state);
    let count = |region: &str| {
        files
            .iter()
            .filter(|f| f.starts_with(&format!("{region}_")) && f.ends_with(".mbtiles"))
            .count()
    };
    assert_eq!((count(OPEN), count(LICENSED)), (1, 2), "{files:?}");

    // ---- every export has its own key
    let newest = archive_of_newest(&state, LICENSED);
    let newest_name = newest.file_name().unwrap().to_string_lossy().into_owned();
    assert_ne!(newest_name, archive_name);
    let new_key = ArchiveKey::derive(&master(), &newest_name);
    assert_ne!(new_key.id_hex(), key.id_hex());
    let reexported = Connection::open(&newest).unwrap();
    assert_eq!(
        metadata(&reexported, "njord:key_id"),
        Some(new_key.id_hex())
    );
    for (_, _, _, blob) in tile_blobs(&reexported) {
        assert!(new_key.open(&blob).is_ok());
        assert_eq!(key.open(&blob), Err(SealError::WrongKey));
    }

    // ---- pruning takes the producers sidecar with the archive
    for _ in 0..2 {
        db.clear_region_export_state(LICENSED).await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
        assert_eq!(export_next(&state).await, ExportResult::Rendered);
    }
    let files = region_files(&state);
    assert!(
        !files.contains(&archive_name),
        "the oldest archive is pruned"
    );
    assert!(
        !files.contains(&format!("{archive_name}.producers")),
        "{files:?}"
    );
    assert!(
        !files.contains(&format!("{archive_name}.sha256")),
        "{files:?}"
    );
    assert_eq!(
        files
            .iter()
            .filter(|f| f.starts_with(LICENSED) && f.ends_with(".producers"))
            .count(),
        2
    );
}

fn archive_of_newest(state: &AppState, region: &str) -> std::path::PathBuf {
    state
        .regions
        .archives_for_region(region)
        .into_iter()
        .next()
        .expect("an archive of the region")
}

/// A licensed region is never exported with plain tiles, and a failed export leaves nothing
/// behind: no archive, no temporary file and no producers sidecar.
#[tokio::test]
async fn a_failed_export_of_a_licensed_region_leaves_nothing() {
    const REGION: &str = "ACCESS_UNKEYED";
    let db = common::fresh_database("njord_rust_server_test_access_unkeyed").await;
    install_restricted(&db).await;
    let region = json!({
        "name": REGION, "description": "", "coverage": wkt(&box_in_tile(0.1, 0.4)), "restricted": true,
    });

    // No master, and a master of the wrong size: refused before anything is written.
    for master in [None, Some("AAECAwQFBgcICQoLDA0ODw==")] {
        let mut overrides = json!({ "regionExports": [region.clone()] });
        if let Some(master) = master {
            overrides["regionKeyMaster"] = json!(master);
        }
        let state = common::state_with("access_unkeyed", db.clone(), &overrides.to_string());
        let error = export_region(&state, &state.config.region_exports[0])
            .await
            .expect_err("a licensed region is not exported without a usable master")
            .to_string();
        assert!(error.contains(REGION), "{error}");
        assert!(
            region_files(&state).is_empty(),
            "{:?}",
            region_files(&state)
        );
    }

    // A failure after the tiles were written: the archive's final name is taken by a directory,
    // so the rename fails. The sidecar written just before it is removed with the temporary file.
    let overrides = json!({ "regionExports": [region], "regionKeyMaster": MASTER_BASE64 });
    let state = common::state_with("access_unkeyed_rename", db.clone(), &overrides.to_string());
    std::fs::create_dir_all(&state.regions.dir).unwrap();
    let now = jiff::Zoned::now().with_time_zone(state.regions.zone.clone());
    for seconds in 0..30 {
        let stamp = (&now + jiff::SignedDuration::from_secs(seconds))
            .strftime("%Y-%m-%dT%H-%M-%S")
            .to_string();
        std::fs::create_dir(state.regions.dir.join(format!("{REGION}_{stamp}.mbtiles"))).unwrap();
    }
    assert!(
        export_region(&state, &state.config.region_exports[0])
            .await
            .is_err()
    );
    let left = region_files(&state);
    assert!(
        !left
            .iter()
            .any(|f| f.ends_with(".tmp") || f.ends_with(".producers")),
        "{left:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// Region tokens
// ---------------------------------------------------------------------------------------------

/// The secret the token tests' issuer signs with.
const TOKEN_SECRET: &str = "a secret shared with the key issuer";
/// Two licensed regions, each the envelope of one z16 tile at opposite corners of [`TILE`], and
/// a public region over the second one's coverage.
const TOKEN_A: &str = "TOKEN_A";
const TOKEN_B: &str = "TOKEN_B";
const TOKEN_OPEN: &str = "TOKEN_OPEN";
/// The z16 tile region A covers exactly, the north-west corner of [`TILE`].
const A_TILE: (u32, i64, i64) = (16, 10476, 22976);
/// Its eastern neighbor, which shares only an edge with region A.
const A_EDGE_TILE: (u32, i64, i64) = (16, 10477, 22976);
/// A tile of [`TILE`] that touches neither region.
const NEITHER_TILE: (u32, i64, i64) = (16, 10478, 22977);
/// The z16 tile region B covers exactly, the south-east corner of [`TILE`].
const B_TILE: (u32, i64, i64) = (16, 10479, 22979);
/// The z10 tile that holds [`TILE`], and so intersects both regions.
const WIDE_TILE: (u32, i64, i64) = (10, 163, 359);
/// A restricted chart drawn from zoom 9, inside [`WIDE_TILE`] and far outside both regions.
const FAR: &str = "ZZ3FAR.000";

static TOKEN_DB: OnceCell<()> = OnceCell::const_new();
const TOKEN_DATABASE: &str = "njord_rust_server_test_access_tokens";

fn envelope_wkt(tile: (u32, i64, i64)) -> String {
    let polygon = njord_geo::TILE_SYSTEM.create_tile_clip_polygon(tile.1, tile.2, tile.0, 0);
    let ring: Vec<[f64; 2]> = polygon.exterior().coords().map(|c| [c.x, c.y]).collect();
    wkt(&ring)
}

/// The token suite's database: the fixture cell, the restricted chart over [`TILE`] and the
/// far restricted chart. Seeded once.
async fn token_db() -> Db {
    TOKEN_DB
        .get_or_init(|| async {
            let db = common::fresh_database(TOKEN_DATABASE).await;
            common::ingest_cell(&db, &testdata().join("fixtures/US5WA22M/US5WA22M.000")).await;
            install_restricted(&db).await;
            let ring = [
                [-122.68, 47.10],
                [-122.68, 47.12],
                [-122.66, 47.12],
                [-122.66, 47.10],
                [-122.68, 47.10],
            ];
            let mut far = chart(FAR, &ring, Some(LICENSED_PRODUCER));
            far.zoom = 9;
            let props = json!({ "LNAM": "ZZFAR00000000001" })
                .as_object()
                .unwrap()
                .clone();
            let land = wkb(polygon(&ring));
            db.install_chart(&far, [("LNDARE", &props, land.as_slice())])
                .await
                .unwrap();
            db.pool().close().await;
        })
        .await;
    common::connect(TOKEN_DATABASE, 8)
}

/// Server state on the token database with the three token regions and `extra` merged over
/// the token configuration.
async fn token_state(name: &str, extra: Value) -> Arc<AppState> {
    let mut overrides = json!({
        "regionExports": [
            { "name": TOKEN_A, "description": "", "coverage": envelope_wkt(A_TILE), "restricted": true },
            { "name": TOKEN_B, "description": "", "coverage": envelope_wkt(B_TILE), "restricted": true },
            { "name": TOKEN_OPEN, "description": "", "coverage": envelope_wkt(B_TILE) },
        ],
        "regionKeyMaster": MASTER_BASE64,
        "chartAccessJwtSecrets": [TOKEN_SECRET],
    });
    for (key, value) in extra.as_object().unwrap() {
        overrides[key] = value.clone();
    }
    common::state_with(name, token_db().await, &overrides.to_string())
}

fn token(regions: &[(&str, i64)]) -> String {
    common::region_token(TOKEN_SECRET, "https://accounts.example.com", regions)
}

async fn get_with(state: &Arc<AppState>, path: &str, headers: &[(&str, &str)]) -> Response {
    let mut request = Request::builder()
        .method("GET")
        .uri(path)
        .header(header::HOST, "localhost:9000");
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    router(state.clone())
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

async fn get_as(state: &Arc<AppState>, path: &str, token: &str) -> Response {
    get_with(
        state,
        path,
        &[("authorization", &format!("Bearer {token}"))],
    )
    .await
}

fn path_of(tile: (u32, i64, i64)) -> String {
    format!("/v1/tile/{}/{}/{}", tile.0, tile.1, tile.2)
}

/// The charts drawn in `tile` for a request carrying `token`.
async fn charts_as(state: &Arc<AppState>, tile: (u32, i64, i64), token: &str) -> Vec<String> {
    let response = get_as(state, &path_of(tile), token).await;
    assert_eq!(response.status(), StatusCode::OK);
    drawn(&bytes(response).await).0
}

fn vary(response: &Response) -> Option<&str> {
    response
        .headers()
        .get(header::VARY)
        .map(|v| v.to_str().unwrap())
}

/// Online, a region is a place: its token opens the restricted charts in the tiles its coverage
/// intersects, a shared boundary included, and in no other tile.
#[tokio::test]
async fn a_region_token_opens_the_tiles_its_region_lies_in() {
    let state = token_state("access_token_tiles", json!({})).await;
    let a = token(&[(TOKEN_A, 3600)]);
    let with_restricted = [PUBLIC.to_owned(), RESTRICTED.to_owned()];

    assert_eq!(charts_as(&state, A_TILE, &a).await, with_restricted);
    assert_eq!(
        charts_as(&state, A_EDGE_TILE, &a).await,
        with_restricted,
        "a tile that shares only its boundary with the region counts as in it"
    );
    for outside in [NEITHER_TILE, B_TILE] {
        let anonymous = bytes(get(&state, &path_of(outside)).await).await;
        assert_eq!(drawn(&anonymous).0, [PUBLIC]);
        assert_eq!(
            bytes(get_as(&state, &path_of(outside), &a).await).await,
            anonymous,
            "outside its region a token holder gets the public tile, byte for byte"
        );
    }
    assert_eq!(
        drawn(&bytes(get(&state, &path_of(A_TILE)).await).await).0,
        [PUBLIC]
    );

    // `info=true` lists the features of exactly the charts the tile draws for the same request.
    for (tile, expected) in [
        (A_TILE, &with_restricted[..]),
        (B_TILE, &with_restricted[..1]),
    ] {
        let info = get_as(&state, &format!("{}?info=true", path_of(tile)), &a).await;
        assert_eq!(chart_names(&body_json(info).await), expected);
    }
}

/// Each region of a token expires on its own, and an entry that grants nothing (unknown, not
/// licensed, expired) is dropped without spoiling the rest.
#[tokio::test]
async fn each_token_entry_stands_on_its_own() {
    let state = token_state("access_token_entries", json!({})).await;
    let restricted = RESTRICTED.to_owned();

    let b_lapsed = token(&[(TOKEN_A, 3600), (TOKEN_B, -60)]);
    assert!(
        charts_as(&state, A_TILE, &b_lapsed)
            .await
            .contains(&restricted)
    );
    assert_eq!(
        charts_as(&state, B_TILE, &b_lapsed).await,
        [PUBLIC],
        "the region whose entry has expired is public again, the other is not"
    );
    let both = token(&[(TOKEN_A, 3600), (TOKEN_B, 3600)]);
    assert!(charts_as(&state, B_TILE, &both).await.contains(&restricted));

    let mixed = token(&[
        ("NOPE", 3600),
        (TOKEN_OPEN, 3600),
        (TOKEN_B, -60),
        (TOKEN_A, 3600),
    ]);
    assert!(
        charts_as(&state, A_TILE, &mixed)
            .await
            .contains(&restricted),
        "the entries that grant nothing do not spoil the one that does"
    );
    assert_eq!(
        charts_as(&state, B_TILE, &mixed).await,
        [PUBLIC],
        "a public region's name opens nothing, though it covers the tile"
    );
    for nothing in [
        token(&[("NOPE", 3600)]),
        token(&[(TOKEN_OPEN, 3600)]),
        token(&[(TOKEN_A, -60)]),
        token(&[]),
    ] {
        assert_eq!(charts_as(&state, A_TILE, &nothing).await, [PUBLIC]);
    }
}

/// A token that does not verify is served the public tile, never an error.
#[tokio::test]
async fn a_token_that_does_not_verify_gets_the_public_tile() {
    let state = token_state("access_token_invalid", json!({})).await;
    let good = token(&[(TOKEN_A, 3600)]);
    let tampered = {
        let (head, signature) = good.rsplit_once('.').unwrap();
        let mut signature = signature.to_owned().into_bytes();
        signature[0] = if signature[0] == b'A' { b'B' } else { b'A' };
        format!("{head}.{}", String::from_utf8(signature).unwrap())
    };
    for bad in [
        common::region_token(
            "another secret",
            "https://accounts.example.com",
            &[(TOKEN_A, 3600)],
        ),
        tampered,
        "not.a.token".to_owned(),
        "garbage".to_owned(),
        String::new(),
    ] {
        let response = get_as(&state, &path_of(A_TILE), &bad).await;
        assert_eq!(response.status(), StatusCode::OK, "{bad:?}");
        assert_eq!(cache_control(&response), None, "{bad:?}");
        assert_eq!(drawn(&bytes(response).await).0, [PUBLIC], "{bad:?}");
    }
    let basic = get_with(
        &state,
        &path_of(A_TILE),
        &[("authorization", "Basic YWRtaW46YWRtaW4=")],
    )
    .await;
    assert_eq!(drawn(&bytes(basic).await).0, [PUBLIC]);

    // With no secret configured, no token is valid.
    let unconfigured = token_state(
        "access_token_unconfigured",
        json!({ "chartAccessJwtSecrets": [] }),
    )
    .await;
    assert_eq!(charts_as(&unconfigured, A_TILE, &good).await, [PUBLIC]);

    // A configured issuer is required of the token.
    let issuer = token_state(
        "access_token_issuer",
        json!({ "chartAccessJwtIssuer": "https://accounts.example.com" }),
    )
    .await;
    assert!(
        charts_as(&issuer, A_TILE, &good)
            .await
            .contains(&RESTRICTED.to_owned())
    );
    let elsewhere = common::region_token(
        TOKEN_SECRET,
        "https://other.example.com",
        &[(TOKEN_A, 3600)],
    );
    assert_eq!(charts_as(&issuer, A_TILE, &elsewhere).await, [PUBLIC]);
}

/// A secret is replaced by listing both for a while: a token of either is honored, and a token
/// of a secret that has been removed opens nothing.
#[tokio::test]
async fn a_token_is_honored_under_any_configured_secret() {
    let old = token(&[(TOKEN_A, 3600)]);
    let new = common::region_token(
        "the new secret",
        "https://accounts.example.com",
        &[(TOKEN_A, 3600)],
    );
    let restricted = RESTRICTED.to_owned();

    let both = token_state(
        "access_token_two_secrets",
        json!({ "chartAccessJwtSecrets": [TOKEN_SECRET, "the new secret"] }),
    )
    .await;
    assert!(charts_as(&both, A_TILE, &old).await.contains(&restricted));
    assert!(charts_as(&both, A_TILE, &new).await.contains(&restricted));

    let new_only = token_state(
        "access_token_new_secret",
        json!({ "chartAccessJwtSecrets": ["the new secret"] }),
    )
    .await;
    assert_eq!(charts_as(&new_only, A_TILE, &old).await, [PUBLIC]);
    assert!(
        charts_as(&new_only, A_TILE, &new)
            .await
            .contains(&restricted)
    );
}

/// At low zoom a tile is wide: a region's token shows the restricted charts in it well beyond
/// the region's polygon, exactly as the region's archive tile of that coordinate does.
#[tokio::test]
async fn a_low_zoom_tile_shows_restricted_charts_beyond_the_region() {
    let state = token_state("access_token_low_zoom", json!({})).await;
    let a = token(&[(TOKEN_A, 3600)]);
    let far = FAR.to_owned();

    let with_token = bytes(get_as(&state, &path_of(WIDE_TILE), &a).await).await;
    assert!(
        drawn(&with_token).0.contains(&far),
        "{:?}",
        drawn(&with_token).0
    );
    let anonymous = bytes(get(&state, &path_of(WIDE_TILE)).await).await;
    assert!(!drawn(&anonymous).0.contains(&far));

    let (z, x, y) = WIDE_TILE;
    let t = njord_server::tile_encoder::TileXyz { z, x, y };
    let archive = njord_server::tile_encoder::archive_tile(
        &state.db,
        state.symbology.clone(),
        t,
        false,
        true,
    )
    .await
    .unwrap()
    .expect("the tile has charts");
    assert_eq!(
        with_token, archive.bytes,
        "the licensed region's archive tile"
    );
}

/// A tile made for a token is private; every tile response says it varies by `Authorization`;
/// and the token holder's tile is the cache variant the admin's request wrote.
#[tokio::test]
async fn token_tiles_are_private_vary_and_share_the_admins_cache() {
    let state = token_state("access_token_headers", json!({ "useTileCache": true })).await;
    let a = token(&[(TOKEN_A, 3600)]);
    let path = path_of(A_TILE);

    let anonymous = get(&state, &path).await;
    assert_eq!(
        (cache_control(&anonymous), vary(&anonymous)),
        (None, Some("Authorization"))
    );
    let with_token = get_as(&state, &path, &a).await;
    assert_eq!(
        (cache_control(&with_token), vary(&with_token)),
        (Some("private"), Some("Authorization"))
    );
    let outside = get_as(&state, &path_of(B_TILE), &a).await;
    assert_eq!(
        (cache_control(&outside), vary(&outside)),
        (None, Some("Authorization")),
        "a token holder's public tile is not private, and still varies"
    );
    let info = get_as(&state, &format!("{path}?info=true"), &a).await;
    assert_eq!(
        (cache_control(&info), vary(&info)),
        (Some("private"), Some("Authorization"))
    );
    let admin = get(&state, &format!("{path}?signature={}", valid(&state))).await;
    assert_eq!(
        (cache_control(&admin), vary(&admin)),
        (Some("private"), Some("Authorization"))
    );

    // The restricted variant is one file, whoever asked first. Mark it, and both get the mark.
    let (z, x, y) = A_TILE;
    let file = state
        .config
        .chart_temp_data
        .join(format!("tiles/restricted/{z}/{x}/{y}.mvt"));
    assert!(file.is_file());
    std::fs::write(&file, b"the cached restricted variant").unwrap();
    assert_eq!(
        bytes(get_as(&state, &path, &a).await).await,
        b"the cached restricted variant"
    );
    let admin = get(&state, &format!("{path}?signature={}", valid(&state))).await;
    assert_eq!(bytes(admin).await, b"the cached restricted variant");
    assert_ne!(
        bytes(get(&state, &path).await).await,
        b"the cached restricted variant"
    );
}

/// A token opens the tile route alone: the signed route stays signed, and the feature route
/// answers a token holder as it answers anyone.
#[tokio::test]
async fn a_token_opens_no_route_but_the_tile_route() {
    let state = token_state("access_token_other_routes", json!({})).await;
    let both = token(&[(TOKEN_A, 3600), (TOKEN_B, 3600)]);

    let geojson = get_as(
        &state,
        &format!("/v1/geojson?chart_name={RESTRICTED}&layer_name=BOYLAT"),
        &both,
    )
    .await;
    assert_eq!(geojson.status(), StatusCode::UNAUTHORIZED);

    let path = "/v1/feature/layer/BOYLAT?start_id=0";
    let anonymous = body_json(get(&state, path).await).await;
    let with_token = get_as(&state, path, &both).await;
    assert_eq!(cache_control(&with_token), None);
    assert_eq!(body_json(with_token).await, anonymous);
    assert!(
        anonymous["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["chartName"] == PUBLIC)
    );
    let lnam = get_as(
        &state,
        &format!("/v1/feature/lnam/{RESTRICTED_LNAM}"),
        &both,
    )
    .await;
    assert_eq!(lnam.status(), StatusCode::NOT_FOUND);
}

/// A browser on another origin cannot send a token directly: the preflight for `Authorization`
/// is refused. Its site proxies instead, and behind a proxy that forwards the host and scheme
/// njord names the proxy's origin in what it builds and honors the token as it would directly.
#[tokio::test]
async fn a_browser_client_reaches_njord_through_its_own_origin() {
    let state = token_state("access_token_proxy", json!({})).await;
    let preflight = |requested: &'static str| {
        let state = state.clone();
        async move {
            let request = Request::builder()
                .method("OPTIONS")
                .uri(path_of(A_TILE))
                .header(header::HOST, "localhost:9000")
                .header(header::ORIGIN, "https://app.example.com")
                .header(header::ACCESS_CONTROL_REQUEST_METHOD, "GET")
                .header(header::ACCESS_CONTROL_REQUEST_HEADERS, requested)
                .body(Body::empty())
                .unwrap();
            router(state).oneshot(request).await.unwrap()
        }
    };
    let refused = preflight("authorization").await;
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    assert!(bytes(refused).await.is_empty());
    assert_eq!(preflight("content-type").await.status(), StatusCode::OK);

    let forwarded = [
        ("x-forwarded-host", "charts.example.com"),
        ("x-forwarded-proto", "https"),
    ];
    let tile_json = body_json(get_with(&state, "/v1/tile_json", &forwarded).await).await;
    assert_eq!(
        tile_json["tiles"][0],
        "https://charts.example.com/v1/tile/{z}/{x}/{y}"
    );
    let style = body_json(get_with(&state, "/v1/style/meters/day", &forwarded).await).await;
    assert_eq!(
        style["sources"]["src_senc"]["url"],
        "https://charts.example.com/v1/tile_json"
    );
    assert!(
        style["sprite"]
            .as_str()
            .unwrap()
            .starts_with("https://charts.example.com/")
    );

    let a = token(&[(TOKEN_A, 3600)]);
    let direct = bytes(get_as(&state, &path_of(A_TILE), &a).await).await;
    let bearer = format!("Bearer {a}");
    let mut headers = forwarded.to_vec();
    headers.push(("authorization", &bearer));
    let proxied = get_with(&state, &path_of(A_TILE), &headers).await;
    assert_eq!(cache_control(&proxied), Some("private"));
    assert_eq!(bytes(proxied).await, direct);
    assert!(drawn(&direct).0.contains(&RESTRICTED.to_owned()));
}

/// A licensed region whose coverage is not WKT stops the server: its tokens would open nothing
/// and nothing would say why. A public region with the same fault does not.
#[tokio::test]
async fn a_licensed_region_whose_coverage_does_not_parse_fails_startup() {
    let state_for = |restricted: bool| {
        let overrides = json!({
            "regionExports": [
                { "name": "FINE", "description": "", "coverage": envelope_wkt(A_TILE), "restricted": true },
                { "name": "BROKEN", "description": "", "coverage": "POLYGON((not wkt", "restricted": restricted },
            ],
        });
        let config =
            ChartsConfig::load(&common::resources(), Some(&overrides.to_string())).unwrap();
        AppState::new(config, &common::resources(), common::connect(DATABASE, 1))
    };
    let error = state_for(true).err().expect("startup fails").to_string();
    assert!(
        error.contains("BROKEN") && !error.contains("FINE"),
        "{error}"
    );
    let state = state_for(false).expect("a public region's coverage is not needed for tokens");
    assert_eq!(state.licensed_regions.len(), 1);
}

async fn sqlx_exec(db: &Db, sql: &str) {
    njord_db::sqlx::raw_sql(njord_db::sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(db.pool())
        .await
        .unwrap();
}
