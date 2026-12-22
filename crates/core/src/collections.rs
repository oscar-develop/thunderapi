//! The saved collections and the session (what was open).

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// A collection folder the user has opened at some point.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollectionEntry {
    /// The folder with `opencollection.yml`.
    pub path: PathBuf,
    /// Name shown; by default the folder's (the collection's own name replaces it once read).
    pub name: String,
    /// Group in the collection list; empty, none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub folder: String,
}

impl CollectionEntry {
    pub fn new(path: PathBuf) -> Self {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        Self {
            path,
            name,
            folder: String::new(),
        }
    }
}

/// A request sent, as it is remembered between runs. The address is the one written in the
/// request, with its `{{variables}}`: their values may be secret.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HistoryRecord {
    /// Local time, `2026-12-22 10:31:05`.
    pub at: String,
    pub id: String,
    pub name: String,
    pub method: String,
    pub url: String,
    pub environment: String,
    /// 0, no answer.
    pub status: u16,
    pub time_ms: u64,
}

/// Records kept of each collection.
pub const HISTORY_KEPT: usize = 100;

/// What was open in one collection.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CollectionSession {
    /// Open request tabs, as paths relative to the collection folder, in order.
    pub open: Vec<String>,
    /// The tab in front.
    pub active: Option<usize>,
    /// Name of the selected environment; empty, none.
    pub environment: String,
    /// Folders unfolded in the sidebar, relative to the collection.
    pub expanded: Vec<String>,
    /// The last requests sent, the newest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<HistoryRecord>,
}

/// What was open when ThunderAPI closed, to restore it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    /// Open collection tabs, in order.
    pub tabs: Vec<PathBuf>,
    /// Active tab; `None`, the collection list.
    pub active: Option<usize>,
    /// State of each open collection, by path.
    pub collections: BTreeMap<String, CollectionSession>,
    /// Sizes of the split panels, by name.
    pub splits: BTreeMap<String, f32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_is_the_folder() {
        let entry = CollectionEntry::new(PathBuf::from("/tmp/pet-store"));
        assert_eq!(entry.name, "pet-store");
        assert!(entry.folder.is_empty());
    }
}
