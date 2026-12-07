//! Server configuration: `<resources>/config/application.json` with the `CHART_SERVER_OPTS` JSON
//! object merged over it.

use std::fmt;
use std::path::{Path, PathBuf};

use njord_model::RegionProduct;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The environment variable holding a JSON object of configuration overrides.
pub const OVERRIDES_ENV: &str = "CHART_SERVER_OPTS";

/// A configuration value that must never be printed: its `Debug` is `<redacted>`.
///
/// [`ChartsConfig`] derives `Debug` and is logged; a secret held as a plain `String` would be
/// written out with it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    /// The secret itself.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl From<&str> for Secret {
    fn from(value: &str) -> Self {
        Secret(value.to_owned())
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

/// One region archive the export worker renders, an entry of `regionExports`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RegionExportConfig {
    pub name: String,
    pub description: String,
    /// WKT polygon.
    pub coverage: String,
    /// Whether the region includes restricted charts, which makes it a licensed region: its
    /// archive holds the restricted charts within it, and every tile blob of it is encrypted
    /// under a key derived from `regionKeyMaster` ([`crate::regions::seal`]). A region without
    /// the flag is public: its archive is plain and holds no restricted chart.
    #[serde(default)]
    pub restricted: bool,
    /// The store products the region is sold as, which the manifest reports unchanged. Nothing
    /// in the export, the archive, a region token or the tile route reads it.
    #[serde(default)]
    pub product: Option<RegionProduct>,
}

impl RegionExportConfig {
    /// Why the region's `product` is not one a key issuer or a client could use, or `None`
    /// when it is absent or sound: it must list at least one product id, each with a key that
    /// is not empty, and no key twice.
    fn product_fault(&self) -> Option<&'static str> {
        let ids = &self.product.as_ref()?.product_ids;
        if ids.is_empty() {
            return Some("productIds is empty");
        }
        if ids.iter().any(|id| id.key.trim().is_empty()) {
            return Some("a productIds entry has an empty key");
        }
        let mut keys: Vec<&str> = ids.iter().map(|id| id.key.as_str()).collect();
        keys.sort_unstable();
        keys.windows(2)
            .any(|pair| pair[0] == pair[1])
            .then_some("a productIds key is listed twice")
    }

    /// Whether the region's archive holds restricted charts and is encrypted: the region is
    /// flagged `restricted` and is not `WORLD`, which is the base map alone and always public.
    pub fn is_licensed(&self) -> bool {
        self.restricted && self.name != crate::regions::WORLD_REGION_NAME
    }
}

/// The server configuration, deserialised from `application.json` and the overrides.
///
/// Field names are the camel-case JSON keys; fields without a default are required, and unknown
/// keys are ignored.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChartsConfig {
    pub admin_key: String,
    pub admin_user: String,
    pub admin_pass: String,
    pub admin_expiration_seconds: i64,
    pub pg_connection_info: String,
    pub host: String,
    pub port: u16,
    pub console_metrics: bool,
    pub chart_temp_data: PathBuf,
    /// The web app's build output, served for every path no route answers. Relative paths are
    /// resolved against the working directory.
    pub web_static_content: PathBuf,
    pub shallow_depth: f32,
    pub safety_depth: f32,
    pub deep_depth: f32,
    pub debug_tile: bool,
    pub chart_ingest_workers: u32,
    #[serde(default = "yes")]
    pub use_tile_cache: bool,
    #[serde(default = "yes")]
    pub enable_ingestion: bool,
    #[serde(default = "yes")]
    pub enable_region_export: bool,
    #[serde(default)]
    pub region_exports: Vec<RegionExportConfig>,
    /// The IHO producer codes (`DSID_AGEN`) whose charts are unrestricted, `unRestrictedProducers`
    /// in the JSON. A chart whose producer is not listed is restricted: its features are served
    /// only to a request entitled to them. Absent or empty, every chart is restricted. The
    /// configurations njord ships list 550, NOAA.
    #[serde(default, rename = "unRestrictedProducers")]
    pub unrestricted_producers: Vec<i32>,
    /// The master secret the keys of licensed region archives are derived from: base64 of 32
    /// random bytes, shared with the key issuer and with nobody else. Only a process that
    /// exports regions needs it, and only when a region is flagged `restricted`.
    #[serde(default)]
    pub region_key_master: Option<Secret>,
    /// The HS256 secrets shared with the key issuer, which mints region tokens with one of them
    /// ([`crate::region_token`]). A token is honored when it verifies under any entry, so two
    /// are listed only while one secret is being replaced by another. Empty, no token is ever
    /// valid, and a restricted chart is served online to the admin alone.
    #[serde(default)]
    pub chart_access_jwt_secrets: Vec<Secret>,
    /// The `iss` a region token must carry. Absent, a token's issuer is not checked.
    #[serde(default)]
    pub chart_access_jwt_issuer: Option<String>,
}

