//! The router's HTTP service.
//!
//! - `POST /v1/route`: the search. Behind the admin signature, as Njord's other signed routes.
//! - `GET /metrics`: Prometheus text. `GET /healthz`: the process answers. Neither is reachable
//!   from outside the cluster: the Ingress routes `/v1/route` alone.
//!
//! A search runs on a thread of its own. Only so many run at once, a few more wait a moment, and
//! the rest are told the router is busy. A search whose client has gone stops.
//!
//! Where somebody is and where they are going are never logged. That is why there is no request
//! log, and why a body that does not parse is refused without its text.

use std::fmt::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, FromRequestParts, Query, State};
use axum::http::request::Parts;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Json, Response};
use axum::routing::{MethodRouter, get, post};
use njord_http::forwarded::Origin;
use njord_http::signature::Verifier;
use njord_model::{RouteErrorCode, RouteFailure, RouteRequest, RouteResponse};
use tokio::sync::Semaphore;
use tower_http::catch_panic::CatchPanicLayer;

use crate::config::{Limits, RouterConfig};
use crate::cost::{Budget, Stop};
use crate::search::{Failure, routes};
use crate::store::Grid;

/// The largest body a request may have. A real one has about 200 bytes.
const MAX_BODY: usize = 4096;
/// How often the grid is checked for a new generation.
const REFRESH: Duration = Duration::from_secs(30);

/// What the handlers share.
pub struct Service {
    grid: Arc<Grid>,
    verifier: Verifier,
    limits: Limits,
    searches: Arc<Semaphore>,
    waiting: AtomicUsize,
    metrics: Arc<Metrics>,
}

impl Service {
    pub fn new(config: &RouterConfig) -> Arc<Service> {
        let limits = config.router.clone();
        Arc::new(Service {
            grid: Arc::new(Grid::new(config.grid_dir(), limits.cache_mb << 20)),
            verifier: config.verifier(),
            searches: Arc::new(Semaphore::new(limits.searches)),
            waiting: AtomicUsize::new(0),
            metrics: Arc::default(),
            limits,
        })
    }

    /// Drops the cached grid whenever `njord-ingest` has rebuilt some of it. Runs forever.
    pub async fn follow_grid(self: Arc<Self>) {
        loop {
            tokio::time::sleep(REFRESH).await;
            let grid = self.grid.clone();
            if let Ok(true) = tokio::task::spawn_blocking(move || grid.refresh()).await {
                tracing::info!("the routing grid has changed");
            }
        }
    }
}

/// The router's routes.
pub fn router(service: Arc<Service>) -> Router {
    Router::new()
        .route("/v1/route", only(post(route)))
        .route("/metrics", only(get(metrics)))
        .route("/healthz", only(get(|| async { "ok" })))
        .fallback(|| async { StatusCode::NOT_FOUND })
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .layer(CatchPanicLayer::new())
        .with_state(service)
}

/// Answers an empty 405 for every other verb, as `njord-server`'s routes do.
fn only(methods: MethodRouter<Arc<Service>>) -> MethodRouter<Arc<Service>> {
    methods.fallback(|| async { StatusCode::METHOD_NOT_ALLOWED })
}

/// An extractor that admits only requests with a valid admin signature, as the `signature` query
/// parameter. Others get an empty 401.
struct Signed;

impl FromRequestParts<Arc<Service>> for Signed {
    type Rejection = StatusCode;

    async fn from_request_parts(
        parts: &mut Parts,
        service: &Arc<Service>,
    ) -> Result<Self, StatusCode> {
        let query = Query::<Vec<(String, String)>>::try_from_uri(&parts.uri)
            .map(|q| q.0)
            .unwrap_or_default();
        let base_url = Origin::of(&parts.headers, &parts.uri).base_url();
        query
            .iter()
            .find(|(key, _)| key == "signature")
            .is_some_and(|(_, signature)| {
                service
                    .verifier
                    .verify_query(signature, &base_url, jiff::Timestamp::now())
            })
            .then_some(Signed)
            .ok_or(StatusCode::UNAUTHORIZED)
    }
}

