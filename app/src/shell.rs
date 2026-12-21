//! The main window: the tab bar (repositories, each open repository, settings), the status
//! bar, the credentials dialog for git, and everything that is saved between runs.

use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, CentralPanel, Context, Frame, Key, Layout, Margin, Modifiers, Panel, RichText,
    Sense, TextEdit, TextureHandle, Ui, vec2,
};
use thunderapi_core::link::{Poll, RequestId, Waker};
use thunderapi_core::repos::{RepoEntry, Session};
use thunderapi_core::secrets::{Secret, SecretStore};
use thunderapi_core::settings::Settings;
use thunderapi_core::storage::{Storage, StorageCmd, StorageEvt};
use thunderapi_core::{Lang, UiError};
use thunderapi_git::askpass::{self, Prompt};
use thunderapi_git::cli::Call;
use thunderapi_git::detect::{self, Tools};
use thunderapi_git::model::InProgress;
use thunderapi_git::{Git, read};
use tokio::sync::{mpsc, oneshot};

use crate::gallery::Gallery;
use crate::home::{Home, HomeOut};
use crate::hosting::{self, Asked};
use crate::i18n::{self, tr};
use crate::integrations::Services;
use crate::perf::Perf;
use crate::preferences::{GitPrefs, Preferences, Section};
use crate::repo::{Out, RepoCx, RepoTab, View};
use crate::theme::{self, dialog, palette};
use crate::update::{self, Checked, Release};
use crate::widgets::confirm::Confirm;
use crate::widgets::icons::{self, icon_button};
use crate::widgets::notices::Notices;
use crate::widgets::tabs::{Tab, TabEvent, move_tab, tabs};
use crate::widgets::toasts::Toasts;

/// Maximum time per frame for reading events; the rest is left for drawing.
const POLL_BUDGET: Duration = Duration::from_millis(4);
/// A stored answer is not given twice to the same question within this time: if git asks
/// again so soon, the stored one was wrong.
const RETRY_WINDOW: Duration = Duration::from_secs(90);

