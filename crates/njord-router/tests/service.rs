//! The router's HTTP service: who may ask, what each outcome is answered with, and what it tells
//! about itself.

mod common;

use std::path::Path;
use std::sync::Arc;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, Response, StatusCode, header};
use common::*;
use njord_router::config::RouterConfig;
use njord_router::service::{Service, router};
use serde_json::{Value, json};
use tower::ServiceExt;

const HOST: &str = "njord.example.com";

/// A service over a grid that has been moved to where the configuration expects it.
struct TestService {
    app: Router,
    config: RouterConfig,
    root: std::path::PathBuf,
}

impl Drop for TestService {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn serve(grid: Option<&TestGrid>, limits: Value) -> TestService {
    let root = std::env::temp_dir().join(format!(
        "njord-router-service-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir_all(&root).unwrap();
    if let Some(grid) = grid {
        std::fs::rename(&grid.dir, root.join("routing")).unwrap();
    }
    let config: RouterConfig = serde_json::from_value(json!({
        "adminKey": "a key",
        "adminExpirationSeconds": 3600,
        "host": "127.0.0.1",
        "chartTempData": root,
        "router": limits,
    }))
    .unwrap();
    TestService {
        app: router(Service::new(&config)),
        config,
        root,
    }
}

impl TestService {
    fn signature(&self) -> String {
        self.config
            .verifier()
            .mint_now(&format!("https://{HOST}"))
            .signature_encoded
    }

    async fn post(&self, signature: Option<&str>, body: impl Into<Body>) -> Response<Body> {
        let query = signature.map_or(String::new(), |s| format!("?signature={s}"));
        let request = Request::post(format!("/v1/route{query}"))
            .header(header::HOST, HOST)
            .header("x-forwarded-proto", "https")
            .header(header::CONTENT_TYPE, "application/json")
            .body(body.into())
            .unwrap();
        self.app.clone().oneshot(request).await.unwrap()
    }

    async fn get(&self, path: &str) -> Response<Body> {
        let request = Request::get(path).body(Body::empty()).unwrap();
        self.app.clone().oneshot(request).await.unwrap()
    }
}

async fn text(response: Response<Body>) -> String {
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    String::from_utf8(bytes.to_vec()).unwrap()
}

fn body() -> String {
    serde_json::to_string(&request((-4000.0, 0.0), (4000.0, 0.0))).unwrap()
}

#[tokio::test]
async fn only_a_signed_request_is_answered() {
    let grid = sea(vec![]);
    let service = serve(Some(&grid), json!({}));
    let mut wrong_key = service.config.clone();
    wrong_key.admin_key = "another key".to_owned();
    let forged = wrong_key
        .verifier()
        .mint_now(&format!("https://{HOST}"))
        .signature_encoded;
    for signature in [None, Some("nonsense"), Some(forged.as_str())] {
        let response = service.post(signature, body()).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(text(response).await, "");
    }
    let response = service.post(Some(&service.signature()), body()).await;
    assert_eq!(response.status(), StatusCode::OK);
    let answer: Value = serde_json::from_str(&text(response).await).unwrap();
    let route = &answer["routes"][0];
    assert_eq!(route["points"].as_array().unwrap().len(), 2);
    assert_eq!(route["shallowestMeters"], 30.0);
}

#[tokio::test]
async fn a_refusal_has_its_status_and_its_code() {
    let grid = sea(vec![]);
    let service = serve(Some(&grid), json!({}));
    let signature = service.signature();
    let far = serde_json::to_string(&request((0.0, 0.0), (1_500_000.0, 0.0))).unwrap();
    for (body, status, code) in [
        ("{".to_owned(), StatusCode::BAD_REQUEST, "invalidRequest"),
        ("{}".to_owned(), StatusCode::BAD_REQUEST, "invalidRequest"),
        (far, StatusCode::UNPROCESSABLE_ENTITY, "tooFar"),
    ] {
        let response = service.post(Some(&signature), body).await;
        assert_eq!(response.status(), status);
        let answer: Value = serde_json::from_str(&text(response).await).unwrap();
        assert_eq!(answer, json!({"error": code}));
    }
    let long = " ".repeat(5000);
    let response = service.post(Some(&signature), long).await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(
        service.get("/v1/route").await.status(),
        StatusCode::METHOD_NOT_ALLOWED
    );
    assert_eq!(
        service.get("/v1/other").await.status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn without_a_grid_the_service_is_unavailable() {
    let service = serve(None, json!({}));
    let response = service.post(Some(&service.signature()), body()).await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert!(text(response).await.contains("unavailable"));
    assert_eq!(service.get("/healthz").await.status(), StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn more_requests_than_it_can_take_are_told_it_is_busy() {
    let grid = sea(vec![(
        "LNDARE",
        area(-800.0, -1200.0, 800.0, 1000.0),
        json!({}),
    )]);
    let limits = json!({"searches": 1, "queue": 1, "queueMillis": 1});
    let service = Arc::new(serve(Some(&grid), limits));
    let signature = service.signature();
    let asks = (0..12).map(|_| {
        let (service, signature) = (service.clone(), signature.clone());
        tokio::spawn(async move { service.post(Some(&signature), body()).await })
    });
    let mut statuses = Vec::new();
    for ask in asks.collect::<Vec<_>>() {
        let response = ask.await.unwrap();
        if response.status() == StatusCode::SERVICE_UNAVAILABLE {
            assert_eq!(response.headers()[header::RETRY_AFTER], "2");
        }
        statuses.push(response.status());
    }
    assert!(statuses.contains(&StatusCode::OK));
    assert!(statuses.contains(&StatusCode::SERVICE_UNAVAILABLE));
    // Afterwards it answers again.
    let response = service.post(Some(&signature), body()).await;
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn the_metrics_count_and_tell_no_position() {
    let grid = sea(vec![]);
    let service = serve(Some(&grid), json!({}));
    service.post(Some(&service.signature()), body()).await;
    service.post(Some(&service.signature()), "{").await;
    let response = service.get("/metrics").await;
    assert_eq!(response.status(), StatusCode::OK);
    let metrics = text(response).await;
    for line in [
        "njord_route_requests_total{outcome=\"found\"} 1",
        "njord_route_requests_total{outcome=\"invalidRequest\"} 1",
        "njord_route_search_seconds_count 1",
        "njord_route_searches_running 0",
        "njord_route_grid_built 1",
    ] {
        assert!(metrics.lines().any(|l| l == line), "{line}\n{metrics}");
    }
    assert!(!metrics.contains("47."), "{metrics}");
}

#[test]
fn the_shipped_configuration_loads() {
    let resources = Path::new(env!("CARGO_MANIFEST_DIR")).join("../njord-server/resources");
    let config = RouterConfig::load(&resources, Some(r#"{"router": {"port": 9100}}"#)).unwrap();
    assert_eq!(config.router.port, 9100);
    assert_eq!(config.router.searches, 2);
    let none = RouterConfig::load(&resources, Some(r#"{"router": {"searches": 0}}"#));
    assert!(none.is_err());
}
