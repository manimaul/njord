//! Reading the configuration document every Njord process takes:
//! `<resources>/config/application.json` with the `CHART_SERVER_OPTS` JSON object merged over it.

use std::fmt;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

/// The environment variable holding a JSON object of configuration overrides.
pub const OVERRIDES_ENV: &str = "CHART_SERVER_OPTS";

/// Why the configuration document could not be read.
#[derive(Debug)]
pub enum DocumentError {
    /// `application.json` could not be read.
    Read(PathBuf, std::io::Error),
    /// The named document (`application.json` or the overrides) is not a JSON object.
    NotAnObject(String),
    /// The named document is not JSON.
    Parse(String, serde_json::Error),
}

impl fmt::Display for DocumentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DocumentError::Read(path, e) => write!(f, "{}: {e}", path.display()),
            DocumentError::NotAnObject(what) => write!(f, "{what} is not a JSON object"),
            DocumentError::Parse(what, e) => write!(f, "{what}: {e}"),
        }
    }
}

impl std::error::Error for DocumentError {}

/// The merged configuration object: `<resources>/config/application.json` with `overrides` (the
/// `CHART_SERVER_OPTS` value) over it.
///
/// The merge is shallow: an override replaces the whole top-level value.
///
/// # Errors
///
/// Returns [`DocumentError`] when `application.json` cannot be read, or either document is not a
/// JSON object.
pub fn load_document(
    resources: &Path,
    overrides: Option<&str>,
) -> Result<Map<String, Value>, DocumentError> {
    let path = resources.join("config/application.json");
    let text = std::fs::read_to_string(&path).map_err(|e| DocumentError::Read(path.clone(), e))?;
    let mut merged = object(&path.display().to_string(), &text)?;
    if let Some(overrides) = overrides {
        merged.extend(object(OVERRIDES_ENV, overrides)?);
    }
    Ok(merged)
}

fn object(what: &str, text: &str) -> Result<Map<String, Value>, DocumentError> {
    match serde_json::from_str(text).map_err(|e| DocumentError::Parse(what.to_owned(), e))? {
        Value::Object(map) => Ok(map),
        _ => Err(DocumentError::NotAnObject(what.to_owned())),
    }
}
