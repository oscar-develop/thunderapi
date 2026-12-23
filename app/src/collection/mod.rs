//! An open collection: the tree on the left, the open requests (and folder settings, the
//! runner and the comparator) as tabs on the right, the environment selector on top.

pub mod compare;
pub mod complete;
pub mod dialogs;
pub mod environments;
pub mod fields;
pub mod folder;
pub mod request;
pub mod response;
pub mod runner;
pub mod script;
pub mod script_api;
pub mod sidebar;
pub mod socket;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Align, CentralPanel, Frame, Layout, Margin, Panel, RichText, Ui};
use serde_json::Value as Json;
use thunderapi_collection::tree::Collection;
use thunderapi_collection::{Auth, Environment, Request, RequestKind};
use thunderapi_compare::capture::{Capture, SENSITIVE_HEADERS, Store};
use thunderapi_core::UiError;
use thunderapi_core::collections::{CollectionSession, HISTORY_KEPT, HistoryRecord};
use thunderapi_core::link::Poll;
use thunderapi_core::secrets::Secret;
use thunderapi_core::settings::{ResponseLayout, Settings};
use thunderapi_engine::exec::{self, Outcome};
use thunderapi_engine::prepare::{self, AuthSource};
use thunderapi_engine::runner as engine_runner;
use thunderapi_engine::{http, oauth2, ws};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::i18n::{self, tr};
use crate::send::{self, Session, Shared};
use crate::theme::{self, palette};
use crate::widgets::controls;
use crate::widgets::icons;
use crate::widgets::tabs::{Tab, TabEvent, tabs};
use crate::worker::{Cmd, Evt, Worker};

use dialogs::Dialog;
use fields::Names;
use request::{Act, RequestTab, Running};
use runner::RunnerOut;

/// Bytes of the answers kept in the history between all of them.
const HISTORY_BYTES: usize = 64 * 1024 * 1024;

/// A file being saved: where, or why it couldn't be.
type Saving = oneshot::Receiver<Option<Result<PathBuf, String>>>;

/// What the window lends a collection tab while it is drawn or polled.
pub struct TabCx<'a> {
    pub settings: &'a Settings,
    pub shared: &'a Shared,
    pub runtime: &'a tokio::runtime::Handle,
    pub waker: &'a thunderapi_core::link::Waker,
    pub captures: &'a Store,
}

/// What the collection asks the window to do.
#[derive(Debug)]
pub enum Out {
    Error(UiError),
    Toast(String, bool),
    LoadSecret(String),
    SaveSecret(String, Option<Secret>),
}

/// Answers of the work done in the background.
pub enum Msg {
    Sent {
        key: u64,
        outcome: Box<Outcome>,
        runtime: Vec<(String, Json)>,
        environment: String,
        /// The address as it is written, without the values of its variables.
        url: String,
    },
    Socket {
        key: u64,
        event: ws::Event,
    },
    Token {
        key: u64,
        result: Result<(), String>,
    },
    Runner {
        key: u64,
        event: engine_runner::Event,
    },
    RunnerEnd {
        key: u64,
        runtime: Vec<(String, Json)>,
    },
    Compare {
        key: u64,
        side: usize,
        outcome: Box<Outcome>,
    },
    Captured(Result<String, String>),
}

pub enum Page {
    Request(Box<RequestTab>),
    Folder(Box<folder::FolderPage>),
    Runner(Box<runner::RunnerPage>),
    Compare(Box<compare::ComparePage>),
}

impl Page {
    pub fn key(&self) -> u64 {
        match self {
            Page::Request(r) => r.key,
            Page::Folder(f) => f.key,
            Page::Runner(r) => r.key,
            Page::Compare(c) => c.key,
        }
    }

    fn dirty(&self) -> bool {
        match self {
            Page::Request(r) => r.dirty(),
            Page::Folder(f) => f.dirty(),
            _ => false,
        }
    }

    fn busy(&self) -> bool {
        match self {
            Page::Request(r) => r.busy(),
            Page::Runner(r) => r.running.is_some(),
            Page::Compare(c) => c.busy(),
            Page::Folder(_) => false,
        }
    }
}

/// One request sent, as the history keeps it (sensitive headers hidden).
pub struct HistoryEntry {
    pub record: HistoryRecord,
    /// Only of the ones sent since ThunderAPI is open.
    pub outcome: Option<Box<Outcome>>,
}

impl HistoryEntry {
    fn bytes(&self) -> usize {
        let Some(o) = &self.outcome else { return 0 };
        o.response.as_ref().map_or(0, |r| r.body.len())
            + o.sent.as_ref().map_or(0, |s| s.body.len())
    }
}

pub struct CollectionTab {
    pub path: PathBuf,
    pub name: String,
    worker: Option<Worker>,
    pub collection: Option<Arc<Collection>>,
    pub failed: Option<UiError>,
    pub pages: Vec<Page>,
    pub active: Option<usize>,
    next_key: u64,
    /// Selected environment; empty, none.
    pub environment: String,
    /// Secret values of the environments, by [`send::local_key`].
    pub secrets: HashMap<String, String>,
    /// Keyring keys asked for, with their local key.
    asked: HashMap<String, String>,
    pub session: Session,
    tx: mpsc::UnboundedSender<Msg>,
    rx: mpsc::UnboundedReceiver<Msg>,
    pub out: Vec<Out>,
    pub expanded: HashSet<String>,
    pub selected: Option<String>,
    pub dialog: Option<Dialog>,
    /// The dialog has been drawn already: its first field had the focus.
    pub dialog_shown: bool,
    /// The last answers given to `{{?Questions}}`, to offer them again.
    answers: HashMap<String, String>,
    saving: Vec<Saving>,
    pub environments: Option<environments::EnvEditor>,
    pub history: VecDeque<HistoryEntry>,
    pub show_history: bool,
    pub filter: String,
    /// What to open once the tree is read (the saved session).
    restore: Option<CollectionSession>,
    /// A request or folder just created: it is opened when the worker says its id.
    open_created: bool,
    /// A response of the history to show once its request's tab is open.
    pub pending_history: Option<(String, Box<Outcome>)>,
    /// Actions asked from outside the page (the tree), done on the next frame.
    queued: Vec<(usize, Act)>,
}

impl CollectionTab {
    pub fn start(
        path: PathBuf,
        waker: thunderapi_core::link::Waker,
        restore: Option<CollectionSession>,
    ) -> Self {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        let worker = Worker::start(path.clone(), waker)
            .inspect_err(|e| log::error!("the collection thread could not start: {e}"))
            .ok();
        let (tx, rx) = mpsc::unbounded_channel();
        let environment = restore
            .as_ref()
            .map(|r| r.environment.clone())
            .unwrap_or_default();
        let expanded = restore
            .as_ref()
            .map(|r| r.expanded.iter().cloned().collect())
            .unwrap_or_default();
        Self {
            path,
            name,
            worker,
            collection: None,
            failed: None,
            pages: Vec::new(),
            active: None,
            next_key: 1,
            environment,
            secrets: HashMap::new(),
            asked: HashMap::new(),
            session: Session::default(),
            tx,
            rx,
            out: Vec::new(),
            expanded,
            selected: None,
            dialog: None,
            dialog_shown: false,
            answers: HashMap::new(),
            saving: Vec::new(),
            environments: None,
            history: restore
                .iter()
                .flat_map(|r| r.history.iter().cloned())
                .map(|record| HistoryEntry {
                    record,
                    outcome: None,
                })
                .collect(),
            show_history: false,
            filter: String::new(),
            restore,
            open_created: false,
            pending_history: None,
            queued: Vec::new(),
        }
    }

