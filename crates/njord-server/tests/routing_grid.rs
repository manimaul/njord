//! The routing grid built from a database: what it is drawn from, and when it is drawn again
//! (`docs/AUTO_ROUTE.md`).

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use njord_db::Db;
use njord_db::sqlx;
use njord_router::cell::{MAX_LEVEL, TILE_CELLS, TileId, code_depth, to_cells};
use njord_router::cost::Budget;
use njord_router::search::{along, routes};
use njord_router::store::Grid;
use njord_server::AppState;
use njord_server::routing_grid::{BuildResult, build};
use serde_json::{Value, json};

/// Writes a chart of the box `[west, south, east, north]` that is water of one depth.
async fn put_chart(db: &Db, name: &str, bounds: [f64; 4], depth: f64, restricted: bool) {
    sqlx::query("DELETE FROM features WHERE chart_name = $1")
        .bind(name)
        .execute(db.pool())
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO charts (name, scale, file_name, updated, issued, zoom, covr, dsid_props,
                             chart_txt, restricted)
         VALUES ($1, 12000, $1, '20260101', '20260101', 14,
                 ST_MakeEnvelope($2, $3, $4, $5, 4326), '{}', '{}', $6)
         ON CONFLICT (name) DO UPDATE SET ingested_at = clock_timestamp()",
    )
    .bind(name)
    .bind(bounds[0])
    .bind(bounds[1])
    .bind(bounds[2])
    .bind(bounds[3])
    .bind(restricted)
    .execute(db.pool())
    .await
    .unwrap();
    put_feature(
        db,
        name,
        "DEPARE",
        bounds,
        json!({"DRVAL1": depth, "OBJL": 42}),
    )
    .await;
}

async fn put_feature(db: &Db, chart: &str, layer: &str, bounds: [f64; 4], props: Value) {
    // z_min: a display hides it at small scale, and the grid must hold it still.
    sqlx::query(
        "INSERT INTO features (layer, geom, props, chart_name, z_min)
         VALUES ($1, ST_MakeEnvelope($2, $3, $4, $5, 4326), $6, $7, 15)",
    )
    .bind(layer)
    .bind(bounds[0])
    .bind(bounds[1])
    .bind(bounds[2])
    .bind(bounds[3])
    .bind(props)
    .bind(chart)
    .execute(db.pool())
    .await
    .unwrap();
}

fn grid(state: &AppState) -> Grid {
    Grid::new(state.config.chart_temp_data.join("routing"), 1 << 24)
}

/// The depth the finest grid has at a place, `None` without a chart.
fn depth(state: &AppState, longitude: f64, latitude: f64) -> Option<f64> {
    let (x, y) = to_cells(MAX_LEVEL, longitude, latitude);
    let (x, y) = (x as i32, y as i32);
    let id = TileId::new(MAX_LEVEL, x / TILE_CELLS, y / TILE_CELLS);
    let tile = grid(state).tile(id).unwrap()?;
    let depth = tile
        .depth
        .get((y % TILE_CELLS * TILE_CELLS + x % TILE_CELLS) as usize);
    Some(code_depth(depth)).filter(|d| d.is_finite())
}

/// When each pack was written.
fn packs(state: &AppState) -> BTreeMap<String, std::time::SystemTime> {
    std::fs::read_dir(state.config.chart_temp_data.join("routing"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "nrg"))
        .map(|e| {
            (
                e.file_name().to_string_lossy().into_owned(),
                e.metadata().unwrap().modified().unwrap(),
            )
        })
        .collect()
}

async fn rebuild(state: &Arc<AppState>) -> usize {
    match build(state, || true).await.unwrap() {
        BuildResult::Current { drawn } => drawn,
        BuildResult::Interrupted => panic!("nothing interrupts"),
    }
}

const NEAR: [f64; 4] = [-40.05, 47.0, -40.0, 47.05];
const FAR: [f64; 4] = [-20.05, 47.0, -20.0, 47.05];
const LICENSED: [f64; 4] = [-30.05, 47.0, -30.0, 47.05];

