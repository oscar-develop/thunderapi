//! The left side of a collection: its tree of folders and requests (with their menus), or the
//! history of the requests sent.

use std::time::Duration;

use eframe::egui::{self, Align, Layout, RichText, Sense, Ui, vec2};
use thunderapi_collection::tree::{Collection, Node, NodeKind};
use thunderapi_collection::{Request, RequestKind};
use thunderapi_core::search::fold;
use thunderapi_core::settings::Settings;

use super::dialogs::Dialog;
use super::request::{method_color, method_short};
use super::response::status_color;
use super::{CollectionTab, Page, TabCx};
use crate::i18n::{self, tr};
use crate::theme::{self, palette};
use crate::widgets::controls;
use crate::widgets::icons::{self, icon_button};
use crate::worker::Cmd;

enum Action {
    Open(String),
    Toggle(String),
    Dialog(Dialog),
    FolderSettings(String),
    Runner(String),
    Compare(String),
    Clone(String, String),
    Copy(String),
    Reveal(String),
    Edit(String),
    MoveUp(String),
    MoveDown(String),
}

pub fn ui(tab: &mut CollectionTab, ui: &mut Ui, cx: &TabCx<'_>) {
    let p = palette(ui);
    let Some(c) = tab.collection.clone() else {
        return;
    };
    let mut actions = Vec::new();
    ui.horizontal(|ui| {
        ui.label(RichText::new(c.name()).font(theme::semibold(13.5)));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icon_button(ui, &icons::SLIDERS, tr(i18n::COLLECTION_SETTINGS)).clicked() {
                actions.push(Action::FolderSettings(String::new()));
            }
            if icon_button(ui, &icons::PLUS, tr(i18n::NEW_REQUEST)).clicked() {
                actions.push(Action::Dialog(Dialog::new_request("")));
            }
        });
    });
    ui.add_space(4.0);
    let label = format!("{} {}", tr(i18n::HISTORY), i18n::number(tab.history.len()));
    controls::segmented(
        ui,
        "side",
        &mut tab.show_history,
        &[(false, tr(i18n::REQUESTS)), (true, &label)],
    );
    ui.add_space(4.0);
    if tab.show_history {
        history(tab, ui, &mut actions);
    } else {
        ui.horizontal(|ui| {
            let folders = folder_ids(&c);
            let room = if folders.is_empty() { 0.0 } else { 34.0 };
            let width = ui.available_width() - room;
            controls::search_field(ui, &mut tab.filter, tr(i18n::FILTER_REQUESTS), width);
            if folders.is_empty() {
                return;
            }
            // All open: the button folds them; otherwise it opens the rest.
            if folders.iter().all(|id| tab.expanded.contains(id)) {
                if icon_button(ui, &icons::FOLD_ALL, tr(i18n::FOLD_ALL)).clicked() {
                    tab.expanded.clear();
                }
            } else if icon_button(ui, &icons::UNFOLD_ALL, tr(i18n::UNFOLD_ALL)).clicked() {
                tab.expanded.extend(folders);
            }
        });
        ui.add_space(4.0);
        egui::ScrollArea::vertical()
            .id_salt("tree")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let filter = fold(tab.filter.trim());
                let root =
                    ui.interact(ui.max_rect(), ui.scope_id().with("tree-bg"), Sense::click());
                controls::context_menu(&root, |ui| folder_menu(ui, "", &mut actions));
                for node in &c.items {
                    node_ui(tab, ui, node, 0, &filter, &mut actions);
                }
                if c.items.is_empty() {
                    ui.add_space(20.0);
                    ui.label(RichText::new(tr(i18n::EMPTY_COLLECTION)).color(p.muted));
                }
                if !c.problems.is_empty() {
                    ui.add_space(12.0);
                    ui.label(
                        RichText::new(tr(i18n::UNREADABLE_FILES))
                            .color(p.error)
                            .small(),
                    );
                    for problem in &c.problems {
                        ui.label(RichText::new(&problem.path).small().color(p.error))
                            .on_hover_text(&problem.message);
                    }
                }
            });
    }
    for action in actions {
        apply(tab, &c, action, cx);
    }
}