    /// The next item the worker creates is opened.
    pub fn open_created_next(&mut self) {
        self.open_created = true;
    }

    /// Copies the page's request as a cURL command (shown in a dialog to copy).
    pub fn copy_curl(&mut self, index: usize) {
        self.queued.push((index, Act::CopyCurl));
    }

    pub fn busy(&self) -> bool {
        self.pages.iter().any(Page::busy)
    }

    pub fn dirty(&self) -> bool {
        self.pages.iter().any(Page::dirty) || self.environments.as_ref().is_some_and(|e| e.dirty())
    }

    /// Why closing the tab would lose something, if it would.
    pub fn close_guard(&self) -> Option<String> {
        let names: Vec<String> = self
            .pages
            .iter()
            .filter(|p| p.dirty())
            .map(|p| self.page_title(p))
            .collect();
        if !names.is_empty() {
            return Some(format!("{} {}", tr(i18n::UNSAVED_IN), names.join(", ")));
        }
        self.busy().then(|| tr(i18n::REQUESTS_RUNNING).to_owned())
    }

    pub fn session_state(&self, keep_history: bool) -> CollectionSession {
        let open: Vec<String> = self
            .pages
            .iter()
            .filter_map(|p| match p {
                Page::Request(r) => Some(r.id.clone()),
                _ => None,
            })
            .collect();
        let active = self.active.and_then(|i| match self.pages.get(i) {
            Some(Page::Request(r)) => open.iter().position(|id| *id == r.id),
            _ => None,
        });
        let mut expanded: Vec<String> = self.expanded.iter().cloned().collect();
        expanded.sort();
        CollectionSession {
            open,
            active,
            environment: self.environment.clone(),
            expanded,
            history: if keep_history {
                let entries = self.history.iter().take(HISTORY_KEPT);
                entries.map(|e| e.record.clone()).collect()
            } else {
                Vec::new()
            },
        }
    }

    fn next_key(&mut self) -> u64 {
        self.next_key += 1;
        self.next_key
    }

    pub fn send_cmd(&mut self, cmd: Cmd) {
        match &self.worker {
            Some(w) => {
                w.link.send(cmd);
            }
            None => self
                .out
                .push(Out::Error(UiError::new(i18n::SAVE_FAILED, ""))),
        }
    }

    pub fn environment(&self) -> Option<&Environment> {
        let c = self.collection.as_ref()?;
        if self.environment.is_empty() {
            return None;
        }
        c.environment(&self.environment)
    }

    /// Reads the background answers. `true` if there is more to read.
    pub fn poll(&mut self, budget: Duration, cx: &TabCx<'_>) -> bool {
        let mut more = false;
        let mut events = Vec::new();
        if let Some(worker) = &mut self.worker {
            match worker.link.poll(budget, |e| events.push(e.body)) {
                Poll::Idle => {}
                Poll::More => more = true,
                Poll::Closed => self.worker = None,
            }
        }
        for event in events {
            self.worker_event(event);
        }
        // A server may talk faster than the window draws.
        let started = Instant::now();
        while let Ok(msg) = self.rx.try_recv() {
            self.message(msg, cx);
            if started.elapsed() > budget {
                more = true;
                break;
            }
        }
        self.saving.retain_mut(|rx| match rx.try_recv() {
            Ok(Some(Ok(path))) => {
                let text = format!("{} {}", tr(i18n::SAVED_IN), path.display());
                self.out.push(Out::Toast(text, true));
                false
            }
            Ok(Some(Err(e))) => {
                self.out
                    .push(Out::Error(UiError::new(i18n::SAVE_FAILED, e)));
                false
            }
            Err(oneshot::error::TryRecvError::Empty) => true,
            Ok(None) | Err(oneshot::error::TryRecvError::Closed) => false,
        });
        for page in &mut self.pages {
            if let Page::Request(r) = page
                && let Some((row, rx)) = &mut r.picking
            {
                match rx.try_recv() {
                    Ok(picked) => {
                        let row = *row;
                        r.picking = None;
                        if let Some(path) = picked {
                            let shown = relative(&self.path, &path);
                            request::add_file(&mut r.draft, row, shown);
                        }
                    }
                    Err(tokio::sync::oneshot::error::TryRecvError::Closed) => r.picking = None,
                    Err(tokio::sync::oneshot::error::TryRecvError::Empty) => {}
                }
            }
            if let Page::Runner(r) = page
                && let Err(e) = r.poll_data()
            {
                self.out
                    .push(Out::Error(UiError::new(i18n::LOAD_DATA_FAILED, e)));
            }
        }
        more
    }

    fn worker_event(&mut self, event: Evt) {
        match event {
            Evt::Snapshot(c) => {
                self.name = c.name().to_owned();
                self.failed = None;
                self.apply_snapshot(&c);
                for problem in &c.problems {
                    log::warn!("{}: {}", problem.path, problem.message);
                }
                self.collection = Some(c);
                self.ask_secrets();
                if let Some(restore) = self.restore.take() {
                    for id in &restore.open {
                        self.open_request(id);
                    }
                    if let Some(i) = restore.active
                        && let Some(id) = restore.open.get(i)
                    {
                        self.active = self
                            .pages
                            .iter()
                            .position(|p| matches!(p, Page::Request(r) if r.id == *id));
                    }
                }
            }
            Evt::Created(id) => {
                if self.open_created {
                    self.open_created = false;
                    let is_folder = self
                        .collection
                        .as_ref()
                        .and_then(|c| c.find(&id))
                        .is_some_and(|n| n.is_folder());
                    if is_folder {
                        self.expanded.insert(id.clone());
                    } else {
                        self.open_request(&id);
                    }
                }
                let parent = thunderapi_collection::tree::parent_id(&id);
                if !parent.is_empty() {
                    self.expanded.insert(parent);
                }
                self.selected = Some(id);
            }
            Evt::Moved(old, new) => {
                for page in &mut self.pages {
                    match page {
                        Page::Request(r) if r.id == old || r.id.starts_with(&format!("{old}/")) => {
                            r.id = format!("{new}{}", &r.id[old.len()..]);
                        }
                        Page::Folder(f) if f.id == old || f.id.starts_with(&format!("{old}/")) => {
                            f.id = format!("{new}{}", &f.id[old.len()..]);
                        }
                        _ => {}
                    }
                }
                if self.expanded.remove(&old) {
                    self.expanded.insert(new.clone());
                }
                self.selected = Some(new);
            }
            Evt::Deleted(id) => {
                let gone = |page_id: &str| page_id == id || page_id.starts_with(&format!("{id}/"));
                self.pages.retain(|p| match p {
                    Page::Request(r) => !gone(&r.id),
                    Page::Folder(f) => !gone(&f.id),
                    _ => true,
                });
                self.fix_active();
            }
            Evt::Outside(ids) => {
                if !ids.is_empty() {
                    log::info!("changed outside: {}", ids.join(", "));
                }
            }
            Evt::Failed(error) => {
                if self.collection.is_none() {
                    self.failed = Some(error.clone());
                }
                self.out.push(Out::Error(error));
            }
        }
    }

    /// A new tree: open pages take what changed on disk, unless they have changes of their own.
    fn apply_snapshot(&mut self, c: &Collection) {
        for page in &mut self.pages {
            match page {
                Page::Request(r) => {
                    if let Some(saved) = c.find(&r.id).and_then(|n| n.request()) {
                        if !r.dirty() {
                            r.draft = saved.clone();
                        }
                        r.saved = saved.clone();
                    }
                }
                Page::Folder(f) => f.refresh(c),
                _ => {}
            }
        }
        if let Some(editor) = &mut self.environments {
            editor.refresh(c);
        }
        if !self.environment.is_empty() && c.environment(&self.environment).is_none() {
            self.environment.clear();
        }
    }

