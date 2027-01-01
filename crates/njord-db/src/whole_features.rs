//! Features read whole, or far beyond a tile, for a rule that has to see more of an object than the part it draws.

use geo_types::Rect;
use sqlx::Row;
use sqlx::postgres::PgRow;

use crate::geometry::from_wkb;
use crate::{ChartFeature, Db, Result};

/// A feature with its geometry as a query for whole features returns it.
#[derive(Clone, Debug, PartialEq)]
pub struct WholeFeature {
    /// `features.id`.
    pub id: i64,
    /// The chart the feature is from.
    pub chart: String,
    /// The feature. The names of associated layers are not read.
    pub feature: ChartFeature,
}

/// What [`Db::find_whole_features`] looks for.
#[derive(Clone, Copy, Debug)]
pub struct WholeFeatureQuery<'a> {
    /// The S-57 object classes.
    pub layers: &'a [&'a str],
    /// The zoom at which the features and their charts are drawn.
    pub zoom: i32,
    /// Whether features of restricted charts are among them.
    pub include_restricted: bool,
}

/// A danger to navigation, for a rule that keeps texts off it.
#[derive(Clone, Debug, PartialEq)]
pub struct Danger {
    /// The chart it is from.
    pub chart: String,
    /// Its S-57 class.
    pub layer: String,
    /// WGS-84.
    pub bounds: Rect,
}

impl Db {
    /// The features of `query` that reach into `window` (WGS-84), in id order. Of the soundings (SOUNDG) among them only
    /// those of at most `deepest` meters.
    ///
    /// # Errors
    ///
    /// [`Error::Connection`](crate::Error::Connection) when no connection could be acquired and
    /// [`Error::Sql`](crate::Error::Sql) when the statement fails.
    pub async fn find_dangers(
        &self,
        window: Rect,
        query: WholeFeatureQuery<'_>,
        deepest: f64,
    ) -> Result<Vec<Danger>> {
        let mut conn = self.conn().await?;
        let rows = sqlx::query(
            "SELECT f.chart_name, f.layer,
                    st_xmin(f.geom), st_ymin(f.geom), st_xmax(f.geom), st_ymax(f.geom)
             FROM features f JOIN charts c ON c.name = f.chart_name
             WHERE f.geom && st_makeenvelope($1, $2, $3, $4, 4326)
               AND f.layer = ANY($5) AND $6 >= f.z_min AND $6 <= f.z_max
               AND (f.layer <> 'SOUNDG' OR (f.props->>'METERS')::float8 <= $8)
               AND c.zoom >= 0 AND c.zoom <= $6 AND ($7 OR NOT c.restricted)
             ORDER BY f.id;",
        )
        .bind(window.min().x)
        .bind(window.min().y)
        .bind(window.max().x)
        .bind(window.max().y)
        .bind(query.layers)
        .bind(query.zoom)
        .bind(query.include_restricted)
        .bind(deepest)
        // As for the named features.
        .persistent(false)
        .fetch_all(&mut *conn)
        .await?;
        rows.iter()
            .map(|row| {
                let at = |i| row.try_get::<f64, _>(i);
                Ok(Danger {
                    chart: row.try_get(0)?,
                    layer: row.try_get(1)?,
                    bounds: Rect::new((at(2)?, at(3)?), (at(4)?, at(5)?)),
                })
            })
            .collect()
    }