#[tokio::test]
async fn the_grid_follows_the_charts() {
    let db = common::fresh_database("njord_rust_server_test_routing_grid").await;
    let state = common::state_with("routing_grid", db.clone(), "{}");
    put_chart(&db, "NEAR", NEAR, 20.0, false).await;
    put_chart(&db, "FAR", FAR, 30.0, false).await;
    put_chart(&db, "LICENSED", LICENSED, 10.0, true).await;

    // Nothing is announced to the router before the whole grid is there.
    let once = AtomicBool::new(true);
    let result = build(&state, || once.swap(false, Ordering::Relaxed)).await;
    assert_eq!(result.unwrap(), BuildResult::Interrupted);
    assert!(!grid(&state).is_built());
    assert!(rebuild(&state).await > 0);
    assert!(grid(&state).is_built());
    assert_eq!(depth(&state, -40.02, 47.02), Some(20.0));
    assert_eq!(depth(&state, -20.02, 47.02), Some(30.0));
    // A restricted chart is not in the grid, and neither is the place it covers.
    assert_eq!(depth(&state, -30.02, 47.02), None);
    assert_eq!(rebuild(&state).await, 0, "the grid is current");

    // A changed chart draws its own packs again and no other.
    let before = packs(&state);
    put_chart(&db, "FAR", FAR, 7.0, false).await;
    put_feature(
        &db,
        "FAR",
        "LNDARE",
        [-20.03, 47.02, -20.02, 47.03],
        json!({}),
    )
    .await;
    assert!(rebuild(&state).await > 0);
    let after = packs(&state);
    let changed: Vec<&String> = after
        .iter()
        .filter(|(name, time)| before.get(*name) != Some(time))
        .map(|(name, _)| name)
        .collect();
    assert!(!changed.is_empty() && changed.len() < after.len());
    let near = to_cells(10, -40.02, 47.02).0 as i32 / TILE_CELLS;
    assert!(
        changed
            .iter()
            .all(|name| !name.starts_with(&format!("10-{near}-")))
    );
    assert_eq!(depth(&state, -20.01, 47.01), Some(7.0));
    assert_eq!(
        depth(&state, -20.025, 47.025),
        None,
        "land, however it is displayed"
    );

    // A chart that becomes restricted leaves the grid, as a deleted one does.
    sqlx::query("UPDATE charts SET restricted = true WHERE name = 'NEAR'")
        .execute(db.pool())
        .await
        .unwrap();
    assert!(rebuild(&state).await > 0);
    assert_eq!(depth(&state, -40.02, 47.02), None);
    for statement in ["DELETE FROM features", "DELETE FROM charts"] {
        sqlx::query(statement).execute(db.pool()).await.unwrap();
    }
    assert!(rebuild(&state).await > 0);
    assert!(packs(&state).is_empty());
}

#[tokio::test]
async fn a_route_over_a_real_chart_crosses_no_hazard() {
    let db = common::fresh_database("njord_rust_server_test_routing_real").await;
    let cell = njord_testdata::testdata().join("fixtures/US5WA22M/US5WA22M.000");
    common::ingest_cell(&db, &cell).await;
    let state = common::state_with("routing_real", db.clone(), "{}");
    assert!(rebuild(&state).await > 0);
    let grid = grid(&state);
    let request = serde_json::from_value(json!({
        "start": {"latitude": REAL[0].1, "longitude": REAL[0].0},
        "end": {"latitude": REAL[1].1, "longitude": REAL[1].0},
        "draft": 1.8,
    }))
    .unwrap();
    let budget = Budget::new(
        Instant::now() + Duration::from_secs(60),
        128 << 20,
        Arc::new(AtomicBool::new(false)),
    );
    let found = routes(&grid, &request, &budget).unwrap();
    for route in &found {
        let line: Vec<(f64, f64)> = route
            .points
            .iter()
            .map(|p| (p.longitude, p.latitude))
            .collect();
        let score = along(&grid, &line).unwrap();
        assert!(
            score.shallowest >= 2.3 && score.shallowest_hazard >= 2.3,
            "{score:?}"
        );
        assert_eq!(score.forbidden_meters, 0.0);
    }
}

/// The middle of Commencement Bay and the waterway in Tacoma on the fixture chart,
/// `(longitude, latitude)`.
const REAL: [(f64, f64); 2] = [(-122.4503, 47.2876), (-122.4349, 47.2590)];
