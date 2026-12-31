//! Feature rows: the feature routes' queries, the TOPMAR association lookup and the feature
//! insert ingest uses.
//!
//! Ingest installs a chart in one [`ChartInstall`] transaction, its row and its features
//! together, which is not retried and whose features are counted only once committed;
//! [`Db::install_chart`] is the same for a chart whose features are already read. Fixtures: `db/lnam_refs.json` and, after ingest, `s57/*/db_state.json`.

use njord_model::{
    Chart, ChartInsert, FeatureRecord, JsonObject, LayerQueryResult, LayerQueryResultPage,
};
use serde_json::Value;
use sqlx::postgres::{PgConnection, Postgres};
use sqlx::{Row, Transaction};

use crate::charts::{lnam, write_chart};
use crate::{Db, Error, Result};

/// The `MINZ` prop when it reads as an `i32` (an integer number, or a string holding one), else 0.
pub fn min_z(props: &JsonObject) -> i32 {
    int_prop(props, "MINZ").unwrap_or(0)
}

/// `MAXZ` read like [`min_z`], else 32 (the column default, 22, is never used).
pub fn max_z(props: &JsonObject) -> i32 {
    int_prop(props, "MAXZ").unwrap_or(32)
}

fn int_prop(props: &JsonObject, key: &str) -> Option<i32> {
    match props.get(key)? {
        Value::Number(n) => n.as_i64().and_then(|i| i32::try_from(i).ok()),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

/// The `LNAM_REFS` array as mirrored into `features.lnam_refs`.
///
/// The GIN index behind the TOPMAR association covers that column. Strings are kept as their
/// text and other scalars as their JSON form (`null` becomes `"null"`); nested arrays and
/// objects are dropped. Empty (stored as `{}`, not NULL) when `LNAM_REFS` is missing or not an
/// array.
pub fn lnam_refs(props: &JsonObject) -> Vec<String> {
    match props.get("LNAM_REFS") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|v| match v {
                Value::String(s) => Some(s.clone()),
                Value::Array(_) | Value::Object(_) => None,
                other => Some(other.to_string()),
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Inserts one feature of `chart_name`, geometry forced 2D in EPSG:4326,
/// `z_min`/`z_max` from [`min_z`]/[`max_z`], `lnam_refs` from [`lnam_refs`]. The rows written.
async fn insert_feature(
    conn: &mut PgConnection,
    layer: &str,
    chart_name: &str,
    wkb: &[u8],
    props: &JsonObject,
) -> Result<u64> {
    Ok(sqlx::query(
        "INSERT INTO features (layer, geom, props, chart_name, z_min, z_max, lnam_refs)
         VALUES ($1, st_force2d(st_setsrid(st_geomfromwkb($2), 4326)), $3, $4, $5, $6, $7);",
    )
    .bind(layer)
    .bind(wkb)
    .bind(sqlx::types::Json(props))
    .bind(chart_name)
    .bind(min_z(props))
    .bind(max_z(props))
    .bind(lnam_refs(props))
    .execute(&mut *conn)
    .await?
    .rows_affected())
}

/// Rewrites `chart_layer_counts` for `chart_name` from its rows in `features`: one row per layer
/// the chart has, holding the number of its features in that layer and the smallest and largest
/// of their ids.
///
/// `chart_layer_counts` is what [`Db::find_layer_positions_page`] reads a layer's totals from,
/// because counting a large layer from `features` takes seconds, and what lets it page past the
/// features of charts a request may not see without reading them. Every path that inserts
/// features calls this for the chart it wrote to, on the same connection; a chart's rows are
/// removed with the chart row by the table's `ON DELETE CASCADE`.
///
/// The table never decides what a request may see: the page query filters on
/// `charts.restricted` itself. A row that is out of date can misreport a total or hide a feature
/// from a page, and cannot expose one.
pub(crate) async fn recount_chart_layers(conn: &mut PgConnection, chart_name: &str) -> Result<()> {
    sqlx::query("DELETE FROM chart_layer_counts WHERE chart_name = $1;")
        .bind(chart_name)
        .execute(&mut *conn)
        .await?;
    sqlx::query(
        "INSERT INTO chart_layer_counts (chart_name, layer, features, min_id, max_id)
         SELECT chart_name, layer, count(*), min(id), max(id) FROM features
         WHERE chart_name = $1 GROUP BY chart_name, layer;",
    )
    .bind(chart_name)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Features per page of [`Db::find_layer_positions_page`].
const LAYER_PAGE_SIZE: usize = 5;

/// The runs of ids that hold every feature `ranges` describe: the union of the `(min_id, max_id)`
/// intervals, as disjoint intervals in ascending order.
///
/// A layer's features in the charts a request may see lie inside these windows, so a scan of the
/// layer in id order can jump from one window to the next instead of reading the features of
/// other charts in between.
fn id_windows(mut ranges: Vec<(i64, i64)>) -> Vec<(i64, i64)> {
    ranges.sort_unstable();
    let mut windows: Vec<(i64, i64)> = Vec::new();
    for (lo, hi) in ranges {
        match windows.last_mut() {
            Some(last) if lo <= last.1 => last.1 = last.1.max(hi),
            _ => windows.push((lo, hi)),
        }
    }
    windows
}

/// The install of one chart, its row and its features, in one transaction.
///
/// Until [`commit`](ChartInstall::commit) everyone else sees the chart it replaces, whole, or no
/// chart. Dropping it uncommitted rolls all of it back, so an install that fails, is aborted or
/// is killed never leaves a chart without features. Such a chart would claim its coverage in the
/// tiles and hide the smaller-scale charts below it. Start one with [`Db::begin_chart_install`].
pub struct ChartInstall {
    tx: Transaction<'static, Postgres>,
    chart: Chart,
    before: Option<i64>,
    inserted: u64,
    failed: bool,
}

impl ChartInstall {
    /// The chart row being installed, with no layers and zero features.
    pub fn chart(&self) -> &Chart {
        &self.chart
    }

    /// The feature count of the chart this install replaces, `None` when it replaces none.
    pub fn before(&self) -> Option<i64> {
        self.before
    }

    /// Features inserted so far; nothing is visible to others until [`commit`](Self::commit).
    pub fn inserted(&self) -> u64 {
        self.inserted
    }

    /// Inserts one feature and returns the rows written.
    ///
    /// `wkb` is the repaired (made valid) geometry and `props` its GDAL-mapped properties. A
    /// failure is final: PostgreSQL aborts the transaction, and [`commit`](Self::commit) then
    /// rolls back and fails.
    ///
    /// # Errors
    ///
    /// [`Error::Sql`] when the insert fails, e.g. for bytes that are not WKB.
    pub async fn insert(&mut self, layer: &str, props: &JsonObject, wkb: &[u8]) -> Result<u64> {
        let inserted = insert_feature(&mut self.tx, layer, &self.chart.name, wkb, props).await;
        let n = inserted.inspect_err(|_| self.failed = true)?;
        self.inserted += n;
        Ok(n)
    }

    /// Records `event` in this transaction, so it commits or rolls back with the chart.
    ///
    /// # Errors
    ///
    /// [`Error::Sql`] when the insert fails; the transaction is then aborted like a failed
    /// [`insert`](Self::insert).
    pub async fn record(&mut self, event: &crate::NewChangeEvent) -> Result<i64> {
        crate::record_change_event(&mut self.tx, event)
            .await
            .inspect_err(|_| self.failed = true)
    }

    /// Commits the chart and returns the number of features installed: the count ingest reports.
    ///
    /// The chart's `chart_layer_counts` rows are rewritten in the same transaction, so the layer
    /// totals change with the features or not at all.
    ///
    /// # Errors
    ///
    /// [`Error::Aborted`] after a failed [`insert`](Self::insert), when nothing is committed
    /// (PostgreSQL answers `COMMIT` of an aborted transaction with a rollback, not an error), and
    /// [`Error::Sql`] when the recount, the commit or the rollback itself fails.
    pub async fn commit(mut self) -> Result<u64> {
        if self.failed {
            self.tx.rollback().await?;
            return Err(Error::Aborted(self.chart.name));
        }
        recount_chart_layers(&mut self.tx, &self.chart.name).await?;
        self.tx.commit().await?;
        Ok(self.inserted)
    }

    /// Rolls everything back: the chart this install would have replaced stays as it was.
    ///
    /// # Errors
    ///
    /// [`Error::Sql`] when the rollback fails.
    pub async fn rollback(self) -> Result<()> {
        Ok(self.tx.rollback().await?)
    }
}

/// A chart written by [`Db::install_chart`].
#[derive(Clone, Debug, PartialEq)]
pub struct InstalledChart {
    /// The chart row as written.
    pub chart: Chart,
    /// The features committed.
    pub feature_count: u64,
}

impl Db {
    /// Starts the install of `insert`, replacing the chart of the same name and its features.
    ///
    /// Installs of the same chart take turns: a second one waits here until the first ends.
    ///
    /// # Errors
    ///
    /// [`Error::Connection`] when no connection could be acquired, and any error of
    /// [`insert_chart`](Db::insert_chart) for a row that cannot be written. Nothing has changed
    /// then.
    pub async fn begin_chart_install(&self, insert: &ChartInsert) -> Result<ChartInstall> {
        let mut tx = self.begin().await?;
        let (chart, before) =
            write_chart(&mut tx, insert, true, self.unrestricted_producers()).await?;
        Ok(ChartInstall {
            tx,
            chart,
            before,
            inserted: 0,
            failed: false,
        })
    }

    /// Installs one read cell: its chart row and its features, in one [`ChartInstall`].
    ///
    /// Features without a geometry are the caller's to skip; only made-valid geometries are
    /// passed in.
    ///
    /// # Errors
    ///
    /// Any error of [`begin_chart_install`](Db::begin_chart_install), [`ChartInstall::insert`] or
    /// [`ChartInstall::commit`]. The chart of the same name, if there was one, is unchanged then.
    pub async fn install_chart<'a>(
        &self,
        insert: &ChartInsert,
        features: impl IntoIterator<Item = (&'a str, &'a JsonObject, &'a [u8])>,
    ) -> Result<InstalledChart> {
        let mut install = self.begin_chart_install(insert).await?;
        for (layer, props, wkb) in features {
            install.insert(layer, props, wkb).await?;
        }
        let chart = install.chart().clone();
        let feature_count = install.commit().await?;
        Ok(InstalledChart {
            chart,
            feature_count,
        })
    }

    /// Inserts one feature on its own (autocommitted), rewrites the chart's
    /// `chart_layer_counts` rows and returns the rows written.
    ///
    /// # Errors
    ///
    /// [`Error::Connection`] when no connection could be acquired, [`Error::Sql`] when the
    /// insert or the recount fails.
    pub async fn insert_feature(
        &self,
        layer: &str,
        chart_name: &str,
        wkb: &[u8],
        props: &JsonObject,
    ) -> Result<u64> {
        let mut conn = self.conn().await?;
        let inserted = insert_feature(&mut conn, layer, chart_name, wkb, props).await?;
        recount_chart_layers(&mut conn, chart_name).await?;
        Ok(inserted)
    }

    /// The next 5 features of `layer` after `start_id` (`GET /v1/feature/layer/{layer}`), and
    /// the layer's two totals.
    ///
    /// Features with `id > start_id` are served in id order, at their centroid, with their
    /// chart's zoom. `last_id` is the largest id served (0 for an empty page). A TOPMAR gets
    /// `_PTFM` (`FLOATING` when anything references it, else `RIGID`) and `_ASOC` (the
    /// referencing layers) appended to its props, as the TOPMAR symbology does.
    ///
    /// The features of restricted charts are served only with `include_restricted`, and paging
    /// passes over them otherwise. The totals do not depend on it: `total_unrestricted` and
    /// `total_restricted` count the whole layer's features in unrestricted and in restricted
    /// charts.
    ///
    /// Both come from `chart_layer_counts`, which holds each chart's count and id range in the
    /// layer. The ranges are why a page costs the same wherever it starts: a layer is read only
    /// inside the id ranges of the charts the request may see, so the features of other charts,
    /// however many lie between two served features, are never read. A feature whose chart has no
    /// current row there is not served; every write of features keeps the rows current.
    ///
    /// # Errors
    ///
    /// [`Error::Connection`] when no connection could be acquired, [`Error::Sql`] when a
    /// statement fails, and [`Error::Json`] when a row's props are not a JSON object.
    pub async fn find_layer_positions_page(
        &self,
        layer: &str,
        start_id: i64,
        include_restricted: bool,
    ) -> Result<LayerQueryResultPage> {
        let mut conn = self.conn().await?;
        // One row per chart that has the layer: where its features are, and how many.
        let charts = sqlx::query(
            "SELECT charts.restricted, c.features, c.min_id, c.max_id
             FROM chart_layer_counts c JOIN charts ON c.chart_name = charts.name
             WHERE c.layer = $1;",
        )
        .bind(layer)
        .fetch_all(&mut *conn)
        .await?;
        let (mut total_unrestricted, mut total_restricted) = (0i64, 0i64);
        let mut visible = Vec::new();
        for chart in &charts {
            let restricted: bool = chart.try_get(0)?;
            let features: i64 = chart.try_get(1)?;
            if restricted {
                total_restricted += features;
            } else {
                total_unrestricted += features;
            }
            let (min_id, max_id): (i64, i64) = (chart.try_get(2)?, chart.try_get(3)?);
            if (include_restricted || !restricted) && max_id > start_id {
                visible.push((min_id, max_id));
            }
        }
        // Read the layer in id order one window at a time. Between two windows lie only the
        // features of charts this request may not see, which can be millions of rows; inside
        // one, the filter on `charts.restricted` still decides every row.
        let mut rows = Vec::new();
        for (lo, hi) in id_windows(visible) {
            let need = LAYER_PAGE_SIZE - rows.len();
            if need == 0 {
                break;
            }
            let found = sqlx::query(
                "SELECT features.id, ST_X(ST_Centroid(geom)), ST_Y(ST_Centroid(geom)),
                        ST_GeometryType(geom), props, charts.name, charts.zoom
                 FROM features JOIN charts ON features.chart_name = charts.name
                 WHERE features.layer = $1 AND features.id >= $2 AND features.id <= $3
                   AND (NOT charts.restricted OR $4)
                 ORDER BY features.id LIMIT $5;",
            )
            .bind(layer)
            .bind(lo.max(start_id + 1))
            .bind(hi)
            .bind(include_restricted)
            .bind(need as i64)
            .fetch_all(&mut *conn)
            .await?;
            rows.extend(found);
        }
        let mut last_id = 0;
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            let id: i64 = row.try_get(0)?;
            last_id = last_id.max(id);
            let x: Option<f64> = row.try_get(1)?;
            let y: Option<f64> = row.try_get(2)?;
            let geom_type: String = row.try_get(3)?;
            let props: Value = row.try_get(4)?;
            let mut props: JsonObject = serde_json::from_value(props)?;
            if layer == "TOPMAR" {
                let assoc = match lnam(&props) {
                    Some(l) => associated_layer_names(&mut conn, &l).await?,
                    None => Vec::new(),
                };
                let platform = if assoc.is_empty() {
                    "RIGID"
                } else {
                    "FLOATING"
                };
                props.insert("_PTFM".into(), platform.into());
                props.insert("_ASOC".into(), assoc.into());
            }
            let zoom: i32 = row.try_get(6)?;
            items.push(LayerQueryResult {
                id,
                lat: y.unwrap_or(0.0),
                lng: x.unwrap_or(0.0),
                zoom: zoom as f32,
                props,
                chart_name: row.try_get(5)?,
                geom_type: geom_type.replace("ST_", ""),
            });
        }
        Ok(LayerQueryResultPage {
            last_id,
            items,
            total_unrestricted,
            total_restricted,
        })
    }

    /// The distinct layers (sorted) of the features whose `lnam_refs` contain `lnam`.
    ///
    /// The query goes through the GIN index (`@>`, not `= ANY`).
    ///
    /// # Errors
    ///
    /// [`Error::Connection`] when no connection could be acquired, [`Error::Sql`] when the query
    /// fails.
    pub async fn find_associated_layer_names(&self, lnam: &str) -> Result<Vec<String>> {
        let mut conn = self.conn().await?;
        associated_layer_names(&mut conn, lnam).await
    }

    /// The feature with `props.LNAM = lnam` (`GET /v1/feature/lnam/{lnam}`).
    ///
    /// A restricted chart's feature is found only with `include_restricted`. When several of the
    /// charts searched carry the LNAM, the lowest id wins.
    ///
    /// The zooms are swapped on the wire: `zoom_max` holds `z_min` and `zoom_min` holds `z_max`,
    /// as the golden `api_04_charts/feature_lnam` records (`"zoomMin": 32, "zoomMax": 13`) and
    /// existing clients read them.
    ///
    /// # Errors
    ///
    /// [`Error::Connection`] when no connection could be acquired, [`Error::Sql`] when the query
    /// fails, and [`Error::Json`] when the row does not decode.
    pub async fn find_feature(
        &self,
        lnam: &str,
        include_restricted: bool,
    ) -> Result<Option<FeatureRecord>> {
        let mut conn = self.conn().await?;
        let row = sqlx::query(
            "SELECT features.id, layer, ST_AsGeoJSON(geom), props, chart_name, z_min, z_max
             FROM features JOIN charts ON features.chart_name = charts.name
             WHERE props->>'LNAM' = $1 AND (NOT charts.restricted OR $2)
             ORDER BY features.id LIMIT 1;",
        )
        .bind(lnam)
        .bind(include_restricted)
        .fetch_optional(&mut *conn)
        .await?;
        let Some(row) = row else { return Ok(None) };
        let geom: String = row.try_get(2)?;
        let props: Value = row.try_get(3)?;
        Ok(Some(FeatureRecord {
            id: row.try_get(0)?,
            layer: row.try_get(1)?,
            geom: serde_json::from_str(&geom)?,
            props: serde_json::from_value(props)?,
            chart_name: row.try_get(4)?,
            zoom_max: row.try_get(5)?,
            zoom_min: row.try_get(6)?,
        }))
    }
}

async fn associated_layer_names(conn: &mut PgConnection, lnam: &str) -> Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT DISTINCT layer FROM features WHERE lnam_refs @> ARRAY[$1::varchar] ORDER BY layer;",
    )
    .bind(lnam)
    .fetch_all(&mut *conn)
    .await?)
}

#[cfg(test)]
mod tests {
    use super::id_windows;

    #[test]
    fn id_windows_are_the_union_of_the_ranges() {
        assert!(id_windows(Vec::new()).is_empty());
        assert_eq!(id_windows(vec![(5, 9)]), [(5, 9)]);
        assert_eq!(
            id_windows(vec![(20, 30), (1, 4), (3, 8), (8, 9), (25, 26), (40, 40)]),
            [(1, 9), (20, 30), (40, 40)],
            "overlapping and touching ranges merge; a range inside another adds nothing"
        );
        assert_eq!(
            id_windows(vec![(1, 2), (3, 4)]),
            [(1, 2), (3, 4)],
            "adjacent ids are separate windows, which costs one more bounded scan"
        );
    }
}
