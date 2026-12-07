//! Chart access control against real restricted S-57 cells, which are licensed and so never in
//! this repository (`docs/CHART_ACCESS_CONTROL.md`, "Verification").
//!
//! `NJORD_RESTRICTED_CELLS` names a directory of `.000` cells on the developer's machine. Unset,
//! the suite reports that it was skipped and passes: the committed check of the same rules is
//! `tests/access.rs`, with a synthetic chart. What the real cells add is the path the synthetic
//! chart never takes, through `njord-s57` and the ingest that reads `DSID_AGEN` from the cell,
//! on to the tiles, the feature queries, a public and a licensed region's export, and the tile
//! route answering a region token.
//!
//! Rules this suite keeps, because the cells' content must not reach the repository:
//! - the directory must be outside the repository, so no `git add` can pick the cells up;
//! - nothing derived from a cell is written anywhere but the suite's own database and temp
//!   directory, and both are removed when it ends, pass or fail;
//! - the assertions are structural (a count is zero or not, an outline is there or not), and no
//!   chart name, producer code, coordinate or attribute value of a cell appears in this file.

mod common;

use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use futures_util::FutureExt;
use njord_db::Db;
use njord_server::regions::export::{ExportResult, export_next};
use njord_server::regions::seal::{ArchiveKey, is_sealed};
use njord_server::tile_encoder::{self, TileXyz};
use njord_server::{AppState, router};
use njord_testdata::repo_root;
use serde_json::{Value, json};
use sqlx::Row;
use tower::ServiceExt;

use njord_db::sqlx;

const ENV: &str = "NJORD_RESTRICTED_CELLS";
const DATABASE: &str = "njord_rust_server_test_restricted_cells";
const REGION: &str = "RESTRICTED_CELLS";
/// A licensed region over the same coverage as [`REGION`], which is public.
const LICENSED_REGION: &str = "RESTRICTED_CELLS_LICENSED";
/// A second licensed region, a small box on the far side of the globe from the cell. Its token
/// is valid and names a licensed region, and the cell's tiles are not in it.
const ELSEWHERE_REGION: &str = "RESTRICTED_CELLS_ELSEWHERE";
/// The master secret the licensed region is exported under: base64 of the bytes 0 to 31.
const MASTER_BASE64: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
/// The secret the region tokens are signed with, as the key issuer would.
const TOKEN_SECRET: &str = "a secret shared with the key issuer";
/// The `iss` the region tokens carry. The suite configures no `chartAccessJwtIssuer`, so it is
/// not checked.
const TOKEN_ISSUER: &str = "https://accounts.example.com";

/// Every `.000` file under `dir`.
fn cells(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|x| x == "000") {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// The XYZ tile of zoom `z` that holds `lon`/`lat`.
fn tile_at(lon: f64, lat: f64, z: u32) -> TileXyz {
    let n = f64::from(1u32 << z);
    let x = ((lon + 180.0) / 360.0 * n).floor();
    let lat = lat.to_radians();
    let y = ((1.0 - (lat.tan() + 1.0 / lat.cos()).ln() / std::f64::consts::PI) / 2.0 * n).floor();
    TileXyz {
        z,
        x: x.clamp(0.0, n - 1.0) as i64,
        y: y.clamp(0.0, n - 1.0) as i64,
    }
}

/// How many features of `chart` a decoded tile draws, and how many `PLY` outlines it holds that
/// say `restricted`.
fn drawn(tile: &[u8], chart: &str) -> (usize, usize) {
    let view = njord_geo::mvt::view::decode_to_json(tile).unwrap();
    let mut features = 0;
    let mut restricted_outlines = 0;
    for layer in view["layers"].as_array().unwrap() {
        for feature in layer["features"].as_array().unwrap() {
            if layer["name"] == "PLY" {
                restricted_outlines += usize::from(feature["props"]["restricted"] == true);
            } else if feature["props"]["NAME"] == chart {
                features += 1;
            }
        }
    }
    (features, restricted_outlines)
}

#[tokio::test]
async fn restricted_cells_are_served_to_the_admin_alone() {
    let Some(dir) = std::env::var_os(ENV).map(PathBuf::from) else {
        eprintln!("skipped: {ENV} is not set (a directory of restricted S-57 cells)");
        return;
    };
    let dir = dir.canonicalize().unwrap_or_else(|e| panic!("{ENV}: {e}"));
    let repository = repo_root().canonicalize().unwrap();
    assert!(
        !dir.starts_with(&repository),
        "{ENV} must be outside the repository: licensed cells are never committed"
    );
    let cells = cells(&dir);
    assert!(!cells.is_empty(), "{ENV} holds no .000 cell");

    let db = common::fresh_database(DATABASE).await;
    let temp = common::temp_dir("restricted_cells");
    let outcome = AssertUnwindSafe(check(&db, &cells)).catch_unwind().await;
    // Decoded licensed data stays nowhere once the suite ends, whatever its outcome.
    db.pool().close().await;
    let admin = common::connect("postgres", 1);
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "DROP DATABASE IF EXISTS {DATABASE} WITH (FORCE);"
    )))
    .execute(admin.pool())
    .await
    .unwrap();
    let _ = std::fs::remove_dir_all(&temp);
    let _ = std::fs::remove_dir_all(
        Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("njord-server-tests")
            .join("restricted_cells_state"),
    );
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}

