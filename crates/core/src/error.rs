use std::path::PathBuf;

use crate::text::Text;

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("the user's configuration folder was not found")]
    NoConfigDir,
    #[error("disk error in {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("the data could not be serialized: {0}")]
    Serialize(#[from] serde_json::Error),
    #[error("{path} was written by a newer version of ThunderAPI (format {found})")]
    NewerFormat { path: PathBuf, found: u32 },
    #[error("system keyring: {0}")]
    Keyring(String),
}

impl CoreError {
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

/// Error ready to show to the user: a translated title and the technical detail as it is
/// (for Git, its real output, which the user can copy).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiError {
    pub title: Text,
    pub detail: String,
    /// What the user can do about it.
    pub hint: Option<String>,
}

impl UiError {
    pub fn new(title: Text, detail: impl ToString) -> Self {
        Self {
            title,
            detail: detail.to_string(),
            hint: None,
        }
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}
