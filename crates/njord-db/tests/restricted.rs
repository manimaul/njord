//! Which charts are restricted, and what follows from it in `njord-db`
//! (`docs/CHART_ACCESS_CONTROL.md`), each test on its own database.
//!
//! A chart is restricted unless its `DSID_AGEN` is one of the handle's unrestricted producers,
//! which the test handles set to NOAA's 550 as the shipped configuration does. Covers the
//! classification where a chart row is written and at startup, the feature queries leaving a
//! restricted chart's features out, and `chart_layer_counts` following every kind of write.

mod common;

use common::{drop_database, exec, migrated_db, wkt_geometry};
use geojson::GeoJson;
use njord_db::Db;
use njord_model::{ChartInsert, FeatureInsert, IndexMap, JsonObject};
use serde_json::{Value, json};
use sqlx::Row;

const SQUARE: &str = r#"{"type":"Polygon","coordinates":[[[-1,-1],[-1,1],[1,1],[1,-1],[-1,-1]]]}"#;

/// The producer the test handles list as unrestricted: NOAA.
const NOAA: i32 = 550;
/// A producer no configuration lists, so its charts are restricted.
const LICENSED: i32 = 9999;

/// A chart insert whose `dsid_props` hold `producer` as `DSID_AGEN`, or no `DSID_AGEN`.
fn chart(name: &str, producer: Option<Value>) -> ChartInsert {
    let mut dsid_props = JsonObject::new();
    dsid_props.insert("DSID_UPDN".into(), json!("1"));
    if let Some(producer) = producer {
        dsid_props.insert("DSID_AGEN".into(), producer);
    }
    ChartInsert {
        name: name.into(),
        scale: 10000,
        file_name: name.into(),
        updated: "20240101".into(),
        issued: "20240101".into(),
        zoom: 14,
        covr: geojson::Feature {
            geometry: Some(serde_json::from_str(SQUARE).unwrap()),
            properties: Some(JsonObject::new()),
            ..Default::default()
        },
        dsid_props,
        chart_txt: IndexMap::new(),
    }
}

fn wkb(wkt: &str) -> Vec<u8> {
    njord_db::geometry::to_wkb(&wkt_geometry(wkt)).unwrap()
}

async fn add_feature(db: &Db, chart: &str, layer: &str, lnam: &str) {
    let props = json!({ "LNAM": lnam }).as_object().unwrap().clone();
    db.insert_feature(layer, chart, &wkb("POINT(0 0)"), &props)
        .await
        .unwrap();
}

/// Installs `chart` with one feature per `(layer, lnam)`, as ingest does.
async fn install(db: &Db, insert: &ChartInsert, features: &[(&str, &str)]) {
    let rows: Vec<(String, JsonObject, Vec<u8>)> = features
        .iter()
        .map(|(layer, lnam)| {
            let props = json!({ "LNAM": lnam }).as_object().unwrap().clone();
            ((*layer).to_owned(), props, wkb("POINT(0 0)"))
        })
        .collect();
    db.install_chart(
        insert,
        rows.iter().map(|(l, p, w)| (l.as_str(), p, w.as_slice())),
    )
    .await
    .unwrap();
}

async fn restricted(db: &Db, name: &str) -> bool {
    sqlx::query_scalar("SELECT restricted FROM charts WHERE name = $1;")
        .bind(name)
        .fetch_one(db.pool())
        .await
        .unwrap()
}

/// `(chart, layer, features)` rows read from `sql`, sorted by chart and layer.
async fn counts(db: &Db, sql: &str) -> Vec<(String, String, i64)> {
    sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
        .fetch_all(db.pool())
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect()
}