fn folder_ids(c: &Collection) -> Vec<String> {
    fn walk(nodes: &[Node], out: &mut Vec<String>) {
        for n in nodes.iter().filter(|n| n.is_folder()) {
            out.push(n.id.clone());
            walk(n.children(), out);
        }
    }
    let mut out = Vec::new();
    walk(&c.items, &mut out);
    out
}

fn matches(node: &Node, filter: &str) -> bool {
    if filter.is_empty() {
        return true;
    }
    if fold(&node.name).contains(filter) {
        return true;
    }
    if let Some(r) = node.request()
        && fold(&r.url).contains(filter)
    {
        return true;
    }
    node.children().iter().any(|c| matches(c, filter))
}

fn node_ui(
    tab: &CollectionTab,
    ui: &mut Ui,
    node: &Node,
    depth: usize,
    filter: &str,
    actions: &mut Vec<Action>,
) {
    if !matches(node, filter) {
        return;
    }
    let p = palette(ui);
    let indent = 8.0 + depth as f32 * 14.0;
    let open_here = tab
        .active
        .and_then(|i| tab.pages.get(i))
        .is_some_and(|page| match page {
            Page::Request(r) => r.id == node.id,
            Page::Folder(f) => f.id == node.id,
            _ => false,
        });
    let selected = open_here || tab.selected.as_deref() == Some(node.id.as_str());
    let height = 26.0;
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    // Painted by hand: the row says what it is for screen readers (and the tests).
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::TreeItem, true, selected, &node.name)
    });
    if selected {
        ui.painter().rect_filled(rect, 6.0, p.selection);
        let bar = egui::Rect::from_min_size(rect.min + vec2(0.0, 6.0), vec2(3.0, height - 12.0));
        ui.painter().rect_filled(bar, 1.5, p.accent);
    } else if response.hovered() {
        ui.painter().rect_filled(rect, 6.0, p.hover);
    }
    let mut x = rect.min.x + indent;
    let mid = rect.center().y;
    match &node.kind {
        NodeKind::Folder { .. } => {
            let open = tab.expanded.contains(&node.id) || !filter.is_empty();
            let chevron = if open {
                &icons::CHEVRON_DOWN
            } else {
                &icons::CHEVRON_RIGHT
            };
            icons::paint(
                ui.painter(),
                egui::Rect::from_center_size(egui::pos2(x + 7.0, mid), vec2(14.0, 14.0)),
                chevron,
                p.muted,
            );
            x += 16.0;
            icons::paint(
                ui.painter(),
                egui::Rect::from_center_size(egui::pos2(x + 7.0, mid), vec2(15.0, 15.0)),
                &icons::FOLDER,
                p.accent_ink,
            );
            x += 20.0;
            ui.painter().text(
                egui::pos2(x, mid),
                egui::Align2::LEFT_CENTER,
                &node.name,
                crate::theme::body(),
                p.ink,
            );
            if response.clicked() {
                actions.push(Action::Toggle(node.id.clone()));
            }
            controls::context_menu(&response, |ui| {
                folder_menu(ui, &node.id, actions);
                ui.separator();
                common_menu(ui, node, actions);
            });
            if open {
                for child in node.children() {
                    node_ui(tab, ui, child, depth + 1, filter, actions);
                }
            }
        }
        NodeKind::Request { request, .. } => {
            x += 16.0;
            let socket = request.kind == RequestKind::Websocket;
            let (label, color) = match request.kind {
                RequestKind::Graphql => ("GQL".to_owned(), p.special),
                RequestKind::Websocket => ("WS".to_owned(), p.special),
                RequestKind::Http => (
                    method_short(&request.method),
                    method_color(p, &request.method),
                ),
            };
            ui.painter().text(
                egui::pos2(x, mid),
                egui::Align2::LEFT_CENTER,
                &label,
                egui::FontId::monospace(10.5),
                color,
            );
            x += 40.0;
            let dirty = tab
                .pages
                .iter()
                .any(|page| matches!(page, Page::Request(r) if r.id == node.id && r.dirty()));
            let name = if dirty {
                format!("{} •", node.name)
            } else {
                node.name.clone()
            };
            ui.painter().text(
                egui::pos2(x, mid),
                egui::Align2::LEFT_CENTER,
                name,
                crate::theme::body(),
                p.ink,
            );
            let response = response.on_hover_text(&request.url);
            if response.clicked() || response.double_clicked() {
                actions.push(Action::Open(node.id.clone()));
            }
            controls::context_menu(&response, |ui| {
                if ui.button(tr(i18n::OPEN)).clicked() {
                    actions.push(Action::Open(node.id.clone()));
                }
                if !socket {
                    if ui.button(tr(i18n::RUN)).clicked() {
                        actions.push(Action::Runner(node.id.clone()));
                    }
                    if ui.button(tr(i18n::COMPARE_THIS)).clicked() {
                        actions.push(Action::Compare(node.id.clone()));
                    }
                }
                if ui.button(tr(i18n::CLONE)).clicked() {
                    actions.push(Action::Clone(
                        node.id.clone(),
                        format!("{} {}", node.name, tr(i18n::COPY_SUFFIX)),
                    ));
                }
                if !socket && ui.button(tr(i18n::COPY_AS_CURL_MENU)).clicked() {
                    actions.push(Action::Copy(node.id.clone()));
                }
                ui.separator();
                common_menu(ui, node, actions);
            });
        }
        NodeKind::Other { kind, .. } => {
            x += 16.0;
            ui.painter().text(
                egui::pos2(x, mid),
                egui::Align2::LEFT_CENTER,
                kind.to_uppercase(),
                egui::FontId::monospace(10.0),
                p.muted,
            );
            x += 40.0;
            ui.painter().text(
                egui::pos2(x, mid),
                egui::Align2::LEFT_CENTER,
                &node.name,
                crate::theme::body(),
                p.muted,
            );
            let response = response.on_hover_text(tr(i18n::NOT_SUPPORTED_YET));
            controls::context_menu(&response, |ui| common_menu(ui, node, actions));
        }
    }
}