/// Sets the flag when it is dropped: a request whose client has gone drops its handler.
struct CancelOnDrop(Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Counts a request as waiting for as long as it exists.
struct Waiting<'a>(&'a AtomicUsize);

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// `POST /v1/route`: finds routes between two positions for a vessel.
///
/// 200 with a [`RouteResponse`], 401 without a valid signature, and otherwise a [`RouteFailure`]
/// with the status of [`status`].
async fn route(_: Signed, State(service): State<Arc<Service>>, body: Bytes) -> Response {
    let answer = answer(&service, &body).await;
    service.metrics.count(answer.as_ref().err().copied());
    match answer {
        Ok(response) => Json(response).into_response(),
        Err(error) => {
            let mut response = (status(error), Json(RouteFailure { error })).into_response();
            if error == RouteErrorCode::Busy {
                response
                    .headers_mut()
                    .insert(header::RETRY_AFTER, HeaderValue::from_static("2"));
            }
            response
        }
    }
}

/// The status a failure is answered with.
fn status(error: RouteErrorCode) -> StatusCode {
    match error {
        RouteErrorCode::InvalidRequest => StatusCode::BAD_REQUEST,
        RouteErrorCode::TooFar
        | RouteErrorCode::Uncharted
        | RouteErrorCode::StartNotNavigable
        | RouteErrorCode::EndNotNavigable
        | RouteErrorCode::NoRoute
        | RouteErrorCode::TooComplex => StatusCode::UNPROCESSABLE_ENTITY,
        RouteErrorCode::Timeout => StatusCode::GATEWAY_TIMEOUT,
        RouteErrorCode::Busy | RouteErrorCode::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
    }
}

async fn answer(service: &Arc<Service>, body: &[u8]) -> Result<RouteResponse, RouteErrorCode> {
    let request: RouteRequest =
        serde_json::from_slice(body).map_err(|_| RouteErrorCode::InvalidRequest)?;
    if !service.grid.is_built() {
        return Err(RouteErrorCode::Unavailable);
    }
    let limits = &service.limits;
    let permit = match service.searches.clone().try_acquire_owned() {
        Ok(permit) => permit,
        Err(_) => {
            let ahead = service.waiting.fetch_add(1, Ordering::Relaxed);
            let _waiting = Waiting(&service.waiting);
            if ahead >= limits.queue {
                return Err(RouteErrorCode::Busy);
            }
            let wait = Duration::from_millis(limits.queue_millis);
            match tokio::time::timeout(wait, service.searches.clone().acquire_owned()).await {
                Ok(Ok(permit)) => permit,
                _ => return Err(RouteErrorCode::Busy),
            }
        }
    };
    let cancelled = Arc::new(AtomicBool::new(false));
    let _cancel = CancelOnDrop(cancelled.clone());
    let grid = service.grid.clone();
    let metrics = service.metrics.clone();
    let time = Duration::from_millis(limits.search_millis);
    let memory = limits.search_memory_mb << 20;
    let search = tokio::task::spawn_blocking(move || {
        // Held by the thread and not by the request: a search nobody waits for still runs for the
        // moment it takes to notice.
        let _permit = permit;
        metrics.running.fetch_add(1, Ordering::Relaxed);
        let _running = Running(&metrics);
        let begun = Instant::now();
        let budget = Budget::new(begun + time, memory, cancelled);
        let result = routes(&grid, &request, &budget);
        metrics.observe(begun.elapsed(), budget.peak());
        result
    });
    match search.await {
        Ok(Ok(routes)) => Ok(RouteResponse { routes }),
        Ok(Err(failure)) => {
            if let Failure::Stopped(Stop::Grid(why)) = &failure {
                tracing::error!("the routing grid cannot be read: {why}");
            }
            Err(failure.code())
        }
        Err(_) => {
            // The panic itself is reported by the runtime.
            tracing::error!("a route search panicked");
            Err(RouteErrorCode::NoRoute)
        }
    }
}

/// Counts a search as running for as long as it exists.
struct Running<'a>(&'a Metrics);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.running.fetch_sub(1, Ordering::Relaxed);
    }
}

/// The upper bounds of the search time histogram, in seconds.
const BUCKETS: [f64; 8] = [0.1, 0.25, 0.5, 1.0, 2.0, 3.0, 4.0, 5.0];

