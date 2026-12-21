//! Captures: a request and its response kept to compare them later.
//!
//! Captures are JSON files in the application's data folder, outside the collection, and never
//! leave this computer. Sensitive headers are hidden before saving, and bodies are cut at a limit.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Headers whose values never reach a capture or the history.
pub const SENSITIVE_HEADERS: &[&str] = &[
    "authorization",
    "proxy-authorization",
    "cookie",
    "set-cookie",
    "x-api-key",
    "api-key",
    "x-auth-token",
    "x-access-token",
    "x-csrf-token",
    "x-xsrf-token",
];

pub const REDACTED: &str = "[redacted]";

/// One side of a comparison: what was sent and what came back.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Side {
    /// What the interface calls it: the environment, the request or the capture.
    pub label: String,
    pub method: String,
    pub url: String,
    pub request_headers: Vec<(String, String)>,
    pub request_body: String,
    pub status: u16,
    pub status_text: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
    /// The body was longer than the limit and was cut.
    pub truncated: bool,
    pub time_ms: u64,
    pub size: u64,
    /// The request failed before a response (network, TLS…).
    pub error: Option<String>,
}

impl Side {
    /// Hides the values of sensitive headers (case doesn't matter) and cuts the bodies.
    pub fn sanitized(mut self, redact: &[String], limit: usize) -> Self {
        let hide = |list: &mut Vec<(String, String)>| {
            for (k, v) in list.iter_mut() {
                if redact.iter().any(|r| r.eq_ignore_ascii_case(k)) {
                    *v = REDACTED.to_owned();
                }
            }
        };
        hide(&mut self.request_headers);
        hide(&mut self.headers);
        if self.body.len() > limit {
            let mut end = limit;
            while !self.body.is_char_boundary(end) {
                end -= 1;
            }
            self.body.truncate(end);
            self.truncated = true;
        }
        if self.request_body.len() > limit {
            let mut end = limit;
            while !self.request_body.is_char_boundary(end) {
                end -= 1;
            }
            self.request_body.truncate(end);
        }
        self
    }

    pub fn content_type(&self) -> String {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
            .map(|(_, v)| v.to_lowercase())
            .unwrap_or_default()
    }
}

/// The default list of headers to hide, as settings keep it.
pub fn default_redact() -> Vec<String> {
    SENSITIVE_HEADERS.iter().map(|s| (*s).to_owned()).collect()
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Capture {
    pub id: String,
    pub name: String,
    /// RFC 3339.
    pub created: String,
    pub collection: String,
    pub request_id: String,
    pub request_name: String,
    pub environment: String,
    pub notes: String,
    pub side: Side,
}

impl Capture {
    pub fn new(name: impl Into<String>, side: Side) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.into(),
            created: jiff::Timestamp::now().to_string(),
            side,
            ..Self::default()
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("{0}: {1}")]
    Io(PathBuf, std::io::Error),
    #[error("{0}: {1}")]
    Json(PathBuf, serde_json::Error),
    #[error("there is no capture {0}")]
    NotFound(String),
}

/// The folder of captures.
#[derive(Clone, Debug)]
pub struct Store {
    dir: PathBuf,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

impl Store {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn file(&self, id: &str) -> Result<PathBuf, StoreError> {
        if !valid_id(id) {
            return Err(StoreError::NotFound(id.to_owned()));
        }
        Ok(self.dir.join(format!("{id}.json")))
    }

    pub fn save(&self, capture: &Capture) -> Result<(), StoreError> {
        std::fs::create_dir_all(&self.dir).map_err(|e| StoreError::Io(self.dir.clone(), e))?;
        let path = self.file(&capture.id)?;
        let text =
            serde_json::to_string_pretty(capture).map_err(|e| StoreError::Json(path.clone(), e))?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| StoreError::Io(tmp.clone(), e))?;
        std::fs::rename(&tmp, &path).map_err(|e| StoreError::Io(path.clone(), e))
    }

    pub fn load(&self, id: &str) -> Result<Capture, StoreError> {
        let path = self.file(id)?;
        let text = std::fs::read_to_string(&path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                StoreError::NotFound(id.to_owned())
            } else {
                StoreError::Io(path.clone(), e)
            }
        })?;
        serde_json::from_str(&text).map_err(|e| StoreError::Json(path, e))
    }

    pub fn delete(&self, id: &str) -> Result<(), StoreError> {
        let path = self.file(id)?;
        std::fs::remove_file(&path).map_err(|e| StoreError::Io(path, e))
    }

    pub fn rename(&self, id: &str, name: &str) -> Result<Capture, StoreError> {
        let mut c = self.load(id)?;
        c.name = name.to_owned();
        self.save(&c)?;
        Ok(c)
    }

    /// Every capture, newest first. Files that can't be read are left out (and logged).
    pub fn list(&self) -> Vec<Capture> {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut out: Vec<Capture> = entries
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| {
                let path = e.path();
                let text = std::fs::read_to_string(&path).ok()?;
                match serde_json::from_str::<Capture>(&text) {
                    Ok(c) => Some(c),
                    Err(err) => {
                        log::warn!("{}: {err}", path.display());
                        None
                    }
                }
            })
            .collect();
        out.sort_by(|a, b| b.created.cmp(&a.created));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sensitive_headers_never_reach_the_file() {
        let side = Side {
            request_headers: vec![("Authorization".into(), "Bearer secret".into())],
            headers: vec![
                ("Set-Cookie".into(), "sid=secret".into()),
                ("X-Ok".into(), "1".into()),
            ],
            body: "ñandú".into(),
            ..Side::default()
        }
        .sanitized(&default_redact(), 3);
        assert_eq!(side.request_headers[0].1, REDACTED);
        assert_eq!(side.headers[0].1, REDACTED);
        assert_eq!(side.headers[1].1, "1");
        assert_eq!(side.body, "ña");
        assert!(side.truncated);

        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().join("captures"));
        let c = Capture::new("first", side);
        store.save(&c).unwrap();
        let text = std::fs::read_to_string(store.dir().join(format!("{}.json", c.id))).unwrap();
        assert!(!text.contains("secret"));
        assert_eq!(store.list(), std::slice::from_ref(&c));
        assert_eq!(store.rename(&c.id, "renamed").unwrap().name, "renamed");
        assert!(matches!(store.load("../x"), Err(StoreError::NotFound(_))));
        store.delete(&c.id).unwrap();
        assert!(store.list().is_empty());
    }
}
