//! Changes made to a collection by other programs (Git, an editor, Bruno).

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use notify::{RecommendedWatcher, RecursiveMode, Watcher};

/// Watches the collection folder. Each change arrives as the path relative to the collection.
pub struct Watch {
    _watcher: RecommendedWatcher,
    pub changes: mpsc::Receiver<String>,
}

impl Watch {
    pub fn start(root: &Path, wake: impl Fn() + Send + 'static) -> notify::Result<Self> {
        let (tx, changes) = mpsc::channel();
        let base: PathBuf = root.to_owned();
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                let Ok(event) = event else { return };
                if matches!(event.kind, notify::EventKind::Access(_)) {
                    return;
                }
                for path in event.paths {
                    let Ok(rel) = path.strip_prefix(&base) else {
                        continue;
                    };
                    let rel = rel.to_string_lossy().replace('\\', "/");
                    if rel
                        .split('/')
                        .any(|p| p.starts_with('.') || p == "node_modules")
                    {
                        continue;
                    }
                    let _ = tx.send(rel);
                }
                wake();
            })?;
        watcher.watch(root, RecursiveMode::Recursive)?;
        Ok(Self {
            _watcher: watcher,
            changes,
        })
    }

    /// Everything that changed since the last call.
    pub fn drain(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        while let Ok(path) = self.changes.recv_timeout(Duration::ZERO) {
            if !out.contains(&path) {
                out.push(path);
            }
        }
        out
    }
}