/// Asserts `chart_layer_counts` holds exactly what counting `features` gives, counts and id
/// ranges both, and returns the counts.
async fn assert_counts_current(db: &Db, after: &str) -> Vec<(String, String, i64)> {
    let differing: i64 = sqlx::query_scalar(
        "WITH counted AS (
             SELECT chart_name, layer, count(*) AS features, min(id) AS min_id, max(id) AS max_id
             FROM features GROUP BY 1, 2)
         SELECT (SELECT count(*) FROM (TABLE counted EXCEPT TABLE chart_layer_counts) a)
              + (SELECT count(*) FROM (TABLE chart_layer_counts EXCEPT TABLE counted) b);",
    )
    .fetch_one(db.pool())
    .await
    .unwrap();
    assert_eq!(differing, 0, "chart_layer_counts rows after {after}");
    let stored = counts(
        db,
        "SELECT chart_name, layer, features FROM chart_layer_counts ORDER BY 1, 2;",
    )
    .await;
    let counted = counts(
        db,
        "SELECT chart_name, layer, count(*) FROM features GROUP BY 1, 2 ORDER BY 1, 2;",
    )
    .await;
    assert_eq!(stored, counted, "chart_layer_counts after {after}");
    stored
}

#[tokio::test]
async fn a_chart_is_restricted_unless_its_producer_is_listed() {
    let db = migrated_db("restricted_classify").await;
    let noaa = db
        .insert_chart(&chart("noaa.000", Some(json!(NOAA))), false)
        .await
        .unwrap();
    assert!(!noaa.restricted, "550 is listed");
    let licensed = db
        .insert_chart(&chart("licensed.000", Some(json!(LICENSED))), false)
        .await
        .unwrap();
    assert!(licensed.restricted, "a producer nobody listed");
    let unknown = db
        .insert_chart(&chart("unknown.000", None), false)
        .await
        .unwrap();
    assert!(unknown.restricted, "no DSID_AGEN is not a listed producer");
    assert!(
        db.find_chart("licensed.000")
            .await
            .unwrap()
            .unwrap()
            .restricted,
        "the chart route reports it"
    );
    let tile = wkt_geometry("POLYGON((-2 -2, -2 2, 2 2, 2 -2, -2 -2))");
    let info: Vec<(String, bool)> = db
        .find_chart_info(&tile)
        .await
        .unwrap()
        .into_iter()
        .map(|c| (c.name, c.restricted))
        .collect();
    assert_eq!(
        info,
        [
            ("licensed.000".into(), true),
            ("noaa.000".into(), false),
            ("unknown.000".into(), true),
        ],
        "and the tile path reads it"
    );

    let closed = db.clone().with_unrestricted_producers(&[]);
    assert!(
        closed
            .insert_chart(&chart("noaa.000", Some(json!(NOAA))), true)
            .await
            .unwrap()
            .restricted,
        "with nothing listed, every chart is restricted"
    );
    drop_database(db).await;
}

#[tokio::test]
async fn a_producer_that_is_not_an_integer_fails_the_insert() {
    let db = migrated_db("restricted_bad_agen").await;
    for producer in [json!("NOAA"), json!(550.5)] {
        assert!(
            db.insert_chart(&chart("bad.000", Some(producer.clone())), true)
                .await
                .is_err(),
            "{producer}"
        );
    }
    let written: i64 = sqlx::query_scalar("SELECT count(*) FROM charts;")
        .fetch_one(db.pool())
        .await
        .unwrap();
    assert_eq!(written, 0, "an error, never a chart of a guessed kind");

    db.insert_chart(&chart("good.000", Some(json!(NOAA))), true)
        .await
        .unwrap();
    assert!(
        db.insert_chart(&chart("good.000", Some(json!("NOAA"))), true)
            .await
            .is_err()
    );
    assert!(
        !restricted(&db, "good.000").await,
        "a failed overwrite keeps the chart it would have replaced"
    );
    drop_database(db).await;
}