    /// Asks the keyring for the secret values of every environment not asked for yet.
    fn ask_secrets(&mut self) {
        let Some(c) = &self.collection else { return };
        let mut asks = Vec::new();
        for file in &c.environments {
            for v in file
                .env
                .variables
                .iter()
                .filter(|v| v.secret && !v.name.is_empty())
            {
                let key = send::secret_key(&c.root, &file.env.name, &v.name);
                if !self.asked.contains_key(&key) {
                    asks.push((key, send::local_key(&file.env.name, &v.name)));
                }
            }
        }
        for (key, local) in asks {
            self.asked.insert(key.clone(), local);
            self.out.push(Out::LoadSecret(key));
        }
    }

    /// A secret the keyring answered. `false` if it isn't this tab's.
    pub fn secret(&mut self, key: &str, value: Option<Secret>) -> bool {
        let Some(local) = self.asked.get(key) else {
            return false;
        };
        if let Some(v) = value {
            self.secrets.insert(local.clone(), v.expose().to_owned());
        }
        if let Some(editor) = &mut self.environments {
            editor.secrets_arrived(&self.secrets);
        }
        true
    }

    /// Saves the secret values of an environment in the keyring (and forgets deleted ones).
    pub fn store_secrets(&mut self, env: &Environment, old: Option<&Environment>) {
        let root = self.path.clone();
        for v in env
            .variables
            .iter()
            .filter(|v| v.secret && !v.name.is_empty())
        {
            let local = send::local_key(&env.name, &v.name);
            let value = self.secrets.get(&local).cloned().unwrap_or_default();
            let key = send::secret_key(&root, &env.name, &v.name);
            self.asked.insert(key.clone(), local);
            let secret = (!value.is_empty()).then(|| Secret::new(value));
            self.out.push(Out::SaveSecret(key, secret));
        }
        if let Some(old) = old {
            for v in old.variables.iter().filter(|v| v.secret) {
                let still = env.name == old.name
                    && env.variables.iter().any(|n| n.secret && n.name == v.name);
                if !still {
                    let key = send::secret_key(&root, &old.name, &v.name);
                    self.out.push(Out::SaveSecret(key, None));
                }
            }
        }
    }

    fn message(&mut self, msg: Msg, cx: &TabCx<'_>) {
        match msg {
            Msg::Sent {
                key,
                outcome,
                runtime,
                environment,
                url,
            } => {
                self.session.runtime = runtime;
                self.apply_changes(&outcome, &environment);
                let id_name = self.pages.iter_mut().find_map(|p| match p {
                    Page::Request(r) if r.key == key => {
                        r.running = None;
                        r.view.reset();
                        r.sent_env.clone_from(&environment);
                        r.outcome = Some(outcome.clone());
                        Some((r.id.clone(), r.draft.name.clone(), r.draft.method.clone()))
                    }
                    _ => None,
                });
                if let Some((id, name, method)) = id_name {
                    let record = HistoryRecord {
                        at: jiff::ZonedDateTime::now()
                            .strftime("%Y-%m-%d %H:%M:%S")
                            .to_string(),
                        id,
                        name,
                        method,
                        url: written_url(&url),
                        environment,
                        status: outcome.response.as_ref().map_or(0, |r| r.status),
                        time_ms: outcome
                            .response
                            .as_ref()
                            .map_or(0, |r| r.time.as_millis() as u64),
                    };
                    self.remember(record, &outcome, cx.settings);
                }
            }
            Msg::Socket { key, event } => {
                if let Some(Page::Request(r)) = self.pages.iter_mut().find(|p| p.key() == key) {
                    r.socket.event(event);
                }
            }
            Msg::Token { key, result } => {
                match result {
                    Ok(()) => self
                        .out
                        .push(Out::Toast(tr(i18n::TOKEN_RECEIVED).to_owned(), true)),
                    Err(e) => self
                        .out
                        .push(Out::Error(UiError::new(i18n::TOKEN_FAILED, e))),
                }
                let _ = key;
            }
            Msg::Runner { key, event } => {
                let changes = match &event {
                    engine_runner::Event::Finished { outcome, .. } => Some(outcome.clone()),
                    _ => None,
                };
                let Some(Page::Runner(r)) = self.pages.iter_mut().find(|p| p.key() == key) else {
                    return;
                };
                r.event(event);
                if let Some(outcome) = changes {
                    // The one it started with: another may be chosen by now.
                    let env = r.environment.clone();
                    self.apply_changes(&outcome, &env);
                }
            }
            Msg::RunnerEnd { key, runtime } => {
                self.session.runtime = runtime;
                if let Some(Page::Runner(r)) = self.pages.iter_mut().find(|p| p.key() == key) {
                    r.running = None;
                }
            }
            Msg::Compare { key, side, outcome } => {
                if let Some(Page::Compare(c)) = self.pages.iter_mut().find(|p| p.key() == key) {
                    let mut redact = thunderapi_compare::capture::default_redact();
                    redact.extend(cx.settings.redact_headers.iter().cloned());
                    c.arrived(side, *outcome, &redact);
                }
            }
            Msg::Captured(result) => match result {
                Ok(name) => self
                    .out
                    .push(Out::Toast(format!("{} {name}", tr(i18n::CAPTURED)), true)),
                Err(e) => self
                    .out
                    .push(Out::Error(UiError::new(i18n::CAPTURE_FAILED, e))),
            },
        }
    }

    /// `bru.setEnvVar` and `bru.setGlobalEnvVar` changes of a run.
    fn apply_changes(&mut self, outcome: &Outcome, environment: &str) {
        send::apply_globals(&mut self.session.globals, &outcome.global_changes);
        if outcome.env_changes.is_empty() || environment.is_empty() {
            return;
        }
        let Some(c) = &self.collection else { return };
        let Some(mut env) = c.environment(environment).cloned() else {
            return;
        };
        let overrides = self
            .session
            .overrides
            .entry(environment.to_owned())
            .or_default();
        let (write, secrets) =
            send::apply_env_changes(&mut env, &outcome.env_changes, &mut self.secrets, overrides);
        for (name, value) in secrets {
            let key = send::secret_key(&self.path, &env.name, &name);
            self.out.push(Out::SaveSecret(key, value.map(Secret::new)));
        }
        if write {
            self.send_cmd(Cmd::SaveEnvironment(env.name.clone(), Box::new(env)));
        }
    }

    fn remember(&mut self, record: HistoryRecord, outcome: &Outcome, settings: &Settings) {
        if settings.history_limit == 0 {
            return;
        }
        let mut kept = outcome.clone();
        let hidden: Vec<String> = SENSITIVE_HEADERS
            .iter()
            .map(|h| (*h).to_owned())
            .chain(settings.redact_headers.iter().cloned())
            .collect();
        let redact = |headers: &mut Vec<(String, String)>| {
            for (k, v) in headers.iter_mut() {
                if hidden.iter().any(|h| h.eq_ignore_ascii_case(k)) {
                    *v = thunderapi_compare::capture::REDACTED.to_owned();
                }
            }
        };
        if let Some(sent) = &mut kept.sent {
            redact(&mut sent.headers);
            if !settings.history_bodies {
                sent.body = thunderapi_engine::http::OutBody::Empty;
            }
        }
        if let Some(r) = &mut kept.response {
            redact(&mut r.headers);
            if !settings.history_bodies {
                r.body = Default::default();
            }
        }
        self.history.push_front(HistoryEntry {
            record,
            outcome: Some(Box::new(kept)),
        });
        self.history.truncate(settings.history_limit as usize);
        // The bodies of the oldest ones go first when they take too much.
        let mut total = 0;
        for entry in &mut self.history {
            total += entry.bytes();
            if total > HISTORY_BYTES {
                entry.outcome = None;
            }
        }
    }

