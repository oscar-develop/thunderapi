//! The collection's own thread: it owns the tree, writes every change to disk in order and
//! watches the folder for changes made by other programs (Git, an editor, Bruno).
//!
//! The interface never touches the files: it sends a command and gets a new snapshot of the
//! tree back, so a slow disk never freezes the window.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use thunderapi_collection::tree::{self, Collection};
use thunderapi_collection::watch::Watch;
use thunderapi_collection::{CollectionInfo, Environment, Folder, Request};
use thunderapi_core::UiError;
use thunderapi_core::link::{Emitter, RequestId, UiLink, Waker, WorkerLink, link};

use crate::i18n;

#[derive(Debug)]
pub enum Cmd {
    SaveRequest(String, Box<Request>),
    SaveFolder(String, Box<Folder>),
    SaveInfo(Box<CollectionInfo>),
    /// `old_name` empty creates it.
    SaveEnvironment(String, Box<Environment>),
    DeleteEnvironment(String),
    CreateRequest(String, Box<Request>),
    CreateFolder(String, String),
    Rename(String, String),
    Delete(String),
    Clone(String, String),
    Move(String, String),
    Reorder(Vec<String>),
}

#[derive(Debug)]
pub enum Evt {
    Snapshot(Arc<Collection>),
    /// A request or folder was created with this id.
    Created(String),
    /// An item changed its id (renamed or moved): `(old, new)`.
    Moved(String, String),
    Deleted(String),
    /// Files changed by another program: their ids.
    Outside(Vec<String>),
    Failed(UiError),
}

pub struct Worker {
    pub link: UiLink<Cmd, Evt>,
}

impl Worker {
    /// Opens the collection on its thread; the first event is its snapshot, or the error.
    pub fn start(root: PathBuf, waker: Waker) -> std::io::Result<Self> {
        let (ui, worker) = link(32, waker.clone());
        std::thread::Builder::new()
            .name("collection".into())
            .spawn(move || run(root, worker, waker))?;
        Ok(Self { link: ui })
    }
}

fn run(root: PathBuf, mut worker: WorkerLink<Cmd, Evt>, waker: Waker) {
    let out = worker.emitter();
    let id = RequestId::UNSOLICITED;
    let mut collection = match Collection::open(&root) {
        Ok(c) => c,
        Err(e) => {
            let _ = out.blocking_send(id, Evt::Failed(open_error(&e)));
            return;
        }
    };
    if out
        .blocking_send(id, Evt::Snapshot(Arc::new(collection.clone())))
        .is_err()
    {
        return;
    }
    let watch = {
        let waker = waker.clone();
        Watch::start(&root, move || waker())
            .inspect_err(|e| log::warn!("the collection folder cannot be watched: {e}"))
            .ok()
    };
    loop {
        let request = match &watch {
            Some(w) => match wait(&mut worker) {
                Wait::Command(r) => r,
                Wait::Timeout => {
                    let changes = w.drain();
                    if !changes.is_empty() && outside(&mut collection, changes, &out).is_err() {
                        return;
                    }
                    continue;
                }
                Wait::Closed => return,
            },
            None => match worker.blocking_recv() {
                Some(r) => r,
                None => return,
            },
        };
        if handle(&mut collection, request.id, request.cmd, &out).is_err() {
            return;
        }
    }
}

enum Wait {
    Command(thunderapi_core::link::Request<Cmd>),
    Timeout,
    Closed,
}