#[tokio::test]
async fn reconcile_follows_the_list_in_both_directions() {
    let db = migrated_db("restricted_reconcile").await;
    db.insert_chart(&chart("noaa.000", Some(json!(NOAA))), false)
        .await
        .unwrap();
    db.insert_chart(&chart("licensed.000", Some(json!(LICENSED))), false)
        .await
        .unwrap();
    db.insert_chart(&chart("unknown.000", None), false)
        .await
        .unwrap();
    assert_eq!(
        db.reconcile_restricted().await.unwrap(),
        0,
        "the rows were written under this list"
    );

    let both = db.clone().with_unrestricted_producers(&[NOAA, LICENSED]);
    assert_eq!(
        both.reconcile_restricted().await.unwrap(),
        1,
        "a code added publishes that producer's charts"
    );
    assert!(!restricted(&db, "licensed.000").await);
    assert!(restricted(&db, "unknown.000").await);
    assert_eq!(both.reconcile_restricted().await.unwrap(), 0, "idempotent");

    let none = db.clone().with_unrestricted_producers(&[]);
    assert_eq!(
        none.reconcile_restricted().await.unwrap(),
        2,
        "a code removed restricts them"
    );
    assert!(restricted(&db, "noaa.000").await);

    exec(
        &db,
        r#"UPDATE charts SET dsid_props = '{"DSID_AGEN":"NOAA"}' WHERE name = 'unknown.000';"#,
    )
    .await;
    assert!(
        db.reconcile_restricted().await.is_err(),
        "a producer that is not an integer cannot be classified"
    );
    assert!(
        restricted(&db, "noaa.000").await,
        "and the failed statement changed no row"
    );
    drop_database(db).await;
}

#[tokio::test]
async fn feature_lookups_leave_restricted_charts_out() {
    let db = migrated_db("restricted_features").await;
    db.insert_chart(&chart("noaa.000", Some(json!(NOAA))), false)
        .await
        .unwrap();
    db.insert_chart(&chart("licensed.000", Some(json!(LICENSED))), false)
        .await
        .unwrap();
    // Ids interleave, so paging has restricted rows to pass over.
    for i in 0..4 {
        add_feature(&db, "licensed.000", "BOYLAT", &format!("R{i}")).await;
        add_feature(&db, "noaa.000", "BOYLAT", &format!("P{i}")).await;
    }
    add_feature(&db, "licensed.000", "BOYLAT", "SHARED").await;
    add_feature(&db, "noaa.000", "BOYLAT", "SHARED").await;
    add_feature(&db, "noaa.000", "LIGHTS", "P-LIGHT").await;
    add_feature(&db, "licensed.000", "WRECKS", "R-WRECK").await;

    let pages = async |include_restricted: bool| {
        let mut charts = Vec::new();
        let mut start = 0;
        loop {
            let page = db
                .find_layer_positions_page("BOYLAT", start, include_restricted)
                .await
                .unwrap();
            assert_eq!(
                (page.total_unrestricted, page.total_restricted),
                (5, 5),
                "the totals count the layer, on every page, whoever asks"
            );
            if page.items.is_empty() {
                assert_eq!(page.last_id, 0);
                return charts;
            }
            assert!(page.items.iter().all(|i| i.id > start));
            assert_eq!(page.last_id, page.items.last().unwrap().id);
            charts.extend(page.items.into_iter().map(|i| i.chart_name));
            start = page.last_id;
        }
    };
    let public = pages(false).await;
    assert_eq!(public.len(), 5);
    assert!(public.iter().all(|c| c == "noaa.000"));
    let all = pages(true).await;
    assert_eq!(all.len(), 10);
    assert_eq!(all.iter().filter(|c| *c == "licensed.000").count(), 5);

    let wrecks = db
        .find_layer_positions_page("WRECKS", 0, false)
        .await
        .unwrap();
    assert_eq!(
        (
            wrecks.items.len(),
            wrecks.total_unrestricted,
            wrecks.total_restricted
        ),
        (0, 0, 1),
        "a layer only restricted charts have: nothing served, and the total says why"
    );
    let unknown = db
        .find_layer_positions_page("NOSUCH", 0, true)
        .await
        .unwrap();
    assert_eq!(
        (
            unknown.items.len(),
            unknown.total_unrestricted,
            unknown.total_restricted
        ),
        (0, 0, 0)
    );

    assert!(db.find_feature("R-WRECK", false).await.unwrap().is_none());
    assert_eq!(
        db.find_feature("R-WRECK", true)
            .await
            .unwrap()
            .unwrap()
            .chart_name,
        "licensed.000"
    );
    assert_eq!(
        db.find_feature("SHARED", false)
            .await
            .unwrap()
            .unwrap()
            .chart_name,
        "noaa.000",
        "the lowest id among the charts searched, not among all charts"
    );
    assert_eq!(
        db.find_feature("SHARED", true)
            .await
            .unwrap()
            .unwrap()
            .chart_name,
        "licensed.000"
    );
    assert!(db.find_feature("P-LIGHT", false).await.unwrap().is_some());
    drop_database(db).await;
}