/// The runtime and the way to wake the window, lent to whoever needs to work in the background.
pub struct AppCx {
    pub runtime: tokio::runtime::Handle,
    pub waker: Waker,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Active {
    Home,
    Repo(usize),
    Gallery,
}

enum Question {
    CloseTab(usize),
    Quit,
}

/// A question from git on screen.
struct Asking {
    prompt: Prompt,
    answer: String,
    remember: bool,
    /// Waiting for the keyring to say whether it has the answer.
    looking: Option<RequestId>,
}

pub struct Shell {
    storage: Option<Storage>,
    /// The system keyring: the tokens of the accounts.
    pub secrets: Arc<dyn SecretStore>,
    pub cx: AppCx,
    _runtime: Option<tokio::runtime::Runtime>,
    pub settings: Settings,
    settings_unsaved: bool,
    pub repos: Vec<RepoEntry>,
    pub loaded: bool,
    pub tabs: Vec<RepoTab>,
    pub active: Active,
    pub home: Home,
    pub prefs: Preferences,
    git_prefs: GitPrefs,
    pub git: Arc<Git>,
    askpass_env: Vec<(OsString, OsString)>,
    prompts: mpsc::Receiver<Prompt>,
    queue: VecDeque<Prompt>,
    asking: Option<Asking>,
    answered: HashMap<String, Instant>,
    pub tools: Option<Tools>,
    tools_rx: Option<oneshot::Receiver<Option<Tools>>>,
    pub git_missing: bool,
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
    pub start_view: Option<String>,
    saved_session: Option<Session>,
    gallery: Option<Gallery>,
    /// The `git_path` setting the current `git` was built with.
    git_path_used: String,
    /// Web pages the tabs asked to open.
    urls: Vec<String>,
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
        let storage = Storage::start(config_dir, Arc::clone(&secrets), Arc::clone(&waker))?;
        storage.link.send(StorageCmd::Load {
            first_lang: system_lang(),
        });
        // The credentials questions of git come to this window.
        let (prompt_tx, prompts) = mpsc::channel(8);
        let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("thunderapi"));
        let askpass_env = match runtime.block_on(askpass::Server::start(&exe, prompt_tx)) {
            Ok(server) => server.env,
            Err(e) => {
                log::error!("the credentials prompt could not start: {e}");
                Vec::new()
            }
        };
        let settings = Settings::default();
        theme::apply(ctx, settings.theme, settings.zoom_percent);
        let git = build_git(&settings, &askpass_env);
        let mut shell = Self {
            storage: Some(storage),
            secrets,
            cx: AppCx {
                runtime: runtime.handle().clone(),
                waker,
            },
            _runtime: Some(runtime),
            settings,
            settings_unsaved: false,
            repos: Vec::new(),
            loaded: false,
            tabs: Vec::new(),
            active: Active::Home,
            home: Home::default(),
            prefs: Preferences::default(),
            git_prefs: GitPrefs::default(),
            git,
            askpass_env,
            prompts,
            queue: VecDeque::new(),
            asking: None,
            answered: HashMap::new(),
            tools: None,
            tools_rx: None,
            git_missing: false,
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
            start_view: None,
            saved_session: None,
            gallery: None,
            git_path_used: String::new(),
            urls: Vec::new(),
        };
        shell.home.logo = shell.logo.clone();
        shell.detect_tools();
        Ok(shell)
    }

    pub fn open_gallery(&mut self) {
        self.gallery = Some(Gallery::default());
        self.active = Active::Gallery;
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

    fn detect_tools(&mut self) {
        let (tx, rx) = oneshot::channel();
        let git = Arc::clone(&self.git);
        let waker = Arc::clone(&self.cx.waker);
        self.cx.runtime.spawn(async move {
            let dir = std::env::temp_dir();
            let _ = tx.send(detect::tools(&git, &dir).await);
            waker();
        });
        self.tools_rx = Some(rx);
    }

    /// Reads pending events. Also called with the window hidden.
    pub fn logic(&mut self, ctx: &Context) {
        let start = Instant::now();
        let mut events = Vec::new();
        let mut more = false;
        if let Some(storage) = &mut self.storage {
            match storage
                .link
                .poll(POLL_BUDGET, |e| events.push((e.id, e.body)))
            {
                Poll::Idle => {}
                Poll::More => more = true,
                Poll::Closed => {
                    self.storage = None;
                    self.notices.error(UiError::new(i18n::STORAGE_DIED, ""));
                }
            }
        }
        for (id, event) in events {
            self.storage_event(ctx, id, event);
        }
        // The visible tab goes first; the others share what's left.
        let count = self.tabs.len();
        let first = match self.active {
            Active::Repo(i) => i,
            _ => 0,
        };
        for i in 0..count {
            let i = (first + i) % count;
            let left = POLL_BUDGET.saturating_sub(start.elapsed());
            more |= self.tabs[i].poll(left, &self.cx.runtime, &self.cx.waker);
        }
        self.tab_outputs();
        self.auto_fetch();
        let outs = self
            .home
            .poll(&self.repos, &self.git, &self.cx.runtime, &self.cx.waker);
        self.home_outputs(outs);
        self.poll_tools();
        self.poll_prompts();
        self.poll_update();
        if self.prefs.poll() {
            // The new version is downloaded: closing ThunderAPI installs it.
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
        }
        if more {
            ctx.request_repaint();
        }
        // Spinners and progress move on their own while something runs.
        if self.tabs.iter().any(RepoTab::busy) || self.home.busy() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if self.settings.auto_fetch_minutes > 0 {
            ctx.request_repaint_after(Duration::from_secs(30));
        }
        self.save_session(false);
        self.close_requested(ctx);
    }

    fn poll_tools(&mut self) {
        let Some(rx) = &mut self.tools_rx else { return };
        match rx.try_recv() {
            Ok(found) => {
                self.tools_rx = None;
                self.git_missing = found.is_none();
                if let Some(tools) = &found {
                    log::info!(
                        "git {} (lfs: {}, flow: {})",
                        tools.version,
                        tools.lfs,
                        tools.flow
                    );
                    self.git_prefs.version = Some(tools.version.clone());
                    self.git_prefs.lfs = tools.lfs;
                    self.git_prefs.flow = tools.flow;
                    self.git_prefs.user_name = tools.user_name.clone();
                    self.git_prefs.user_email = tools.user_email.clone();
                } else {
                    log::warn!("git was not found at {}", self.git.exe.display());
                    self.git_prefs.version = None;
                }
                self.tools = found;
            }
            Err(oneshot::error::TryRecvError::Closed) => self.tools_rx = None,
            Err(oneshot::error::TryRecvError::Empty) => {}
        }
    }

    fn poll_prompts(&mut self) {
        while let Ok(prompt) = self.prompts.try_recv() {
            self.queue.push_back(prompt);
        }
        if self.asking.is_none()
            && let Some(prompt) = self.queue.pop_front()
        {
            // Questions for the host of an account are answered with its user and its token.
            let account = hosting::prompt_host(&prompt.text).and_then(|(asked, host)| {
                self.settings
                    .accounts
                    .iter()
                    .find(|a| hosting::clean_host(&a.host) == host)
                    .map(|a| (asked, a.clone()))
            });
            if let Some((Asked::User, account)) = &account {
                let _ = prompt.reply.send(Some(Secret::new(account.user.clone())));
                return;
            }
            let key = match &account {
                Some((_, account)) => account.secret_key(),
                None => secret_key(&prompt.text),
            };
            let recently = self
                .answered
                .get(&key)
                .is_some_and(|t| t.elapsed() < RETRY_WINDOW);
            // A secret the user saved is given without asking, but only once in a while: if git
            // asks again right away, the saved one didn't work and the user is asked.
            let looking = (prompt.is_secret() && !recently)
                .then(|| self.send(StorageCmd::LoadSecret(key)))
                .flatten();
            self.asking = Some(Asking {
                prompt,
                answer: String::new(),
                remember: false,
                looking,
            });
        }
    }

    fn poll_update(&mut self) {
        if self.update_check.is_none() {
            return;
        }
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

    fn storage_event(&mut self, ctx: &Context, id: RequestId, event: StorageEvt) {
        match event {
            StorageEvt::Loaded {
                settings,
                repos,
                session,
            } => {
                let path_changed = settings.git_path != self.git_path_used;
                self.settings = *settings;
                i18n::set_lang(self.settings.lang);
                theme::apply(ctx, self.settings.theme, self.settings.zoom_percent);
                if path_changed {
                    self.git_path_used = self.settings.git_path.clone();
                    self.git = build_git(&self.settings, &self.askpass_env);
                    self.detect_tools();
                }
                self.repos = repos;
                // Tabs opened before the list was read (from the command line) take their
                // saved name.
                for tab in &mut self.tabs {
                    if let Some(entry) = self.repos.iter().find(|r| r.path == tab.path) {
                        tab.name.clone_from(&entry.name);
                    }
                }
                self.loaded = true;
                self.restore(session);
                if self.check_updates && self.settings.check_updates {
                    self.update_check =
                        Some(update::check(&self.cx.runtime, Arc::clone(&self.cx.waker)));
                }
            }
            StorageEvt::Secret(key, secret) => {
                if let Some(asking) = &mut self.asking
                    && asking.looking == Some(id)
                {
                    asking.looking = None;
                    if let Some(secret) = secret.filter(|s| !s.is_empty())
                        && let Some(asking) = self.asking.take()
                    {
                        self.answered.insert(key, Instant::now());
                        let _ = asking.prompt.reply.send(Some(secret));
                    }
                }
            }
            StorageEvt::Failed(error) => {
                if let Some(asking) = &mut self.asking
                    && asking.looking == Some(id)
                {
                    asking.looking = None;
                }
                self.notices.error(error);
            }
        }
    }

    fn restore(&mut self, session: Session) {
        let views = session.views.clone();
        for path in &session.tabs {
            if read::is_repo(path) {
                let view = views
                    .get(&path.display().to_string())
                    .and_then(|v| View::from_key(v))
                    .unwrap_or(View::History);
                self.start_tab(path.clone(), view);
            }
        }
        self.active = match session.active {
            Some(i) if i < self.tabs.len() => Active::Repo(i),
            _ => Active::Home,
        };
        for path in std::mem::take(&mut self.open_on_start) {
            self.open_repo(&path);
        }
        if let Some(view) = self.start_view.take().and_then(|v| View::from_key(&v))
            && let Active::Repo(i) = self.active
        {
            self.tabs[i].view = view;
        }
        if self.gallery.is_some() {
            self.active = Active::Gallery;
        }
        self.saved_session = Some(self.session());
    }

    fn session(&self) -> Session {
        Session {
            tabs: self.tabs.iter().map(|t| t.path.clone()).collect(),
            active: match self.active {
                Active::Repo(i) => Some(i),
                _ => None,
            },
            views: self
                .tabs
                .iter()
                .map(|t| (t.path.display().to_string(), t.view.key().to_owned()))
                .collect(),
            splits: Default::default(),
        }
    }

    fn save_session(&mut self, force: bool) {
        if !self.loaded || self.gallery.is_some() {
            return;
        }
        let session = self.session();
        if force || self.saved_session.as_ref() != Some(&session) {
            self.send(StorageCmd::SaveSession(session.clone()));
            self.saved_session = Some(session);
        }
    }

    fn start_tab(&mut self, path: PathBuf, view: View) -> usize {
        // The tab shows the name given in the list (by default, the folder's).
        let name = self
            .repos
            .iter()
            .find(|r| r.path == path)
            .map(|r| r.name.clone());
        let mut tab = RepoTab::start(
            path,
            Arc::clone(&self.git),
            &self.cx.runtime,
            Arc::clone(&self.cx.waker),
            view,
        );
        if let Some(name) = name {
            tab.name = name;
        }
        self.tabs.push(tab);
        self.tabs.len() - 1
    }

    /// Opens a repository in its tab (or goes to it), and keeps it in the list.
    pub fn open_repo(&mut self, path: &Path) {
        let path = read::workdir_of(path).unwrap_or_else(|| path.to_owned());
        if let Some(i) = self.tabs.iter().position(|t| t.path == path) {
            self.active = Active::Repo(i);
            self.prefs.open = false;
            return;
        }
        if !read::is_repo(&path) {
            self.notices
                .error(UiError::new(i18n::NOT_A_REPO, path.display().to_string()));
            return;
        }
        if !self.repos.iter().any(|r| r.path == path) {
            self.repos.push(RepoEntry::new(path.clone()));
            self.send(StorageCmd::SaveRepos(self.repos.clone()));
            self.home
                .refresh_summaries(&self.repos, &self.git, &self.cx.runtime, &self.cx.waker);
        }
        let i = self.start_tab(path, View::History);
        self.active = Active::Repo(i);
        self.prefs.open = false;
    }

    fn close_tab(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        self.tabs.remove(index);
        self.active = match self.active {
            Active::Repo(i) if i == index => {
                if self.tabs.is_empty() {
                    Active::Home
                } else {
                    Active::Repo(index.min(self.tabs.len() - 1))
                }
            }
            Active::Repo(i) if i > index => Active::Repo(i - 1),
            other => other,
        };
    }

    fn ask_close_tab(&mut self, index: usize) {
        match self.tabs.get(index).and_then(RepoTab::close_guard) {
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
        if !reasons.is_empty() {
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
        let mut open = Vec::new();
        let mut save_repos = false;
        for tab in &mut self.tabs {
            for out in tab.out.drain(..) {
                match out {
                    Out::Error(error) => self.notices.error(error),
                    Out::Toast(text, ok) => self.toasts.push(text, ok),
                    Out::OpenRepo(path) => open.push(path),
                    Out::OpenUrl(url) => self.urls.push(url),
                    Out::Remember(message) => {
                        if let Some(entry) = self.repos.iter_mut().find(|r| r.path == tab.path) {
                            entry.remember_message(&message);
                            save_repos = true;
                        }
                    }
                }
            }
        }
        if save_repos {
            self.send(StorageCmd::SaveRepos(self.repos.clone()));
        }
        for path in open {
            self.open_repo(&path);
        }
    }

    fn home_outputs(&mut self, outs: Vec<HomeOut>) {
        let mut changed = false;
        for out in outs {
            match out {
                HomeOut::Open(path) => self.open_repo(&path),
                HomeOut::Add(paths, open) => {
                    for path in paths {
                        let path = read::workdir_of(&path).unwrap_or(path);
                        if !self.repos.iter().any(|r| r.path == path) {
                            self.repos.push(RepoEntry::new(path.clone()));
                            changed = true;
                        }
                        if open {
                            self.open_repo(&path);
                        }
                    }
                }
                HomeOut::Remove(path) => {
                    self.repos.retain(|r| r.path != path);
                    changed = true;
                }
                HomeOut::Rename(path, name) => {
                    if let Some(entry) = self.repos.iter_mut().find(|r| r.path == path) {
                        entry.name = if name.is_empty() {
                            RepoEntry::new(path.clone()).name
                        } else {
                            name
                        };
                        // Its tab, if open, takes the new name at once.
                        for tab in self.tabs.iter_mut().filter(|t| t.path == path) {
                            tab.name.clone_from(&entry.name);
                        }
                        changed = true;
                    }
                }
                HomeOut::SetFolder(path, folder) => {
                    if let Some(entry) = self.repos.iter_mut().find(|r| r.path == path) {
                        entry.folder = folder;
                        changed = true;
                    }
                }
                HomeOut::Error(error) => self.notices.error(error),
                HomeOut::OpenAccounts => self.prefs.show_section(Section::Accounts),
            }
        }
        if changed {
            self.repos
                .sort_by(|a, b| read::natural_cmp(&a.name.to_lowercase(), &b.name.to_lowercase()));
            self.send(StorageCmd::SaveRepos(self.repos.clone()));
            self.home
                .refresh_summaries(&self.repos, &self.git, &self.cx.runtime, &self.cx.waker);
        }
    }

    fn auto_fetch(&mut self) {
        let minutes = self.settings.auto_fetch_minutes;
        if minutes == 0 {
            return;
        }
        let every = Duration::from_secs(u64::from(minutes) * 60);
        for tab in &mut self.tabs {
            if tab.last_fetch.elapsed() >= every {
                tab.auto_fetch();
            }
        }
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        for url in self.urls.drain(..) {
            ctx.open_url(egui::OpenUrl::new_tab(url));
        }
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
            if read::is_repo(&path) {
                self.open_repo(&path);
            } else if path.is_dir() {
                self.active = Active::Home;
                self.home.new_init(Some(&path));
            }
        }
    }

    fn modal_open(&self) -> bool {
        self.confirm.is_some()
            || self.update.is_some()
            || self.asking.is_some()
            || self.shortcuts_open
            || self.home.clone.is_some()
            || self.home.init.is_some()
            || self
                .tabs
                .iter()
                .any(|t| t.dialog.is_some() || t.failure.is_some())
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
        let (close, back, next, home, clone, add) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::COMMAND, Key::W),
                i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab),
                i.consume_key(Modifiers::CTRL, Key::Tab),
                i.consume_key(Modifiers::COMMAND, Key::T),
                i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::O),
                i.consume_key(Modifiers::COMMAND, Key::O),
            )
        });
        if home {
            self.active = Active::Home;
            self.prefs.open = false;
        }
        if clone {
            self.active = Active::Home;
            self.home.new_clone(&self.settings);
        }
        if add {
            self.home.pick(&self.cx.runtime, &self.cx.waker, None, 0);
        }
        // Ctrl+Tab goes round the repositories tab and the open ones.
        let count = self.tabs.len() + 1;
        let at = match self.active {
            Active::Repo(i) => i + 1,
            _ => 0,
        };
        let to = if next {
            Some((at + 1) % count)
        } else if back {
            Some((at + count - 1) % count)
        } else {
            None
        };
        if let Some(to) = to {
            self.prefs.open = false;
            self.active = if to == 0 {
                Active::Home
            } else {
                Active::Repo(to - 1)
            };
        }
        if close && let Active::Repo(i) = self.active {
            self.ask_close_tab(i);
        }
    }

    /// The thin bar at the bottom: settings, GitHub and the repository's state on the left, the
    /// version on the right.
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
                    if icon_button(ui, &icons::KEYBOARD, tr(i18n::SHORTCUTS)).clicked() {
                        self.shortcuts_open = true;
                    }
                    ui.add_space(10.0);
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if self.git_missing {
                        ui.label(RichText::new(tr(i18n::GIT_MISSING)).small().color(p.error));
                        ui.hyperlink_to(
                            RichText::new(tr(i18n::DOWNLOAD_GIT)).small(),
                            detect::DOWNLOAD_URL,
                        );
                    }
                    if let Active::Repo(i) = self.active
                        && let Some(tab) = self.tabs.get(i)
                    {
                        repo_status(ui, tab);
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
                        if let Some(tools) = &self.tools {
                            ui.label(
                                RichText::new(format!("git {}", tools.version))
                                    .small()
                                    .color(p.muted),
                            );
                        }
                    });
                });
            });
    }

    fn content(&mut self, ui: &mut Ui) {
        let settings_open = self.prefs.open;
        let p = palette(ui);
        let repo_names: Vec<String> = self.tabs.iter().map(|t| t.name.clone()).collect();
        let folders: Vec<String> = self
            .tabs
            .iter()
            .map(|t| t.path.display().to_string())
            .collect();
        let subtitles: Vec<String> = self
            .tabs
            .iter()
            .map(|t| {
                t.info
                    .as_ref()
                    .and_then(|i| i.head.branch.clone())
                    .unwrap_or_default()
            })
            .collect();
        let mut items: Vec<Tab<'_>> = Vec::new();
        items.push(Tab {
            icon: Some(icons::REPO),
            closable: false,
            ..Tab::new(tr(i18n::REPOSITORIES))
        });
        for (i, tab) in self.tabs.iter().enumerate() {
            let dot = if tab.busy() {
                Some(p.accent)
            } else if tab.status.conflicts().next().is_some() {
                Some(p.error)
            } else if tab
                .info
                .as_ref()
                .is_some_and(|i| i.state != InProgress::None)
            {
                Some(p.accent_ink)
            } else {
                None
            };
            items.push(Tab {
                icon: Some(icons::BRANCH),
                subtitle: (!subtitles[i].is_empty()).then_some(subtitles[i].as_str()),
                dot,
                pull: tab.info.as_ref().map_or(0, |i| i.behind),
                push: tab.info.as_ref().map_or(0, |i| i.ahead),
                hint: Some(folders[i].as_str()),
                renamable: true,
                ..Tab::new(&repo_names[i])
            });
        }
        if self.gallery.is_some() {
            items.push(Tab {
                icon: Some(icons::TABLE),
                ..Tab::new(tr(i18n::GALLERY))
            });
        }
        let gallery_index = self.tabs.len() + 1;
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
                Active::Repo(i) => i + 1,
                Active::Gallery => gallery_index,
            }
        };
        let event = tabs(ui, "repositories", &items, active);
        if settings_open {
            self.preferences(ui);
        } else {
            match self.active {
                Active::Home => {
                    let open: Vec<PathBuf> = self.tabs.iter().map(|t| t.path.clone()).collect();
                    let outs = self.home.ui(
                        ui,
                        &self.repos,
                        &open,
                        &mut self.settings,
                        &self.git,
                        &self.cx,
                        &self.secrets,
                    );
                    self.home_outputs(outs);
                }
                Active::Repo(i) => {
                    let before = self.settings.clone();
                    if let Some(tab) = self.tabs.get_mut(i) {
                        let messages = self
                            .repos
                            .iter()
                            .find(|r| r.path == tab.path)
                            .map(|r| r.messages.clone())
                            .unwrap_or_default();
                        let mut cx = RepoCx {
                            runtime: &self.cx.runtime,
                            waker: &self.cx.waker,
                            settings: &mut self.settings,
                            messages: &messages,
                            tools: self.tools.as_ref(),
                        };
                        let path = tab.path.clone();
                        ui.push_id(path, |ui| tab.ui(ui, &mut cx));
                    }
                    if self.settings != before {
                        self.settings_unsaved = true;
                    }
                    self.save_settings_when_idle(ui.ctx());
                }
                Active::Gallery => {
                    if let Some(gallery) = &mut self.gallery {
                        gallery.ui(ui, &mut self.settings);
                    }
                }
            }
        }
        let repos = self.tabs.len();
        match event {
            Some(TabEvent::Select(0)) => {
                self.prefs.open = false;
                self.active = Active::Home;
            }
            Some(TabEvent::New) => {
                self.prefs.open = false;
                self.active = Active::Home;
            }
            Some(TabEvent::Select(i)) if i <= repos => {
                self.prefs.open = false;
                self.active = Active::Repo(i - 1);
            }
            Some(TabEvent::Select(i)) if self.gallery.is_some() && i == gallery_index => {
                self.prefs.open = false;
                self.active = Active::Gallery;
            }
            Some(TabEvent::Rename(i)) if i >= 1 && i <= repos => {
                if let Some(tab) = self.tabs.get(i - 1) {
                    self.home.rename(tab.path.clone(), tab.name.clone());
                }
            }
            Some(TabEvent::Close(i)) if i >= 1 && i <= repos => self.ask_close_tab(i - 1),
            Some(TabEvent::Close(i)) if i == settings_index && settings_open => {
                self.prefs.open = false
            }
            Some(TabEvent::Close(i)) if self.gallery.is_some() && i == gallery_index => {
                self.gallery = None;
                self.active = Active::Home;
            }
            Some(TabEvent::Move { from, to })
                if from >= 1 && to >= 1 && from <= repos && to <= repos =>
            {
                let mut active = match self.active {
                    Active::Repo(i) => i,
                    _ => usize::MAX,
                };
                move_tab(&mut self.tabs, &mut active, from - 1, to - 1);
                if active != usize::MAX {
                    self.active = Active::Repo(active);
                }
            }
            _ => {}
        }
    }

    fn save_settings_when_idle(&mut self, ctx: &Context) {
        // Saved once the mouse is let go: sliders change on every step of a drag.
        if self.settings_unsaved && !ctx.input(|i| i.pointer.any_down()) {
            self.settings_unsaved = false;
            self.send(StorageCmd::SaveSettings(self.settings.clone()));
        }
    }

    fn dialogs(&mut self, ctx: &Context) {
        if let Some((confirm, _)) = &mut self.confirm
            && let Some(accepted) = confirm.show(ctx)
            && let Some((_, question)) = self.confirm.take()
            && accepted
        {
            match question {
                Question::CloseTab(i) => self.close_tab(i),
                Question::Quit => {
                    self.quitting = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
        if let Some(out) = self.home.edit_dialog(ctx) {
            self.home_outputs(vec![out]);
        }
        self.prompt_dialog(ctx);
        if self.shortcuts_open {
            self.shortcuts_dialog(ctx);
        }
        if self.confirm.is_none() && self.asking.is_none() {
            self.update_dialog(ctx);
        }
    }

    fn prompt_dialog(&mut self, ctx: &Context) {
        let Some(asking) = &mut self.asking else {
            return;
        };
        if asking.looking.is_some() {
            return;
        }
        let secret = asking.prompt.is_secret();
        let mut answer = None;
        let modal = dialog(ctx, "askpass").show(ctx, |ui| {
            ui.set_width(440.0);
            let p = palette(ui);
            ui.heading(tr(i18n::GIT_ASKS));
            ui.add_space(6.0);
            ui.label(asking.prompt.text.trim());
            ui.add_space(8.0);
            let edit = ui.add(
                TextEdit::singleline(&mut asking.answer)
                    .password(secret)
                    .desired_width(f32::INFINITY),
            );
            // Enter is read before asking for the focus again, which would hide that it was lost.
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            edit.request_focus();
            if secret {
                ui.add_space(4.0);
                ui.checkbox(&mut asking.remember, tr(i18n::REMEMBER_IN_KEYRING));
                ui.label(RichText::new(tr(i18n::KEYRING_HELP)).small().color(p.muted));
            }
            ui.add_space(10.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(theme::primary_button(ui, tr(i18n::OK))).clicked() || enter {
                    answer = Some(true);
                }
                if ui.button(tr(i18n::CANCEL)).clicked() {
                    answer = Some(false);
                }
            });
        });
        if answer.is_none() && modal.should_close() {
            answer = Some(false);
        }
        let Some(accepted) = answer else { return };
        let Some(asking) = self.asking.take() else {
            return;
        };
        if accepted {
            let secret_value = Secret::new(asking.answer.clone());
            if secret && asking.remember {
                let key = secret_key(&asking.prompt.text);
                self.send(StorageCmd::SaveSecret(
                    key.clone(),
                    Some(secret_value.clone()),
                ));
                self.answered.insert(key, Instant::now());
            }
            let _ = asking.prompt.reply.send(Some(secret_value));
        } else {
            let _ = asking.prompt.reply.send(None);
        }
    }

    fn shortcuts_dialog(&mut self, ctx: &Context) {
        let mut close = false;
        let modal = dialog(ctx, "shortcuts").show(ctx, |ui| {
            ui.set_width(460.0);
            ui.heading(tr(i18n::SHORTCUTS));
            ui.add_space(8.0);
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
            ui.add_space(10.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button(tr(i18n::CLOSE)).clicked() {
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
            ui.label(RichText::new(format!("ThunderAPI {}", release.version)).strong());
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
            self.send(StorageCmd::SaveSettings(self.settings.clone()));
        } else if close || modal.should_close() {
            self.update = None;
        }
    }

    fn preferences(&mut self, ui: &mut Ui) {
        let ctx = &ui.ctx().clone();
        let before = self.settings.clone();
        let mut close_app = false;
        let services = Services {
            cx: &self.cx,
            secrets: &self.secrets,
            git: &self.git,
        };
        self.prefs.page(
            ui,
            &mut self.settings,
            self.logo.as_ref(),
            &services,
            &mut self.git_prefs,
            &mut close_app,
        );
        if close_app {
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
        }
        if self.git_prefs.save_identity {
            self.git_prefs.save_identity = false;
            let git = Arc::clone(&self.git);
            let (name, email) = (
                self.git_prefs.user_name.trim().to_owned(),
                self.git_prefs.user_email.trim().to_owned(),
            );
            let waker = Arc::clone(&self.cx.waker);
            self.cx.runtime.spawn(async move {
                let dir = std::env::temp_dir();
                for (key, value) in [("user.name", name), ("user.email", email)] {
                    if value.is_empty() {
                        continue;
                    }
                    if let Err(e) = git
                        .ok(&dir, Call::new(["config", "--global", key]).arg(value))
                        .await
                    {
                        log::error!("could not save {key}: {e}");
                    }
                }
                waker();
            });
            self.detect_tools();
        }
        if self.settings != before {
            i18n::set_lang(self.settings.lang);
            if self.settings.theme != before.theme {
                theme::apply(ctx, self.settings.theme, self.settings.zoom_percent);
            }
            self.settings_unsaved = true;
        }
        if self.settings_unsaved && !ctx.input(|i| i.pointer.any_down()) {
            if self.settings.git_path != self.git_path_used {
                self.git_path_used = self.settings.git_path.clone();
                self.git = build_git(&self.settings, &self.askpass_env);
                self.detect_tools();
            }
            self.settings_unsaved = false;
            self.send(StorageCmd::SaveSettings(self.settings.clone()));
        }
    }
}

/// The repository's state in the status bar: branch, ahead/behind, an operation halfway, and
/// what is running.
fn repo_status(ui: &mut Ui, tab: &RepoTab) {
    let p = palette(ui);
    if let Some(info) = &tab.info {
        let branch = match (&info.head.branch, info.head.id) {
            (Some(b), _) => b.clone(),
            (None, Some(id)) => format!("HEAD {}", &id.to_string()[..8]),
            (None, None) => "—".into(),
        };
        let rect = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover()).0;
        icons::paint(ui.painter(), rect, &icons::BRANCH, p.muted);
        ui.label(RichText::new(branch).small().strong());
        if info.ahead > 0 || info.behind > 0 {
            ui.label(
                RichText::new(format!("↑{} ↓{}", info.ahead, info.behind))
                    .small()
                    .color(p.muted),
            );
        }
        if let Some(upstream) = &info.upstream {
            ui.label(
                RichText::new(format!("→ {upstream}"))
                    .small()
                    .color(p.muted),
            );
        }
        let state = match info.state {
            InProgress::None => None,
            InProgress::Merge => Some(i18n::MERGE_IN_PROGRESS),
            InProgress::Rebase { .. } => Some(i18n::REBASE_IN_PROGRESS),
            InProgress::CherryPick => Some(i18n::CHERRY_PICK_IN_PROGRESS),
            InProgress::Revert => Some(i18n::REVERT_IN_PROGRESS),
            InProgress::Bisect => Some(i18n::BISECT_IN_PROGRESS),
            InProgress::Apply => Some(i18n::APPLY_IN_PROGRESS),
        };
        if let Some(state) = state {
            ui.label(RichText::new(tr(state)).small().color(p.accent_ink));
        }
        if info.shallow {
            ui.label(RichText::new(tr(i18n::SHALLOW)).small().color(p.muted));
        }
    }
    if let Some(running) = &tab.running {
        ui.spinner();
        let secs = running.started.elapsed().as_secs();
        let elapsed = if secs >= 2 {
            format!(" · {secs} s")
        } else {
            String::new()
        };
        let text = match &running.progress {
            Some(progress) => match progress.fraction {
                Some(f) => format!(
                    "git {} · {} {:.0} %{elapsed}",
                    running.name,
                    progress.phase,
                    f * 100.0
                ),
                None => format!("git {} · {}{elapsed}", running.name, progress.phase),
            },
            None => format!("git {}{elapsed}", running.name),
        };
        ui.label(RichText::new(text).small().color(p.muted));
    } else if let Some((name, ok, when)) = &tab.last_result
        && when.elapsed() < Duration::from_secs(6)
    {
        let (mark, color) = if *ok { ("●", p.ok) } else { ("●", p.error) };
        ui.label(
            RichText::new(format!("{mark} git {name}"))
                .small()
                .color(color),
        );
    }
}

const SHORTCUTS: &[(&str, thunderapi_core::Text)] = &[
    ("Ctrl+Enter", i18n::SHORTCUT_COMMIT),
    ("Ctrl+Shift+C", i18n::SHORTCUT_COMMIT_VIEW),
    ("F5", i18n::SHORTCUT_REFRESH),
    ("Ctrl+1 / 2 / 3", i18n::SHORTCUT_VIEWS),
    ("Ctrl+Shift+L", i18n::SHORTCUT_PULL),
    ("Ctrl+Shift+P", i18n::SHORTCUT_PUSH),
    ("Ctrl+Shift+F", i18n::SHORTCUT_FETCH),
    ("Ctrl+Shift+B", i18n::SHORTCUT_BRANCH),
    ("Ctrl+Shift+S", i18n::SHORTCUT_STASH),
    ("Space", i18n::SHORTCUT_STAGE),
    ("Ctrl+Click / Shift+Click", i18n::SHORTCUT_MULTI),
    ("Ctrl+A", i18n::SHORTCUT_SELECT_ALL),
    ("Double click", i18n::SHORTCUT_OPEN_FILE),
    ("Ctrl+C", i18n::SHORTCUT_COPY_TEXT),
    ("Ctrl+Tab / Ctrl+Shift+Tab", i18n::SHORTCUT_TABS),
    ("Ctrl+W", i18n::SHORTCUT_CLOSE_TAB),
    ("Ctrl+T", i18n::SHORTCUT_HOME),
    ("Ctrl+O", i18n::SHORTCUT_ADD),
    ("Ctrl+Shift+O", i18n::SHORTCUT_CLONE),
    ("Ctrl+,", i18n::SHORTCUT_SETTINGS),
    ("F1", i18n::SHORTCUT_HELP),
    ("F12", i18n::SHORTCUT_PERF),
];

/// The key a credentials answer is stored under in the keyring.
fn secret_key(prompt: &str) -> String {
    format!("askpass:{}", prompt.trim())
}

fn build_git(settings: &Settings, askpass_env: &[(OsString, OsString)]) -> Arc<Git> {
    let mut git = Git::new(detect::locate(&settings.git_path));
    git.env = askpass_env.to_vec();
    git.helper = std::env::current_exe().ok();
    Arc::new(git)
}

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
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use thunderapi_core::secrets::MemoryStore;
    use thunderapi_git::ops::Op;

    /// Runs git in `dir` and fails the test if it fails.
    fn git(dir: &Path, args: &[&str]) -> String {
        let output = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .output()
            .unwrap();
        assert!(
            output.status.success() || args.first() == Some(&"merge"),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    /// A repository with an identity of its own and a commit per file given.
    fn repo(dir: &Path, files: &[(&str, &str)]) -> PathBuf {
        let path = dir.join("repo");
        std::fs::create_dir_all(&path).unwrap();
        git(&path, &["init", "-q", "-b", "main"]);
        git(&path, &["config", "user.name", "Test"]);
        git(&path, &["config", "user.email", "test@example.com"]);
        git(&path, &["config", "core.autocrlf", "false"]);
        for (name, text) in files {
            std::fs::write(path.join(name), text).unwrap();
            git(&path, &["add", "-A"]);
            git(&path, &["commit", "-q", "-m", &format!("Add {name}")]);
        }
        path
    }

    fn harness(config: &Path) -> Harness<'static, Option<Shell>> {
        let config = config.to_owned();
        let mut harness = Harness::builder()
            .with_size(vec2(1400.0, 900.0))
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
        settle(&mut harness, |s| s.loaded && s.tools.is_some());
        harness
    }

    /// Advances frames until the background work has answered.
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

    fn tab(shell: &Shell) -> &RepoTab {
        &shell.tabs[0]
    }

    /// Opens the repository and waits for its history.
    fn open(h: &mut Harness<'_, Option<Shell>>, path: &Path, commits: usize) {
        h.state_mut().as_mut().unwrap().open_repo(path);
        settle(h, |s| {
            s.tabs
                .first()
                .is_some_and(|t| t.loaded && t.info.is_some() && t.history.rows.len() == commits)
        });
    }

    #[test]
    fn opening_a_repository_shows_its_history_and_branch() {
        let dir = tempfile::tempdir().unwrap();
        let path = repo(
            dir.path(),
            &[("a.txt", "a\n"), ("b.txt", "b\n"), ("c.txt", "c\n")],
        );
        let mut h = harness(&dir.path().join("config"));
        open(&mut h, &path, 3);
        let shell = h.state().as_ref().unwrap();
        assert_eq!(tab(shell).history.rows[0].summary, "Add c.txt");
        assert_eq!(
            tab(shell).info.as_ref().unwrap().head.branch.as_deref(),
            Some("main")
        );
        // The repository is remembered, and its tab with it.
        assert!(shell.repos.iter().any(|r| r.path == path));
        h.get_by_label(tr(i18n::REPOSITORIES)).click();
        h.run_steps(3);
        assert_eq!(h.state().as_ref().unwrap().active, Active::Home);
    }

    #[test]
    fn stage_everything_and_commit() {
        let dir = tempfile::tempdir().unwrap();
        let path = repo(dir.path(), &[("a.txt", "one\n")]);
        std::fs::write(path.join("a.txt"), "one\ntwo\n").unwrap();
        std::fs::write(path.join("new.txt"), "new\n").unwrap();
        let mut h = harness(&dir.path().join("config"));
        open(&mut h, &path, 1);
        settle(&mut h, |s| tab(s).status.entries.len() == 2);

        h.get_by_label(tr(i18n::COMMIT)).click();
        settle(&mut h, |s| tab(s).view == View::Status);
        h.get_by_label(tr(i18n::STAGE_ALL)).click();
        settle(&mut h, |s| tab(s).status.staged().count() == 2);
        h.state_mut().as_mut().unwrap().tabs[0].files.message = "Second line and a new file".into();
        h.run_steps(2);
        // The toolbar now says "Commit (2)": the only "Commit" left is the button.
        h.get_by_label(tr(i18n::COMMIT)).click();
        settle(&mut h, |s| {
            tab(s).history.rows.len() == 2 && tab(s).status.entries.is_empty()
        });

        let log = git(&path, &["log", "--format=%s"]);
        assert_eq!(log.lines().next(), Some("Second line and a new file"));
    }

    #[test]
    fn create_a_branch_and_switch_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = repo(dir.path(), &[("a.txt", "a\n")]);
        let mut h = harness(&dir.path().join("config"));
        open(&mut h, &path, 1);

        h.get_by_label(tr(i18n::BRANCH)).click();
        h.run_steps(3);
        // The name field takes the focus when the dialog opens.
        h.event(egui::Event::Text("feature/login".into()));
        h.run_steps(2);
        h.get_by_label(tr(i18n::CREATE_BRANCH)).click();
        settle(&mut h, |s| {
            tab(s).info.as_ref().and_then(|i| i.head.branch.as_deref()) == Some("feature/login")
        });
        assert!(git(&path, &["branch", "--list"]).contains("feature/login"));

        let shell = h.state_mut().as_mut().unwrap();
        shell.tabs[0].run(Op::Checkout("main".into()));
        settle(&mut h, |s| {
            tab(s).info.as_ref().and_then(|i| i.head.branch.as_deref()) == Some("main")
        });
    }

    #[test]
    fn merge_with_a_conflict_and_resolve_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = repo(
            dir.path(),
            &[("config.toml", "port = 1\nname = \"shop\"\n")],
        );
        git(&path, &["checkout", "-q", "-b", "feature"]);
        std::fs::write(path.join("config.toml"), "port = 2\nname = \"shop\"\n").unwrap();
        git(&path, &["commit", "-q", "-am", "Port 2"]);
        git(&path, &["checkout", "-q", "main"]);
        std::fs::write(path.join("config.toml"), "port = 3\nname = \"shop\"\n").unwrap();
        git(&path, &["commit", "-q", "-am", "Port 3"]);
        let mut h = harness(&dir.path().join("config"));
        open(&mut h, &path, 3);

        // Toolbar, then the dialog's own button with the same name.
        h.get_by_label(tr(i18n::MERGE)).click();
        h.run_steps(3);
        let buttons = h.get_all_by_label(tr(i18n::MERGE)).count();
        assert!(buttons >= 2, "the merge dialog didn't open");
        h.get_all_by_label(tr(i18n::MERGE)).last().unwrap().click();
        settle(&mut h, |s| {
            tab(s).status.conflicts().count() == 1 && !tab(s).busy()
        });
        // Stopping on conflicts is not an error: no dialog, straight to the files.
        let shell = h.state().as_ref().unwrap();
        assert!(tab(shell).failure.is_none());
        assert!(matches!(tab(shell).view, View::Status));

        h.state_mut().as_mut().unwrap().tabs[0].open_conflict("config.toml");
        h.run_steps(10);
        settle(&mut h, |_| true);
        let limit = Instant::now() + Duration::from_secs(20);
        while h.query_by_label(tr(i18n::ALL_OURS)).is_none() {
            assert!(Instant::now() < limit, "the conflict editor didn't load");
            h.step();
            std::thread::sleep(Duration::from_millis(5));
        }
        h.get_by_label(tr(i18n::ALL_OURS)).click();
        h.run_steps(3);
        h.get_by_label(tr(i18n::SAVE_AND_RESOLVE)).click();
        settle(&mut h, |s| {
            tab(s).status.conflicts().count() == 0 && !tab(s).busy()
        });
        assert_eq!(
            std::fs::read_to_string(path.join("config.toml")).unwrap(),
            "port = 3\nname = \"shop\"\n"
        );

        h.get_by_label(tr(i18n::CONTINUE)).click();
        settle(&mut h, |s| {
            tab(s)
                .info
                .as_ref()
                .is_some_and(|i| i.state == InProgress::None)
                && tab(s).history.rows.len() == 4
        });
        let parents = git(&path, &["log", "-1", "--format=%P"]);
        assert_eq!(
            parents.split_whitespace().count(),
            2,
            "the merge commit has two parents"
        );
    }

    #[test]
    fn settings_from_the_status_bar_show_the_version() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = harness(dir.path());
        h.get_by_label(tr(i18n::SETTINGS)).click();
        settle(&mut h, |s| s.prefs.open);
        // The settings are a tab of their own.
        assert!(h.get_all_by_label(tr(i18n::SETTINGS)).count() >= 2);

        h.get_by_label(&format!("v{}", update::current())).click();
        settle(&mut h, |s| s.prefs.section == Section::About);
        assert!(h.query_all_by_label_contains(update::current()).count() >= 2);
    }

    /// The Remote tab of the repository browser, with an account whose list is already loaded.
    fn remote_list(h: &mut Harness<'_, Option<Shell>>) {
        let account = thunderapi_core::settings::Account {
            host: "github.com".into(),
            user: "owner".into(),
            ..Default::default()
        };
        let key = account.secret_key();
        let shell = h.state_mut().as_mut().unwrap();
        shell.settings.accounts.push(account);
        shell.home.remote_tab = true;
        shell.home.remote.preload(
            key,
            vec![crate::hosting::RemoteRepo {
                full_name: "owner/name".into(),
                description: String::new(),
                private: false,
                https_url: "https://github.com/owner/name.git".into(),
                ssh_url: "git@github.com:owner/name.git".into(),
                web_url: "https://github.com/owner/name".into(),
            }],
        );
        h.run_steps(3);
    }

    #[test]
    fn the_buttons_of_a_remote_repository_work() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = harness(&dir.path().join("config"));
        remote_list(&mut h);
        h.get_by_label(tr(i18n::OPEN_IN_BROWSER)).click();
        h.step();
        let opened = h.output().platform_output.commands.iter().any(|c| {
            matches!(c, egui::OutputCommand::OpenUrl(o) if o.url == "https://github.com/owner/name")
        });
        assert!(opened, "Open in browser didn't open the page");
        h.run_steps(3);
        // Two buttons are called Clone: the one at the top and the repository's.
        let clone = h.query_all_by_label(tr(i18n::CLONE)).last().unwrap();
        clone.click();
        h.run_steps(3);
        let shell = h.state().as_ref().unwrap();
        assert_eq!(
            shell.home.clone.as_ref().map(|c| c.url.as_str()),
            Some("https://github.com/owner/name.git")
        );
    }

    #[test]
    fn the_plus_after_the_tabs_opens_the_repository_list() {
        let dir = tempfile::tempdir().unwrap();
        let path = repo(dir.path(), &[("a.txt", "a\n")]);
        let mut h = harness(&dir.path().join("config"));
        open(&mut h, &path, 1);
        assert_eq!(h.state().as_ref().unwrap().active, Active::Repo(0));
        h.get_by_label(tr(i18n::OPEN_ANOTHER_REPO)).click();
        h.run_steps(3);
        let shell = h.state().as_ref().unwrap();
        assert_eq!(shell.active, Active::Home);
        // The repository stays open in its tab.
        assert_eq!(shell.tabs.len(), 1);
    }

    #[test]
    fn a_renamed_repository_keeps_its_name_in_the_tab() {
        let dir = tempfile::tempdir().unwrap();
        let path = repo(dir.path(), &[("a.txt", "a\n")]);
        let mut h = harness(&dir.path().join("config"));
        open(&mut h, &path, 1);
        let shell = h.state_mut().as_mut().unwrap();
        shell.home_outputs(vec![HomeOut::Rename(path.clone(), "Shop · backend".into())]);
        assert_eq!(tab(shell).name, "Shop · backend");
        // Reopened, the tab takes the saved name again.
        shell.close_tab(0);
        shell.open_repo(&path);
        assert_eq!(tab(shell).name, "Shop · backend");
        // Empty goes back to the folder's name.
        shell.home_outputs(vec![HomeOut::Rename(path.clone(), String::new())]);
        let folder = path.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(tab(shell).name, folder);
    }
}
