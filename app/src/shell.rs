//! The main window: the tab bar (collections, each open collection, settings), the status bar,
//! and everything that is saved between runs.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, CentralPanel, Context, Frame, Key, Layout, Margin, Modifiers, Panel, RichText,
    Sense, TextureHandle, Ui,
};
use thunderapi_collection::tree;
use thunderapi_compare::capture::Store;
use thunderapi_core::collections::{CollectionEntry, Session};
use thunderapi_core::link::{Poll, RequestId, Waker};
use thunderapi_core::secrets::{Secret, SecretStore};
use thunderapi_core::settings::Settings;
use thunderapi_core::storage::{Storage, StorageCmd, StorageEvt};
use thunderapi_core::{Lang, UiError, folders};
use thunderapi_engine::http::Clients;
use tokio::sync::oneshot;

use crate::collection::{CollectionTab, Out, TabCx};
use crate::home::{Arrangement, Home, HomeOut};
use crate::i18n::{self, tr};
use crate::perf::Perf;
use crate::preferences::{Preferences, Section};
use crate::send::Shared;
use crate::theme::{self, dialog, palette};
use crate::update::{self, Checked, Release};
use crate::widgets::confirm::Confirm;
use crate::widgets::icons::{self, icon_button};
use crate::widgets::notices::Notices;
use crate::widgets::tabs::{Tab, TabEvent, move_tab, tabs};
use crate::widgets::toasts::Toasts;

/// Maximum time per frame for reading events; the rest is left for drawing.
const POLL_BUDGET: Duration = Duration::from_millis(4);

/// The runtime and the way to wake the window, lent to whoever needs to work in the background.
pub struct AppCx {
    pub runtime: tokio::runtime::Handle,
    pub waker: Waker,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Active {
    Home,
    Collection(usize),
}

enum Question {
    RemoveCollections(Vec<PathBuf>),
    CloseTab(usize),
    Quit,
}

pub struct Shell {
    storage: Option<Storage>,
    pub cx: AppCx,
    _runtime: Option<tokio::runtime::Runtime>,
    pub settings: Settings,
    settings_unsaved: bool,
    pub collections: Vec<CollectionEntry>,
    pub loaded: bool,
    pub tabs: Vec<CollectionTab>,
    pub active: Active,
    pub home: Home,
    pub prefs: Preferences,
    pub notices: Notices,
    toasts: Toasts,
    pub perf: Perf,
    logo: Option<TextureHandle>,
    pub check_updates: bool,
    update_check: Option<oneshot::Receiver<Checked>>,
    update: Option<Release>,
    confirm: Option<(Confirm, Question)>,
    quitting: bool,
    shortcuts_open: bool,
    pub open_on_start: Vec<PathBuf>,
    saved_session: Option<Session>,
    /// The sessions of collections not open now, kept to save them back.
    session_rest: Session,
    shared: Shared,
    captures: Store,
}

impl Shell {
    pub fn new(
        ctx: &Context,
        config_dir: PathBuf,
        secrets: Arc<dyn SecretStore>,
    ) -> anyhow::Result<Self> {
        theme::install(ctx);
        crate::highlight::warm_up();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .thread_name("worker")
            .enable_all()
            .build()?;
        let waker: Waker = {
            let ctx = ctx.clone();
            Arc::new(move || ctx.request_repaint())
        };
        let captures = Store::new(config_dir.join("captures"));
        let storage = Storage::start(config_dir, Arc::clone(&secrets), Arc::clone(&waker))?;
        storage.link.send(StorageCmd::Load {
            first_lang: system_lang(),
        });
        let settings = Settings::default();
        theme::apply(ctx, settings.theme, settings.zoom_percent);
        let browser_ctx = ctx.clone();
        let shared = Shared {
            clients: Arc::new(Clients::default()),
            browser: Arc::new(move |url: &str| browser_ctx.open_url(egui::OpenUrl::new_tab(url))),
            handle: runtime.handle().clone(),
            plain: reqwest::Client::new(),
        };
        let mut shell = Self {
            storage: Some(storage),
            cx: AppCx {
                runtime: runtime.handle().clone(),
                waker,
            },
            _runtime: Some(runtime),
            settings,
            settings_unsaved: false,
            collections: Vec::new(),
            loaded: false,
            tabs: Vec::new(),
            active: Active::Home,
            home: Home::default(),
            prefs: Preferences::default(),
            notices: Notices::default(),
            toasts: Toasts::default(),
            perf: Perf::default(),
            logo: load_logo(ctx),
            check_updates: false,
            update_check: None,
            update: None,
            confirm: None,
            quitting: false,
            shortcuts_open: false,
            open_on_start: Vec::new(),
            saved_session: None,
            session_rest: Session::default(),
            shared,
            captures,
        };
        shell.home.logo = shell.logo.clone();
        Ok(shell)
    }

    /// Waits for pending writes before quitting.
    pub fn shutdown(&mut self) {
        self.save_session(true);
        self.tabs.clear();
        if let Some(storage) = self.storage.take() {
            storage.shutdown(Duration::from_secs(3));
        }
        if let Some(runtime) = self._runtime.take() {
            runtime.shutdown_timeout(Duration::from_secs(1));
        }
        if let Some((installer, all_users)) = self.prefs.installer()
            && let Err(e) = update::run_installer(installer, all_users)
        {
            log::error!("could not run the installer {}: {e}", installer.display());
        }
    }

    fn send(&self, cmd: StorageCmd) -> Option<RequestId> {
        self.storage.as_ref().map(|s| s.link.send(cmd))
    }

    fn tab_cx(&self) -> TabCx<'_> {
        TabCx {
            settings: &self.settings,
            shared: &self.shared,
            runtime: &self.cx.runtime,
            waker: &self.cx.waker,
            captures: &self.captures,
        }
    }

    /// Reads pending events. Also called with the window hidden.
    pub fn logic(&mut self, ctx: &Context) {
        let start = Instant::now();
        let mut events = Vec::new();
        let mut more = false;
        if let Some(storage) = &mut self.storage {
            match storage.link.poll(POLL_BUDGET, |e| events.push(e.body)) {
                Poll::Idle => {}
                Poll::More => more = true,
                Poll::Closed => {
                    self.storage = None;
                    self.notices.error(UiError::new(i18n::STORAGE_DIED, ""));
                }
            }
        }
        for event in events {
            self.storage_event(ctx, event);
        }
        let count = self.tabs.len();
        let first = match self.active {
            Active::Collection(i) => i,
            Active::Home => 0,
        };
        let mut tabs = std::mem::take(&mut self.tabs);
        {
            let cx = self.tab_cx();
            for i in 0..count {
                let i = (first + i) % count;
                let left = POLL_BUDGET.saturating_sub(start.elapsed());
                more |= tabs[i].poll(left, &cx);
            }
        }
        self.tabs = tabs;
        self.tab_outputs();
        let outs = self
            .home
            .poll(&self.settings, &self.cx.runtime, &self.cx.waker);
        self.home_outputs(outs);
        self.poll_update();
        if self.prefs.poll() {
            // The new version is downloaded: closing ThunderAPI installs it.
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
        }
        if more {
            ctx.request_repaint();
        }
        // Spinners and timers move on their own while something runs.
        if self.tabs.iter().any(CollectionTab::busy) || self.home.busy() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        self.save_session(false);
        self.close_requested(ctx);
    }