/// Paging costs the same wherever the restricted charts' features sit: a request that may not
/// see them never reads them, however long the run of them before its next feature.
#[tokio::test]
async fn paging_jumps_over_runs_of_restricted_features() {
    let db = migrated_db("restricted_paging").await;
    db.insert_chart(&chart("licensed.000", Some(json!(LICENSED))), false)
        .await
        .unwrap();
    db.insert_chart(&chart("other.000", None), false)
        .await
        .unwrap();
    for name in ["early.000", "late.000"] {
        db.insert_chart(&chart(name, Some(json!(NOAA))), false)
            .await
            .unwrap();
    }
    // In id order: a public chart, a long run of two restricted charts, a public chart, more
    // restricted features, and the first public chart again (its range now spans all of it).
    let run = |chart: &'static str, n: usize| {
        let db = db.clone();
        async move {
            let rows: Vec<(String, JsonObject, Vec<u8>)> = (0..n)
                .map(|i| {
                    let props = json!({ "LNAM": format!("{chart}-{i}") });
                    (
                        "BOYLAT".to_owned(),
                        props.as_object().unwrap().clone(),
                        wkb("POINT(0 0)"),
                    )
                })
                .collect();
            let mut install = db.begin_feature_install(chart).await.unwrap();
            for (layer, props, wkb) in &rows {
                install.insert(layer, props, wkb).await.unwrap();
            }
            install.commit().await.unwrap();
        }
    };
    add_feature(&db, "early.000", "BOYLAT", "E0").await;
    add_feature(&db, "early.000", "BOYLAT", "E1").await;
    run("licensed.000", 400).await;
    run("other.000", 400).await;
    for i in 0..7 {
        add_feature(&db, "late.000", "BOYLAT", &format!("L{i}")).await;
    }
    add_feature(&db, "licensed.000", "BOYLAT", "R-after").await;
    add_feature(&db, "early.000", "BOYLAT", "E2").await;
    assert_counts_current(&db, "the interleaved installs").await;

    let pages = async |include_restricted: bool| {
        let (mut lnams, mut start, mut sizes) = (Vec::new(), 0, Vec::new());
        loop {
            let page = db
                .find_layer_positions_page("BOYLAT", start, include_restricted)
                .await
                .unwrap();
            assert_eq!((page.total_unrestricted, page.total_restricted), (10, 801));
            if page.items.is_empty() {
                return (lnams, sizes);
            }
            sizes.push(page.items.len());
            assert!(page.items.windows(2).all(|w| w[0].id < w[1].id));
            assert!(page.items.iter().all(|i| i.id > start));
            lnams.extend(
                page.items
                    .iter()
                    .map(|i| i.props["LNAM"].as_str().unwrap().to_owned()),
            );
            start = page.last_id;
        }
    };
    let (public, sizes) = pages(false).await;
    assert_eq!(
        public,
        ["E0", "E1", "L0", "L1", "L2", "L3", "L4", "L5", "L6", "E2"],
        "every public feature, in id order, across the restricted runs"
    );
    assert_eq!(
        sizes,
        [5, 5],
        "a page is filled across a run, not cut short by it"
    );
    let (all, _) = pages(true).await;
    assert_eq!(all.len(), 811);
    assert_eq!(&all[..3], ["E0", "E1", "licensed.000-0"]);

    // A page that starts in the middle of a restricted run.
    let mid: i64 =
        sqlx::query_scalar("SELECT id FROM features WHERE props->>'LNAM' = 'other.000-200';")
            .fetch_one(db.pool())
            .await
            .unwrap();
    let page = db
        .find_layer_positions_page("BOYLAT", mid, false)
        .await
        .unwrap();
    assert_eq!(page.items[0].props["LNAM"], "L0");
    drop_database(db).await;
}

