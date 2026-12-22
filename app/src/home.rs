//! The first tab: the collections opened before, and the ways to get a new one (create it,
//! open a folder, import from Postman, Insomnia, OpenAPI, HAR or cURL).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui::{
    self, Align, Key, Layout, Modifiers, Rect, RichText, Role, ScrollArea, Sense, Stroke,
    StrokeKind, TextEdit, TextureHandle, Ui, WidgetInfo, pos2, vec2,
};
use thunderapi_collection::tree;
use thunderapi_core::UiError;
use thunderapi_core::collections::CollectionEntry;
use thunderapi_core::link::Waker;
use thunderapi_core::search::fold;
use thunderapi_core::settings::Settings;
use thunderapi_import::Imported;
use tokio::sync::oneshot::{self, error::TryRecvError};

use crate::i18n::{self, tr};
use crate::theme::{self, dialog, palette};
use crate::widgets::controls;
use crate::widgets::icons::{self, icon_button};
use crate::widgets::list::line_job;

pub enum HomeOut {
    Open(PathBuf),
    Remove(Vec<PathBuf>),
    SetFolder(Vec<PathBuf>, String),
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
    pub filter: String,
    /// The chosen ones. Those the filter hides are left out of every action.
    picked: BTreeSet<PathBuf>,
    /// Where a range chosen with Shift starts.
    anchor: Option<PathBuf>,
    /// The folder being typed for these collections.
    moving: Option<(Vec<PathBuf>, String)>,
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
        self.new.is_some() || self.preview.is_some() || self.moving.is_some()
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
            &["json", "yaml", "yml", "har", "http", "rest", "txt", "sh"],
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