async fn check(db: &Db, cells: &[PathBuf]) {
    for (index, cell) in cells.iter().enumerate() {
        common::ingest_cell(db, cell).await;
        // Nothing below names the cell: it is `cell #<index>` in every message.
        let label = format!("cell #{index}");
        let row = sqlx::query(
            "SELECT name, restricted, jsonb_typeof(dsid_props->'DSID_AGEN'),
                    (dsid_props->>'DSID_AGEN')::int = ANY($1), zoom,
                    ST_X(ST_PointN(ST_ExteriorRing(ST_GeometryN(covr, 1)), 1)),
                    ST_Y(ST_PointN(ST_ExteriorRing(ST_GeometryN(covr, 1)), 1)),
                    ST_AsText(ST_Envelope(covr))
             FROM charts ORDER BY ingested_at DESC LIMIT 1;",
        )
        .bind(db.unrestricted_producers())
        .fetch_one(db.pool())
        .await
        .unwrap();
        let name: String = row.get(0);
        let restricted: bool = row.get(1);
        let producer_type: Option<String> = row.get(2);
        let listed: Option<bool> = row.get(3);
        assert_eq!(
            producer_type.as_deref(),
            Some("number"),
            "{label}: ingest writes DSID_AGEN as a JSON number"
        );
        assert_eq!(
            listed,
            Some(false),
            "{label}: its producer is one of the unrestricted producers, so it is not a \
             restricted cell"
        );
        assert!(restricted, "{label}: the chart row is written restricted");

        let zoom: i32 = row.get(4);
        let z = zoom.clamp(0, 16) as u32;
        let state = state(db, row.get::<String, _>(7));

        // The tile at a corner of the coverage holds the chart's outline for anyone.
        let corner = tile_at(row.get(5), row.get(6), z);
        let (features, outlines) = drawn(&tile(&state, corner, false).await, &name);
        assert_eq!(
            features, 0,
            "{label}: no feature in an anonymous tile at its corner"
        );
        assert!(
            outlines > 0,
            "{label}: its outline is drawn, and says restricted"
        );

        // A tile over one of its features draws the chart for the admin alone.
        let at = sqlx::query(
            "SELECT ST_X(ST_PointOnSurface(geom)), ST_Y(ST_PointOnSurface(geom)) FROM features
             WHERE chart_name = $1 AND z_min <= $2 AND z_max >= $2 AND layer <> 'LIGHTS'
             ORDER BY id LIMIT 1;",
        )
        .bind(&name)
        .bind(z as i32)
        .fetch_optional(db.pool())
        .await
        .unwrap();
        let Some(at) = at else {
            panic!("{label}: no feature is drawn at its own zoom");
        };
        let over = tile_at(at.get(0), at.get(1), z);
        assert_eq!(
            drawn(&tile(&state, over, false).await, &name).0,
            0,
            "{label}: an anonymous tile over it draws none of its features"
        );
        assert!(
            drawn(&tile(&state, over, true).await, &name).0 > 0,
            "{label}: the admin's tile draws them"
        );
        let anonymous = tile_encoder::info(&state.db, state.symbology.clone(), over, false)
            .await
            .unwrap();
        assert!(
            anonymous
                .iter()
                .all(|f| f.props.get("NAME") != Some(&Value::from(name.as_str()))),
            "{label}: nor does the anonymous chart query list them"
        );

        // The feature routes' queries leave it out too.
        let layer: String =
            sqlx::query_scalar("SELECT layer FROM features WHERE chart_name = $1 LIMIT 1;")
                .bind(&name)
                .fetch_one(db.pool())
                .await
                .unwrap();
        let page = db
            .find_layer_positions_page(&layer, 0, false)
            .await
            .unwrap();
        assert!(
            page.items.iter().all(|i| i.chart_name != name),
            "{label}: its features are on no anonymous layer page"
        );
        assert!(
            page.total_restricted > 0,
            "{label}: and are counted as restricted"
        );

        // A public region over it holds none of it: a restricted chart does not even make the
        // region stale.
        assert_eq!(
            export_next(&state).await,
            ExportResult::NothingToDo,
            "{label}: a restricted chart makes no public region stale"
        );
        assert!(
            std::fs::read_dir(&state.regions.dir).map_or(true, |mut d| d.next().is_none()),
            "{label}: no public archive was written"
        );

        // A licensed region over it exports it, sealed.
        let producer: i32 = sqlx::query_scalar(
            "SELECT (dsid_props->>'DSID_AGEN')::int FROM charts WHERE name = $1;",
        )
        .bind(&name)
        .fetch_one(db.pool())
        .await
        .unwrap();
        let state = licensed_state(
            db,
            row.get::<String, _>(7),
            antipode_wkt(row.get(5), row.get(6)),
        );
        assert_eq!(
            export_next(&state).await,
            ExportResult::Rendered,
            "{label}: it makes a licensed region stale"
        );
        let archive = state
            .regions
            .archives_for_region(LICENSED_REGION)
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("{label}: the licensed region has no archive"));
        assert!(
            state.regions.archives_for_region(REGION).is_empty(),
            "{label}: the public region beside it still has none"
        );
        let file_name = archive.file_name().unwrap().to_string_lossy().into_owned();
        let key = ArchiveKey::derive(&std::array::from_fn(|i| i as u8), &file_name);
        let conn = rusqlite::Connection::open(&archive).unwrap();
        let cataloged: i64 = conn
            .query_row(
                "SELECT count(*) FROM charts WHERE name = ?1",
                [&name],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            cataloged, 1,
            "{label}: it is in the licensed archive's catalog"
        );
        let schema: String = conn
            .query_row(
                "SELECT value FROM metadata WHERE name = 'njord:schema_version'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(schema, "2", "{label}: the archive declares sealed tiles");
        let mut stmt = conn.prepare("SELECT tile_data FROM tiles").unwrap();
        let blobs: Vec<Vec<u8>> = stmt
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert!(!blobs.is_empty(), "{label}: the licensed archive has tiles");
        let mut drawn_in = 0;
        for blob in &blobs {
            assert!(is_sealed(blob), "{label}: every tile blob is sealed");
            let gz = key
                .open(blob)
                .unwrap_or_else(|e| panic!("{label}: a tile does not open under its key: {e}"));
            let mut tile = Vec::new();
            std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(&gz[..]), &mut tile)
                .unwrap();
            drawn_in += usize::from(drawn(&tile, &name).0 > 0);
        }
        assert!(
            drawn_in > 0,
            "{label}: its features are in the sealed tiles"
        );
        let listed = state
            .regions
            .manifest(&state.config.region_exports)
            .into_iter()
            .find(|e| e.name == LICENSED_REGION)
            .unwrap();
        assert!(
            listed.restricted,
            "{label}: the manifest lists the region as licensed"
        );
        assert!(
            listed
                .producer_codes
                .is_some_and(|codes| codes.contains(&producer)),
            "{label}: and reports its producer"
        );

        // Online, a token for the licensed region opens the cell in the region's tiles: the
        // tile route serves its holder the tile the admin is served.
        let admins = tile(&state, over, true).await;
        let publics = tile(&state, over, false).await;
        let granted = common::region_token(TOKEN_SECRET, TOKEN_ISSUER, &[(LICENSED_REGION, 3600)]);
        let (private, served) = tile_as(&state, over, Some(&granted)).await;
        assert!(
            drawn(&served, &name).0 > 0,
            "{label}: a token for its licensed region draws it"
        );
        assert_eq!(
            served, admins,
            "{label}: the token holder's tile is the admin's"
        );
        assert!(private, "{label}: and is marked private");
        assert_eq!(
            tile_as(&state, over, None).await,
            (false, publics.clone()),
            "{label}: with no token the route serves the public tile"
        );

        // Every token that grants nothing here is served the public tile, byte for byte.
        let refused = [
            (
                "of a licensed region the tile is not in",
                common::region_token(TOKEN_SECRET, TOKEN_ISSUER, &[(ELSEWHERE_REGION, 3600)]),
            ),
            (
                "of the public region over the same waters",
                common::region_token(TOKEN_SECRET, TOKEN_ISSUER, &[(REGION, 3600)]),
            ),
            (
                "whose entry for the region has expired",
                common::region_token(
                    TOKEN_SECRET,
                    TOKEN_ISSUER,
                    &[(LICENSED_REGION, -60), (ELSEWHERE_REGION, 3600)],
                ),
            ),
            (
                "signed with a secret the server does not hold",
                common::region_token(
                    "a secret the server does not hold",
                    TOKEN_ISSUER,
                    &[(LICENSED_REGION, 3600)],
                ),
            ),
        ];
        for (what, token) in &refused {
            assert_eq!(
                tile_as(&state, over, Some(token)).await,
                (false, publics.clone()),
                "{label}: a token {what} is served the public tile"
            );
        }
        // Each cell gets a region directory of its own; nothing sealed or plain is left of it.
        let _ = std::fs::remove_dir_all(&state.config.chart_temp_data);
    }
}

