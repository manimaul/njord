//! `POST /v1/route`: the automatic route search of `njord-router`.

use serde::{Deserialize, Serialize};

/// A WGS 84 position in degrees.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RoutePosition {
    pub latitude: f64,
    pub longitude: f64,
}

/// The body of `POST /v1/route`: where to go, and the vessel that goes there.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RouteRequest {
    pub start: RoutePosition,
    pub end: RoutePosition,
    /// The vessel's draft in meters. The search adds a margin under the keel to it. Absent, the
    /// search looks for water charted at least 5 m deep.
    #[serde(default)]
    pub draft: Option<f64>,
    /// The vessel's height above the water in meters, to which the search adds a margin. Absent,
    /// bridges and overhead cables are ignored.
    #[serde(default)]
    pub height: Option<f64>,
}

/// The answer of `POST /v1/route`: one to three clearly different routes, the cheapest first.
///
/// They differ in where they go, for example either side of an island. The caller picks one, by
/// the time it takes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RouteResponse {
    pub routes: Vec<RouteCandidate>,
}

/// One route of a [`RouteResponse`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct RouteCandidate {
    /// The route's points. The first and the last are the requested positions exactly, which may
    /// lie up to 250 m from the water the search started and ended in.
    pub points: Vec<RoutePosition>,
    /// The length along the points, in meters.
    pub distance_meters: f64,
    /// The route's cost relative to the cheapest one's, which is 1.
    pub relative_cost: f64,
    /// How much of the route lies inside a traffic lane or a separation zone, in meters.
    pub lane_meters: f64,
    /// How much of the route, in meters, lies in water that may be too shallow for the vessel: the
    /// charted range of depths begins below what it needs, or a hazard is close by. Such water, and uncharted water, is used
    /// only where there is no better way, and the user should be told to check it.
    pub doubtful_meters: f64,
    /// How much of the route, in meters, lies where no chart gives a depth.
    pub uncharted_meters: f64,
    /// The least charted depth along the route in meters, at chart datum. `null` when no part of it
    /// has one.
    pub shallowest_meters: Option<f64>,
    /// The least charted overhead clearance along the route in meters, `null` when nothing charted
    /// crosses over it. 0 stands for a structure charted without its clearance.
    pub lowest_overhead_meters: Option<f64>,
}

/// Why `POST /v1/route` has no route to answer with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum RouteErrorCode {
    /// The body is not a [`RouteRequest`], or a value in it is out of range.
    InvalidRequest,
    /// The positions are more than 500 nautical miles apart, or on both sides of the
    /// antimeridian.
    TooFar,
    /// There is no water the vessel can use within 250 m of the start.
    StartNotNavigable,
    /// There is no water the vessel can use within 250 m of the end.
    EndNotNavigable,
    /// Land, water a large scale chart shows to be too shallow, a hazard, a clearance or an area that
    /// must not be entered closes every way.
    NoRoute,
    /// The search needed more memory than one search may use.
    TooComplex,
    /// The search did not finish in time.
    Timeout,
    /// Too many searches are running. Ask again after `Retry-After`.
    Busy,
    /// The router has no routing grid to search.
    Unavailable,
}

/// The body of every refused `POST /v1/route` but the 401, which is empty.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RouteFailure {
    pub error: RouteErrorCode,
}