/// Waits a little for a command, so the watcher is looked at a few times a second.
fn wait(worker: &mut WorkerLink<Cmd, Evt>) -> Wait {
    let deadline = std::time::Instant::now() + Duration::from_millis(250);
    loop {
        match worker.try_next() {
            Ok(Some(r)) => return Wait::Command(r),
            Ok(None) => {}
            Err(_) => return Wait::Closed,
        }
        if std::time::Instant::now() >= deadline {
            return Wait::Timeout;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn outside(
    collection: &mut Collection,
    changes: Vec<String>,
    out: &Emitter<Evt>,
) -> Result<(), thunderapi_core::link::Closed> {
    let mut changed = Vec::new();
    let mut reopen = false;
    for path in changes {
        match collection.reload_file(&path) {
            Ok(true) => changed.push(path),
            Ok(false) => {}
            Err(e) => {
                log::warn!("{path}: {e}");
                reopen = true;
            }
        }
    }
    if reopen {
        match Collection::open(&collection.root) {
            Ok(c) => *collection = c,
            Err(e) => {
                out.blocking_send(RequestId::UNSOLICITED, Evt::Failed(open_error(&e)))?;
                return Ok(());
            }
        }
    }
    if changed.is_empty() && !reopen {
        return Ok(());
    }
    out.blocking_send(
        RequestId::UNSOLICITED,
        Evt::Snapshot(Arc::new(collection.clone())),
    )?;
    out.blocking_send(RequestId::UNSOLICITED, Evt::Outside(changed))
}

fn handle(
    collection: &mut Collection,
    id: RequestId,
    cmd: Cmd,
    out: &Emitter<Evt>,
) -> Result<(), thunderapi_core::link::Closed> {
    let result: tree::Result<Option<Evt>> = match cmd {
        Cmd::SaveRequest(at, request) => collection.save_request(&at, *request).map(|_| None),
        Cmd::SaveFolder(at, folder) => collection.save_folder(&at, *folder).map(|_| None),
        Cmd::SaveInfo(info) => collection.save_info(*info).map(|_| None),
        Cmd::SaveEnvironment(old, env) => collection.save_environment(&old, *env).map(|_| None),
        Cmd::DeleteEnvironment(name) => collection.delete_environment(&name).map(|()| None),
        Cmd::CreateRequest(parent, request) => collection
            .create_request(&parent, *request)
            .map(|new| Some(Evt::Created(new))),
        Cmd::CreateFolder(parent, name) => collection
            .create_folder(&parent, &name)
            .map(|new| Some(Evt::Created(new))),
        Cmd::Rename(at, name) => collection
            .rename(&at, &name)
            .map(|new| Some(Evt::Moved(at, new))),
        Cmd::Delete(at) => collection.delete(&at).map(|()| Some(Evt::Deleted(at))),
        Cmd::Clone(at, name) => collection
            .clone_request(&at, &name)
            .map(|new| Some(Evt::Created(new))),
        Cmd::Move(at, folder) => collection
            .move_to(&at, &folder)
            .map(|new| Some(Evt::Moved(at, new))),
        Cmd::Reorder(ids) => collection.reorder(&ids).map(|()| None),
    };
    match result {
        Ok(evt) => {
            out.blocking_send(id, Evt::Snapshot(Arc::new(collection.clone())))?;
            if let Some(evt) = evt {
                out.blocking_send(id, evt)?;
            }
            Ok(())
        }
        Err(e) => {
            log::warn!("collection: {e}");
            let error = match &e {
                tree::Error::Conflict(_) => UiError::new(i18n::CHANGED_OUTSIDE, e),
                tree::Error::Exists(_) => UiError::new(i18n::ALREADY_EXISTS, e),
                tree::Error::BadName(_) => UiError::new(i18n::BAD_NAME, e),
                _ => UiError::new(i18n::SAVE_FAILED, e),
            };
            // The tree is sent again: a failed write may have left it as it was on disk.
            out.blocking_send(id, Evt::Snapshot(Arc::new(collection.clone())))?;
            out.blocking_send(id, Evt::Failed(error))
        }
    }
}

pub fn open_error(e: &tree::Error) -> UiError {
    match e {
        tree::Error::Legacy(_) => {
            UiError::new(i18n::LEGACY_BRUNO, e).with_hint(i18n::tr(i18n::LEGACY_BRUNO_HINT))
        }
        tree::Error::NotACollection(_) => UiError::new(i18n::NOT_A_COLLECTION, e),
        _ => UiError::new(i18n::OPEN_FAILED, e),
    }
}