    pub fn page_title(&self, page: &Page) -> String {
        match page {
            Page::Request(r) => r.draft.name.clone(),
            Page::Folder(f) => {
                if f.id.is_empty() {
                    tr(i18n::COLLECTION_SETTINGS).to_owned()
                } else {
                    f.name.clone()
                }
            }
            Page::Runner(r) => format!("{} · {}", tr(i18n::RUNNER), r.title),
            Page::Compare(_) => tr(i18n::COMPARE).to_owned(),
        }
    }

    fn fix_active(&mut self) {
        self.active = match self.active {
            _ if self.pages.is_empty() => None,
            Some(i) => Some(i.min(self.pages.len() - 1)),
            None => None,
        };
    }

    /// Opens a request in its tab, or goes to it.
    pub fn open_request(&mut self, id: &str) {
        if let Some(i) = self
            .pages
            .iter()
            .position(|p| matches!(p, Page::Request(r) if r.id == id))
        {
            self.active = Some(i);
            return;
        }
        let Some(request) = self
            .collection
            .as_ref()
            .and_then(|c| c.find(id))
            .and_then(|n| n.request())
            .cloned()
        else {
            return;
        };
        let key = self.next_key();
        self.pages.push(Page::Request(Box::new(RequestTab::new(
            key,
            id.to_owned(),
            request,
        ))));
        self.active = Some(self.pages.len() - 1);
    }

    pub fn open_folder_settings(&mut self, id: &str) {
        if let Some(i) = self
            .pages
            .iter()
            .position(|p| matches!(p, Page::Folder(f) if f.id == id))
        {
            self.active = Some(i);
            return;
        }
        let Some(c) = self.collection.clone() else {
            return;
        };
        let key = self.next_key();
        if let Some(page) = folder::FolderPage::new(key, id, &c) {
            self.pages.push(Page::Folder(Box::new(page)));
            self.active = Some(self.pages.len() - 1);
        }
    }

    pub fn open_runner(&mut self, folder: &str) {
        if let Some(i) = self
            .pages
            .iter()
            .position(|p| matches!(p, Page::Runner(r) if r.folder == folder))
        {
            self.active = Some(i);
            return;
        }
        let title = match &self.collection {
            Some(c) if folder.is_empty() => c.name().to_owned(),
            Some(c) => c.find(folder).map(|n| n.name.clone()).unwrap_or_default(),
            None => String::new(),
        };
        let key = self.next_key();
        self.pages
            .push(Page::Runner(Box::new(runner::RunnerPage::new(
                key, folder, title,
            ))));
        self.active = Some(self.pages.len() - 1);
    }

    pub fn open_compare(&mut self, request: Option<&str>) {
        let key = self.next_key();
        let mut page = compare::ComparePage::new(key);
        if let Some(id) = request {
            page.sides[0].request = id.to_owned();
            page.sides[1].request = id.to_owned();
            page.sides[0].environment.clone_from(&self.environment);
            // The other side starts on another environment: the usual comparison.
            if let Some(c) = &self.collection
                && let Some(other) = c
                    .environments
                    .iter()
                    .map(|f| &f.env.name)
                    .find(|n| **n != self.environment)
            {
                page.sides[1].environment.clone_from(other);
            }
        }
        self.pages.push(Page::Compare(Box::new(page)));
        self.active = Some(self.pages.len() - 1);
    }

    pub fn create_request(&mut self, parent: &str, request: Request) {
        self.open_created = true;
        self.send_cmd(Cmd::CreateRequest(parent.to_owned(), Box::new(request)));
    }

    pub fn create_folder(&mut self, parent: &str, name: &str) {
        self.open_created = true;
        self.send_cmd(Cmd::CreateFolder(parent.to_owned(), name.to_owned()));
    }

    /// The variables that exist for a request: their value and where it comes from, from the
    /// ones that give way to the ones that win.
    fn names(&self, plan: Option<&prepare::Plan>, settings: &Settings) -> Names {
        let mut names = Names::default();
        let Some(c) = &self.collection else {
            return names;
        };
        for g in settings.globals.iter().filter(|g| g.enabled) {
            names.add(g.name.trim(), &g.value, i18n::FROM_GLOBAL);
        }
        for (name, value) in &self.session.globals {
            names.add(name, value, i18n::FROM_GLOBAL_SESSION);
        }
        let own = |names: &mut Names, vars: &[thunderapi_collection::Variable], from| {
            for v in vars.iter().filter(|v| v.enabled) {
                names.add(&v.name, &v.value, from);
            }
        };
        own(&mut names, &c.info.defaults.vars, i18n::FROM_COLLECTION);
        if let Some(env) = self.environment() {
            for e in send::chain(c, env) {
                for v in e.variables.iter().filter(|v| v.enabled) {
                    if !v.secret {
                        names.add(&v.name, &v.value, i18n::FROM_ENVIRONMENT);
                        continue;
                    }
                    let known = self.secrets.get(&send::local_key(&e.name, &v.name));
                    let shown = if known.is_some_and(|s| !s.is_empty()) {
                        "••••••"
                    } else {
                        tr(i18n::NO_VALUE)
                    };
                    names.add(&v.name, shown, i18n::FROM_SECRET);
                }
            }
            for (name, value) in self.session.overrides.get(&env.name).into_iter().flatten() {
                match value {
                    Some(value) => names.add(name, value, i18n::FROM_ENVIRONMENT_SESSION),
                    None => drop(names.known.remove(name)),
                }
            }
        }
        if let Some(plan) = plan {
            for layer in plan.layers.iter().filter(|l| !l.id.is_empty()) {
                own(&mut names, &layer.defaults.vars, i18n::FROM_FOLDER);
            }
            own(&mut names, &plan.request.vars, i18n::FROM_REQUEST);
            for v in plan.request.response_vars.iter().filter(|v| v.enabled) {
                if !names.known.contains_key(&v.name) {
                    names.add(&v.name, tr(i18n::NO_VALUE), i18n::FROM_RESPONSE);
                }
            }
        }
        for (name, value) in &self.session.runtime {
            // A long value isn't written whole on every frame.
            match value {
                Json::String(text) => names.add(name, text, i18n::FROM_RUNTIME),
                Json::Array(l) if l.len() > 20 => names.add(name, "[…]", i18n::FROM_RUNTIME),
                Json::Object(m) if m.len() > 20 => names.add(name, "{…}", i18n::FROM_RUNTIME),
                other => names.add(name, &other.to_string(), i18n::FROM_RUNTIME),
            }
        }
        names
    }

    /// The variables of the page in front.
    pub fn names_in_front(&self, settings: &Settings) -> Names {
        let plan = match (
            self.active.and_then(|i| self.pages.get(i)),
            &self.collection,
        ) {
            (Some(Page::Request(r)), Some(c)) => Some(prepare::plan(c, &r.id, r.draft.clone())),
            _ => None,
        };
        self.names(plan.as_ref(), settings)
    }

    fn vars(&self, settings: &Settings) -> thunderapi_engine::vars::Vars {
        match &self.collection {
            Some(c) => send::vars(
                c,
                self.environment(),
                &self.secrets,
                &self.session,
                settings,
            ),
            None => Default::default(),
        }
    }