    fn poll_update(&mut self) {
        if let Some(check) = &mut self.update_check {
            match check.try_recv() {
                Ok(found) => {
                    self.update_check = None;
                    self.update = found
                        .ok()
                        .flatten()
                        .filter(|r| r.version != self.settings.skipped_version);
                    if let Some(release) = &self.update {
                        self.prefs.found(release.clone());
                    }
                }
                Err(oneshot::error::TryRecvError::Empty) => {}
                Err(oneshot::error::TryRecvError::Closed) => self.update_check = None,
            }
        }
    }

    fn storage_event(&mut self, ctx: &Context, event: StorageEvt) {
        match event {
            StorageEvt::Loaded {
                settings,
                collections,
                session,
            } => {
                self.settings = *settings;
                i18n::set_lang(self.settings.lang);
                theme::apply(ctx, self.settings.theme, self.settings.zoom_percent);
                self.collections = collections;
                self.loaded = true;
                self.restore(session);
                if self.check_updates && self.settings.check_updates {
                    self.update_check =
                        Some(update::check(&self.cx.runtime, Arc::clone(&self.cx.waker)));
                }
            }
            StorageEvt::Secret(key, secret) => {
                let mut secret = secret;
                for tab in &mut self.tabs {
                    if tab.secret(&key, secret.take()) {
                        break;
                    }
                }
            }
            StorageEvt::Failed(error) => self.notices.error(error),
        }
    }

    fn restore(&mut self, session: Session) {
        for path in &session.tabs {
            if path.join("opencollection.yml").is_file() {
                let saved = session
                    .collections
                    .get(&path.display().to_string())
                    .cloned();
                self.start_tab(path.clone(), saved);
            }
        }
        self.active = match session.active {
            Some(i) if i < self.tabs.len() => Active::Collection(i),
            _ => Active::Home,
        };
        self.session_rest = session;
        for path in std::mem::take(&mut self.open_on_start) {
            self.open_collection(&path);
        }
        self.saved_session = Some(self.session());
    }

    fn session(&self) -> Session {
        let mut collections = self.session_rest.collections.clone();
        for tab in &self.tabs {
            let state = tab.session_state(self.settings.history_saved);
            collections.insert(tab.path.display().to_string(), state);
        }
        // Collections no longer in the list are forgotten.
        collections.retain(|k, _| {
            self.collections
                .iter()
                .any(|c| c.path.display().to_string() == *k)
        });
        Session {
            tabs: self.tabs.iter().map(|t| t.path.clone()).collect(),
            active: match self.active {
                Active::Collection(i) => Some(i),
                Active::Home => None,
            },
            collections,
            splits: Default::default(),
        }
    }

    fn save_session(&mut self, force: bool) {
        if !self.loaded {
            return;
        }
        let session = self.session();
        if force || self.saved_session.as_ref() != Some(&session) {
            self.send(StorageCmd::SaveSession(session.clone()));
            self.saved_session = Some(session);
        }
    }

    fn start_tab(
        &mut self,
        path: PathBuf,
        saved: Option<thunderapi_core::collections::CollectionSession>,
    ) -> usize {
        let mut tab = CollectionTab::start(path, Arc::clone(&self.cx.waker), saved);
        if let Some(entry) = self.collections.iter().find(|c| c.path == tab.path) {
            tab.name.clone_from(&entry.name);
        }
        self.tabs.push(tab);
        self.tabs.len() - 1
    }

    /// Opens a collection in its tab (or goes to it), and keeps it in the list.
    pub fn open_collection(&mut self, path: &Path) {
        let path = path.to_owned();
        if let Some(i) = self.tabs.iter().position(|t| t.path == path) {
            self.active = Active::Collection(i);
            self.prefs.open = false;
            return;
        }
        if let Err(e) = tree::detect(&path) {
            self.notices.error(crate::worker::open_error(&e));
            return;
        }
        if !self.collections.iter().any(|c| c.path == path) {
            self.collections.push(CollectionEntry::new(path.clone()));
            self.sort_and_save_collections();
        }
        let saved = self
            .session_rest
            .collections
            .get(&path.display().to_string())
            .cloned();
        let i = self.start_tab(path, saved);
        self.active = Active::Collection(i);
        self.prefs.open = false;
    }

    fn sort_and_save_collections(&mut self) {
        self.collections
            .sort_by(|a, b| tree::natural(&a.name.to_lowercase(), &b.name.to_lowercase()));
        self.send(StorageCmd::SaveCollections(self.collections.clone()));
    }

    fn close_tab(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        let state = self.tabs[index].session_state(self.settings.history_saved);
        self.session_rest
            .collections
            .insert(self.tabs[index].path.display().to_string(), state);
        self.tabs.remove(index);
        self.active = match self.active {
            Active::Collection(i) if i == index => {
                if self.tabs.is_empty() {
                    Active::Home
                } else {
                    Active::Collection(index.min(self.tabs.len() - 1))
                }
            }
            Active::Collection(i) if i > index => Active::Collection(i - 1),
            other => other,
        };
    }

    fn ask_close_tab(&mut self, index: usize) {
        match self.tabs.get(index).and_then(CollectionTab::close_guard) {
            Some(reason) => {
                self.confirm = Some((
                    Confirm::new(
                        tr(i18n::CLOSE_TAB),
                        format!("{}\n\n{reason}", tr(i18n::CLOSE_BUSY_BODY)),
                        tr(i18n::CLOSE),
                    ),
                    Question::CloseTab(index),
                ));
            }
            None => self.close_tab(index),
        }
    }

    fn close_requested(&mut self, ctx: &Context) {
        if self.quitting || !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        let reasons: Vec<String> = self
            .tabs
            .iter()
            .filter_map(|t| Some(format!("{}: {}", t.name, t.close_guard()?)))
            .collect();
        if !reasons.is_empty() && self.settings.confirm_unsaved {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirm = Some((
                Confirm::new(
                    tr(i18n::QUIT),
                    format!("{}\n\n{}", tr(i18n::QUIT_BUSY_BODY), reasons.join("\n")),
                    tr(i18n::QUIT),
                ),
                Question::Quit,
            ));
        }
    }

    fn tab_outputs(&mut self) {
        let mut renamed = false;
        for tab in &mut self.tabs {
            for out in tab.out.drain(..) {
                match out {
                    Out::Error(error) => self.notices.error(error),
                    Out::Toast(text, ok) => self.toasts.push(text, ok),
                    Out::LoadSecret(key) => {
                        if let Some(s) = &self.storage {
                            s.link.send(StorageCmd::LoadSecret(key));
                        }
                    }
                    Out::SaveSecret(key, value) => {
                        if let Some(s) = &self.storage {
                            s.link.send(StorageCmd::SaveSecret(key, value));
                        }
                    }
                }
            }
            // The list shows the collection's own name once it is read.
            if let Some(entry) = self.collections.iter_mut().find(|c| c.path == tab.path)
                && tab.collection.is_some()
                && entry.name != tab.name
            {
                entry.name.clone_from(&tab.name);
                renamed = true;
            }
        }
        if renamed {
            self.sort_and_save_collections();
        }
    }