fn yes() -> bool {
    true
}

/// Why the configuration could not be loaded.
#[derive(Debug)]
pub enum ConfigError {
    /// `application.json` could not be read.
    Read(PathBuf, std::io::Error),
    /// A document (`application.json` or the overrides) is not a JSON object.
    NotAnObject(String),
    /// A document is not JSON, or the merged object is not a valid [`ChartsConfig`].
    Parse(String, serde_json::Error),
    /// The named region's `product` parses and cannot be used, for the reason given.
    Product(String, &'static str),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::Read(path, e) => write!(f, "{}: {e}", path.display()),
            ConfigError::NotAnObject(what) => write!(f, "{what} is not a JSON object"),
            ConfigError::Parse(what, e) => write!(f, "{what}: {e}"),
            ConfigError::Product(region, why) => {
                write!(f, "regionExports: the product of {region}: {why}")
            }
        }
    }
}

impl std::error::Error for ConfigError {}

impl ChartsConfig {
    /// Reads `<resources>/config/application.json` with `overrides` (the `CHART_SERVER_OPTS` value)
    /// merged over it.
    ///
    /// The merge is shallow: an override replaces the whole top-level value, so `regionExports`
    /// is replaced, not extended.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError`] when `application.json` cannot be read, either document is not a
    /// JSON object, the merged object is not a valid configuration, or a region's `product`
    /// lists no product id, an empty key, or a key twice.
    pub fn load(resources: &Path, overrides: Option<&str>) -> Result<Self, ConfigError> {
        let path = resources.join("config/application.json");
        let text =
            std::fs::read_to_string(&path).map_err(|e| ConfigError::Read(path.clone(), e))?;
        let mut merged = object(&path.display().to_string(), &text)?;
        if let Some(overrides) = overrides {
            merged.extend(object(OVERRIDES_ENV, overrides)?);
        }
        let config: Self = serde_json::from_value(Value::Object(merged))
            .map_err(|e| ConfigError::Parse("configuration".to_owned(), e))?;
        match config
            .region_exports
            .iter()
            .find_map(|region| Some((region, region.product_fault()?)))
        {
            Some((region, why)) => Err(ConfigError::Product(region.name.clone(), why)),
            None => Ok(config),
        }
    }

    /// Calls [`load`](Self::load) with the overrides read from [`OVERRIDES_ENV`].
    ///
    /// # Errors
    ///
    /// As [`load`](Self::load).
    pub fn from_env(resources: &Path) -> Result<Self, ConfigError> {
        Self::load(resources, std::env::var(OVERRIDES_ENV).ok().as_deref())
    }

    /// The 32 bytes of `regionKeyMaster`, or `None` when it is absent, is not base64, or does
    /// not decode to exactly 32 bytes. An unusable master is no master: nothing is ever sealed
    /// under a key of the wrong size.
    pub fn region_key_master(&self) -> Option<[u8; 32]> {
        use base64::Engine;
        let secret = self.region_key_master.as_ref()?;
        base64::engine::general_purpose::STANDARD
            .decode(secret.expose().trim())
            .ok()?
            .try_into()
            .ok()
    }

    /// The first licensed region, when the configuration has one and no usable
    /// `regionKeyMaster` to seal its archive with.
    ///
    /// A process that exports regions must not start in that state: the export of that region
    /// would fail every time, and the export worker retries a failed region at once, so it
    /// would spin on it and never reach the regions configured after it.
    pub fn licensed_region_without_key(&self) -> Option<&RegionExportConfig> {
        if self.region_key_master().is_some() {
            return None;
        }
        self.region_exports.iter().find(|r| r.is_licensed())
    }

    pub fn symbology(&self) -> njord_symbology::SymbologyConfig {
        njord_symbology::SymbologyConfig {
            shallow_depth: self.shallow_depth,
            safety_depth: self.safety_depth,
            deep_depth: self.deep_depth,
            debug_tile: self.debug_tile,
        }
    }
}

fn object(what: &str, text: &str) -> Result<serde_json::Map<String, Value>, ConfigError> {
    match serde_json::from_str(text).map_err(|e| ConfigError::Parse(what.to_owned(), e))? {
        Value::Object(map) => Ok(map),
        _ => Err(ConfigError::NotAnObject(what.to_owned())),
    }
}