    /// The questions of the page (`{{?Name}}`) are asked before doing `act`. `false` if there
    /// are none.
    fn ask(&mut self, index: usize, act: &Act, cx: &TabCx<'_>) -> bool {
        let (Some(c), Some(Page::Request(r))) = (&self.collection, self.pages.get(index)) else {
            return false;
        };
        let plan = prepare::plan(c, &r.id, r.draft.clone());
        let questions = prepare::questions(&plan, &self.vars(cx.settings));
        if questions.is_empty() {
            return false;
        }
        let known = |q: &String| self.answers.get(q).cloned().unwrap_or_default();
        self.dialog = Some(Dialog::Ask {
            key: r.key,
            questions: questions
                .into_iter()
                .map(|q| (q.clone(), known(&q)))
                .collect(),
            act: act.clone(),
        });
        true
    }

    /// The questions were answered.
    pub fn answered(&mut self, key: u64, answers: Vec<(String, String)>, act: Act, cx: &TabCx<'_>) {
        self.answers.extend(answers.iter().cloned());
        let Some(index) = self.pages.iter().position(|p| p.key() == key) else {
            return;
        };
        match act {
            Act::Connect => self.connect(index, answers, cx),
            _ => self.send_request(index, answers, cx),
        }
    }

    fn connect(&mut self, index: usize, answers: Vec<(String, String)>, cx: &TabCx<'_>) {
        let Some(c) = self.collection.clone() else {
            return;
        };
        let cancel = CancellationToken::new();
        let Some(ctx) = self.context(cx, cancel.clone()) else {
            return;
        };
        let mut vars = self.vars(cx.settings);
        vars.answers = answers;
        let Some(Page::Request(r)) = self.pages.get_mut(index) else {
            return;
        };
        if r.socket.active() {
            return;
        }
        let plan = prepare::plan(&c, &r.id, r.draft.clone());
        let keep_alive = Duration::from_millis(r.draft.settings.keep_alive);
        let (commands, receive) = mpsc::unbounded_channel();
        r.socket.begin(commands, cancel);
        let key = r.key;
        let tx = self.tx.clone();
        let waker = Arc::clone(cx.waker);
        cx.runtime.spawn(async move {
            let mut on_event = move |event: ws::Event| {
                let _ = tx.send(Msg::Socket { key, event });
                waker();
            };
            ws::run(&plan, &mut vars, &ctx, keep_alive, receive, &mut on_event).await;
        });
    }

    /// Sends a message of a WebSocket request, with its variables.
    fn send_message(&mut self, index: usize, message: usize, cx: &TabCx<'_>) {
        let (Some(c), Some(Page::Request(r))) = (&self.collection, self.pages.get(index)) else {
            return;
        };
        let Some(m) = r.draft.messages.get(message) else {
            return;
        };
        let mut vars = self.vars(cx.settings);
        prepare::plan(c, &r.id, r.draft.clone()).fill_vars(&mut vars);
        vars.answers
            .extend(self.answers.iter().map(|(k, v)| (k.clone(), v.clone())));
        r.socket.send(vars.interpolate(&m.data));
    }

    fn context(&self, cx: &TabCx<'_>, cancel: CancellationToken) -> Option<exec::Context> {
        let c = self.collection.as_ref()?;
        let mut ctx = send::context(cx.settings, cx.shared, &self.session, c, cancel);
        ctx.run_request = Some(engine_runner::request_runner(
            Arc::clone(c),
            self.vars(cx.settings),
            ctx.clone(),
        ));
        Some(ctx)
    }

    fn send_request(&mut self, index: usize, answers: Vec<(String, String)>, cx: &TabCx<'_>) {
        let Some(c) = self.collection.clone() else {
            return;
        };
        let cancel = CancellationToken::new();
        let Some(mut ctx) = self.context(cx, cancel.clone()) else {
            return;
        };
        let live = http::Live::default();
        ctx.live = Some(Arc::clone(&live));
        let mut vars = self.vars(cx.settings);
        vars.answers = answers;
        let environment = self.environment.clone();
        let Some(Page::Request(r)) = self.pages.get_mut(index) else {
            return;
        };
        if r.running.is_some() {
            return;
        }
        let plan = prepare::plan(&c, &r.id, r.draft.clone());
        r.running = Some(Running {
            cancel,
            started: Instant::now(),
            live,
        });
        let url = r.draft.url.clone();
        let key = r.key;
        let tx = self.tx.clone();
        let waker = Arc::clone(cx.waker);
        cx.runtime.spawn(async move {
            let outcome = exec::execute(&plan, &mut vars, &ctx).await;
            let _ = tx.send(Msg::Sent {
                key,
                outcome: Box::new(outcome),
                runtime: vars.runtime,
                environment,
                url,
            });
            waker();
        });
    }

    fn oauth_config(
        &self,
        r: &RequestTab,
        settings: &Settings,
    ) -> Option<(oauth2::Config, prepare::Plan)> {
        let c = self.collection.as_ref()?;
        let plan = prepare::plan(c, &r.id, r.draft.clone());
        let (auth, _) = plan.auth();
        if auth.kind() != "oauth2" {
            return None;
        }
        let mut vars = self.vars(settings);
        plan.fill_vars(&mut vars);
        let auth = prepare::interpolate_auth(&auth, &vars);
        Some((oauth2::Config::read(&auth), plan))
    }

    /// With `fetch`, the client is the one the settings ask for; otherwise a plain one (the
    /// kept tokens are only looked at).
    fn oauth_context(&self, cx: &TabCx<'_>, fetch: bool) -> Option<oauth2::Context> {
        let ctx = self.context(cx, CancellationToken::new())?;
        let client = if fetch {
            match ctx.clients.get(&ctx.client_config) {
                Ok(c) => c,
                Err(e) => {
                    log::warn!("no client for OAuth 2.0: {e}");
                    return None;
                }
            }
        } else {
            cx.shared.plain.clone()
        };
        Some(oauth2::Context {
            client,
            tokens: ctx.tokens,
            browser: ctx.browser,
            collection: ctx.root.to_string_lossy().into_owned(),
            cancel: ctx.cancel,
        })
    }

    fn token_text(&self, r: &RequestTab, cx: &TabCx<'_>) -> Option<String> {
        let (config, _) = self.oauth_config(r, cx.settings)?;
        let ctx = self.oauth_context(cx, false)?;
        let token = oauth2::kept(&config, &ctx)?;
        let shown: String = token.access_token.chars().take(48).collect();
        let more = if token.access_token.len() > 48 {
            "…"
        } else {
            ""
        };
        let expiry = if token.expired() {
            format!(" ({})", tr(i18n::EXPIRED))
        } else {
            String::new()
        };
        Some(format!("{shown}{more}{expiry}"))
    }