    fn home_outputs(&mut self, outs: Vec<HomeOut>) {
        for out in outs {
            match out {
                HomeOut::Open(path) => self.open_collection(&path),
                HomeOut::Remove(paths) if paths.len() > 1 => {
                    /// Names listed one by one in the question.
                    const NAMED: usize = 10;
                    let entries = self.collections.iter();
                    let mut names: Vec<String> = entries
                        .filter(|c| paths.contains(&c.path))
                        .map(|c| c.name.clone())
                        .collect();
                    if names.len() > NAMED {
                        let more = names.len() - NAMED;
                        names.truncate(NAMED);
                        names.push(format!("+ {}", i18n::number(more)));
                    }
                    let body = tr(i18n::REMOVE_COLLECTIONS_BODY);
                    let confirm = Confirm::new(
                        tr(i18n::REMOVE_COLLECTIONS),
                        format!("{}\n\n{body}", names.join("\n")),
                        tr(i18n::REMOVE_FROM_LIST),
                    );
                    self.confirm = Some((confirm, Question::RemoveCollections(paths)));
                }
                HomeOut::Remove(paths) => self.remove_collections(&paths),
                HomeOut::SetFolder(paths, folder) => {
                    self.set_folder(&paths, &folder);
                    self.send(StorageCmd::SaveCollections(self.collections.clone()));
                }
                HomeOut::Error(error) => self.notices.error(error),
                HomeOut::Secrets(list) => {
                    for (key, value) in list {
                        self.send(StorageCmd::SaveSecret(key, Some(Secret::new(value))));
                    }
                }
            }
        }
    }

    /// Moves collections to a folder. If they were all of theirs and this one is new, the folder
    /// has only changed its name: it keeps its place, and it stays collapsed if it was.
    fn set_folder(&mut self, paths: &[PathBuf], folder: &str) {
        let new = !self.collections.iter().any(|c| c.folder == folder);
        let mut left = std::collections::BTreeSet::new();
        let moved = self.collections.iter_mut();
        for entry in moved.filter(|c| paths.contains(&c.path)) {
            left.insert(std::mem::replace(&mut entry.folder, folder.to_owned()));
        }
        if let Some(old) = left.pop_first()
            && left.is_empty()
            && new
            && !old.is_empty()
            && !folder.is_empty()
            && !self.collections.iter().any(|c| c.folder == old)
        {
            folders::rename(&mut self.settings.folder_order, &old, folder);
            if self.settings.folded.remove(&old) {
                self.settings.folded.insert(folder.to_owned());
            }
            self.send(StorageCmd::SaveSettings(Box::new(
                self.settings.clone().sanitized(),
            )));
        }
    }

    /// Takes these collections out of the list; their files stay.
    fn remove_collections(&mut self, paths: &[PathBuf]) {
        self.collections.retain(|c| !paths.contains(&c.path));
        for path in paths {
            self.session_rest
                .collections
                .remove(&path.display().to_string());
        }
        self.send(StorageCmd::SaveCollections(self.collections.clone()));
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.dropped(&ctx);
        self.shortcuts(&ctx);
        self.status_bar(ui);
        CentralPanel::no_frame().show(ui, |ui| {
            ui.painter().rect_filled(ui.max_rect(), 0.0, palette(ui).bg);
            self.content(ui);
        });
        self.dialogs(&ctx);
        self.notices.show(&ctx);
        self.toasts.show(&ctx);
        self.perf.show(&ctx);
    }