    #[allow(clippy::too_many_arguments)]
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        collections: &[CollectionEntry],
        open: &[PathBuf],
        settings: &Settings,
        folded: &mut BTreeSet<String>,
        runtime: &tokio::runtime::Handle,
        waker: &Waker,
    ) -> Vec<HomeOut> {
        let mut out = Vec::new();
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(28, 18))
            .show(ui, |ui| {
                // In a narrow window the secondary buttons are only their icon.
                let compact = ui.available_width() < 1000.0;
                let secondary = |ui: &mut Ui, icon: &icons::Icon, text: &str| {
                    if compact {
                        icon_button(ui, icon, text)
                    } else {
                        controls::icon_text_button(ui, icon, text, false)
                    }
                };
                ui.horizontal(|ui| {
                    if let Some(logo) = &self.logo {
                        ui.image((logo.id(), vec2(34.0, 34.0)));
                    }
                    ui.label(RichText::new(tr(i18n::COLLECTIONS)).font(theme::semibold(22.0)));
                    ui.add_space(12.0);
                    let rest = if compact { 270.0 } else { 480.0 };
                    let width = (ui.available_width() - rest).clamp(120.0, 300.0);
                    let hint = tr(i18n::SEARCH_COLLECTIONS);
                    controls::search_field(ui, &mut self.filter, hint, width);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if secondary(ui, &icons::PULL, tr(i18n::IMPORT_COLLECTION))
                            .on_hover_text(tr(i18n::IMPORT_HELP))
                            .clicked()
                        {
                            self.import(runtime, waker);
                        }
                        if secondary(ui, &icons::FOLDER, tr(i18n::OPEN_COLLECTION)).clicked() {
                            self.open_folder(runtime, waker, settings);
                        }
                        let new = tr(i18n::NEW_COLLECTION);
                        if controls::icon_text_button(ui, &icons::PLUS, new, true).clicked() {
                            self.new_collection(settings);
                        }
                        if self.busy() {
                            ui.spinner();
                        }
                    });
                });
                ui.add_space(16.0);
                if collections.is_empty() {
                    let (title, hint) = (tr(i18n::NO_COLLECTIONS), tr(i18n::NO_COLLECTIONS_HELP));
                    controls::empty_state(ui, &icons::REPO, title, hint);
                    return;
                }
                self.list(ui, collections, open, folded, &secondary, &mut out);
            });
        out
    }

    /// Chooses a collection as a file manager does: `range` adds everything from the last one
    /// chosen, and otherwise it is added or taken out.
    fn choose(&mut self, path: &Path, range: bool, rows: &[PathBuf]) {
        let at = |p: &Path| rows.iter().position(|r| r == p);
        if range
            && let Some(from) = self.anchor.as_deref().and_then(at)
            && let Some(to) = at(path)
        {
            let rows = &rows[from.min(to)..=from.max(to)];
            self.picked.extend(rows.iter().cloned());
            return;
        }
        if !self.picked.remove(path) {
            self.picked.insert(path.to_owned());
        }
        self.anchor = Some(path.to_owned());
    }

    /// The collections, in their folders, with what can be done with the chosen ones on top.
    fn list(
        &mut self,
        ui: &mut Ui,
        collections: &[CollectionEntry],
        open: &[PathBuf],
        folded: &mut BTreeSet<String>,
        button: &dyn Fn(&mut Ui, &icons::Icon, &str) -> egui::Response,
        out: &mut Vec<HomeOut>,
    ) {
        let filter = fold(self.filter.trim());
        let filtering = !filter.is_empty();
        let matches = |c: &CollectionEntry| {
            let path = fold(&c.path.display().to_string());
            !filtering
                || fold(&c.name).contains(&filter)
                || fold(&c.folder).contains(&filter)
                || path.contains(&filter)
        };
        let folders: BTreeSet<&str> = collections.iter().map(|c| c.folder.as_str()).collect();
        let groups: Vec<(&str, Vec<&CollectionEntry>)> = folders
            .iter()
            .map(|folder| {
                let items = collections.iter().filter(|c| c.folder == *folder);
                (*folder, items.filter(|c| matches(c)).collect())
            })
            .filter(|(_, items): &(_, Vec<_>)| !items.is_empty())
            .collect();
        let visible: Vec<&CollectionEntry> =
            groups.iter().flat_map(|(_, i)| i.iter().copied()).collect();
        let chosen: Vec<&CollectionEntry> = visible
            .iter()
            .copied()
            .filter(|c| self.picked.contains(&c.path))
            .collect();
        // The button that collapses them all: not while the filter shows everything.
        let foldable: Vec<&str> = folders
            .iter()
            .copied()
            .filter(|f| !f.is_empty() && !filtering)
            .collect();
        self.selection_bar(ui, &visible, &chosen, &foldable, folded, button, out);
        // A range goes over what is on screen: not over what is inside a collapsed folder.
        let rows: Vec<PathBuf> = groups
            .iter()
            .filter(|(folder, _)| filtering || !folded.contains(*folder))
            .flat_map(|(_, items)| items.iter().map(|c| c.path.clone()))
            .collect();
        ui.add_space(8.0);
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if visible.is_empty() {
                    ui.weak(tr(i18n::NO_MATCHES));
                }
                for (folder, items) in &groups {
                    if !folder.is_empty()
                        && !self.folder_header(ui, folder, items, filtering, folded)
                    {
                        continue;
                    }
                    for entry in items {
                        self.row(ui, entry, open.contains(&entry.path), &chosen, &rows, out);
                    }
                }
            });
    }

    #[allow(clippy::too_many_arguments)]
    fn selection_bar(
        &mut self,
        ui: &mut Ui,
        visible: &[&CollectionEntry],
        chosen: &[&CollectionEntry],
        folders: &[&str],
        folded: &mut BTreeSet<String>,
        button: &dyn Fn(&mut Ui, &icons::Icon, &str) -> egui::Response,
        out: &mut Vec<HomeOut>,
    ) {
        let paths = || chosen.iter().map(|c| c.path.clone()).collect::<Vec<_>>();
        ui.horizontal(|ui| {
            ui.set_min_height(theme::CONTROL);
            ui.add_space(14.0);
            let mut all = !chosen.is_empty() && chosen.len() == visible.len();
            let text = if chosen.is_empty() {
                tr(i18n::SELECT_ALL_COLLECTIONS).to_owned()
            } else {
                i18n::count(chosen.len(), i18n::SELECTED_ONE, i18n::SELECTED_MANY)
            };
            ui.add_enabled_ui(!visible.is_empty(), |ui| {
                if controls::check(ui, &mut all, text).changed() {
                    self.picked.clear();
                    if all {
                        self.picked.extend(visible.iter().map(|c| c.path.clone()));
                    }
                }
            });
            if !chosen.is_empty() {
                if icon_button(ui, &icons::CLOSE, tr(i18n::CLEAR_SELECTION)).clicked() {
                    self.picked.clear();
                }
                ui.add_space(8.0);
                if button(ui, &icons::EXTERNAL, tr(i18n::OPEN)).clicked() {
                    out.extend(paths().into_iter().map(HomeOut::Open));
                }
                if button(ui, &icons::FOLDER, tr(i18n::MOVE_TO_FOLDER)).clicked() {
                    self.move_to_folder(chosen);
                }
                if button(ui, &icons::TRASH, tr(i18n::REMOVE_FROM_LIST)).clicked() {
                    out.push(HomeOut::Remove(paths()));
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if folders.is_empty() {
                    return;
                }
                let fold = folders.iter().any(|f| !folded.contains(*f));
                let (icon, text) = if fold {
                    (&icons::FOLD_ALL, i18n::FOLD_ALL)
                } else {
                    (&icons::UNFOLD_ALL, i18n::UNFOLD_ALL)
                };
                if button(ui, icon, tr(text)).clicked() {
                    folded.clear();
                    if fold {
                        folded.extend(folders.iter().map(|f| (*f).to_owned()));
                    }
                }
            });
        });
        // Nothing of this while a dialog, a menu or a text field has the keyboard.
        let ctx = ui.ctx();
        if ctx.text_edit_focused()
            || ctx.memory(|m| m.top_modal_layer().is_some())
            || egui::Popup::is_any_open(ctx)
        {
            return;
        }
        ctx.input_mut(|i| {
            if i.consume_key(Modifiers::COMMAND, Key::A) {
                self.picked.extend(visible.iter().map(|c| c.path.clone()));
            }
            if !chosen.is_empty() && i.consume_key(Modifiers::NONE, Key::Escape) {
                self.picked.clear();
            }
            if !chosen.is_empty() && i.consume_key(Modifiers::NONE, Key::Delete) {
                out.push(HomeOut::Remove(paths()));
            }
        });
    }

    fn move_to_folder(&mut self, entries: &[&CollectionEntry]) {
        // The folder they are in, if it is the same for all.
        let folder = entries.first().map_or("", |c| c.folder.as_str());
        let same = entries.iter().all(|c| c.folder == folder);
        self.moving = Some((
            entries.iter().map(|c| c.path.clone()).collect(),
            if same {
                folder.to_owned()
            } else {
                String::new()
            },
        ));
    }

    /// The header of a folder: its box chooses everything in it, the rest collapses it. Says
    /// whether its collections are in sight.
    fn folder_header(
        &mut self,
        ui: &mut Ui,
        folder: &str,
        items: &[&CollectionEntry],
        filtering: bool,
        folded: &mut BTreeSet<String>,
    ) -> bool {
        let p = palette(ui);
        let unfolded = filtering || !folded.contains(folder);
        ui.add_space(4.0);
        // What the filter finds is always in sight: there is nothing to collapse meanwhile.
        let sense = if filtering {
            Sense::hover()
        } else {
            Sense::click()
        };
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), sense);
        response.widget_info(|| WidgetInfo::selected(Role::Button, !filtering, unfolded, folder));
        let left = Rect::from_min_size(rect.min, vec2(42.0, rect.height()));
        let tick = ui.interact(left, response.id.with("tick"), Sense::click());
        let picked = items
            .iter()
            .filter(|c| self.picked.contains(&c.path))
            .count();
        let all = picked == items.len();
        tick.widget_info(|| {
            let label = format!("{} {folder}", tr(i18n::SELECT));
            WidgetInfo::selected(Role::CheckBox, true, all, label)
        });
        if tick.clicked() {
            for entry in items {
                if all {
                    self.picked.remove(&entry.path);
                } else {
                    self.picked.insert(entry.path.clone());
                }
            }
        } else if response.clicked() && !folded.remove(folder) {
            folded.insert(folder.to_owned());
        }

        let painter = ui.painter();
        let y = rect.center().y;
        if (response.hovered() && !filtering) || response.has_focus() {
            painter.rect_filled(rect, 8.0, p.raised);
        }
        let square = |x: f32, size: f32| Rect::from_center_size(pos2(x, y), vec2(size, size));
        let at = square(rect.left() + 22.0, 16.0);
        controls::paint_check(painter, at, f32::from(u8::from(all)), tick.hovered(), p);
        if picked > 0 && !all {
            let line = Stroke::new(2.0, p.accent_ink);
            painter.hline(at.shrink(4.0).x_range(), y, line);
        }
        if tick.has_focus() {
            let line = Stroke::new(1.5, p.accent);
            painter.rect_stroke(at.expand(3.0), 6.0, line, StrokeKind::Outside);
        }
        let arrow = if unfolded {
            &icons::CHEVRON_DOWN
        } else {
            &icons::CHEVRON_RIGHT
        };
        icons::paint(painter, square(rect.left() + 52.0, 13.0), arrow, p.muted);
        let icon = square(rect.left() + 73.0, 16.0);
        icons::paint(painter, icon, &icons::FOLDER, p.muted);
        let x = rect.left() + 88.0;
        let width = (rect.right() - 66.0 - x).max(40.0);
        let name = painter.layout_job(line_job(folder, theme::semibold(13.5), p.ink, width));
        let end = x + name.size().x + 8.0;
        painter.galley(pos2(x, y - name.size().y / 2.0), name, p.ink);
        painter.text(
            pos2(end, y),
            egui::Align2::LEFT_CENTER,
            i18n::number(items.len()),
            theme::small(),
            p.muted,
        );
        unfolded
    }

    /// A collection: a click opens it, and its box (or Ctrl and Shift) chooses it.
    fn row(
        &mut self,
        ui: &mut Ui,
        entry: &CollectionEntry,
        is_open: bool,
        chosen: &[&CollectionEntry],
        rows: &[PathBuf],
        out: &mut Vec<HomeOut>,
    ) {
        let p = palette(ui);
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 60.0), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &entry.name));
        let selected = self.picked.contains(&entry.path);
        // Easier to hit than what is painted: the whole left end of the row.
        let left = Rect::from_min_size(rect.min, vec2(42.0, rect.height()));
        let tick = ui.interact(left, response.id.with("tick"), Sense::click());
        tick.widget_info(|| {
            let label = format!("{} {}", tr(i18n::SELECT), entry.name);
            WidgetInfo::selected(Role::CheckBox, true, selected, label)
        });
        let over = response.contains_pointer();
        let hot = ui.ctx().animate_bool_with_time(response.id, over, 0.1);
        let ticked = ui.ctx().animate_bool_with_time(tick.id, selected, 0.1);
        let painter = ui.painter();
        let (fill, border) = if selected {
            (p.selection, p.accent.gamma_multiply(0.7))
        } else {
            (p.panel.lerp_to_gamma(p.raised, hot), p.line)
        };
        let line = Stroke::new(1.0, border);
        painter.rect(rect, theme::RADIUS_CARD, fill, line, StrokeKind::Inside);
        let y = rect.center().y;
        let at = Rect::from_center_size(pos2(rect.left() + 22.0, y), vec2(16.0, 16.0));
        controls::paint_check(painter, at, ticked, tick.hovered(), p);
        if tick.has_focus() || response.has_focus() {
            let (around, radius) = if tick.has_focus() {
                (at.expand(3.0), 6.0)
            } else {
                (rect, f32::from(theme::RADIUS_CARD))
            };
            let line = Stroke::new(1.5, p.accent);
            painter.rect_stroke(around, radius, line, StrokeKind::Outside);
        }
        // A tile in a colour of its own, so each collection is found at a glance.
        let tint = controls::name_color(&entry.name, p);
        let tile = Rect::from_center_size(pos2(rect.left() + 62.0, y), vec2(36.0, 36.0));
        painter.rect_filled(tile, 9.0, tint.gamma_multiply(0.16));
        icons::paint(painter, tile.shrink(8.5), &icons::REPO, tint);
        let mut right = rect.right() - 16.0;
        if is_open {
            let fill = p.accent_ink.gamma_multiply(0.16);
            let text = tr(i18n::OPEN_NOW);
            right = controls::paint_pill(painter, pos2(right, y), text, p.accent_ink, fill);
        }
        let x = tile.right() + 14.0;
        let width = (right - x - 12.0).max(40.0);
        let path = entry.path.display().to_string();
        let name = painter.layout_job(line_job(&entry.name, theme::semibold(14.5), p.ink, width));
        let path = painter.layout_job(line_job(&path, theme::small(), p.muted, width));
        let top = y - (name.size().y + path.size().y + 1.0) / 2.0;
        let path_y = top + name.size().y + 1.0;
        painter.galley(pos2(x, top), name, p.ink);
        painter.galley(pos2(x, path_y), path, p.muted);

        let mods = ui.input(|i| i.modifiers);
        if tick.clicked() || (response.clicked() && (mods.command || mods.shift)) {
            self.choose(&entry.path, mods.shift, rows);
        } else if response.clicked() {
            out.push(HomeOut::Open(entry.path.clone()));
        }
        // The menu is for all the chosen ones if it opens on one of them.
        let several = selected && chosen.len() > 1;
        let one = [entry];
        let targets = if several { chosen } else { &one };
        let paths = || targets.iter().map(|c| c.path.clone()).collect::<Vec<_>>();
        controls::context_menu(&response, |ui| {
            if several {
                let text = i18n::count(chosen.len(), i18n::COLLECTION_ONE, i18n::COLLECTION_MANY);
                ui.label(RichText::new(text).small().color(p.muted));
            }
            if ui.button(tr(i18n::OPEN)).clicked() {
                out.extend(paths().into_iter().map(HomeOut::Open));
                ui.close();
            }
            if !several && ui.button(tr(i18n::SHOW_IN_FOLDER)).clicked() {
                if let Err(e) = crate::system::open_folder(&entry.path) {
                    log::warn!("{}: {e}", entry.path.display());
                }
                ui.close();
            }
            ui.separator();
            if ui.button(tr(i18n::MOVE_TO_FOLDER)).clicked() {
                self.move_to_folder(targets);
                ui.close();
            }
            if ui.button(tr(i18n::REMOVE_FROM_LIST)).clicked() {
                out.push(HomeOut::Remove(paths()));
                ui.close();
            }
        });
    }

    /// Asks for the folder of the collections being moved. `folders` are the ones there are, to
    /// choose without typing.
    pub fn folder_dialog(
        &mut self,
        ctx: &egui::Context,
        folders: &BTreeSet<String>,
    ) -> Option<HomeOut> {
        let (paths, folder) = self.moving.as_mut()?;
        let (mut save, mut close) = (false, false);
        let modal = dialog(ctx, "collection-folder").show(ctx, |ui| {
            ui.set_width(360.0);
            ui.heading(tr(i18n::FOLDER));
            let count = i18n::count(paths.len(), i18n::COLLECTION_ONE, i18n::COLLECTION_MANY);
            ui.label(RichText::new(count).small().weak());
            ui.add_space(6.0);
            let field = ui.add(
                TextEdit::singleline(folder)
                    .hint_text(tr(i18n::NO_FOLDER))
                    .desired_width(f32::INFINITY),
            );
            // Enter is read before asking for the focus again, which would hide that it was lost.
            if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                save = true;
            }
            field.request_focus();
            if !folders.is_empty() {
                ui.add_space(4.0);
                ScrollArea::vertical().max_height(150.0).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for name in folders {
                            if ui.add(controls::small_button(name)).clicked() {
                                folder.clone_from(name);
                            }
                        }
                    });
                });
            }
            ui.add_space(10.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                save |= ui.add(theme::primary_button(ui, tr(i18n::SAVE))).clicked();
                close = ui.button(tr(i18n::CANCEL)).clicked();
            });
        });
        let out = save.then(|| HomeOut::SetFolder(paths.clone(), folder.trim().to_owned()));
        if save || close || modal.should_close() {
            self.moving = None;
        }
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
                ui.label(
                    RichText::new(format!("{}: {}", tr(i18n::FORMAT), r.format))
                        .font(theme::semibold(13.5)),
                );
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
