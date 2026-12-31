//! Builds the routing grid once and exits, to measure the build and to try the router without
//! running the ingest workers.
//!
//! ```text
//! cargo run --release -p njord-server --example build_routing_grid -- <resources dir>
//! ```
//!
//! The configuration is `njord-server`'s, `CHART_SERVER_OPTS` included. It must not run beside a
//! process that builds the same grid.

use std::path::PathBuf;
use std::time::Instant;

use njord_server::{AppState, ChartsConfig, connect, routing_grid};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt().init();
    let resources = PathBuf::from(std::env::args_os().nth(1).ok_or("no resources dir")?);
    let config = ChartsConfig::from_env(&resources)?;
    let db = connect(&config)?;
    let state = AppState::new(config, &resources, db)?;
    let begun = Instant::now();
    let result = routing_grid::build(&state, || true).await?;
    println!("{result:?} in {:.1} s", begun.elapsed().as_secs_f64());
    Ok(())
}