fn folder_menu(ui: &mut Ui, id: &str, actions: &mut Vec<Action>) {
    if ui.button(tr(i18n::NEW_REQUEST)).clicked() {
        actions.push(Action::Dialog(Dialog::new_request(id)));
    }
    if ui.button(tr(i18n::NEW_FOLDER)).clicked() {
        actions.push(Action::Dialog(Dialog::NewFolder {
            parent: id.to_owned(),
            name: String::new(),
        }));
    }
    if ui.button(tr(i18n::FROM_CURL)).clicked() {
        actions.push(Action::Dialog(Dialog::Curl {
            parent: id.to_owned(),
            text: String::new(),
            error: None,
        }));
    }
    ui.separator();
    if ui.button(tr(i18n::RUN)).clicked() {
        actions.push(Action::Runner(id.to_owned()));
    }
    if ui.button(tr(i18n::SETTINGS)).clicked() {
        actions.push(Action::FolderSettings(id.to_owned()));
    }
}

fn common_menu(ui: &mut Ui, node: &Node, actions: &mut Vec<Action>) {
    if ui.button(tr(i18n::RENAME)).clicked() {
        actions.push(Action::Dialog(Dialog::Rename {
            id: node.id.clone(),
            name: node.name.clone(),
        }));
    }
    if ui.button(tr(i18n::MOVE_UP)).clicked() {
        actions.push(Action::MoveUp(node.id.clone()));
    }
    if ui.button(tr(i18n::MOVE_DOWN)).clicked() {
        actions.push(Action::MoveDown(node.id.clone()));
    }
    if ui.button(tr(i18n::MOVE_TO)).clicked() {
        actions.push(Action::Dialog(Dialog::Move {
            id: node.id.clone(),
            folder: thunderapi_collection::tree::parent_id(&node.id),
        }));
    }
    if ui.button(tr(i18n::SHOW_IN_FOLDER)).clicked() {
        actions.push(Action::Reveal(node.id.clone()));
    }
    if ui.button(tr(i18n::OPEN_IN_EDITOR)).clicked() {
        actions.push(Action::Edit(node.id.clone()));
    }
    ui.separator();
    if ui
        .button(RichText::new(tr(i18n::DELETE)).color(palette(ui).error))
        .clicked()
    {
        actions.push(Action::Dialog(Dialog::Delete {
            id: node.id.clone(),
            name: node.name.clone(),
        }));
    }
}