/// Every outcome a request can have, by the name the metrics give it.
const OUTCOMES: [(&str, Option<RouteErrorCode>); 11] = [
    ("found", None),
    ("invalidRequest", Some(RouteErrorCode::InvalidRequest)),
    ("tooFar", Some(RouteErrorCode::TooFar)),
    ("uncharted", Some(RouteErrorCode::Uncharted)),
    ("startNotNavigable", Some(RouteErrorCode::StartNotNavigable)),
    ("endNotNavigable", Some(RouteErrorCode::EndNotNavigable)),
    ("noRoute", Some(RouteErrorCode::NoRoute)),
    ("tooComplex", Some(RouteErrorCode::TooComplex)),
    ("timeout", Some(RouteErrorCode::Timeout)),
    ("busy", Some(RouteErrorCode::Busy)),
    ("unavailable", Some(RouteErrorCode::Unavailable)),
];

/// The counters behind `GET /metrics`. None of them says where anybody is.
#[derive(Default)]
struct Metrics {
    outcomes: [AtomicU64; OUTCOMES.len()],
    buckets: [AtomicU64; BUCKETS.len()],
    searches: AtomicU64,
    search_micros: AtomicU64,
    peak_bytes: AtomicUsize,
    running: AtomicI64,
}

impl Metrics {
    fn count(&self, error: Option<RouteErrorCode>) {
        if let Some(i) = OUTCOMES.iter().position(|(_, code)| *code == error) {
            self.outcomes[i].fetch_add(1, Ordering::Relaxed);
        }
    }

    fn observe(&self, took: Duration, peak: usize) {
        let seconds = took.as_secs_f64();
        for (bucket, bound) in self.buckets.iter().zip(BUCKETS) {
            if seconds <= bound {
                bucket.fetch_add(1, Ordering::Relaxed);
            }
        }
        self.searches.fetch_add(1, Ordering::Relaxed);
        self.search_micros
            .fetch_add(took.as_micros() as u64, Ordering::Relaxed);
        self.peak_bytes.fetch_max(peak, Ordering::Relaxed);
    }
}

/// `GET /metrics`: the counters in the Prometheus text format.
async fn metrics(State(service): State<Arc<Service>>) -> Response {
    let (m, cache) = (&service.metrics, service.grid.stats());
    let get = |n: &AtomicU64| n.load(Ordering::Relaxed);
    let mut out = String::new();
    out.push_str("# TYPE njord_route_requests_total counter\n");
    for ((name, _), count) in OUTCOMES.iter().zip(&m.outcomes) {
        let _ = writeln!(
            out,
            "njord_route_requests_total{{outcome=\"{name}\"}} {}",
            get(count)
        );
    }
    out.push_str("# TYPE njord_route_search_seconds histogram\n");
    for (bound, count) in BUCKETS.iter().zip(&m.buckets) {
        let _ = writeln!(
            out,
            "njord_route_search_seconds_bucket{{le=\"{bound}\"}} {}",
            get(count)
        );
    }
    let searches = get(&m.searches);
    let _ = write!(
        out,
        "njord_route_search_seconds_bucket{{le=\"+Inf\"}} {searches}\n\
         njord_route_search_seconds_sum {}\n\
         njord_route_search_seconds_count {searches}\n",
        get(&m.search_micros) as f64 / 1e6,
    );
    let gauges = [
        (
            "searches_running",
            m.running.load(Ordering::Relaxed).max(0) as u64,
        ),
        (
            "requests_waiting",
            service.waiting.load(Ordering::Relaxed) as u64,
        ),
        (
            "search_memory_peak_bytes",
            m.peak_bytes.load(Ordering::Relaxed) as u64,
        ),
        ("grid_cache_bytes", cache.bytes as u64),
        ("grid_built", u64::from(service.grid.is_built())),
    ];
    for (name, value) in gauges {
        let _ = write!(
            out,
            "# TYPE njord_route_{name} gauge\nnjord_route_{name} {value}\n"
        );
    }
    let _ = write!(
        out,
        "# TYPE njord_route_grid_tiles_total counter\n\
         njord_route_grid_tiles_total{{from=\"cache\"}} {}\n\
         njord_route_grid_tiles_total{{from=\"disk\"}} {}\n",
        cache.hits, cache.misses
    );
    let mut response = out.into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; version=0.0.4; charset=utf-8"),
    );
    response
}