    /// A collection folder dropped on the window opens; a file is imported.
    fn dropped(&mut self, ctx: &Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        });
        for path in dropped {
            if path.is_dir() {
                self.open_collection(&path);
            } else if path.is_file() {
                self.active = Active::Home;
                self.home
                    .read_import(path, &self.cx.runtime, &self.cx.waker);
            }
        }
    }

    fn modal_open(&self) -> bool {
        self.confirm.is_some()
            || self.update.is_some()
            || self.shortcuts_open
            || self.home.modal_open()
            || self
                .tabs
                .iter()
                .any(|t| t.dialog.is_some() || t.environments.is_some())
    }

    fn shortcuts(&mut self, ctx: &Context) {
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Comma)) {
            self.prefs.show_section(Section::General);
        }
        if ctx.input_mut(|i| {
            i.consume_key(Modifiers::NONE, Key::F1) || i.consume_key(Modifiers::COMMAND, Key::Slash)
        }) {
            self.shortcuts_open = !self.shortcuts_open;
        }
        if self.prefs.open && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.prefs.open = false;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F12)) {
            self.perf.visible = !self.perf.visible;
            self.perf.continuous = false;
        }
        if self.modal_open() {
            return;
        }
        let (close, back, next, home, open, new_request, import) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::COMMAND, Key::W),
                i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab),
                i.consume_key(Modifiers::CTRL, Key::Tab),
                i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::H),
                i.consume_key(Modifiers::COMMAND, Key::O),
                i.consume_key(Modifiers::COMMAND, Key::N),
                i.consume_key(Modifiers::COMMAND, Key::I),
            )
        });
        let find = ctx.input_mut(|i| {
            i.consume_key(Modifiers::COMMAND, Key::K) || i.consume_key(Modifiers::COMMAND, Key::P)
        });
        if find
            && !self.prefs.open
            && let Active::Collection(i) = self.active
            && let Some(tab) = self.tabs.get_mut(i)
        {
            tab.dialog = Some(crate::collection::dialogs::Dialog::find());
        }
        if home {
            self.active = Active::Home;
            self.prefs.open = false;
        }
        if open {
            self.home
                .open_folder(&self.cx.runtime, &self.cx.waker, &self.settings);
        }
        if import {
            self.home.import(&self.cx.runtime, &self.cx.waker);
        }
        if new_request
            && let Active::Collection(i) = self.active
            && let Some(tab) = self.tabs.get_mut(i)
        {
            tab.dialog = Some(crate::collection::dialogs::Dialog::new_request(""));
        }
        // Ctrl+W closes the request in front; with none, the collection.
        if close && let Active::Collection(i) = self.active {
            match self.tabs.get_mut(i) {
                Some(tab) if tab.active.is_some() => {
                    if let Some(page) = tab.active {
                        tab.ask_close_page(page);
                    }
                }
                Some(_) => self.ask_close_tab(i),
                None => {}
            }
        }
        // Ctrl+Tab goes round the requests of the collection in front.
        if (next || back)
            && let Active::Collection(i) = self.active
            && let Some(tab) = self.tabs.get_mut(i)
            && !tab.pages.is_empty()
        {
            let n = tab.pages.len();
            let at = tab.active.unwrap_or(0);
            tab.active = Some(if next { (at + 1) % n } else { (at + n - 1) % n });
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S))
            && let Active::Collection(i) = self.active
            && let Some(tab) = self.tabs.get_mut(i)
        {
            tab.save_active();
        }
    }

    /// The thin bar at the bottom: settings, GitHub, shortcuts; warnings; the version.
    fn status_bar(&mut self, ui: &mut Ui) {
        let p = palette(ui);
        Panel::bottom("status-bar")
            .exact_size(28.0)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(p.panel)
                    .inner_margin(Margin::symmetric(6, 2)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if icon_button(ui, &icons::SLIDERS, tr(i18n::SETTINGS)).clicked() {
                        self.prefs.show_section(Section::General);
                    }
                    if icon_button(ui, &icons::GITHUB, tr(i18n::OPEN_GITHUB)).clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(update::REPO_URL));
                    }
                    if icon_button(ui, &icons::HELP, tr(i18n::HELP)).clicked() {
                        self.prefs.show_section(Section::Help);
                    }
                    if icon_button(ui, &icons::KEYBOARD, tr(i18n::SHORTCUTS)).clicked() {
                        self.shortcuts_open = true;
                    }
                    ui.add_space(10.0);
                    ui.spacing_mut().item_spacing.x = 10.0;
                    // Turning certificate checks off is never silent.
                    if !self.settings.verify_tls {
                        let warning = ui.add(
                            egui::Label::new(
                                RichText::new(tr(i18n::TLS_OFF)).small().color(p.error),
                            )
                            .sense(Sense::click()),
                        );
                        if warning.on_hover_text(tr(i18n::TLS_OFF_HELP)).clicked() {
                            self.prefs.show_section(Section::Network);
                        }
                    }
                    if !self.settings.proxy.trim().is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "{} {}",
                                tr(i18n::PROXY),
                                self.settings.proxy.trim()
                            ))
                            .small()
                            .color(p.muted),
                        );
                    }
                    if let Active::Collection(i) = self.active
                        && let Some(tab) = self.tabs.get(i)
                    {
                        let env = if tab.environment.is_empty() {
                            tr(i18n::NO_ENVIRONMENT)
                        } else {
                            tab.environment.as_str()
                        };
                        ui.label(
                            RichText::new(format!("{} · {env}", tab.name))
                                .small()
                                .color(p.muted),
                        );
                        let running = tab
                            .pages
                            .iter()
                            .filter(
                                |p| matches!(p, crate::collection::Page::Request(r) if r.busy()),
                            )
                            .count();
                        if running > 0 {
                            ui.spinner();
                            ui.label(
                                RichText::new(format!("{running} {}", tr(i18n::RUNNING)))
                                    .small()
                                    .color(p.muted),
                            );
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let version = ui
                            .add(
                                egui::Label::new(
                                    RichText::new(format!("v{}", update::current()))
                                        .small()
                                        .color(p.muted),
                                )
                                .sense(Sense::click()),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(tr(i18n::VERSION_HELP));
                        if version.clicked() {
                            self.prefs.show_section(Section::About);
                            if self.check_updates {
                                self.prefs.check(&self.cx);
                            }
                        }
                        if let Some(release) = self.prefs.available() {
                            let text = format!("{} {}", tr(i18n::NEW_VERSION), release.version);
                            let link = ui.add(
                                egui::Label::new(RichText::new(text).small().color(p.accent))
                                    .sense(Sense::click()),
                            );
                            if link
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                self.prefs.show_section(Section::About);
                            }
                        }
                    });
                });
            });
    }

    fn content(&mut self, ui: &mut Ui) {
        let settings_open = self.prefs.open;
        let p = palette(ui);
        let names: Vec<String> = self.tabs.iter().map(|t| t.name.clone()).collect();
        let folders: Vec<String> = self
            .tabs
            .iter()
            .map(|t| t.path.display().to_string())
            .collect();
        let envs: Vec<String> = self.tabs.iter().map(|t| t.environment.clone()).collect();
        let mut items: Vec<Tab<'_>> = vec![Tab {
            icon: Some(icons::REPO),
            closable: false,
            ..Tab::new(tr(i18n::COLLECTIONS))
        }];
        for (i, tab) in self.tabs.iter().enumerate() {
            let dot = if tab.busy() {
                Some(p.accent)
            } else if tab.failed.is_some() {
                Some(p.error)
            } else if tab.dirty() {
                Some(p.muted)
            } else {
                None
            };
            items.push(Tab {
                icon: Some(icons::FOLDER),
                subtitle: (!envs[i].is_empty()).then_some(envs[i].as_str()),
                dot,
                hint: Some(folders[i].as_str()),
                ..Tab::new(&names[i])
            });
        }
        let settings_index = items.len();
        if settings_open {
            items.push(Tab {
                icon: Some(icons::SLIDERS),
                ..Tab::new(tr(i18n::SETTINGS))
            });
        }
        let active = if settings_open {
            settings_index
        } else {
            match self.active {
                Active::Home => 0,
                Active::Collection(i) => i + 1,
            }
        };
        // The page starts right under the tabs.
        let gap = std::mem::take(&mut ui.spacing_mut().item_spacing.y);
        let event = tabs(ui, "collections", &items, active);
        ui.spacing_mut().item_spacing.y = gap;
        if settings_open {
            self.preferences(ui);
        } else {
            match self.active {
                Active::Home => {
                    let open: Vec<PathBuf> = self.tabs.iter().map(|t| t.path.clone()).collect();
                    let mut folded = self.settings.folded.clone();
                    let mut order = self.settings.folder_order.clone();
                    let outs = self.home.ui(
                        ui,
                        &self.collections,
                        &open,
                        &self.settings,
                        Arrangement {
                            folded: &mut folded,
                            order: &mut order,
                        },
                        &self.cx.runtime,
                        &self.cx.waker,
                    );
                    if folded != self.settings.folded || order != self.settings.folder_order {
                        self.settings.folded = folded;
                        self.settings.folder_order = order;
                        self.send(StorageCmd::SaveSettings(Box::new(
                            self.settings.clone().sanitized(),
                        )));
                    }
                    self.home_outputs(outs);
                }
                Active::Collection(i) => {
                    let mut tabs = std::mem::take(&mut self.tabs);
                    if let Some(tab) = tabs.get_mut(i) {
                        let cx = self.tab_cx();
                        let path = tab.path.clone();
                        ui.push_id(path, |ui| tab.ui(ui, &cx));
                    }
                    self.tabs = tabs;
                    self.tab_outputs();
                }
            }
        }
        let count = self.tabs.len();
        match event {
            Some(TabEvent::Select(0)) | Some(TabEvent::New) => {
                self.prefs.open = false;
                self.active = Active::Home;
            }
            Some(TabEvent::Select(i)) if i <= count => {
                self.prefs.open = false;
                self.active = Active::Collection(i - 1);
            }
            Some(TabEvent::Close(i)) if i >= 1 && i <= count => self.ask_close_tab(i - 1),
            Some(TabEvent::Close(i)) if i == settings_index && settings_open => {
                self.prefs.open = false
            }
            Some(TabEvent::Move { from, to })
                if from >= 1 && to >= 1 && from <= count && to <= count =>
            {
                let mut active = match self.active {
                    Active::Collection(i) => i,
                    Active::Home => usize::MAX,
                };
                move_tab(&mut self.tabs, &mut active, from - 1, to - 1);
                if active != usize::MAX {
                    self.active = Active::Collection(active);
                }
            }
            _ => {}
        }
    }

    fn dialogs(&mut self, ctx: &Context) {
        if let Some((confirm, _)) = &mut self.confirm
            && let Some(accepted) = confirm.show(ctx)
            && let Some((_, question)) = self.confirm.take()
            && accepted
        {
            match question {
                Question::RemoveCollections(paths) => self.remove_collections(&paths),
                Question::CloseTab(i) => self.close_tab(i),
                Question::Quit => {
                    self.quitting = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
        self.home.dialogs(ctx, &self.cx.runtime, &self.cx.waker);
        let order = &self.settings.folder_order;
        if let Some(out) = self.home.folder_dialog(ctx, &self.collections, order) {
            self.home_outputs(vec![out]);
        }
        if self.shortcuts_open {
            self.shortcuts_dialog(ctx);
        }
        if self.confirm.is_none() {
            self.update_dialog(ctx);
        }
    }

    fn shortcuts_dialog(&mut self, ctx: &Context) {
        let mut close = false;
        let modal = dialog(ctx, "shortcuts").show(ctx, |ui| {
            ui.set_width(520.0);
            ui.heading(tr(i18n::SHORTCUTS));
            ui.add_space(8.0);
            // The title, the button and the margins stay in sight in a low window.
            theme::dialog_scroll(ctx, 170.0).show(ui, |ui| {
                egui::Grid::new("shortcut-grid")
                    .num_columns(2)
                    .spacing([24.0, 6.0])
                    .striped(true)
                    .show(ui, |ui| {
                        for (keys, what) in SHORTCUTS {
                            ui.label(RichText::new(*keys).monospace());
                            ui.label(tr(*what));
                            ui.end_row();
                        }
                    });
            });
            ui.add_space(10.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button(tr(i18n::CLOSE)).clicked() {
                    close = true;
                }
                if ui.button(tr(i18n::HELP)).clicked() {
                    self.prefs.show_section(Section::Help);
                    close = true;
                }
            });
        });
        if close || modal.should_close() {
            self.shortcuts_open = false;
        }
    }

    fn update_dialog(&mut self, ctx: &Context) {
        let Some(release) = &self.update else { return };
        let mut close = false;
        let mut skip = false;
        let mut install = false;
        let can_install = self.prefs.can_install();
        let modal = dialog(ctx, "update").show(ctx, |ui| {
            ui.set_width(380.0);
            ui.heading(tr(i18n::UPDATE_TITLE));
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("ThunderAPI {}", release.version))
                    .font(theme::semibold(13.5)),
            );
            ui.label(
                RichText::new(format!(
                    "{} {}",
                    tr(i18n::UPDATE_YOU_HAVE),
                    update::current()
                ))
                .color(palette(ui).muted),
            );
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if can_install {
                    if ui
                        .add(theme::primary_button(ui, tr(i18n::UPDATE_NOW)))
                        .clicked()
                    {
                        install = true;
                    }
                } else if ui.button(tr(i18n::UPDATE_DOWNLOAD)).clicked() {
                    ui.ctx()
                        .open_url(egui::OpenUrl::new_tab(update::DOWNLOAD_PAGE));
                    close = true;
                }
                if !release.notes_url.is_empty() && ui.button(tr(i18n::UPDATE_NOTES)).clicked() {
                    ui.ctx()
                        .open_url(egui::OpenUrl::new_tab(&release.notes_url));
                }
                if ui.button(tr(i18n::UPDATE_LATER)).clicked() {
                    close = true;
                }
                if ui.button(tr(i18n::UPDATE_SKIP)).clicked() {
                    skip = true;
                }
            });
        });
        if install && let Some(release) = self.update.take() {
            self.prefs.show_section(Section::About);
            self.prefs.install(&self.cx, release);
        } else if skip && let Some(release) = self.update.take() {
            self.settings.skipped_version = release.version;
            self.send(StorageCmd::SaveSettings(Box::new(self.settings.clone())));
        } else if close || modal.should_close() {
            self.update = None;
        }
    }

    fn preferences(&mut self, ui: &mut Ui) {
        let ctx = &ui.ctx().clone();
        let before = self.settings.clone();
        let mut close_app = false;
        self.prefs.page(
            ui,
            &mut self.settings,
            self.logo.as_ref(),
            &self.cx,
            &mut close_app,
        );
        if close_app {
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
        }
        if self.settings != before {
            i18n::set_lang(self.settings.lang);
            if self.settings.theme != before.theme {
                theme::apply(ctx, self.settings.theme, self.settings.zoom_percent);
            }
            self.settings_unsaved = true;
        }
        if self.settings_unsaved && !ctx.input(|i| i.pointer.any_down()) {
            self.settings_unsaved = false;
            self.send(StorageCmd::SaveSettings(Box::new(
                self.settings.clone().sanitized(),
            )));
        }
    }
}

