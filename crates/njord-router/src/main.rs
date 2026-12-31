//! The Njord router binary: `POST /v1/route` over the routing grid `njord-ingest` builds.
//!
//! # Usage
//!
//! ```text
//! njord-router <resources dir>
//! ```
//!
//! It takes the configuration of `njord-server` (`<resources dir>/config/application.json` with
//! `CHART_SERVER_OPTS` merged over it) and reads the few keys of
//! [`njord_router::config::RouterConfig`]. It connects to no database. Without a grid it runs and
//! answers `unavailable`, and picks the grid up within half a minute of its first build. Logging
//! follows `RUST_LOG` (default `info`).

use std::path::PathBuf;
use std::process::ExitCode;

use njord_router::config::RouterConfig;
use njord_router::service::{Service, router};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();
    let Some(resources) = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .filter(|p| p.exists())
    else {
        println!("Path to resources directory was not supplied");
        return ExitCode::FAILURE;
    };
    match serve(resources).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("{e}");
            ExitCode::FAILURE
        }
    }
}

async fn serve(resources: PathBuf) -> Result<(), Box<dyn std::error::Error>> {
    let config = RouterConfig::from_env(&resources)?;
    let service = Service::new(&config);
    tokio::spawn(service.clone().follow_grid());
    let address = (config.host.clone(), config.router.port);
    let listener = tokio::net::TcpListener::bind(address).await?;
    tracing::info!("listening on {}", listener.local_addr()?);
    axum::serve(listener, router(service))
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

/// Resolves on SIGINT or SIGTERM.
async fn shutdown_signal() {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate()).expect("SIGTERM handler");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
    }
}
