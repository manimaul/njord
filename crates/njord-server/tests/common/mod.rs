//! The seeded test database and server state the DB-backed tests share.
//!
//! The database is `njord_rust_server_test` on the dev PostGIS (`chart_server_db/`,
//! `podman-compose up`); `NJORD_TEST_PG` overrides the server URL without a database name
//! (default `postgresql://admin:mysecretpassword@localhost:6432`, as `njord-db`'s tests). It
//! holds the three fixture cells and the Natural Earth 110m coastline extract, ingested the way
//! the goldens were seeded (GDAL read, `makeValid`, one transaction per cell),
//! and is created and seeded once, under a PostgreSQL advisory lock so the test binaries running
//! in parallel do not race. `NJORD_RESEED=1` drops and reseeds it. No other database is touched.

#![allow(dead_code)]

pub mod tiles;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use njord_db::Db;
use njord_db::sqlx::{self, postgres::PgPoolOptions};
use njord_model::JsonObject;
use njord_s57::{GdalCell, S57Reader, Shapefile, normalize_layer_name, scale_from_filename};
use njord_server::{AppState, ChartsConfig};
use njord_testdata::{repo_root, testdata};
use tokio::sync::OnceCell;

pub const DEFAULT_PG: &str = "postgresql://admin:mysecretpassword@localhost:6432";
pub const DATABASE: &str = "njord_rust_server_test";
/// The unrestricted producers every test database handle classifies charts by, as the shipped
/// configuration lists them: NOAA's 550, which the three fixture cells carry. A chart from any
/// other producer, or with no `DSID_AGEN`, is restricted.
pub const UNRESTRICTED_PRODUCERS: [i32; 1] = [550];
const SEED_LOCK: i64 = 0x6e6a_6f72_6473_7276;

pub const CELLS: [&str; 3] = [
    "fixtures/US5WA22M/US5WA22M.000",
    "fixtures/synthetic/US4ZZ01M.000",
    "fixtures/synthetic/US5ZZ02M.000",
];
pub const CHART_NAMES: [&str; 3] = ["US5WA22M.000", "US4ZZ01M.000", "US5ZZ02M.000"];

pub fn pg() -> String {
    std::env::var("NJORD_TEST_PG").unwrap_or_else(|_| DEFAULT_PG.to_owned())
}

pub fn url(database: &str) -> String {
    format!("{}/{database}", pg().trim_end_matches('/'))
}

pub fn resources() -> PathBuf {
    repo_root().join("crates/njord-server/resources")
}

static SEEDED: OnceCell<()> = OnceCell::const_new();

/// The seeded database, created on first use.
pub async fn seeded_db() -> Db {
    SEEDED.get_or_init(seed).await;
    connect(DATABASE, 8)
}

/// Server state on the seeded database, with its own `chartTempData` (tile cache off, as in
/// the shipped config) under the target directory.
pub async fn state(name: &str) -> Arc<AppState> {
    let db = seeded_db().await;
    state_with(name, db, "{}")
}

/// Server state on a lazy pool to the test database that the test never queries.
pub fn offline_state(name: &str) -> Arc<AppState> {
    let db = connect(DATABASE, 1);
    state_with(name, db, "{}")
}

/// A lazy pool of `max_connections` to `database`, classifying charts by
/// [`UNRESTRICTED_PRODUCERS`] as the server's own handle does.
pub fn connect(database: &str, max_connections: u32) -> Db {
    Db::connect_lazy(&url(database), max_connections)
        .unwrap()
        .with_unrestricted_producers(&UNRESTRICTED_PRODUCERS)
}

pub fn state_with(name: &str, db: Db, overrides: &str) -> Arc<AppState> {
    let temp = temp_dir(name);
    let mut config = ChartsConfig::load(&resources(), Some(overrides)).unwrap();
    config.chart_temp_data = temp;
    AppState::new(config, &resources(), db).unwrap()
}

/// A region token as the key issuer mints one: an HS256 JWT signed with `secret`, issued by
/// `issuer`, whose `regions` claim holds one entry per element of `regions`, a region name and
/// the seconds from now at which that entry expires (negative for one already expired). The
/// token's own `exp` is the latest entry's, and at least a minute away, so an expired entry is
/// refused as an entry and not with the whole token (`docs/CHART_ACCESS_CONTROL.md`, "The online
/// token").
pub fn region_token(secret: &str, issuer: &str, regions: &[(&str, i64)]) -> String {
    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use serde_json::{Value, json};
    let now = jiff::Timestamp::now().as_second();
    let entries: Vec<Value> = regions
        .iter()
        .map(|(name, seconds)| json!({ "name": name, "exp": now + seconds }))
        .collect();
    let latest = regions
        .iter()
        .map(|(_, s)| *s)
        .max()
        .unwrap_or(3600)
        .max(60);
    let payload = json!({
        "sub": "user_8f3a1c", "iss": issuer, "iat": now, "exp": now + latest, "regions": entries,
    });
    let part = |v: &Value| URL_SAFE_NO_PAD.encode(serde_json::to_vec(v).unwrap());
    let (header, payload) = (
        part(&json!({ "alg": "HS256", "typ": "JWT" })),
        part(&payload),
    );
    let signature = URL_SAFE_NO_PAD.encode(njord_server::signature::hmac(
        secret,
        &[&header, ".", &payload],
    ));
    format!("{header}.{payload}.{signature}")
}