    fn act(&mut self, index: usize, act: Act, cx: &TabCx<'_>) {
        match act {
            Act::Send | Act::Connect if self.ask(index, &act, cx) => {}
            Act::Send => self.send_request(index, Vec::new(), cx),
            Act::Connect => self.connect(index, Vec::new(), cx),
            Act::Disconnect => {
                if let Some(Page::Request(r)) = self.pages.get(index) {
                    r.socket.close();
                }
            }
            Act::SendMessage(message) => self.send_message(index, message, cx),
            Act::Cookies => {
                self.dialog = Some(Dialog::Cookies {
                    filter: String::new(),
                });
            }
            Act::Method => {
                if let Some(Page::Request(r)) = self.pages.get(index) {
                    self.dialog = Some(Dialog::Method {
                        key: r.key,
                        text: r.draft.method.clone(),
                    });
                }
            }
            Act::SaveBody => {
                if let Some(Page::Request(r)) = self.pages.get(index)
                    && let Some(outcome) = &r.outcome
                    && let Some(response) = &outcome.response
                {
                    // As it came: the bytes, unless a script changed it.
                    let bytes = match &outcome.body_override {
                        Some(_) => response::body_text(outcome).into_bytes(),
                        None => response.body.to_vec(),
                    };
                    self.save_file(response::file_name(outcome), bytes, cx);
                }
            }
            Act::Cancel => {
                if let Some(Page::Request(r)) = self.pages.get_mut(index)
                    && let Some(running) = &r.running
                {
                    running.cancel.cancel();
                }
            }
            Act::Save => {
                if let Some(Page::Request(r)) = self.pages.get(index) {
                    let cmd = Cmd::SaveRequest(r.id.clone(), Box::new(r.draft.clone()));
                    self.send_cmd(cmd);
                }
            }
            Act::GetToken | Act::ForgetToken => {
                let Some(Page::Request(r)) = self.pages.get(index) else {
                    return;
                };
                let key = r.key;
                let Some((config, _)) = self.oauth_config(r, cx.settings) else {
                    return;
                };
                let Some(ctx) = self.oauth_context(cx, act == Act::GetToken) else {
                    return;
                };
                if act == Act::ForgetToken {
                    oauth2::forget(&config, &ctx);
                    return;
                }
                let tx = self.tx.clone();
                let waker = Arc::clone(cx.waker);
                cx.runtime.spawn(async move {
                    let result = oauth2::fetch(&config, &ctx)
                        .await
                        .map(drop)
                        .map_err(|e| e.0);
                    let _ = tx.send(Msg::Token { key, result });
                    waker();
                });
            }
            Act::PickFile(row) => {
                if let Some(Page::Request(r)) = self.pages.get_mut(index)
                    && r.picking.is_none()
                {
                    let rx = crate::system::pick_file(cx.runtime, Arc::clone(cx.waker), &["*"]);
                    r.picking = Some((row, rx));
                }
            }
            Act::Code | Act::CopyCurl => {
                let Some(c) = &self.collection else { return };
                let Some(Page::Request(r)) = self.pages.get(index) else {
                    return;
                };
                let plan = prepare::plan(c, &r.id, r.draft.clone());
                let mut vars = self.vars(cx.settings);
                vars.answers
                    .extend(self.answers.iter().map(|(k, v)| (k.clone(), v.clone())));
                let timeout = Duration::from_millis(cx.settings.timeout_ms);
                match exec::preview(&plan, &mut vars, c.root.clone(), timeout) {
                    Ok(out) if act == Act::CopyCurl => {
                        self.out.push(Out::Toast(tr(i18n::COPIED).to_owned(), true));
                        self.dialog = Some(Dialog::copy(thunderapi_engine::codegen::curl(&out)));
                    }
                    Ok(out) => self.dialog = Some(Dialog::code(out)),
                    Err(e) => self
                        .out
                        .push(Out::Error(UiError::new(i18n::PREPARE_FAILED, e))),
                }
            }
            Act::Capture => {
                let Some(Page::Request(r)) = self.pages.get(index) else {
                    return;
                };
                let Some(outcome) = &r.outcome else { return };
                let label = format!(
                    "{} · {}",
                    r.draft.name,
                    if r.sent_env.is_empty() {
                        tr(i18n::NO_ENVIRONMENT)
                    } else {
                        r.sent_env.as_str()
                    }
                );
                let limit = cx.settings.capture_limit_mb as usize * 1024 * 1024;
                let mut redact = thunderapi_compare::capture::default_redact();
                redact.extend(cx.settings.redact_headers.iter().cloned());
                let side = send::side(&label, outcome).sanitized(&redact, limit);
                let mut capture = Capture::new(label.clone(), side);
                capture.collection = self.path.display().to_string();
                capture.request_id.clone_from(&r.id);
                capture.request_name.clone_from(&r.draft.name);
                capture.environment.clone_from(&r.sent_env);
                let store = Store::new(cx.captures.dir().to_owned());
                let tx = self.tx.clone();
                let waker = Arc::clone(cx.waker);
                cx.runtime.spawn_blocking(move || {
                    let result = store
                        .save(&capture)
                        .map(|()| label)
                        .map_err(|e| e.to_string());
                    let _ = tx.send(Msg::Captured(result));
                    waker();
                });
            }
        }
    }