    /// The lines and areas that meet one of `boxes` (WGS-84) and are drawn at the zoom of `query`, in id order,
    /// without those whose id is in `known`.
    ///
    /// A chart draws its features from its own zoom on. No `boxes` is an empty answer without a query.
    ///
    /// # Errors
    ///
    /// [`Error::Connection`](crate::Error::Connection) when no connection could be acquired,
    /// [`Error::Sql`](crate::Error::Sql) when the statement fails, and
    /// [`Error::Json`](crate::Error::Json) when a row does not decode.
    pub async fn find_whole_features(
        &self,
        boxes: &[Rect],
        query: WholeFeatureQuery<'_>,
        known: &[i64],
    ) -> Result<Vec<WholeFeature>> {
        if boxes.is_empty() {
            return Ok(Vec::new());
        }
        let side = |of: fn(&Rect) -> f64| boxes.iter().map(of).collect::<Vec<f64>>();
        let mut conn = self.conn().await?;
        let rows = sqlx::query(
            // The index of the layers is read once, for the bounds of all boxes, and not for each of them.
            "WITH b AS (
                 SELECT st_makeenvelope(west, south, east, north, 4326) AS box
                 FROM unnest($1::float8[], $2::float8[], $3::float8[], $4::float8[])
                          AS u(west, south, east, north)
             ), near AS MATERIALIZED (
                 SELECT g.id, g.geom
                 FROM features g
                 WHERE g.geom && (SELECT st_setsrid(st_extent(box)::geometry, 4326) FROM b)
                   AND g.layer = ANY($5) AND $6 >= g.z_min AND $6 <= g.z_max AND g.id <> ALL($8)
             )
             SELECT f.id, f.chart_name, st_asbinary(f.geom), f.props, f.layer
             FROM features f JOIN charts c ON c.name = f.chart_name
             WHERE f.id IN (SELECT n.id FROM near n JOIN b ON st_intersects(n.geom, b.box))
               AND st_dimension(f.geom) > 0
               AND c.zoom >= 0 AND c.zoom <= $6 AND ($7 OR NOT c.restricted)
             ORDER BY f.id;",
        )
        .bind(side(|b| b.min().x))
        .bind(side(|b| b.min().y))
        .bind(side(|b| b.max().x))
        .bind(side(|b| b.max().y))
        .bind(query.layers)
        .bind(query.zoom)
        .bind(query.include_restricted)
        .bind(known)
        .fetch_all(&mut *conn)
        .await?;
        rows.iter().map(feature).collect()
    }

    /// The features of `charts` that reach into `window` (WGS-84), are drawn at `zoom` and have one of `names`, in id
    /// order.
    ///
    /// `names` are values of `OBJNAM` in lower case and without spaces and punctuation, all of ASCII only, and
    /// match every way to write them. Whether a chart is restricted is not looked at: the caller names the charts.
    ///
    /// # Errors
    ///
    /// [`Error::Connection`](crate::Error::Connection) when no connection could be acquired,
    /// [`Error::Sql`](crate::Error::Sql) when the statement fails, and
    /// [`Error::Json`](crate::Error::Json) when a row does not decode.
    pub async fn find_named_features(
        &self,
        window: Rect,
        charts: &[&str],
        layers: &[&str],
        names: &[&str],
        zoom: i32,
    ) -> Result<Vec<WholeFeature>> {
        let mut conn = self.conn().await?;
        let rows = sqlx::query(
            // The C collation lowers ASCII alone.
            r##"SELECT id, chart_name, st_asbinary(geom), props, layer
             FROM features
             WHERE geom && st_makeenvelope($1, $2, $3, $4, 4326)
               AND layer = ANY($5) AND chart_name = ANY($6) AND $7 >= z_min AND $7 <= z_max
               AND translate(lower((props->>'OBJNAM') COLLATE "C"),
                             ' !"#$%&''()*+,-./:;<=>?@[\]^_`{|}~', '') = ANY($8)
             ORDER BY id;"##,
        )
        .bind(window.min().x)
        .bind(window.min().y)
        .bind(window.max().x)
        .bind(window.max().y)
        .bind(layers)
        .bind(charts)
        .bind(zoom)
        .bind(names)
        // A plan that is made for any window reads all that is in it, whatever its layer.
        .persistent(false)
        .fetch_all(&mut *conn)
        .await?;
        rows.iter().map(feature).collect()
    }
}

/// Decodes id, chart, geometry, props and layer.
fn feature(row: &PgRow) -> Result<WholeFeature> {
    let wkb: Vec<u8> = row.try_get(2)?;
    let props: serde_json::Value = row.try_get(3)?;
    Ok(WholeFeature {
        id: row.try_get(0)?,
        chart: row.try_get(1)?,
        feature: ChartFeature {
            layer: row.try_get(4)?,
            props: serde_json::from_value(props)?,
            geometry: from_wkb(&wkb).ok(),
            associated_layer_names: Vec::new(),
            below_scale: false,
        },
    })
}
