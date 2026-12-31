//! What the routing grid is drawn from: the unrestricted charts and the objects in an area.
//!
//! Restricted charts are left out by every query here. The grid is one product for everybody, and
//! a route drawn around a depth tells that depth.

use geo_types::Geometry;
use njord_model::JsonObject;
use sqlx::Row;

use crate::geometry::from_wkb;
use crate::{Db, Result};

/// An unrestricted chart, by what decides whether the grid has to be drawn again.
#[derive(Clone, Debug, PartialEq)]
pub struct RoutingChart {
    pub name: String,
    pub scale: i32,
    /// `ingested_at` in microseconds since the epoch: it moves whenever the chart is written.
    pub ingested_micros: i64,
    /// The box of the coverage, `[west, south, east, north]` in degrees.
    pub bounds: [f64; 4],
}

/// An object of an unrestricted chart.
#[derive(Clone, Debug)]
pub struct RoutingObject {
    pub chart_name: String,
    pub layer: String,
    /// The part of the geometry in the box that was asked for.
    pub geometry: Geometry,
    /// The attributes that were asked for, those that the object has.
    pub props: JsonObject,
}

impl Db {
    /// The unrestricted charts, by name.
    ///
    /// # Errors
    ///
    /// [`Error::Connection`](crate::Error::Connection) when no connection could be acquired, [`Error::Sql`](crate::Error::Sql) when a statement
    /// fails.
    pub async fn find_routing_charts(&self) -> Result<Vec<RoutingChart>> {
        let mut conn = self.conn().await?;
        let rows = sqlx::query(
            "SELECT name, scale, (extract(epoch FROM ingested_at) * 1000000)::bigint,
                    ST_XMin(covr), ST_YMin(covr), ST_XMax(covr), ST_YMax(covr)
             FROM charts
             WHERE NOT restricted AND NOT ST_IsEmpty(covr)
             ORDER BY name;",
        )
        .fetch_all(&mut *conn)
        .await?;
        rows.iter()
            .map(|row| {
                Ok(RoutingChart {
                    name: row.try_get(0)?,
                    scale: row.try_get(1)?,
                    ingested_micros: row.try_get(2)?,
                    bounds: [
                        row.try_get(3)?,
                        row.try_get(4)?,
                        row.try_get(5)?,
                        row.try_get(6)?,
                    ],
                })
            })
            .collect()
    }

    /// The name, compilation scale and coverage of the unrestricted charts whose coverage touches
    /// `bounds` (`[west, south, east, north]` in degrees), by name.
    ///
    /// # Errors
    ///
    /// As [`find_routing_charts`](Self::find_routing_charts), and [`Error::Geometry`](crate::Error::Geometry) for a stored
    /// coverage that cannot be read.
    pub async fn find_routing_coverages(
        &self,
        bounds: [f64; 4],
    ) -> Result<Vec<(String, i32, Geometry)>> {
        let mut conn = self.conn().await?;
        let rows = sqlx::query(
            "SELECT name, scale, ST_AsBinary(covr)
             FROM charts
             WHERE NOT restricted AND covr && ST_MakeEnvelope($1, $2, $3, $4, 4326)
               AND NOT ST_IsEmpty(covr)
             ORDER BY name;",
        )
        .bind(bounds[0])
        .bind(bounds[1])
        .bind(bounds[2])
        .bind(bounds[3])
        .fetch_all(&mut *conn)
        .await?;
        rows.iter()
            .map(|row| {
                let covr: Vec<u8> = row.try_get(2)?;
                Ok((row.try_get(0)?, row.try_get(1)?, from_wkb(&covr)?))
            })
            .collect()
    }

    /// The objects of `layers` in `bounds`, of the unrestricted charts of compilation scale
    /// 1:`least_scale` or smaller scale, cut off at the box and with only the `attributes` named.
    ///
    /// The scale at which a chart display hides an object plays no part: a rock that is not drawn
    /// is still there.
    ///
    /// # Errors
    ///
    /// As [`find_routing_coverages`](Self::find_routing_coverages), and [`Error::Sql`](crate::Error::Sql) too for
    /// attributes that are not a JSON object.
    pub async fn find_routing_objects(
        &self,
        bounds: [f64; 4],
        least_scale: i32,
        layers: &[&str],
        attributes: &[&str],
    ) -> Result<Vec<RoutingObject>> {
        let mut conn = self.conn().await?;
        let rows = sqlx::query(
            "SELECT chart_name, layer, ST_AsBinary(part), props FROM (
                 SELECT f.chart_name, f.layer,
                        ST_ClipByBox2D(f.geom, ST_MakeEnvelope($1, $2, $3, $4, 4326)) AS part,
                        (SELECT coalesce(jsonb_object_agg(p.key, p.value), '{}'::jsonb)
                         FROM jsonb_each(f.props) p WHERE p.key = ANY($7)) AS props
                 FROM features f JOIN charts c ON c.name = f.chart_name
                 WHERE f.geom && ST_MakeEnvelope($1, $2, $3, $4, 4326)
                   AND f.layer = ANY($6) AND c.scale >= $5 AND NOT c.restricted
             ) objects
             WHERE NOT ST_IsEmpty(part);",
        )
        .bind(bounds[0])
        .bind(bounds[1])
        .bind(bounds[2])
        .bind(bounds[3])
        .bind(least_scale)
        .bind(layers)
        .bind(attributes)
        .fetch_all(&mut *conn)
        .await?;
        rows.iter()
            .map(|row| {
                let part: Vec<u8> = row.try_get(2)?;
                let props: sqlx::types::Json<JsonObject> = row.try_get(3)?;
                Ok(RoutingObject {
                    chart_name: row.try_get(0)?,
                    layer: row.try_get(1)?,
                    geometry: from_wkb(&part)?,
                    props: props.0,
                })
            })
            .collect()
    }
}
