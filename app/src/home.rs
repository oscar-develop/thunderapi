//! The first tab: the collections opened before, and the ways to get a new one (create it,
//! open a folder, import from Postman, Insomnia, OpenAPI, HAR or cURL).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui::{self, Align, Layout, RichText, Sense, TextEdit, TextureHandle, Ui, vec2};
use thunderapi_collection::tree;
use thunderapi_core::UiError;
use thunderapi_core::collections::CollectionEntry;
use thunderapi_core::link::Waker;
use thunderapi_core::settings::Settings;
use thunderapi_import::Imported;
use tokio::sync::oneshot::{self, error::TryRecvError};

use crate::i18n::{self, tr};
use crate::theme::{self, dialog, palette};
use crate::widgets::icons::{self, icon_button};

pub enum HomeOut {
    Open(PathBuf),
    Remove(PathBuf),
    Error(UiError),
    /// Secret values of imported environments, for the keyring: `(key, value)`.
    Secrets(Vec<(String, String)>),
}

struct NewCollection {
    name: String,
    folder: String,
}

struct ImportPreview {
    imported: Box<Imported>,
    name: String,
    folder: String,
}

#[derive(Default)]
pub struct Home {
    pub logo: Option<TextureHandle>,
    filter: String,
    new: Option<NewCollection>,
    preview: Option<ImportPreview>,
    pick_open: Option<oneshot::Receiver<Option<PathBuf>>>,
    pick_import: Option<oneshot::Receiver<Option<PathBuf>>>,
    pick_folder: Option<(bool, oneshot::Receiver<Option<PathBuf>>)>,
    reading: Option<oneshot::Receiver<Result<Imported, String>>>,
    writing: Option<oneshot::Receiver<Result<Written, String>>>,
}

/// A written import: where the collection went, and the secrets to keep in the keyring.
type Written = (PathBuf, Vec<(String, String)>);

/// Where new collections go by default: the setting, or `Documents\ThunderAPI`.
pub fn default_dir(settings: &Settings) -> PathBuf {
    if !settings.collections_dir.trim().is_empty() {
        return PathBuf::from(settings.collections_dir.trim());
    }
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    home.join("Documents").join("ThunderAPI")
}

impl Home {
    pub fn busy(&self) -> bool {
        self.reading.is_some() || self.writing.is_some()
    }

    pub fn modal_open(&self) -> bool {
        self.new.is_some() || self.preview.is_some()
    }

    pub fn new_collection(&mut self, settings: &Settings) {
        self.new = Some(NewCollection {
            name: String::new(),
            folder: default_dir(settings).display().to_string(),
        });
    }

    pub fn open_folder(
        &mut self,
        runtime: &tokio::runtime::Handle,
        waker: &Waker,
        settings: &Settings,
    ) {
        self.pick_open = Some(crate::system::pick_folder(
            runtime,
            Arc::clone(waker),
            Some(default_dir(settings)),
        ));
    }

    pub fn import(&mut self, runtime: &tokio::runtime::Handle, waker: &Waker) {
        self.pick_import = Some(crate::system::pick_file(
            runtime,
            Arc::clone(waker),
            &["json", "yaml", "yml", "har", "txt", "sh"],
        ));
    }

    /// Reads a file to import, away from the window.
    pub fn read_import(&mut self, path: PathBuf, runtime: &tokio::runtime::Handle, waker: &Waker) {
        let (tx, rx) = oneshot::channel();
        let waker = Arc::clone(waker);
        runtime.spawn_blocking(move || {
            let result = std::fs::read_to_string(&path)
                .map_err(|e| format!("{}: {e}", path.display()))
                .and_then(|text| thunderapi_import::import(&text).map_err(|e| e.to_string()));
            let _ = tx.send(result);
            waker();
        });
        self.reading = Some(rx);
    }