/// A fresh, empty directory under `target/njord-server-tests/<name>`.
pub fn temp_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("njord-server-tests")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Drops and recreates `database` (a name starting `njord_rust_server_test_`) with PostGIS and
/// the current schema, for a suite whose data would disturb the shared seeded database.
pub async fn fresh_database(database: &str) -> Db {
    assert!(
        database.starts_with("njord_rust_server_test_"),
        "{database}"
    );
    let admin = PgPoolOptions::new()
        .max_connections(1)
        .connect(&url("postgres"))
        .await
        .unwrap_or_else(|e| panic!("cannot connect to {}: {e} (start chart_server_db)", pg()));
    for sql in [
        format!("DROP DATABASE IF EXISTS {database} WITH (FORCE);"),
        format!("CREATE DATABASE {database};"),
    ] {
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
            .execute(&admin)
            .await
            .unwrap();
    }
    admin.close().await;
    let db = connect(database, 8);
    sqlx::query("CREATE EXTENSION IF NOT EXISTS postgis;")
        .execute(db.pool())
        .await
        .unwrap();
    njord_server::migrate(&db).await.expect("migrate");
    db
}

async fn seed() {
    let admin = PgPoolOptions::new()
        .max_connections(1)
        .connect(&url("postgres"))
        .await
        .unwrap_or_else(|e| panic!("cannot connect to {}: {e} (start chart_server_db)", pg()));
    let mut conn = admin.acquire().await.unwrap();
    sqlx::query("SELECT pg_advisory_lock($1);")
        .bind(SEED_LOCK)
        .execute(&mut *conn)
        .await
        .unwrap();
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_database WHERE datname = $1);")
            .bind(DATABASE)
            .fetch_one(&mut *conn)
            .await
            .unwrap();
    let reseed = std::env::var("NJORD_RESEED").is_ok_and(|v| v == "1");
    if !exists || reseed || !complete().await {
        for sql in [
            format!("DROP DATABASE IF EXISTS {DATABASE} WITH (FORCE);"),
            format!("CREATE DATABASE {DATABASE};"),
        ] {
            sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
                .execute(&mut *conn)
                .await
                .unwrap();
        }
        populate().await;
    }
    sqlx::query("SELECT pg_advisory_unlock($1);")
        .bind(SEED_LOCK)
        .execute(&mut *conn)
        .await
        .unwrap();
}

/// The three charts with features and the coastline are present, in the current schema. A
/// database seeded by an older build is reseeded rather than migrated, so the shared database is
/// always what a fresh seed gives.
async fn complete() -> bool {
    let Ok(pool) = PgPoolOptions::new()
        .max_connections(1)
        .connect(&url(DATABASE))
        .await
    else {
        return false;
    };
    let charts: i64 = sqlx::query_scalar(
        "SELECT count(DISTINCT chart_name) FROM features WHERE chart_name = ANY($1);",
    )
    .bind(CHART_NAMES.map(String::from).to_vec())
    .fetch_one(&pool)
    .await
    .unwrap_or(0);
    let base: i64 = sqlx::query_scalar("SELECT count(*) FROM base_features;")
        .fetch_one(&pool)
        .await
        .unwrap_or(0);
    let version: i32 = sqlx::query_scalar("SELECT value FROM meta_data WHERE key = 'version';")
        .fetch_optional(&pool)
        .await
        .ok()
        .flatten()
        .and_then(|v: String| v.parse().ok())
        .unwrap_or(0);
    pool.close().await;
    charts == 3 && base > 0 && version == njord_db::CURRENT_VERSION
}

async fn populate() {
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&url(DATABASE))
        .await
        .unwrap();
    sqlx::query("CREATE EXTENSION IF NOT EXISTS postgis;")
        .execute(&pool)
        .await
        .unwrap();
    let db = Db::new(pool).with_unrestricted_producers(&UNRESTRICTED_PRODUCERS);
    njord_server::migrate(&db).await.expect("migrate");
    for cell in CELLS {
        ingest_cell(&db, &testdata().join(cell)).await;
    }
    ingest_shapefile(
        &db,
        &repo_root().join("testdata/fixtures/ne_110_extract/ne_110m_coastline.shp"),
    )
    .await;
    db.pool().close().await;
}

/// `TestIngest.ingestCharts` for one cell: insert with overwrite, then every feature of the
/// inserted layers with a geometry, repaired with GDAL's `makeValid`, in one transaction.
pub async fn ingest_cell(db: &Db, path: &Path) {
    let cell = GdalCell::open(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let insert = cell.chart_insert().unwrap();
    let mut rows: Vec<(String, JsonObject, Vec<u8>)> = Vec::new();
    for layer in cell.inserted_layers() {
        for feature in cell.features(&layer).unwrap_or_default() {
            if let Some(geometry) = feature.geometry.and_then(|g| g.make_valid()) {
                rows.push((layer.clone(), feature.props, geometry.wkb()));
            }
        }
    }
    db.install_chart(
        &insert,
        rows.iter().map(|(l, p, w)| (l.as_str(), p, w.as_slice())),
    )
    .await
    .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
}

/// `NaturalEarthIngest.processShapefile`.
async fn ingest_shapefile(db: &Db, path: &Path) {
    let shp = Shapefile::open(path).unwrap();
    let file_name = path.file_name().unwrap().to_str().unwrap();
    let scale = scale_from_filename(file_name);
    db.delete_base_features(file_name, scale).await.unwrap();
    for layer in shp.layer_names() {
        let layer_name = normalize_layer_name(&layer);
        for feature in shp.features(&layer).unwrap_or_default() {
            if let Some(geometry) = feature.geometry.and_then(|g| g.make_valid()) {
                db.insert_base_feature(
                    &geometry.wkb(),
                    &feature.props,
                    file_name,
                    scale,
                    &layer_name,
                )
                .await
                .unwrap();
            }
        }
    }
}