fn history(tab: &mut CollectionTab, ui: &mut Ui, actions: &mut Vec<Action>) {
    let p = palette(ui);
    if tab.history.is_empty() {
        ui.add_space(20.0);
        ui.label(RichText::new(tr(i18n::NO_HISTORY)).color(p.muted));
        return;
    }
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            if ui.add(controls::small_button(tr(i18n::CLEAR))).clicked() {
                tab.history.clear();
            }
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                let help = RichText::new(tr(i18n::HISTORY_HELP)).small();
                ui.add(egui::Label::new(help.color(p.muted)).wrap());
            });
        });
    });
    let mut show = None;
    let today = jiff::ZonedDateTime::now().strftime("%Y-%m-%d").to_string();
    egui::ScrollArea::vertical()
        .id_salt("history")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (i, entry) in tab.history.iter().enumerate() {
                let record = &entry.record;
                let method = &record.method;
                // The day too, if it isn't today.
                let at = match record.at.split_once(' ') {
                    Some((day, time)) if day == today => time,
                    _ => record.at.get(5..16).unwrap_or(&record.at),
                };
                let response = ui
                    .horizontal(|ui| {
                        ui.label(RichText::new(at).small().monospace().color(p.muted));
                        ui.label(
                            RichText::new(method_short(method))
                                .small()
                                .monospace()
                                .color(method_color(p, method)),
                        );
                        match record.status {
                            0 => ui.label(RichText::new("×").small().color(p.error)),
                            status => ui.label(
                                RichText::new(status.to_string())
                                    .small()
                                    .color(status_color(p, status)),
                            ),
                        };
                        ui.add(
                            egui::Label::new(RichText::new(&record.name).small())
                                .truncate()
                                .sense(Sense::click()),
                        )
                    })
                    .inner;
                let sent = entry.outcome.as_ref().and_then(|o| o.sent.as_ref());
                let url = sent.map_or(&record.url, |s| &s.url);
                let time = Duration::from_millis(record.time_ms);
                let response = response.on_hover_text(format!(
                    "{url}\n{}\n{}",
                    record.environment,
                    super::response::time_text(time)
                ));
                if response.clicked() {
                    show = Some(i);
                }
            }
        });
    if let Some(i) = show
        && let Some(entry) = tab.history.get(i)
    {
        let id = entry.record.id.clone();
        actions.push(Action::Open(id.clone()));
        // The response is shown in the request's tab once it opens. Of the ones from other days
        // only what was sent is known.
        tab.pending_history = entry.outcome.clone().map(|outcome| (id, outcome));
    }
}