/// Server state on `db` with one region whose coverage is `coverage_wkt`.
fn state(db: &Db, coverage_wkt: String) -> Arc<AppState> {
    let overrides = json!({
        "regionExports": [{ "name": REGION, "description": "", "coverage": coverage_wkt }],
    });
    common::state_with("restricted_cells_state", db.clone(), &overrides.to_string())
}

/// Server state on `db` with a public and a licensed region over `coverage_wkt`, a second
/// licensed region over `elsewhere_wkt`, the master the licensed ones are sealed under, and the
/// secret their tokens are verified with.
fn licensed_state(db: &Db, coverage_wkt: String, elsewhere_wkt: String) -> Arc<AppState> {
    let overrides = json!({
        "regionExports": [
            { "name": REGION, "description": "", "coverage": coverage_wkt },
            { "name": LICENSED_REGION, "description": "", "coverage": coverage_wkt, "restricted": true },
            { "name": ELSEWHERE_REGION, "description": "", "coverage": elsewhere_wkt, "restricted": true },
        ],
        "regionKeyMaster": MASTER_BASE64,
        "chartAccessJwtSecrets": [TOKEN_SECRET],
    });
    common::state_with("restricted_cells_state", db.clone(), &overrides.to_string())
}

/// The WKT of a one-degree box centered on the point of the globe opposite `lon`/`lat`, kept
/// clear of the poles and the antimeridian.
fn antipode_wkt(lon: f64, lat: f64) -> String {
    let x = if lon > 0.0 { lon - 180.0 } else { lon + 180.0 }.clamp(-179.0, 179.0);
    let y = (-lat).clamp(-80.0, 80.0);
    let (w, e, s, n) = (x - 0.5, x + 0.5, y - 0.5, y + 0.5);
    format!("POLYGON (({w} {s},{e} {s},{e} {n},{w} {n},{w} {s}))")
}

/// What `GET /v1/tile` answers for tile `t` to a request carrying `token` as its bearer token,
/// or to an anonymous request: whether the response is `Cache-Control: private`, and the tile.
async fn tile_as(state: &Arc<AppState>, t: TileXyz, token: Option<&str>) -> (bool, Vec<u8>) {
    let mut request = Request::builder()
        .method("GET")
        .uri(format!("/v1/tile/{}/{}/{}", t.z, t.x, t.y))
        .header(header::HOST, "localhost:9000");
    if let Some(token) = token {
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let response = router(state.clone())
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let private = response
        .headers()
        .get(header::CACHE_CONTROL)
        .is_some_and(|v| v == "private");
    let tile = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec();
    (private, tile)
}

async fn tile(state: &AppState, t: TileXyz, include_restricted: bool) -> Vec<u8> {
    tile_encoder::tile(
        &state.db,
        state.symbology.clone(),
        t,
        false,
        include_restricted,
    )
    .await
    .unwrap()
}
