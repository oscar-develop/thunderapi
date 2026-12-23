use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::text::Lang;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    #[default]
    Dark,
    Light,
    System,
}

/// Where the response goes: beside the request or below it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ResponseLayout {
    #[default]
    Right,
    Below,
}

/// A client certificate (mTLS), as PEM files, and the server it is for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClientCert {
    /// `api.example.com`, `*.example.com` or with `:port`.
    pub host: String,
    pub cert: String,
    pub key: String,
}

/// A variable every collection sees. Not for secrets: it is kept in the settings file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GlobalVar {
    pub name: String,
    pub value: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub lang: Lang,
    pub theme: ThemeChoice,
    /// Interface scale, in percent.
    pub zoom_percent: u16,
    /// Ask GitHub at startup whether there is a new version.
    pub check_updates: bool,
    /// Version the user decided to skip: it is not announced again.
    pub skipped_version: String,

    /// Default time limit of a request, in milliseconds; 0, none.
    pub timeout_ms: u64,
    /// New requests start with these two; each one keeps its own.
    pub follow_redirects: bool,
    pub max_redirects: u32,
    /// Check TLS certificates. Turning it off is shown in the status bar all the time.
    pub verify_tls: bool,
    /// Store cookies sent by the servers and send them back, per collection.
    pub store_cookies: bool,
    /// Largest body kept in memory, in megabytes. Bigger ones are cut, with a notice.
    pub max_body_mb: u32,
    /// Bodies bigger than this are shown as plain text, without colours or tree, in kilobytes.
    pub pretty_limit_kb: u32,
    /// Proxy for every request (`http://host:port`); empty, none (or the system's, below).
    pub proxy: String,
    /// Use the `HTTP_PROXY`/`HTTPS_PROXY`/`NO_PROXY` variables of the system.
    pub system_proxy: bool,
    /// Extra certificate authorities, as PEM files.
    pub ca_files: Vec<String>,
    /// Keep the default authorities as well as the extra ones.
    pub keep_default_ca: bool,
    pub client_certs: Vec<ClientCert>,
    pub globals: Vec<GlobalVar>,

    pub response_layout: ResponseLayout,
    /// Wrap long lines in the body editors and the response.
    pub wrap_lines: bool,
    /// Ask before closing a tab with unsaved changes.
    pub confirm_unsaved: bool,
    /// Requests kept in the history.
    pub history_limit: u32,
    /// Keep the bodies of the responses in the history.
    pub history_bodies: bool,
    /// Remember the history when ThunderAPI closes: what was sent and its result, never headers
    /// nor bodies.
    pub history_saved: bool,
    /// Largest capture body, in megabytes.
    pub capture_limit_mb: u32,
    /// Headers hidden in captures and history, besides the usual ones.
    pub redact_headers: Vec<String>,
    /// Time limit of a script, in milliseconds.
    pub script_timeout_ms: u64,
    /// Scripts may send requests of their own (`bru.sendRequest`, `bru.runRequest`).
    pub script_network: bool,
    /// Folder offered for new collections.
    pub collections_dir: String,
    /// Command that opens a file in an editor (`code`, `notepad++`…); empty, the system's default.
    pub editor: String,
    /// Collapsed folders of the collection list.
    pub folded: BTreeSet<String>,
    /// The folders of that list in the order the user gave them.
    pub folder_order: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            lang: Lang::Es,
            theme: ThemeChoice::Dark,
            zoom_percent: 100,
            check_updates: true,
            skipped_version: String::new(),
            timeout_ms: 0,
            follow_redirects: true,
            max_redirects: 5,
            verify_tls: true,
            store_cookies: true,
            max_body_mb: 64,
            pretty_limit_kb: 4096,
            proxy: String::new(),
            system_proxy: true,
            ca_files: Vec::new(),
            keep_default_ca: true,
            client_certs: Vec::new(),
            globals: Vec::new(),
            response_layout: ResponseLayout::Right,
            wrap_lines: true,
            confirm_unsaved: true,
            history_limit: 500,
            history_bodies: true,
            history_saved: true,
            capture_limit_mb: 16,
            redact_headers: Vec::new(),
            script_timeout_ms: 10_000,
            script_network: true,
            collections_dir: String::new(),
            editor: String::new(),
            folded: BTreeSet::new(),
            folder_order: Vec::new(),
        }
    }
}

impl Settings {
    /// Fixes impossible values from a hand-edited file.
    pub fn sanitized(mut self) -> Self {
        self.zoom_percent = self.zoom_percent.clamp(60, 200);
        self.max_redirects = self.max_redirects.min(100);
        self.max_body_mb = self.max_body_mb.clamp(1, 2048);
        self.pretty_limit_kb = self.pretty_limit_kb.clamp(64, 512 * 1024);
        self.history_limit = self.history_limit.min(100_000);
        self.capture_limit_mb = self.capture_limit_mb.clamp(1, 512);
        self.script_timeout_ms = self.script_timeout_ms.clamp(100, 10 * 60 * 1000);
        self.redact_headers.retain(|h| !h.trim().is_empty());
        self.ca_files.retain(|f| !f.trim().is_empty());
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn impossible_values_are_fixed() {
        let s = Settings {
            zoom_percent: 5,
            max_body_mb: 0,
            script_timeout_ms: 1,
            redact_headers: vec![" ".into(), "X-Api-Key".into()],
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(s.zoom_percent, 60);
        assert_eq!(s.max_body_mb, 1);
        assert_eq!(s.script_timeout_ms, 100);
        assert_eq!(s.redact_headers, ["X-Api-Key"]);
    }

    #[test]
    fn missing_fields_take_the_default() {
        let s: Settings = serde_json::from_str(r#"{"lang":"ca"}"#).unwrap();
        assert_eq!(s.lang, Lang::Ca);
        assert!(s.verify_tls);
        assert_eq!(s.max_redirects, 5);
    }
}