    pub fn poll(
        &mut self,
        settings: &Settings,
        runtime: &tokio::runtime::Handle,
        waker: &Waker,
    ) -> Vec<HomeOut> {
        let mut out = Vec::new();
        if let Some(rx) = &mut self.pick_open {
            match rx.try_recv() {
                Ok(picked) => {
                    self.pick_open = None;
                    if let Some(path) = picked {
                        out.push(HomeOut::Open(path));
                    }
                }
                Err(TryRecvError::Closed) => self.pick_open = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some(rx) = &mut self.pick_import {
            match rx.try_recv() {
                Ok(picked) => {
                    self.pick_import = None;
                    if let Some(path) = picked {
                        self.read_import(path, runtime, waker);
                    }
                }
                Err(TryRecvError::Closed) => self.pick_import = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some((for_import, rx)) = &mut self.pick_folder {
            let for_import = *for_import;
            match rx.try_recv() {
                Ok(picked) => {
                    self.pick_folder = None;
                    if let Some(path) = picked {
                        let shown = path.display().to_string();
                        if for_import {
                            if let Some(p) = &mut self.preview {
                                p.folder = shown;
                            }
                        } else if let Some(n) = &mut self.new {
                            n.folder = shown;
                        }
                    }
                }
                Err(TryRecvError::Closed) => self.pick_folder = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some(rx) = &mut self.reading {
            match rx.try_recv() {
                Ok(Ok(imported)) => {
                    self.reading = None;
                    self.preview = Some(ImportPreview {
                        name: imported.info.name.clone(),
                        imported: Box::new(imported),
                        folder: default_dir(settings).display().to_string(),
                    });
                }
                Ok(Err(e)) => {
                    self.reading = None;
                    out.push(HomeOut::Error(UiError::new(i18n::IMPORT_FAILED, e)));
                }
                Err(TryRecvError::Closed) => self.reading = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some(rx) = &mut self.writing {
            match rx.try_recv() {
                Ok(Ok((path, secrets))) => {
                    self.writing = None;
                    self.preview = None;
                    self.new = None;
                    if !secrets.is_empty() {
                        out.push(HomeOut::Secrets(secrets));
                    }
                    out.push(HomeOut::Open(path));
                }
                Ok(Err(e)) => {
                    self.writing = None;
                    out.push(HomeOut::Error(UiError::new(i18n::CREATE_FAILED, e)));
                }
                Err(TryRecvError::Closed) => self.writing = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        out
    }

    pub fn ui(
        &mut self,
        ui: &mut Ui,
        collections: &[CollectionEntry],
        open: &[PathBuf],
        settings: &Settings,
        runtime: &tokio::runtime::Handle,
        waker: &Waker,
    ) -> Vec<HomeOut> {
        let mut out = Vec::new();
        let p = palette(ui);
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(28, 18))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if let Some(logo) = &self.logo {
                        ui.image((logo.id(), vec2(34.0, 34.0)));
                    }
                    ui.label(RichText::new(tr(i18n::COLLECTIONS)).size(22.0).strong());
                    ui.add_space(12.0);
                    ui.add(
                        TextEdit::singleline(&mut self.filter)
                            .hint_text(tr(i18n::SEARCH_COLLECTIONS))
                            .desired_width(260.0),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .button(tr(i18n::IMPORT_COLLECTION))
                            .on_hover_text(tr(i18n::IMPORT_HELP))
                            .clicked()
                        {
                            self.import(runtime, waker);
                        }
                        if ui.button(tr(i18n::OPEN_COLLECTION)).clicked() {
                            self.open_folder(runtime, waker, settings);
                        }
                        if ui
                            .add(theme::primary_button(ui, tr(i18n::NEW_COLLECTION)))
                            .clicked()
                        {
                            self.new_collection(settings);
                        }
                        if self.busy() {
                            ui.spinner();
                        }
                    });
                });
                ui.add_space(14.0);
                let filter = self.filter.trim().to_lowercase();
                let shown: Vec<&CollectionEntry> = collections
                    .iter()
                    .filter(|c| {
                        filter.is_empty()
                            || c.name.to_lowercase().contains(&filter)
                            || c.path
                                .display()
                                .to_string()
                                .to_lowercase()
                                .contains(&filter)
                    })
                    .collect();
                if collections.is_empty() {
                    ui.vertical_centered(|ui| {
                        ui.add_space(60.0);
                        ui.label(RichText::new(tr(i18n::NO_COLLECTIONS)).size(16.0));
                        ui.add_space(6.0);
                        ui.label(RichText::new(tr(i18n::NO_COLLECTIONS_HELP)).color(p.muted));
                    });
                    return;
                }
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for entry in shown {
                            card(ui, entry, open.contains(&entry.path), &mut out);
                            ui.add_space(6.0);
                        }
                    });
            });
        out
    }

    /// The dialogs of the home tab: new collection and import preview.
    pub fn dialogs(
        &mut self,
        ctx: &egui::Context,
        runtime: &tokio::runtime::Handle,
        waker: &Waker,
    ) {
        if let Some(new) = &mut self.new {
            let mut close = false;
            let mut create = false;
            let mut browse = false;
            let modal = dialog(ctx, "new-collection").show(ctx, |ui| {
                ui.set_width(480.0);
                let p = palette(ui);
                ui.heading(tr(i18n::NEW_COLLECTION));
                ui.add_space(8.0);
                ui.label(tr(i18n::NAME));
                ui.add(TextEdit::singleline(&mut new.name).desired_width(f32::INFINITY))
                    .request_focus();
                ui.add_space(6.0);
                ui.label(tr(i18n::LOCATION));
                ui.horizontal(|ui| {
                    ui.add(TextEdit::singleline(&mut new.folder).desired_width(360.0));
                    browse = ui.button(tr(i18n::BROWSE)).clicked();
                });
                if let Some(dir) = tree::sanitize(new.name.trim()) {
                    ui.label(
                        RichText::new(Path::new(&new.folder).join(dir).display().to_string())
                            .small()
                            .color(p.muted),
                    );
                }
                ui.add_space(12.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let valid = tree::sanitize(new.name.trim()).is_some()
                        && !new.folder.trim().is_empty()
                        && self.writing.is_none();
                    if ui
                        .add_enabled(valid, theme::primary_button(ui, tr(i18n::CREATE)))
                        .clicked()
                        || (valid && theme::enter_submits(ui))
                    {
                        create = true;
                    }
                    if ui.button(tr(i18n::CANCEL)).clicked() {
                        close = true;
                    }
                });
            });
            if browse {
                self.pick_folder = Some((
                    false,
                    crate::system::pick_folder(
                        runtime,
                        Arc::clone(waker),
                        Some(PathBuf::from(&new.folder)),
                    ),
                ));
            }
            if create {
                let (tx, rx) = oneshot::channel();
                let dir = PathBuf::from(new.folder.trim());
                let name = new.name.trim().to_owned();
                let waker = Arc::clone(waker);
                runtime.spawn_blocking(move || {
                    let result = std::fs::create_dir_all(&dir)
                        .map_err(|e| e.to_string())
                        .and_then(|()| tree::create(&dir, &name).map_err(|e| e.to_string()))
                        .map(|c| (c.root, Vec::new()));
                    let _ = tx.send(result);
                    waker();
                });
                self.writing = Some(rx);
            } else if close || (modal.should_close() && self.writing.is_none()) {
                self.new = None;
            }
        }
        if let Some(preview) = &mut self.preview {
            let mut close = false;
            let mut create = false;
            let mut browse = false;
            let modal = dialog(ctx, "import-preview").show(ctx, |ui| {
                ui.set_width(560.0);
                let p = palette(ui);
                let r = &preview.imported.report;
                ui.heading(tr(i18n::IMPORT_COLLECTION));
                ui.add_space(6.0);
                ui.label(RichText::new(format!("{}: {}", tr(i18n::FORMAT), r.format)).strong());
                ui.label(format!(
                    "{} {} · {} {} · {} {}",
                    r.requests,
                    tr(i18n::REQUESTS_LOWER),
                    r.folders,
                    tr(i18n::FOLDERS_LOWER),
                    r.environments,
                    tr(i18n::ENVIRONMENTS_LOWER)
                ));
                if !r.warnings.is_empty() {
                    ui.add_space(6.0);
                    ui.label(RichText::new(tr(i18n::IMPORT_WARNINGS)).color(p.number));
                    egui::ScrollArea::vertical()
                        .max_height(140.0)
                        .show(ui, |ui| {
                            for w in &r.warnings {
                                ui.label(RichText::new(format!("• {w}")).small());
                            }
                        });
                }
                ui.label(RichText::new(tr(i18n::IMPORT_SAFE)).small().color(p.muted));
                ui.add_space(8.0);
                ui.label(tr(i18n::NAME));
                ui.add(TextEdit::singleline(&mut preview.name).desired_width(f32::INFINITY));
                ui.label(tr(i18n::LOCATION));
                ui.horizontal(|ui| {
                    ui.add(TextEdit::singleline(&mut preview.folder).desired_width(420.0));
                    browse = ui.button(tr(i18n::BROWSE)).clicked();
                });
                ui.add_space(12.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let valid =
                        tree::sanitize(preview.name.trim()).is_some() && self.writing.is_none();
                    if ui
                        .add_enabled(valid, theme::primary_button(ui, tr(i18n::IMPORT)))
                        .clicked()
                    {
                        create = true;
                    }
                    if ui.button(tr(i18n::CANCEL)).clicked() {
                        close = true;
                    }
                    if self.writing.is_some() {
                        ui.spinner();
                    }
                });
            });
            if browse {
                self.pick_folder = Some((
                    true,
                    crate::system::pick_folder(
                        runtime,
                        Arc::clone(waker),
                        Some(PathBuf::from(&preview.folder)),
                    ),
                ));
            }
            if create && let Some(dir_name) = tree::sanitize(preview.name.trim()) {
                let (tx, rx) = oneshot::channel();
                let mut imported = (*preview.imported).clone();
                imported.info.name = preview.name.trim().to_owned();
                let dir = PathBuf::from(preview.folder.trim()).join(dir_name);
                let waker = Arc::clone(waker);
                runtime.spawn_blocking(move || {
                    let result = std::fs::create_dir_all(dir.parent().unwrap_or(&dir))
                        .map_err(|e| e.to_string())
                        .and_then(|()| {
                            thunderapi_import::write(&dir, &imported).map_err(|e| e.to_string())
                        })
                        .map(|c| {
                            // Secret values never reach the files: they go to the keyring.
                            let secrets = imported
                                .environments
                                .iter()
                                .flat_map(|e| {
                                    let root = c.root.clone();
                                    e.variables
                                        .iter()
                                        .filter(|v| v.secret && !v.value.is_empty())
                                        .map(move |v| {
                                            (
                                                crate::send::secret_key(&root, &e.name, &v.name),
                                                v.value.clone(),
                                            )
                                        })
                                })
                                .collect();
                            (c.root, secrets)
                        });
                    let _ = tx.send(result);
                    waker();
                });
                self.writing = Some(rx);
            } else if close || (modal.should_close() && self.writing.is_none()) {
                self.preview = None;
            }
        }
    }
}