fn apply(tab: &mut CollectionTab, c: &Collection, action: Action, cx: &TabCx<'_>) {
    match action {
        Action::Open(id) => {
            tab.selected = Some(id.clone());
            tab.open_request(&id);
            if let Some((hid, outcome)) = tab.pending_history.take()
                && hid == id
                && let Some(Page::Request(r)) = tab.active.and_then(|i| tab.pages.get_mut(i))
            {
                r.view.reset();
                r.outcome = Some(outcome);
            }
        }
        Action::Toggle(id) => {
            tab.selected = Some(id.clone());
            if !tab.expanded.remove(&id) {
                tab.expanded.insert(id);
            }
        }
        Action::Dialog(d) => tab.dialog = Some(d),
        Action::FolderSettings(id) => tab.open_folder_settings(&id),
        Action::Runner(id) => {
            if c.find(&id).is_some_and(|n| !n.is_folder()) {
                // One request in the runner: its folder, filtered to it.
                tab.open_runner(&thunderapi_collection::tree::parent_id(&id));
                if let Some(Page::Runner(r)) = tab.active.and_then(|i| tab.pages.get_mut(i)) {
                    r.only = Some(id);
                }
            } else {
                tab.open_runner(&id);
            }
        }
        Action::Compare(id) => tab.open_compare(Some(&id)),
        Action::Clone(id, name) => {
            tab.open_created_next();
            tab.send_cmd(Cmd::Clone(id, name));
        }
        Action::Copy(id) => {
            tab.open_request(&id);
            if let Some(i) = tab.active {
                tab.copy_curl(i);
            }
        }
        Action::Edit(id) => {
            // A folder opens its folder.yml; the collection, opencollection.yml.
            let mut path = c.path_of(&id);
            if path.is_dir() {
                path = path.join(if id.is_empty() {
                    "opencollection.yml"
                } else {
                    "folder.yml"
                });
            }
            if let Err(e) = crate::system::open_file(&cx.settings.editor, &path, &c.root) {
                log::warn!("{}: {e}", path.display());
            }
        }
        Action::Reveal(id) => {
            let path = c.path_of(&id);
            if let Err(e) = crate::system::reveal(&path) {
                log::warn!("{}: {e}", path.display());
            }
        }
        Action::MoveUp(id) => {
            if let Some(ids) = reordered(c, &id, true) {
                tab.send_cmd(Cmd::Reorder(ids));
            }
        }
        Action::MoveDown(id) => {
            if let Some(ids) = reordered(c, &id, false) {
                tab.send_cmd(Cmd::Reorder(ids));
            }
        }
    }
}

/// The ids of a folder's children in their order, with `id` moved one place.
pub fn reordered(c: &Collection, id: &str, up: bool) -> Option<Vec<String>> {
    let parent = thunderapi_collection::tree::parent_id(id);
    let siblings: Vec<String> = if parent.is_empty() {
        c.items.iter().map(|n| n.id.clone()).collect()
    } else {
        c.find(&parent)?
            .children()
            .iter()
            .map(|n| n.id.clone())
            .collect()
    };
    let at = siblings.iter().position(|s| s == id)?;
    let to = if up { at.checked_sub(1)? } else { at + 1 };
    if to >= siblings.len() {
        return None;
    }
    let mut ids = siblings;
    ids.swap(at, to);
    Some(ids)
}

/// A new request named and placed as the dialog says.
pub fn new_request(
    name: &str,
    method: &str,
    url: &str,
    kind: RequestKind,
    settings: &Settings,
) -> Request {
    if kind == RequestKind::Websocket {
        return Request::websocket(name.trim(), url.trim());
    }
    let mut r = Request::new(name.trim(), method, url.trim());
    r.settings.follow_redirects = settings.follow_redirects;
    r.settings.max_redirects = settings.max_redirects;
    if kind == RequestKind::Graphql {
        r.kind = RequestKind::Graphql;
        r.method = "POST".into();
        r.body = thunderapi_collection::Body::Graphql {
            query: "query {\n  \n}".into(),
            variables: String::new(),
        };
    }
    super::request::sync_from_url(&mut r);
    r
}
