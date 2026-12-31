//! What Njord's HTTP services share, so that `njord-server` and `njord-router` accept the same
//! admin login and read the same configuration.
//!
//! - [`signature`]: minting and verifying admin signatures. A signature that `njord-server` minted
//!   (`GET /v1/admin`) verifies in every service that has the same `adminKey`.
//! - [`forwarded`]: the external origin of a request, which a signature is bound to.
//! - [`config`]: `application.json` with the `CHART_SERVER_OPTS` overrides merged over it.
//!
//! The crate has no database and no GDAL dependency, which keeps both out of `njord-router`.

pub mod config;
pub mod forwarded;
pub mod signature;
