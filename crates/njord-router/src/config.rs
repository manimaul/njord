//! The router's configuration: the keys it reads of the document every Njord process shares
//! ([`njord_http::config`]).

use std::fmt;
use std::path::{Path, PathBuf};

use njord_http::config::{DocumentError, OVERRIDES_ENV, load_document};
use njord_http::signature::Verifier;
use serde::Deserialize;
use serde_json::Value;

/// The router's settings. Keys that other processes read are ignored.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouterConfig {
    /// The key admin signatures are signed with; the same as `njord-server`'s.
    pub admin_key: String,
    pub admin_expiration_seconds: i64,
    pub host: String,
    /// The data directory shared with `njord-ingest`, whose [`GRID_DIR`] holds the grid.
    pub chart_temp_data: PathBuf,
    #[serde(default)]
    pub router: Limits,
}

/// The directory of the routing grid in `chartTempData`.
pub const GRID_DIR: &str = "routing";

/// What the router may use: the `router` object of the configuration.
///
/// These protect the process. How often somebody may ask is the caller's to limit.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Limits {
    /// The port to listen on. Not `port`, so that the router and `njord-server` run side by side
    /// with one configuration.
    pub port: u16,
    /// How many searches run at once. Each takes a processor and up to `searchMemoryMb`.
    pub searches: usize,
    /// How many requests may wait for one of them to end.
    pub queue: usize,
    /// How long a request waits before it is told the router is busy, in milliseconds.
    pub queue_millis: u64,
    /// How long a search runs, in milliseconds.
    pub search_millis: u64,
    /// The most memory one search uses, in MiB.
    pub search_memory_mb: usize,
    /// The most memory the grid tiles kept between searches use, in MiB.
    pub cache_mb: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            port: 9001,
            searches: 2,
            queue: 4,
            queue_millis: 800,
            search_millis: 4000,
            search_memory_mb: 64,
            cache_mb: 64,
        }
    }
}

/// Why the configuration could not be used.
#[derive(Debug)]
pub enum ConfigError {
    Document(DocumentError),
    Invalid(String),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::Document(e) => write!(f, "{e}"),
            ConfigError::Invalid(why) => write!(f, "configuration: {why}"),
        }
    }
}

impl std::error::Error for ConfigError {}

impl RouterConfig {
    /// Reads `<resources>/config/application.json` with `overrides` merged over it.
    ///
    /// # Errors
    ///
    /// The document cannot be read, or lacks a key the router needs, or `router` allows no search.
    pub fn load(resources: &Path, overrides: Option<&str>) -> Result<RouterConfig, ConfigError> {
        let document = load_document(resources, overrides).map_err(ConfigError::Document)?;
        let config: RouterConfig = serde_json::from_value(Value::Object(document))
            .map_err(|e| ConfigError::Invalid(e.to_string()))?;
        if config.router.searches == 0 {
            return Err(ConfigError::Invalid("router.searches is 0".to_owned()));
        }
        Ok(config)
    }

    /// As [`load`](Self::load), with the overrides in [`OVERRIDES_ENV`].
    ///
    /// # Errors
    ///
    /// As [`load`](Self::load).
    pub fn from_env(resources: &Path) -> Result<RouterConfig, ConfigError> {
        Self::load(resources, std::env::var(OVERRIDES_ENV).ok().as_deref())
    }

    /// The directory of the routing grid.
    pub fn grid_dir(&self) -> PathBuf {
        self.chart_temp_data.join(GRID_DIR)
    }

    pub fn verifier(&self) -> Verifier {
        Verifier {
            admin_key: self.admin_key.clone(),
            expiration_seconds: self.admin_expiration_seconds,
        }
    }
}