    fn save_file(&mut self, name: String, bytes: Vec<u8>, cx: &TabCx<'_>) {
        let waker = Arc::clone(cx.waker);
        self.saving
            .push(crate::system::save_file(cx.runtime, waker, name, bytes));
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &TabCx<'_>) {
        for (index, act) in std::mem::take(&mut self.queued) {
            self.act(index, act, cx);
        }
        let p = palette(ui);
        if self.collection.is_none() {
            CentralPanel::no_frame().show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(80.0);
                    match &self.failed {
                        Some(e) => {
                            ui.label(
                                RichText::new(e.title.get(i18n::lang()))
                                    .font(theme::semibold(13.5))
                                    .color(p.error),
                            );
                            ui.label(RichText::new(&e.detail).color(p.muted));
                            if let Some(hint) = &e.hint {
                                ui.add_space(6.0);
                                ui.label(hint);
                            }
                        }
                        None => {
                            ui.spinner();
                        }
                    }
                });
            });
            return;
        }
        let width = ui.available_width();
        Panel::left("collection-sidebar")
            .resizable(true)
            .default_size(270.0)
            .size_range(200.0..=(width * 0.45).max(200.0))
            .frame(
                Frame::new()
                    .fill(p.panel)
                    .inner_margin(Margin::symmetric(8, 8)),
            )
            .show(ui, |ui| sidebar::ui(self, ui, cx));
        CentralPanel::no_frame().show(ui, |ui| {
            ui.painter().rect_filled(ui.max_rect(), 0.0, p.bg);
            self.pages_ui(ui, cx);
        });
        self.dialogs(ui.ctx(), cx);
    }

    fn top_bar(&mut self, ui: &mut Ui) {
        let Some(c) = self.collection.clone() else {
            return;
        };
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(10.0);
            if ui
                .add(controls::small_button(tr(i18n::ENVIRONMENTS)))
                .clicked()
            {
                self.environments = Some(environments::EnvEditor::new(
                    &c,
                    &self.environment,
                    &self.secrets,
                ));
            }
            let names =
                environments::environment_choices(c.environments.iter().map(|f| &f.env.name));
            controls::select(
                ui,
                "environment",
                Some(190.0),
                &mut self.environment,
                &names,
            );
        });
    }

    fn pages_ui(&mut self, ui: &mut Ui, cx: &TabCx<'_>) {
        let p = palette(ui);
        let titles: Vec<String> = self
            .pages
            .iter()
            .map(|page| self.page_title(page))
            .collect();
        let dirty: Vec<bool> = self.pages.iter().map(Page::dirty).collect();
        let busy: Vec<bool> = self.pages.iter().map(Page::busy).collect();
        let subtitles: Vec<String> = self
            .pages
            .iter()
            .map(|page| match page {
                Page::Request(r) if r.is_socket() => "WS".to_owned(),
                Page::Request(r) => r.draft.method.clone(),
                _ => String::new(),
            })
            .collect();
        let items: Vec<Tab<'_>> = titles
            .iter()
            .enumerate()
            .map(|(i, title)| Tab {
                subtitle: (!subtitles[i].is_empty()).then_some(subtitles[i].as_str()),
                dot: if busy[i] {
                    Some(p.accent)
                } else if dirty[i] {
                    Some(p.muted)
                } else {
                    None
                },
                ..Tab::new(title)
            })
            .collect();
        ui.horizontal(|ui| {
            ui.set_height(40.0);
            ui.painter().rect_filled(ui.max_rect(), 0.0, p.panel);
            let bar_width = ui.available_width() - 320.0;
            let size = egui::vec2(bar_width.max(100.0), 40.0);
            ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
                if !items.is_empty() {
                    let event = tabs(ui, "requests", &items, self.active.unwrap_or(usize::MAX));
                    self.tab_event(event);
                }
            });
            let rest = ui.max_rect().with_min_x(ui.cursor().left());
            let line = egui::Stroke::new(1.0, p.line);
            ui.painter()
                .hline(rest.x_range(), ui.min_rect().bottom() - 0.5, line);
            self.top_bar(ui);
        });
        let Some(index) = self.active.filter(|i| *i < self.pages.len()) else {
            self.empty(ui);
            return;
        };
        let c = self.collection.clone();
        let mut acts = Vec::new();
        Frame::new()
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                let settings = cx.settings;
                let token = match &self.pages[index] {
                    Page::Request(r) if c.is_some() => self.token_text(r, cx),
                    _ => None,
                };
                let plan = match (&self.pages[index], &c) {
                    (Page::Request(r), Some(c)) => Some(prepare::plan(c, &r.id, r.draft.clone())),
                    _ => None,
                };
                let names = self.names(plan.as_ref(), cx.settings);
                let environment = self.environment.clone();
                let page = &mut self.pages[index];
                match page {
                    Page::Request(r) => {
                        let edit = EditCx {
                            names: &names,
                            inherited_headers: inherited_headers(plan.as_ref()),
                            inherited_auth: inherited_auth(plan.as_ref()),
                            token,
                        };
                        request_page(ui, r, &edit, settings, &mut acts);
                    }
                    Page::Folder(f) => {
                        if let Some(c) = &c
                            && let Some(cmd) = f.ui(ui, c, &names)
                        {
                            self.send_cmd(cmd);
                        }
                    }
                    Page::Runner(r) => {
                        if let Some(c) = &c
                            && let Some(out) = r.ui(ui, c, &environment)
                        {
                            self.runner_out(index, out, cx);
                        }
                    }
                    Page::Compare(cmp) => {
                        if let Some(c) = &c {
                            let captures = cx.captures;
                            if let Some(sides) = cmp.ui(ui, c, captures, settings) {
                                self.start_compare(index, sides, cx);
                            }
                        }
                    }
                }
            });
        for act in acts {
            self.act(index, act, cx);
        }
    }

    fn empty(&mut self, ui: &mut Ui) {
        controls::empty_state(ui, &icons::FOLDER, &self.name, tr(i18n::PICK_A_REQUEST));
        ui.add_space(16.0);
        ui.vertical_centered(|ui| {
            let new = tr(i18n::NEW_REQUEST);
            if controls::icon_text_button(ui, &icons::PLUS, new, true).clicked() {
                self.dialog = Some(Dialog::new_request(""));
            }
            ui.add_space(4.0);
            if ui.button(tr(i18n::RUN_COLLECTION)).clicked() {
                self.open_runner("");
            }
            if ui.button(tr(i18n::COMPARE)).clicked() {
                self.open_compare(None);
            }
            if ui.button(tr(i18n::COLLECTION_SETTINGS)).clicked() {
                self.open_folder_settings("");
            }
        });
    }

    fn tab_event(&mut self, event: Option<TabEvent>) {
        match event {
            Some(TabEvent::Select(i)) if i < self.pages.len() => self.active = Some(i),
            Some(TabEvent::Close(i)) if i < self.pages.len() => self.ask_close_page(i),
            Some(TabEvent::Move { from, to })
                if from < self.pages.len() && to < self.pages.len() =>
            {
                let mut active = self.active.unwrap_or(usize::MAX);
                crate::widgets::tabs::move_tab(&mut self.pages, &mut active, from, to);
                self.active = (active != usize::MAX).then_some(active);
            }
            _ => {}
        }
    }

    pub fn ask_close_page(&mut self, i: usize) {
        if self.pages.get(i).is_some_and(Page::dirty) {
            let title = self
                .pages
                .get(i)
                .map(|p| self.page_title(p))
                .unwrap_or_default();
            self.dialog = Some(Dialog::ClosePage { index: i, title });
        } else {
            self.close_page(i);
        }
    }

    pub fn close_page(&mut self, i: usize) {
        if i >= self.pages.len() {
            return;
        }
        if let Page::Request(r) = &self.pages[i]
            && let Some(running) = &r.running
        {
            running.cancel.cancel();
        }
        self.pages.remove(i);
        self.active = match self.active {
            Some(a) if a == i => {
                if self.pages.is_empty() {
                    None
                } else {
                    Some(i.min(self.pages.len() - 1))
                }
            }
            Some(a) if a > i => Some(a - 1),
            other => other,
        };
    }

    /// Saves the page in front (Ctrl+S from anywhere in the tab).
    pub fn save_active(&mut self) {
        let Some(i) = self.active else { return };
        match self.pages.get(i) {
            Some(Page::Request(r)) => {
                let cmd = Cmd::SaveRequest(r.id.clone(), Box::new(r.draft.clone()));
                self.send_cmd(cmd);
            }
            Some(Page::Folder(f)) => {
                if let Some(cmd) = f.save_cmd() {
                    self.send_cmd(cmd);
                }
            }
            _ => {}
        }
    }

    fn runner_out(&mut self, index: usize, out: RunnerOut, cx: &TabCx<'_>) {
        let Some(Page::Runner(r)) = self.pages.get_mut(index) else {
            return;
        };
        match out {
            RunnerOut::Start => self.start_runner(index, cx),
            RunnerOut::PickData if r.picking.is_some() => {}
            RunnerOut::PickData => {
                let waker = Arc::clone(cx.waker);
                let kinds = &["csv", "json", "txt"];
                r.picking = Some(crate::system::pick_text(cx.runtime, waker, kinds));
            }
            RunnerOut::Export(format) => {
                if let Some((name, bytes)) = r.report(format) {
                    self.save_file(name, bytes, cx);
                }
            }
        }
    }

    fn start_runner(&mut self, index: usize, cx: &TabCx<'_>) {
        let Some(c) = self.collection.clone() else {
            return;
        };
        let cancel = CancellationToken::new();
        let Some(ctx) = self.context(cx, cancel.clone()) else {
            return;
        };
        let mut vars = self.vars(cx.settings);
        let environment = self.environment.clone();
        let Some(Page::Runner(r)) = self.pages.get_mut(index) else {
            return;
        };
        let options = match r.options() {
            Ok(o) => o,
            Err(e) => {
                self.out.push(Out::Error(UiError::new(i18n::RUN_FAILED, e)));
                return;
            }
        };
        let ids = r.filter(engine_runner::selection(&c, &r.folder, &options));
        r.begin(cancel, ids.len());
        r.environment = environment;
        let key = r.key;
        let tx = self.tx.clone();
        let waker = Arc::clone(cx.waker);
        cx.runtime.spawn(async move {
            let events = tx.clone();
            let wake = Arc::clone(&waker);
            let mut on_event = move |event: engine_runner::Event| {
                let _ = events.send(Msg::Runner { key, event });
                wake();
            };
            engine_runner::run(c, ids, &mut vars, &ctx, &options, &mut on_event).await;
            let _ = tx.send(Msg::RunnerEnd {
                key,
                runtime: vars.runtime,
            });
            waker();
        });
    }

    fn start_compare(
        &mut self,
        index: usize,
        sides: [Option<(String, String)>; 2],
        cx: &TabCx<'_>,
    ) {
        let Some(c) = self.collection.clone() else {
            return;
        };
        let Some(Page::Compare(page)) = self.pages.get_mut(index) else {
            return;
        };
        let key = page.key;
        let cancel = page.begin();
        for (side, live) in sides.into_iter().enumerate() {
            let Some((id, env)) = live else { continue };
            let Some(request) = c.find(&id).and_then(|n| n.request()).cloned() else {
                continue;
            };
            let environment = c.environment(&env).cloned();
            let mut vars = send::vars(
                &c,
                environment.as_ref(),
                &self.secrets,
                &self.session,
                cx.settings,
            );
            let mut ctx = send::context(cx.settings, cx.shared, &self.session, &c, cancel.clone());
            ctx.run_request = Some(engine_runner::request_runner(
                Arc::clone(&c),
                vars.clone(),
                ctx.clone(),
            ));
            let plan = prepare::plan(&c, &id, request);
            let tx = self.tx.clone();
            let waker = Arc::clone(cx.waker);
            cx.runtime.spawn(async move {
                let outcome = exec::execute(&plan, &mut vars, &ctx).await;
                let _ = tx.send(Msg::Compare {
                    key,
                    side,
                    outcome: Box::new(outcome),
                });
                waker();
            });
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context, cx: &TabCx<'_>) {
        if let Some(mut editor) = self.environments.take() {
            let result = editor.show(ctx, &mut self.secrets);
            match result {
                environments::Result::Open => self.environments = Some(editor),
                environments::Result::Close => {}
                environments::Result::Variables => {
                    self.dialog = Some(Dialog::Variables {
                        filter: String::new(),
                    });
                }
                environments::Result::Cookies => {
                    self.dialog = Some(Dialog::Cookies {
                        filter: String::new(),
                    });
                }
                environments::Result::Save { old_name, env, old } => {
                    self.store_secrets(&env, old.as_ref());
                    if self.environment == old_name && !old_name.is_empty() {
                        self.environment.clone_from(&env.name);
                    }
                    self.send_cmd(Cmd::SaveEnvironment(old_name, Box::new(env)));
                    self.environments = Some(editor);
                }
                environments::Result::Delete(env) => {
                    let empty = Environment {
                        name: String::new(),
                        ..Environment::default()
                    };
                    self.store_secrets(&empty, Some(&env));
                    if self.environment == env.name {
                        self.environment.clear();
                    }
                    self.send_cmd(Cmd::DeleteEnvironment(env.name.clone()));
                    self.environments = Some(editor);
                }
            }
        }
        if let Some(dialog) = self.dialog.take() {
            dialogs::show(self, dialog, ctx, cx);
        }
        if self.dialog.is_none() {
            self.dialog_shown = false;
        }
    }
}