#[tokio::test]
async fn layer_counts_follow_every_write() {
    let db = migrated_db("restricted_counts").await;
    let a = chart("a.000", Some(json!(NOAA)));
    let b = chart("b.000", Some(json!(LICENSED)));

    install(
        &db,
        &a,
        &[("BOYLAT", "A1"), ("BOYLAT", "A2"), ("LIGHTS", "A3")],
    )
    .await;
    install(&db, &b, &[("BOYLAT", "B1"), ("WRECKS", "B2")]).await;
    assert_eq!(
        assert_counts_current(&db, "two installs").await,
        [
            ("a.000".into(), "BOYLAT".into(), 2),
            ("a.000".into(), "LIGHTS".into(), 1),
            ("b.000".into(), "BOYLAT".into(), 1),
            ("b.000".into(), "WRECKS".into(), 1),
        ]
    );

    install(&db, &a, &[("BOYLAT", "A1")]).await;
    assert_eq!(
        assert_counts_current(&db, "a second install with fewer layers").await[0],
        ("a.000".into(), "BOYLAT".into(), 1)
    );
    assert_eq!(
        assert_counts_current(&db, "a second install with fewer layers")
            .await
            .len(),
        3,
        "the layer the chart no longer has is gone"
    );

    let mut aborted = db.begin_feature_install("a.000").await.unwrap();
    let props = json!({ "LNAM": "A9" }).as_object().unwrap().clone();
    aborted
        .insert("LIGHTS", &props, &wkb("POINT(0 0)"))
        .await
        .unwrap();
    drop(aborted);
    assert_eq!(
        assert_counts_current(&db, "an install that was rolled back")
            .await
            .len(),
        3
    );

    let existing = db.find_chart("a.000").await.unwrap().unwrap();
    let collection: GeoJson = serde_json::from_value(json!({
        "type": "FeatureCollection",
        "features": [
            { "type": "Feature", "properties": {}, "geometry": { "type": "Point", "coordinates": [0, 0] } },
            { "type": "Feature", "properties": {}, "geometry": { "type": "Point", "coordinates": [1, 1] } },
        ],
    }))
    .unwrap();
    let inserted = db
        .geojson_insert(&FeatureInsert {
            layer_name: "LNDARE".into(),
            chart: existing,
            geo: collection,
        })
        .await
        .unwrap();
    assert_eq!(inserted, 2);
    assert!(
        assert_counts_current(&db, "a GeoJSON insert")
            .await
            .contains(&("a.000".into(), "LNDARE".into(), 2))
    );

    add_feature(&db, "b.000", "BOYLAT", "B3").await;
    assert_counts_current(&db, "a single feature insert").await;

    db.delete_chart("b.000", None).await.unwrap();
    let after_delete = assert_counts_current(&db, "a chart delete").await;
    assert!(after_delete.iter().all(|(chart, _, _)| chart == "a.000"));

    db.insert_chart(&a, true).await.unwrap();
    assert!(
        assert_counts_current(&db, "a chart row replaced without its features")
            .await
            .is_empty()
    );

    install(&db, &a, &[("BOYLAT", "A1")]).await;
    db.truncate_all().await.unwrap();
    assert!(assert_counts_current(&db, "a nuke").await.is_empty());
    drop_database(db).await;
}