const SHORTCUTS: &[(&str, thunderapi_core::Text)] = &[
    ("Ctrl+Enter", i18n::SHORTCUT_SEND),
    ("Ctrl+S", i18n::SHORTCUT_SAVE),
    ("Ctrl+N", i18n::SHORTCUT_NEW_REQUEST),
    ("Ctrl+K / Ctrl+P", i18n::SHORTCUT_FIND_REQUEST),
    ("Ctrl+F", i18n::SHORTCUT_SEARCH_RESPONSE),
    ("Ctrl+W", i18n::SHORTCUT_CLOSE_TAB),
    ("Ctrl+Tab / Ctrl+Shift+Tab", i18n::SHORTCUT_TABS),
    ("Ctrl+O", i18n::SHORTCUT_OPEN),
    ("Ctrl+I", i18n::SHORTCUT_IMPORT),
    ("Ctrl+Shift+H", i18n::SHORTCUT_HOME),
    ("Ctrl+Click / Shift+Click", i18n::SHORTCUT_PICK),
    ("Ctrl+A", i18n::SHORTCUT_PICK_ALL),
    ("Del", i18n::SHORTCUT_PICK_REMOVE),
    ("Ctrl+,", i18n::SHORTCUT_SETTINGS),
    ("F1", i18n::SHORTCUT_HELP),
    ("F12", i18n::SHORTCUT_PERF),
];

/// System language for the first launch. In tests, always Spanish.
fn system_lang() -> Lang {
    if cfg!(test) {
        return Lang::Es;
    }
    Lang::from_locale(&sys_locale::get_locale().unwrap_or_default())
}