fn request_page(
    ui: &mut Ui,
    r: &mut RequestTab,
    edit: &EditCx<'_>,
    settings: &Settings,
    acts: &mut Vec<Act>,
) {
    let p = palette(ui);
    let width = ui.available_width();
    let height = ui.available_height();
    // Side by side needs room for both.
    let below = settings.response_layout == ResponseLayout::Below || ui.available_width() < 640.0;
    let running = r.running.as_ref().map(|r| (r.started.elapsed(), &r.live));
    let pretty_limit = settings.pretty_limit_kb as usize * 1024;
    let wrap = settings.wrap_lines;
    let key = r.key;
    let panel = if below {
        Panel::bottom(("response", key))
            .resizable(true)
            .default_size(height * 0.5)
            .size_range(120.0..=(height - 120.0).max(120.0))
    } else {
        Panel::right(("response", key))
            .resizable(true)
            .default_size(width * 0.48)
            .size_range(260.0..=(width - 300.0).max(260.0))
    };
    panel
        .frame(
            Frame::new()
                .fill(p.bg)
                .inner_margin(Margin::symmetric(10, 4)),
        )
        .show(ui, |ui| {
            // A short answer must not make the panel smaller.
            ui.set_min_size(ui.available_size());
            if r.draft.kind == RequestKind::Websocket {
                r.socket.ui(ui, wrap);
                return;
            }
            let outcome = r.outcome.as_deref();
            r.view.ui(ui, outcome, running, wrap, pretty_limit, acts);
        });
    // Some room between the editor and the edge of the response.
    let margin = Margin {
        right: 10,
        ..Margin::ZERO
    };
    let editor = CentralPanel::no_frame().frame(Frame::new().inner_margin(margin));
    editor.show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(&r.draft.name).font(theme::semibold(13.5)));
            if r.dirty() {
                ui.label(RichText::new(tr(i18n::UNSAVED)).small().color(p.muted));
                if ui
                    .add(controls::small_button(tr(i18n::SAVE)))
                    .on_hover_text("Ctrl+S")
                    .clicked()
                {
                    acts.push(Act::Save);
                }
            }
            if r.is_socket() {
                return;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(controls::small_button(tr(i18n::CODE))).clicked() {
                    acts.push(Act::Code);
                }
                if ui
                    .add(controls::small_button("cURL"))
                    .on_hover_text(tr(i18n::COPY_CURL))
                    .clicked()
                {
                    acts.push(Act::CopyCurl);
                }
            });
        });
        r.ui(ui, edit, acts);
    });
}

use request::EditCx;

fn inherited_headers(plan: Option<&prepare::Plan>) -> Vec<(String, String, String)> {
    let Some(plan) = plan else { return Vec::new() };
    let mut out: Vec<(String, String, String)> = Vec::new();
    for layer in &plan.layers {
        for h in layer
            .defaults
            .headers
            .iter()
            .filter(|h| h.enabled && !h.name.is_empty())
        {
            out.retain(|(k, _, _)| !k.eq_ignore_ascii_case(&h.name));
            out.push((h.name.clone(), h.value.clone(), layer.name.clone()));
        }
    }
    out
}

fn inherited_auth(plan: Option<&prepare::Plan>) -> String {
    let Some(plan) = plan else {
        return String::new();
    };
    let mut probe = plan.clone();
    probe.request.auth = Auth::Inherit;
    let (auth, source) = probe.auth();
    let from = match source {
        AuthSource::Collection => tr(i18n::THE_COLLECTION).to_owned(),
        AuthSource::Folder(id) => plan
            .layers
            .iter()
            .find(|l| l.id == id)
            .map(|l| format!("{} «{}»", tr(i18n::THE_FOLDER), l.name))
            .unwrap_or(id),
        AuthSource::Request => String::new(),
    };
    format!(
        "{} {from}: {}",
        tr(i18n::INHERITS_FROM),
        fields::auth_label(&auth.kind())
    )
}

/// An address as it can be written to disk in the history: without what is after `?` nor a user
/// and password, which may be secret.
fn written_url(url: &str) -> String {
    let plain = url.split(['?', '#']).next().unwrap_or_default();
    let Some((scheme, rest)) = plain.split_once("://") else {
        return plain.to_owned();
    };
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    format!("{scheme}://{host}{path}")
}

/// A picked file as the collection writes it: relative to its folder when inside it.
fn relative(root: &Path, path: &Path) -> String {
    match path.strip_prefix(root) {
        Ok(rel) => rel.to_string_lossy().replace('\\', "/"),
        Err(_) => path.display().to_string(),
    }
}

/// A node of the tree a request page shows as its title.
pub fn node_name(c: &Collection, id: &str) -> String {
    c.find(id).map(|n| n.name.clone()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    #[test]
    fn addresses_kept_have_no_secrets() {
        let written = super::written_url;
        assert_eq!(
            written("https://me:pw@x.test/a@b?token=1#f"),
            "https://x.test/a@b"
        );
        assert_eq!(written("{{base}}/a?b"), "{{base}}/a");
    }
}