fn card(ui: &mut Ui, entry: &CollectionEntry, is_open: bool, out: &mut Vec<HomeOut>) {
    let p = palette(ui);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width().min(900.0), 54.0), Sense::click());
    let fill = if response.hovered() { p.hover } else { p.panel };
    ui.painter().rect_filled(rect, theme::RADIUS, fill);
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(rect.left_center() + vec2(26.0, 0.0), vec2(22.0, 22.0)),
        &icons::FOLDER,
        p.accent_ink,
    );
    ui.painter().text(
        rect.left_top() + vec2(52.0, 10.0),
        egui::Align2::LEFT_TOP,
        &entry.name,
        egui::FontId::proportional(15.0),
        p.ink,
    );
    ui.painter().text(
        rect.left_top() + vec2(52.0, 31.0),
        egui::Align2::LEFT_TOP,
        entry.path.display().to_string(),
        theme::small(),
        p.muted,
    );
    if is_open {
        ui.painter().text(
            rect.right_center() - vec2(44.0, 0.0),
            egui::Align2::RIGHT_CENTER,
            tr(i18n::OPEN_NOW),
            theme::small(),
            p.accent_ink,
        );
    }
    let button =
        egui::Rect::from_center_size(rect.right_center() - vec2(22.0, 0.0), vec2(24.0, 24.0));
    let removed = ui
        .scope_builder(egui::UiBuilder::new().max_rect(button), |ui| {
            icon_button(ui, &icons::CLOSE, tr(i18n::REMOVE_FROM_LIST)).clicked()
        })
        .inner;
    if removed {
        out.push(HomeOut::Remove(entry.path.clone()));
    } else if response.clicked() {
        out.push(HomeOut::Open(entry.path.clone()));
    }
    response.context_menu(|ui| {
        if ui.button(tr(i18n::OPEN)).clicked() {
            out.push(HomeOut::Open(entry.path.clone()));
        }
        if ui.button(tr(i18n::SHOW_IN_FOLDER)).clicked()
            && let Err(e) = crate::system::open_folder(&entry.path)
        {
            log::warn!("{}: {e}", entry.path.display());
        }
        if ui.button(tr(i18n::REMOVE_FROM_LIST)).clicked() {
            out.push(HomeOut::Remove(entry.path.clone()));
        }
    });
}