fn load_logo(ctx: &Context) -> Option<TextureHandle> {
    let icon = crate::app_icon()?;
    let size = [icon.width as usize, icon.height as usize];
    let image = egui::ColorImage::from_rgba_unmultiplied(size, &icon.rgba);
    let options = egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear));
    Some(ctx.load_texture("logo", image, options))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collection::Page;
    use crate::preferences::Section as Section_;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use thunderapi_collection::model::Request;
    use thunderapi_core::secrets::MemoryStore;

    fn harness(config: &Path) -> Harness<'static, Option<Shell>> {
        let config = config.to_owned();
        let mut harness = Harness::builder()
            .with_size(egui::vec2(1400.0, 900.0))
            .build_ui_state(
                move |ui, shell: &mut Option<Shell>| {
                    let shell = shell.get_or_insert_with(|| {
                        Shell::new(ui.ctx(), config.clone(), Arc::new(MemoryStore::default()))
                            .unwrap()
                    });
                    shell.logic(ui.ctx());
                    shell.ui(ui);
                },
                None,
            );
        settle(&mut harness, |s| s.loaded);
        harness
    }

    /// Steps the interface until `ready`, or fails after a while.
    fn settle(harness: &mut Harness<'_, Option<Shell>>, ready: impl Fn(&Shell) -> bool) {
        let limit = Instant::now() + Duration::from_secs(30);
        while !harness.state().as_ref().is_some_and(&ready) {
            assert!(
                Instant::now() < limit,
                "the interface didn't reach the expected state"
            );
            harness.step();
            std::thread::sleep(Duration::from_millis(5));
        }
        harness.run_steps(3);
    }

    fn shell<'a>(h: &'a mut Harness<'_, Option<Shell>>) -> &'a mut Shell {
        h.state_mut().as_mut().unwrap()
    }

    /// A collection with one request, written as Bruno writes it.
    fn collection(dir: &Path) -> PathBuf {
        let root = dir.join("api");
        let mut c = tree::create(&root, "Shop API").unwrap();
        c.create_request(
            "",
            Request::new("List products", "GET", "{{baseUrl}}/products"),
        )
        .unwrap();
        root
    }

    #[test]
    fn starts_on_the_collection_list() {
        let config = tempfile::tempdir().unwrap();
        let h = harness(config.path());
        h.get_by_label(tr(i18n::NO_COLLECTIONS));
        h.get_by_label(tr(i18n::NEW_COLLECTION));
        h.get_by_label(tr(i18n::IMPORT_COLLECTION));
    }

    #[test]
    fn opens_a_collection_and_shows_its_requests() {
        let config = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let root = collection(dir.path());
        let mut h = harness(config.path());
        shell(&mut h).open_collection(&root);
        settle(&mut h, |s| {
            s.tabs.first().is_some_and(|t| t.collection.is_some())
        });
        assert_eq!(shell(&mut h).active, Active::Collection(0));
        assert_eq!(shell(&mut h).collections.len(), 1);
        h.get_by_label_contains("List products");
        // Opened again, it goes to the same tab.
        shell(&mut h).open_collection(&root);
        assert_eq!(shell(&mut h).tabs.len(), 1);
    }

    #[test]
    fn an_edited_request_is_saved_to_its_file() {
        let config = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let root = collection(dir.path());
        let mut h = harness(config.path());
        shell(&mut h).open_collection(&root);
        settle(&mut h, |s| {
            s.tabs.first().is_some_and(|t| t.collection.is_some())
        });
        shell(&mut h).tabs[0].open_request("List products.yml");
        h.run_steps(2);
        {
            let tab = &mut shell(&mut h).tabs[0];
            let Some(Page::Request(r)) = tab.pages.first_mut() else {
                panic!("the request didn't open");
            };
            r.draft.url = "{{baseUrl}}/products?page=2".into();
        }
        h.run_steps(2);
        assert!(shell(&mut h).tabs[0].dirty());
        shell(&mut h).tabs[0].save_active();
        settle(&mut h, |s| !s.tabs[0].dirty());
        let file = std::fs::read_to_string(root.join("List products.yml")).unwrap();
        assert!(file.contains("/products?page=2"), "{file}");
    }

    /// A server that answers every request with what `answer` says of its first line.
    fn server(answer: fn(&str) -> (&'static str, String)) -> String {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                let _ = reader.read_line(&mut first);
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap_or(0);
                    }
                }
                let mut body = vec![0; length];
                let _ = reader.read_exact(&mut body);
                let (kind, text) = answer(&first);
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                    text.len()
                );
            }
        });
        address
    }

    /// The window with a collection of these requests, the first one open.
    fn with_requests(
        config: &Path,
        dir: &Path,
        requests: Vec<Request>,
    ) -> Harness<'static, Option<Shell>> {
        let root = dir.join("api");
        let mut c = tree::create(&root, "Api").unwrap();
        let ids: Vec<String> = requests
            .into_iter()
            .map(|r| c.create_request("", r).unwrap())
            .collect();
        let mut h = harness(config);
        shell(&mut h).open_collection(&root);
        settle(&mut h, |s| {
            s.tabs.first().is_some_and(|t| t.collection.is_some())
        });
        shell(&mut h).tabs[0].open_request(&ids[0]);
        h.run_steps(3);
        h
    }

    fn page<'a>(
        h: &'a mut Harness<'_, Option<Shell>>,
    ) -> &'a mut crate::collection::request::RequestTab {
        let tab = &mut shell(h).tabs[0];
        let at = tab.active.unwrap();
        match &mut tab.pages[at] {
            Page::Request(r) => r,
            _ => panic!("it isn't a request"),
        }
    }

    fn sent(s: &Shell) -> bool {
        matches!(&s.tabs[0].pages[0], Page::Request(r) if !r.busy() && r.outcome.is_some())
    }

    #[test]
    fn a_request_is_sent_and_its_answer_searched_and_kept() {
        let config = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let base = server(|_| {
            let list: Vec<String> = (0..300).map(|i| format!("{{\"id\":{i}}}")).collect();
            (
                "application/json",
                format!("{{\"items\":[{}]}}", list.join(",")),
            )
        });
        let request = Request::new("List", "GET", format!("{base}/items?key=s3cret"));
        let mut h = with_requests(config.path(), dir.path(), vec![request]);
        h.key_press_modifiers(Modifiers::COMMAND, Key::Enter);
        h.run_steps(2);
        settle(&mut h, sent);
        h.get_by_label("200 OK");
        h.key_press_modifiers(Modifiers::COMMAND, Key::F);
        h.run_steps(3);
        h.event(egui::Event::Text("\"ID\": 29".into()));
        h.run_steps(3);
        h.get_by_label("1/11");
        h.get_by_label(tr(i18n::NEXT)).click();
        h.run_steps(3);
        h.get_by_label("2/11");
        // The history stays for the next time, without what may be secret.
        shell(&mut h).shutdown();
        drop(h);
        let session = std::fs::read_dir(config.path())
            .unwrap()
            .filter_map(|e| std::fs::read_to_string(e.unwrap().path()).ok())
            .collect::<String>();
        assert!(session.contains("/items"), "{session}");
        assert!(!session.contains("s3cret"), "{session}");
        let h = harness(config.path());
        assert_eq!(h.state().as_ref().unwrap().tabs[0].history.len(), 1);
    }

    #[test]
    fn questions_are_asked_before_sending() {
        let config = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let base = server(|line| ("text/plain", line.to_owned()));
        let request = Request::new("Ask", "GET", format!("{base}/{{{{?User id}}}}"));
        let mut h = with_requests(config.path(), dir.path(), vec![request]);
        h.key_press_modifiers(Modifiers::COMMAND, Key::Enter);
        h.run_steps(3);
        h.get_by_label("User id");
        h.event(egui::Event::Text("42".into()));
        h.run_steps(2);
        h.key_press(Key::Enter);
        h.run_steps(2);
        settle(&mut h, sent);
        let body = page(&mut h)
            .outcome
            .as_ref()
            .unwrap()
            .response
            .as_ref()
            .unwrap()
            .text();
        assert!(body.starts_with("GET /42 "), "{body}");
    }

    #[test]
    fn a_new_request_is_written_with_the_keyboard() {
        let config = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let first = Request::new("One", "GET", "https://x.test");
        let mut h = with_requests(config.path(), dir.path(), vec![first]);
        shell(&mut h).settings.max_redirects = 3;
        h.key_press_modifiers(Modifiers::COMMAND, Key::N);
        h.run_steps(3);
        h.event(egui::Event::Text("Two".into()));
        h.run_steps(2);
        // The second field can be written too.
        h.key_press(Key::Tab);
        h.run_steps(2);
        h.key_press(Key::Tab);
        h.run_steps(2);
        h.event(egui::Event::Text("https://x.test/two".into()));
        h.run_steps(2);
        h.key_press(Key::Enter);
        h.run_steps(2);
        settle(&mut h, |s| s.tabs[0].pages.len() == 2);
        let r = &page(&mut h).draft;
        assert_eq!(
            (r.name.as_str(), r.url.as_str()),
            ("Two", "https://x.test/two")
        );
        assert_eq!(r.settings.max_redirects, 3);
    }

    #[test]
    fn a_request_is_found_by_its_name() {
        let config = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let requests = ["Uno", "Petición dos", "Tres"]
            .map(|name| Request::new(name, "GET", "https://x.test"))
            .to_vec();
        let mut h = with_requests(config.path(), dir.path(), requests);
        h.key_press_modifiers(Modifiers::COMMAND, Key::K);
        h.run_steps(3);
        h.event(egui::Event::Text("PETICION".into()));
        h.run_steps(2);
        h.key_press(Key::Enter);
        h.run_steps(4);
        assert_eq!(page(&mut h).draft.name, "Petición dos");
        assert!(shell(&mut h).tabs[0].dialog.is_none());
    }

    #[test]
    fn variables_are_completed_while_writing() {
        let config = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut request = Request::new("One", "GET", "");
        request.vars = ["baseUrl", "basePath"]
            .map(|n| thunderapi_collection::Variable::new(n, "x"))
            .to_vec();
        let mut h = with_requests(config.path(), dir.path(), vec![request]);
        h.get_all_by_role(egui::accesskit::Role::TextInput)
            .find(|n| n.rect().width() > 300.0 && n.rect().top() < 200.0)
            .unwrap()
            .click();
        h.run_steps(3);
        for text in ["{{", "bas"] {
            h.event(egui::Event::Text(text.into()));
            h.run_steps(3);
        }
        h.key_press(Key::ArrowDown);
        h.run_steps(2);
        h.key_press(Key::Enter);
        h.run_steps(2);
        h.event(egui::Event::Text("/a".into()));
        h.run_steps(2);
        assert_eq!(page(&mut h).draft.url, "{{baseUrl}}/a");
        assert!(!page(&mut h).busy(), "Enter chose, it didn't send");
    }

    #[test]
    fn a_script_is_written_with_help() {
        let config = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let request = Request::new("One", "GET", "http://localhost");
        let mut h = with_requests(config.path(), dir.path(), vec![request]);
        page(&mut h).section = crate::collection::request::Section::Tests;
        h.run_steps(3);
        h.get_by_role(egui::accesskit::Role::MultilineTextInput)
            .click();
        h.run_steps(3);
        for text in ["tes", "t"] {
            h.event(egui::Event::Text(text.into()));
            h.run_steps(3);
        }
        h.key_press(Key::Tab);
        h.run_steps(3);
        h.event(egui::Event::Text("ok".into()));
        h.run_steps(3);
        assert_eq!(
            page(&mut h).draft.scripts.tests,
            "test(\"ok\", () => {\n  \n});"
        );
        // From the list, where the cursor is.
        h.get_by_label(tr(i18n::SCRIPT_REFERENCE)).click();
        h.run_steps(3);
        h.get_by_role_and_label(egui::accesskit::Role::Button, "res.status")
            .click();
        h.run_steps(3);
        assert!(
            page(&mut h)
                .draft
                .scripts
                .tests
                .starts_with("test(\"okres.status\"")
        );
        // A new line keeps the indent.
        page(&mut h).draft.scripts.tests = String::new();
        h.run_steps(3);
        h.event(egui::Event::Text("  if (a) {".into()));
        h.run_steps(3);
        h.key_press(Key::Enter);
        h.run_steps(2);
        h.event(egui::Event::Text("1;".into()));
        h.run_steps(2);
        assert_eq!(page(&mut h).draft.scripts.tests, "  if (a) {\n    1;");
    }

    #[test]
    fn every_page_draws_in_a_small_window() {
        let config = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut one = Request::new("One", "POST", "https://x.test/:id?a=1");
        one.body = thunderapi_collection::Body::Json("{\"a\": {{b}}}".into());
        let socket = Request::websocket("Socket", "wss://x.test");
        let mut h = with_requests(config.path(), dir.path(), vec![one, socket]);
        h.set_size(egui::vec2(640.0, 420.0));
        use crate::collection::dialogs::Dialog;
        use crate::collection::request::Section;
        for section in [
            Section::Params,
            Section::Body,
            Section::Headers,
            Section::Auth,
            Section::Vars,
            Section::Script,
            Section::Assert,
            Section::Tests,
            Section::Docs,
            Section::Settings,
        ] {
            page(&mut h).section = section;
            h.run_steps(2);
        }
        shell(&mut h).tabs[0].open_request("Socket.yml");
        h.run_steps(3);
        h.get_by_label(tr(i18n::CONNECT));
        shell(&mut h).tabs[0].open_runner("");
        h.run_steps(3);
        shell(&mut h).tabs[0].open_folder_settings("");
        h.run_steps(3);
        shell(&mut h).tabs[0].open_compare(None);
        h.run_steps(3);
        let empty = String::new;
        for dialog in [
            Dialog::new_request(""),
            Dialog::find(),
            Dialog::Cookies { filter: empty() },
            Dialog::Variables { filter: empty() },
            Dialog::Method {
                key: 1,
                text: empty(),
            },
        ] {
            shell(&mut h).tabs[0].dialog = Some(dialog);
            h.run_steps(3);
            assert!(shell(&mut h).tabs[0].dialog.is_some());
        }
        shell(&mut h).tabs[0].dialog = None;
        for section in [Section_::Network, Section_::Variables, Section_::Scripts] {
            shell(&mut h).prefs.show_section(section);
            h.run_steps(3);
        }
    }

    /// The window with these collections in the list.
    fn with_collections(config: &Path, names: &[&str]) -> Harness<'static, Option<Shell>> {
        let mut h = harness(config);
        shell(&mut h).collections = names
            .iter()
            .map(|name| CollectionEntry::new(PathBuf::from("/tmp").join(name)))
            .collect();
        shell(&mut h).sort_and_save_collections();
        h.run_steps(3);
        h
    }

    fn listed(h: &mut Harness<'_, Option<Shell>>) -> Vec<String> {
        let entries = shell(h).collections.iter();
        entries.map(|c| c.name.clone()).collect()
    }

    fn tick(h: &mut Harness<'_, Option<Shell>>, name: &str) {
        h.get_by_label(&format!("{} {name}", tr(i18n::SELECT)))
            .click();
        h.run_steps(3);
    }

    #[test]
    fn several_collections_are_removed_at_once() {
        let config = tempfile::tempdir().unwrap();
        let mut h = with_collections(config.path(), &["one", "two", "three"]);
        tick(&mut h, "one");
        tick(&mut h, "three");
        h.get_by_label(tr(i18n::REMOVE_FROM_LIST)).click();
        h.run_steps(3);
        assert_eq!(listed(&mut h).len(), 3, "it asks first");
        h.get_all_by_label(tr(i18n::REMOVE_FROM_LIST))
            .last()
            .unwrap()
            .click();
        h.run_steps(3);
        assert_eq!(listed(&mut h), ["two"]);
        assert!(shell(&mut h).tabs.is_empty(), "nothing opens");
    }

    #[test]
    fn collections_hidden_by_the_filter_are_left_out() {
        let config = tempfile::tempdir().unwrap();
        let mut h = with_collections(config.path(), &["one", "two", "three"]);
        h.key_press_modifiers(Modifiers::COMMAND, Key::A);
        h.run_steps(3);
        shell(&mut h).home.filter = "two".into();
        h.run_steps(3);
        h.key_press(Key::Delete);
        h.run_steps(3);
        assert_eq!(listed(&mut h), ["one", "three"]);
    }

    fn drag(h: &mut Harness<'_, Option<Shell>>, from: egui::Pos2, to: egui::Pos2) {
        h.hover_at(from);
        h.run_steps(1);
        h.drag_at(from);
        h.run_steps(1);
        for step in 1..=6 {
            h.hover_at(from.lerp(to, step as f32 / 6.0));
            h.run_steps(1);
        }
        h.event(egui::Event::PointerButton {
            pos: to,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        h.run_steps(30);
    }

    #[test]
    fn collections_and_folders_are_dragged() {
        let config = tempfile::tempdir().unwrap();
        let mut h = with_collections(config.path(), &["one", "two", "three"]);
        for (name, folder) in [("one", "A"), ("two", "B"), ("three", "C")] {
            let entries = shell(&mut h).collections.iter();
            let path = entries
                .clone()
                .find(|c| c.name == name)
                .unwrap()
                .path
                .clone();
            shell(&mut h).home_outputs(vec![HomeOut::SetFolder(vec![path], folder.into())]);
        }
        h.run_steps(30);
        let center = |h: &Harness<'_, Option<Shell>>, name: &str| h.get_by_label(name).rect();
        let (from, to) = (center(&h, "one").center(), center(&h, "C").center());
        drag(&mut h, from, to);
        let folder = |h: &mut Harness<'_, Option<Shell>>, name: &str| {
            let mut entries = shell(h).collections.iter();
            entries.find(|c| c.name == name).unwrap().folder.clone()
        };
        assert_eq!(folder(&mut h, "one"), "C");
        assert!(shell(&mut h).tabs.is_empty(), "dragging doesn't open it");

        let (from, to) = (center(&h, "C").center(), center(&h, "B").center_top());
        drag(&mut h, from, to);
        assert_eq!(shell(&mut h).settings.folder_order, ["C", "B"]);
        assert!(center(&h, "C").top() < center(&h, "B").top());

        // From the menu, and the dialog's list.
        h.get_by_label("C").click_secondary();
        h.run_steps(3);
        h.get_by_label(tr(i18n::MOVE_DOWN)).click();
        h.run_steps(30);
        assert_eq!(shell(&mut h).settings.folder_order, ["B", "C"]);
        tick(&mut h, "one");
        h.get_by_label(tr(i18n::MOVE_TO_FOLDER)).click();
        h.run_steps(3);
        h.get_by_label(tr(i18n::OUT_OF_FOLDER)).click();
        h.run_steps(3);
        assert_eq!(folder(&mut h, "one"), "");
    }

    #[test]
    fn folders_collapse_and_stay_so() {
        let config = tempfile::tempdir().unwrap();
        let mut h = with_collections(config.path(), &["one", "two", "three"]);
        tick(&mut h, "one");
        h.get_by_label(tr(i18n::MOVE_TO_FOLDER)).click();
        h.run_steps(3);
        h.event(egui::Event::Text("Work".into()));
        h.run_steps(2);
        h.get_by_label(tr(i18n::SAVE)).click();
        h.run_steps(3);
        h.get_by_label("Work").click();
        h.run_steps(3);
        assert!(h.query_by_label("one").is_none());
        assert!(h.query_by_label("two").is_some());

        // The filter finds what is in a collapsed folder.
        shell(&mut h).home.filter = "one".into();
        h.run_steps(3);
        assert!(h.query_by_label("one").is_some());

        // Kept for the next time.
        shell(&mut h).shutdown();
        drop(h);
        let mut h = harness(config.path());
        assert!(h.query_by_label("one").is_none());
        h.get_by_label(tr(i18n::UNFOLD_ALL)).click();
        h.run_steps(3);
        assert!(h.query_by_label("one").is_some());
    }

    #[test]
    fn the_shortcuts_fit_in_a_small_window() {
        let config = tempfile::tempdir().unwrap();
        let mut h = harness(config.path());
        h.set_size(egui::vec2(820.0, 420.0));
        shell(&mut h).shortcuts_open = true;
        h.run_steps(5);
        let title = h.get_all_by_label(tr(i18n::SHORTCUTS)).last().unwrap();
        assert!(title.rect().top() > 0.0, "the title is cut");
        let close = h.get_all_by_label(tr(i18n::CLOSE)).last().unwrap();
        assert!(close.rect().bottom() < 420.0, "the button is cut");
    }

    #[test]
    fn an_old_bru_collection_is_explained_not_opened() {
        let config = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("bruno.json"),
            r#"{"name":"Old","version":"1"}"#,
        )
        .unwrap();
        std::fs::write(dir.path().join("Health.bru"), "meta {\n  name: Health\n}\n").unwrap();
        let mut h = harness(config.path());
        shell(&mut h).open_collection(dir.path());
        h.run_steps(3);
        assert!(shell(&mut h).tabs.is_empty());
        h.get_by_label_contains(tr(i18n::LEGACY_BRUNO));
    }

    #[test]
    fn the_help_is_one_click_away() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = harness(dir.path());
        h.run_steps(3);
        h.get_by_label(tr(i18n::HELP)).click();
        h.run_steps(3);
        h.get_by_label(tr(i18n::HELP_INTRO));
    }
}
