//! The small windows of a collection: new request or folder, from cURL, rename, move, delete,
//! close with unsaved changes, the code of a request in other languages, the questions of a
//! request (`{{?Name}}`), the cookies, the variables and the quick search of requests.

use eframe::egui::{self, Align, Key, Layout, Modifiers, Response, RichText, Sense, TextEdit, Ui};
use thunderapi_collection::RequestKind;
use thunderapi_collection::tree::{Collection, Node};
use thunderapi_core::search::fold;
use thunderapi_engine::codegen::{self, Language};
use thunderapi_engine::http::{self, Outgoing};

use super::fields::{self, Lang};
use super::request::{Act, METHODS, method_color, method_short};
use super::{CollectionTab, TabCx, sidebar};
use crate::i18n::{self, tr};
use crate::theme::{self, dialog, palette};
use crate::widgets::controls;
use crate::widgets::icons::{self, icon_button};
use crate::worker::Cmd;

pub enum Dialog {
    NewRequest {
        parent: String,
        name: String,
        method: String,
        url: String,
        kind: RequestKind,
    },
    NewFolder {
        parent: String,
        name: String,
    },
    Curl {
        parent: String,
        text: String,
        error: Option<String>,
    },
    Rename {
        id: String,
        name: String,
    },
    Move {
        id: String,
        folder: String,
    },
    Delete {
        id: String,
        name: String,
    },
    ClosePage {
        index: usize,
        title: String,
    },
    Code {
        out: Box<Outgoing>,
        language: Language,
        text: String,
    },
    Copy {
        text: String,
        /// Already in the clipboard.
        copied: bool,
    },
    /// The answers a request needs before `act` is done on the page with this key.
    Ask {
        key: u64,
        questions: Vec<(String, String)>,
        act: Act,
    },
    /// A method that isn't in the list, for the page with this key.
    Method {
        key: u64,
        text: String,
    },
    Cookies {
        filter: String,
    },
    Variables {
        filter: String,
    },
    /// Go to a request by its name.
    Find {
        query: String,
        at: usize,
    },
}

impl Dialog {
    pub fn new_request(parent: &str) -> Self {
        Dialog::NewRequest {
            parent: parent.to_owned(),
            name: String::new(),
            method: "GET".into(),
            url: String::new(),
            kind: RequestKind::Http,
        }
    }

    pub fn code(out: Outgoing) -> Self {
        let text = codegen::generate(&out, Language::Curl);
        Dialog::Code {
            out: Box::new(out),
            language: Language::Curl,
            text,
        }
    }

    pub fn copy(text: String) -> Self {
        Dialog::Copy {
            text,
            copied: false,
        }
    }

    pub fn find() -> Self {
        Dialog::Find {
            query: String::new(),
            at: 0,
        }
    }
}

enum Answer {
    Open,
    Close,
    Ok,
}

/// Buttons at the bottom: OK (primary) and Cancel.
fn buttons(ui: &mut Ui, ok: &str, enabled: bool) -> Answer {
    let mut answer = Answer::Open;
    ui.add_space(12.0);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if ui
            .add_enabled(enabled, theme::primary_button(ui, ok))
            .clicked()
            || (enabled && theme::enter_submits(ui))
        {
            answer = Answer::Ok;
        }
        if ui.button(tr(i18n::CANCEL)).clicked() {
            answer = Answer::Close;
        }
    });
    answer
}

/// The first field of a dialog takes the focus when it opens; then it is the user's.
fn first(field: Response, opened: bool) {
    if opened {
        field.request_focus();
    }
}

/// Every request, with the folders it is in.
fn all_requests(c: &Collection) -> Vec<(&Node, String)> {
    fn walk<'a>(nodes: &'a [Node], path: &str, out: &mut Vec<(&'a Node, String)>) {
        for n in nodes {
            if n.is_folder() {
                let inside = if path.is_empty() {
                    n.name.clone()
                } else {
                    format!("{path} / {}", n.name)
                };
                walk(n.children(), &inside, out);
            } else if n.request().is_some() {
                out.push((n, path.to_owned()));
            }
        }
    }
    let mut out = Vec::new();
    walk(&c.items, "", &mut out);
    out
}

/// The requests that have every word of the query in their name, folder or address; the ones
/// with it in the name go first.
fn matching<'a>(all: Vec<(&'a Node, String)>, query: &str) -> Vec<(&'a Node, String)> {
    let query = fold(query.trim());
    let words: Vec<&str> = query.split_whitespace().collect();
    let mut found: Vec<(u8, (&Node, String))> = all
        .into_iter()
        .filter_map(|(node, path)| {
            let name = fold(&node.name);
            let url = node.request().map(|r| fold(&r.url)).unwrap_or_default();
            let whole = format!("{name} {} {url}", fold(&path));
            if !words.iter().all(|w| whole.contains(w)) {
                return None;
            }
            let rank = match name.find(&query) {
                Some(0) => 0,
                Some(_) => 1,
                None => 2,
            };
            Some((rank, (node, path)))
        })
        .collect();
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, item)| item).collect()
}

fn folders(c: &thunderapi_collection::tree::Collection) -> Vec<(String, String)> {
    fn walk(
        nodes: &[thunderapi_collection::tree::Node],
        prefix: &str,
        out: &mut Vec<(String, String)>,
    ) {
        for n in nodes.iter().filter(|n| n.is_folder()) {
            let shown = format!("{prefix}{}", n.name);
            out.push((n.id.clone(), shown.clone()));
            walk(n.children(), &format!("{shown} / "), out);
        }
    }
    let mut out = vec![(String::new(), c.name().to_owned())];
    walk(&c.items, "", &mut out);
    out
}

pub fn show(tab: &mut CollectionTab, mut d: Dialog, ctx: &egui::Context, cx: &TabCx<'_>) {
    let Some(c) = tab.collection.clone() else {
        return;
    };
    let mut answer = Answer::Open;
    let opened = !std::mem::replace(&mut tab.dialog_shown, true);
    let modal = dialog(ctx, "collection-dialog").show(ctx, |ui| {
        ui.set_width(460.0);
        let p = palette(ui);
        match &mut d {
            Dialog::NewRequest {
                name,
                method,
                url,
                kind,
                ..
            } => {
                ui.heading(tr(i18n::NEW_REQUEST));
                ui.add_space(8.0);
                let kinds = [
                    (RequestKind::Http, "HTTP"),
                    (RequestKind::Graphql, "GraphQL"),
                    (RequestKind::Websocket, "WebSocket"),
                ];
                controls::segmented(ui, "kind", kind, &kinds);
                ui.add_space(6.0);
                ui.label(tr(i18n::NAME));
                first(
                    ui.add(TextEdit::singleline(name).desired_width(f32::INFINITY)),
                    opened,
                );
                ui.add_space(6.0);
                ui.label("URL");
                ui.horizontal(|ui| {
                    if *kind == RequestKind::Http {
                        let methods: Vec<(String, &str)> =
                            METHODS.iter().map(|m| ((*m).to_owned(), *m)).collect();
                        controls::select(ui, "new-method", Some(104.0), method, &methods);
                    }
                    ui.add(
                        TextEdit::singleline(url)
                            .font(theme::mono())
                            .align(eframe::egui::Align2::LEFT_CENTER)
                            .hint_text(if *kind == RequestKind::Websocket {
                                "wss://example.com/socket"
                            } else {
                                tr(i18n::URL_HINT)
                            })
                            .desired_width(f32::INFINITY),
                    );
                });
                if *kind == RequestKind::Http {
                    ui.label(
                        RichText::new(tr(i18n::PASTE_CURL_HINT))
                            .small()
                            .color(p.muted),
                    );
                }
                answer = buttons(ui, tr(i18n::CREATE), !name.trim().is_empty());
            }
            Dialog::NewFolder { name, .. } => {
                ui.heading(tr(i18n::NEW_FOLDER));
                ui.add_space(8.0);
                ui.label(tr(i18n::NAME));
                first(
                    ui.add(TextEdit::singleline(name).desired_width(f32::INFINITY)),
                    opened,
                );
                answer = buttons(ui, tr(i18n::CREATE), !name.trim().is_empty());
            }
            Dialog::Curl { text, error, .. } => {
                ui.heading(tr(i18n::FROM_CURL));
                ui.add_space(6.0);
                ui.label(RichText::new(tr(i18n::CURL_HELP)).small().color(p.muted));
                let field = theme::dialog_scroll(ctx, 220.0)
                    .max_height(260.0)
                    .min_scrolled_height(120.0)
                    .show(ui, |ui| {
                        ui.add(
                            TextEdit::multiline(text)
                                .font(theme::mono())
                                .desired_rows(8)
                                .desired_width(f32::INFINITY),
                        )
                    });
                first(field.inner, opened);
                if let Some(e) = error {
                    ui.label(RichText::new(e.as_str()).color(p.error));
                }
                answer = buttons(ui, tr(i18n::IMPORT), !text.trim().is_empty());
            }
            Dialog::Rename { name, .. } => {
                ui.heading(tr(i18n::RENAME));
                ui.add_space(8.0);
                first(
                    ui.add(TextEdit::singleline(name).desired_width(f32::INFINITY)),
                    opened,
                );
                answer = buttons(ui, tr(i18n::RENAME), !name.trim().is_empty());
            }
            Dialog::Move { folder, .. } => {
                ui.heading(tr(i18n::MOVE_TO));
                ui.add_space(8.0);
                let list = folders(&c);
                controls::select(ui, "move-to", Some(400.0), folder, &list);
                answer = buttons(ui, tr(i18n::MOVE), true);
            }
            Dialog::Delete { name, .. } => {
                ui.heading(tr(i18n::DELETE));
                ui.add_space(8.0);
                ui.label(format!("{} «{name}»", tr(i18n::DELETE_BODY)));
                ui.label(
                    RichText::new(tr(i18n::DELETE_FILES_HELP))
                        .small()
                        .color(p.muted),
                );
                answer = buttons(ui, tr(i18n::DELETE), true);
            }
            Dialog::ClosePage { title, .. } => {
                ui.heading(tr(i18n::UNSAVED_CHANGES));
                ui.add_space(8.0);
                ui.label(format!("«{title}» {}", tr(i18n::UNSAVED_BODY)));
                ui.add_space(12.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(theme::primary_button(ui, tr(i18n::SAVE_AND_CLOSE)))
                        .clicked()
                    {
                        answer = Answer::Ok;
                    }
                    if ui.button(tr(i18n::DISCARD)).clicked() {
                        if let Dialog::ClosePage { index, .. } = &d {
                            tab.close_page(*index);
                        }
                        answer = Answer::Close;
                    }
                    if ui.button(tr(i18n::CANCEL)).clicked() {
                        answer = Answer::Close;
                    }
                });
            }
            Dialog::Code {
                out,
                language,
                text,
            } => {
                ui.set_width(640.0);
                ui.heading(tr(i18n::CODE));
                ui.add_space(6.0);
                let languages: Vec<(Language, &str)> =
                    Language::ALL.into_iter().map(|l| (l, l.label())).collect();
                if controls::select(ui, "language", Some(240.0), language, &languages).changed() {
                    *text = codegen::generate(out, *language);
                }
                ui.add_space(6.0);
                theme::dialog_scroll(ctx, 220.0).show(ui, |ui| {
                    fields::code_view(ui, "code-snippet", text, Lang::Text, false);
                });
                ui.label(RichText::new(tr(i18n::CODE_HELP)).small().color(p.muted));
                ui.add_space(8.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(theme::primary_button(ui, tr(i18n::COPY))).clicked() {
                        ui.ctx().copy_text(text.clone());
                        answer = Answer::Close;
                    }
                    if ui.button(tr(i18n::CLOSE)).clicked() {
                        answer = Answer::Close;
                    }
                });
            }
            Dialog::Copy { text, copied } => {
                ui.set_width(640.0);
                ui.heading("cURL");
                ui.add_space(6.0);
                theme::dialog_scroll(ctx, 200.0).show(ui, |ui| {
                    fields::code_view(ui, "curl-copy", text, Lang::Text, true);
                });
                if !std::mem::replace(copied, true) {
                    ui.ctx().copy_text(text.clone());
                }
                ui.label(RichText::new(tr(i18n::COPIED)).small().color(p.ok));
                ui.add_space(8.0);
                answer = close_button(ui);
            }
            Dialog::Ask { questions, act, .. } => {
                ui.heading(tr(i18n::ASK_TITLE));
                ui.label(RichText::new(tr(i18n::ASK_HELP)).small().color(p.muted));
                ui.add_space(8.0);
                for (i, (question, value)) in questions.iter_mut().enumerate() {
                    ui.label(question.as_str());
                    let field = TextEdit::singleline(value).desired_width(f32::INFINITY);
                    first(ui.add(field), opened && i == 0);
                    ui.add_space(4.0);
                }
                let ok = if *act == Act::Connect {
                    tr(i18n::CONNECT)
                } else {
                    tr(i18n::SEND)
                };
                answer = buttons(ui, ok, true);
            }
            Dialog::Method { text, .. } => {
                ui.heading(tr(i18n::OTHER_METHOD));
                ui.add_space(8.0);
                let field = TextEdit::singleline(text)
                    .font(theme::mono())
                    .hint_text("PURGE, PROPFIND, QUERY")
                    .desired_width(f32::INFINITY);
                first(ui.add(field), opened);
                answer = buttons(ui, tr(i18n::ACCEPT), valid_method(text));
            }
            Dialog::Cookies { filter } => answer = cookies(ui, ctx, &tab.session.jar, filter),
            Dialog::Variables { filter } => {
                answer = variables(ui, ctx, tab, filter, cx);
            }
            Dialog::Find { query, at } => answer = find(ui, ctx, &c, query, at, opened),
        }
    });
    if matches!(answer, Answer::Open) && modal.should_close() {
        answer = Answer::Close;
    }
    match answer {
        Answer::Open => tab.dialog = Some(d),
        Answer::Close => {}
        Answer::Ok => accept(tab, d, cx),
    }
}

fn close_button(ui: &mut Ui) -> Answer {
    let row = Layout::right_to_left(Align::Center);
    if ui
        .with_layout(row, |ui| ui.button(tr(i18n::CLOSE)).clicked())
        .inner
    {
        Answer::Close
    } else {
        Answer::Open
    }
}

/// What HTTP allows in a method.
fn valid_method(text: &str) -> bool {
    let text = text.trim();
    !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c))
}

/// The cookies kept in this session, to see them and take them away.
fn cookies(ui: &mut Ui, ctx: &egui::Context, jar: &http::Jar, filter: &mut String) -> Answer {
    let p = palette(ui);
    ui.set_width(760.0_f32.min(ctx.content_rect().width() - 80.0));
    ui.heading(tr(i18n::COOKIES));
    ui.label(RichText::new(tr(i18n::COOKIES_HELP)).small().color(p.muted));
    ui.add_space(8.0);
    let rows = http::cookies(jar);
    ui.horizontal(|ui| {
        controls::search_field(ui, filter, tr(i18n::SEARCH), 260.0);
        if !rows.is_empty() && ui.button(tr(i18n::DELETE_ALL)).clicked() {
            http::clear_cookies(jar, None);
        }
    });
    ui.add_space(6.0);
    let wanted = fold(filter.trim());
    theme::dialog_scroll(ctx, 240.0)
        .max_height(theme::dialog_height(ctx, 240.0).min(420.0))
        .min_scrolled_height(120.0)
        .show(ui, |ui| {
            if rows.is_empty() {
                ui.label(RichText::new(tr(i18n::NO_COOKIES_KEPT)).color(p.muted));
            }
            let mut domain = "";
            for row in rows
                .iter()
                .filter(|r| fold(&format!("{} {} {}", r.domain, r.name, r.value)).contains(&wanted))
            {
                if row.domain != domain {
                    domain = &row.domain;
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(domain).font(theme::semibold(13.5)));
                        let label = format!("{} {domain}", tr(i18n::DELETE));
                        if icon_button(ui, &icons::TRASH, &label).clicked() {
                            http::clear_cookies(jar, Some(domain));
                        }
                    });
                }
                ui.horizontal(|ui| {
                    let label = format!("{} {}", tr(i18n::DELETE), row.name);
                    if icon_button(ui, &icons::CLOSE, &label).clicked() {
                        http::remove_cookie(jar, row);
                    }
                    ui.label(RichText::new(&row.name).font(theme::mono()).color(p.key));
                    let mut about = format!("{} · {}", row.path, row.expires);
                    for (on, name) in [(row.secure, "Secure"), (row.http_only, "HttpOnly")] {
                        if on {
                            about.push_str(&format!(" · {name}"));
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(about).small().color(p.muted));
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            let value = RichText::new(&row.value).font(theme::mono());
                            ui.add(egui::Label::new(value).truncate());
                        });
                    });
                });
            }
        });
    ui.add_space(8.0);
    close_button(ui)
}

/// Every variable of the request in front, with its value and where it comes from.
fn variables(
    ui: &mut Ui,
    ctx: &egui::Context,
    tab: &mut CollectionTab,
    filter: &mut String,
    cx: &TabCx<'_>,
) -> Answer {
    let p = palette(ui);
    ui.set_width(760.0_f32.min(ctx.content_rect().width() - 80.0));
    ui.heading(tr(i18n::VARIABLES_IN_USE));
    ui.label(
        RichText::new(tr(i18n::VARIABLES_IN_USE_HELP))
            .small()
            .color(p.muted),
    );
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        controls::search_field(ui, filter, tr(i18n::SEARCH), 260.0);
        let some = !tab.session.runtime.is_empty()
            || !tab.session.globals.is_empty()
            || !tab.session.overrides.is_empty();
        if some
            && ui
                .button(tr(i18n::FORGET_SESSION_VARS))
                .on_hover_text(tr(i18n::FORGET_SESSION_VARS_HELP))
                .clicked()
        {
            tab.session.runtime.clear();
            tab.session.globals.clear();
            tab.session.overrides.clear();
        }
    });
    ui.add_space(6.0);
    let names = tab.names_in_front(cx.settings);
    let wanted = fold(filter.trim());
    let mut rows: Vec<(&String, &super::complete::Known)> = names
        .known
        .iter()
        .filter(|(name, known)| fold(&format!("{name} {}", known.value)).contains(&wanted))
        .collect();
    rows.sort_by_key(|(name, _)| fold(name));
    theme::dialog_scroll(ctx, 240.0)
        .max_height(theme::dialog_height(ctx, 240.0).min(420.0))
        .min_scrolled_height(120.0)
        .show(ui, |ui| {
            if rows.is_empty() {
                ui.label(RichText::new(tr(i18n::NO_MATCHES)).color(p.muted));
            }
            let width = ui.available_width();
            egui::Grid::new("variables-in-use")
                .num_columns(3)
                .striped(true)
                .spacing([16.0, 6.0])
                .show(ui, |ui| {
                    for (name, known) in rows {
                        ui.label(RichText::new(name).font(theme::mono()).color(p.key));
                        ui.scope(|ui| {
                            ui.set_max_width(width * 0.5);
                            let value = RichText::new(&known.value).font(theme::mono());
                            ui.add(egui::Label::new(value).truncate());
                        });
                        ui.label(RichText::new(tr(known.from)).small().color(p.muted));
                        ui.end_row();
                    }
                });
        });
    ui.add_space(8.0);
    close_button(ui)
}

/// Requests drawn at once in the quick search.
const FOUND_SHOWN: usize = 50;

fn find(
    ui: &mut Ui,
    ctx: &egui::Context,
    c: &Collection,
    query: &mut String,
    at: &mut usize,
    opened: bool,
) -> Answer {
    let p = palette(ui);
    ui.set_width(560.0);
    let (up, down) = ui.input_mut(|i| {
        (
            i.consume_key(Modifiers::NONE, Key::ArrowUp),
            i.consume_key(Modifiers::NONE, Key::ArrowDown),
        )
    });
    let field = controls::search_field(ui, query, tr(i18n::GO_TO_REQUEST), 560.0);
    if field.changed() {
        *at = 0;
    }
    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    first(field, opened);
    ui.add_space(8.0);
    let found = matching(all_requests(c), query);
    let n = found.len().min(FOUND_SHOWN);
    if n > 0 {
        if down {
            *at = (*at + 1) % n;
        }
        if up {
            *at = (*at + n - 1) % n;
        }
        *at = (*at).min(n - 1);
    }
    let mut answer = Answer::Open;
    let height = theme::dialog_height(ctx, 160.0).min(380.0);
    egui::ScrollArea::vertical()
        .max_height(height)
        .min_scrolled_height(height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            if n == 0 {
                ui.label(RichText::new(tr(i18n::NO_MATCHES)).color(p.muted));
            }
            for (i, (node, path)) in found.iter().take(n).enumerate() {
                let Some(r) = node.request() else { continue };
                let size = egui::vec2(ui.available_width(), 38.0);
                let (rect, row) = ui.allocate_exact_size(size, Sense::click());
                row.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::ListItem, true, i == *at, &node.name)
                });
                if i == *at {
                    ui.painter().rect_filled(rect, 6.0, p.selection);
                    if up || down {
                        row.scroll_to_me(None);
                    }
                } else if row.hovered() {
                    ui.painter().rect_filled(rect, 6.0, p.hover);
                }
                let (label, color) = match r.kind {
                    RequestKind::Http => (method_short(&r.method), method_color(p, &r.method)),
                    RequestKind::Graphql => ("GQL".to_owned(), p.special),
                    RequestKind::Websocket => ("WS".to_owned(), p.special),
                };
                ui.painter().text(
                    rect.left_center() + egui::vec2(10.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    label,
                    egui::FontId::monospace(10.5),
                    color,
                );
                let room = rect.width() - 70.0;
                let under = if path.is_empty() {
                    r.url.clone()
                } else {
                    format!("{path} · {}", r.url)
                };
                for (text, font, ink, y) in [
                    (&node.name, theme::body(), p.ink, 3.0),
                    (&under, theme::small(), p.muted, 20.0),
                ] {
                    let job = crate::widgets::list::line_job(text, font, ink, room);
                    let galley = ui.painter().layout_job(job);
                    ui.painter()
                        .galley(rect.min + egui::vec2(58.0, y), galley, ink);
                }
                if row.clicked() {
                    *at = i;
                    answer = Answer::Ok;
                }
            }
        });
    if enter && n > 0 {
        answer = Answer::Ok;
    }
    answer
}

fn accept(tab: &mut CollectionTab, d: Dialog, cx: &TabCx<'_>) {
    match d {
        Dialog::NewRequest {
            parent,
            name,
            method,
            url,
            kind,
        } => {
            // A cURL command pasted as the URL becomes the request.
            if url.trim_start().starts_with("curl ") {
                match thunderapi_engine::curl::parse(&url) {
                    Ok(parsed) => {
                        let mut r = parsed.request;
                        r.name = name.trim().to_owned();
                        tab.create_request(&parent, r);
                    }
                    Err(e) => {
                        tab.dialog = Some(Dialog::Curl {
                            parent,
                            text: url,
                            error: Some(e.to_string()),
                        });
                    }
                }
                return;
            }
            let request = sidebar::new_request(&name, &method, &url, kind, cx.settings);
            tab.create_request(&parent, request);
        }
        Dialog::NewFolder { parent, name } => tab.create_folder(&parent, name.trim()),
        Dialog::Curl { parent, text, .. } => match thunderapi_engine::curl::parse(&text) {
            Ok(parsed) => {
                for warning in &parsed.warnings {
                    tab.out.push(super::Out::Toast(warning.clone(), false));
                }
                let mut r = parsed.request;
                if r.name.trim().is_empty() {
                    r.name = curl_name(&r.url);
                }
                tab.create_request(&parent, r);
            }
            Err(e) => {
                tab.dialog = Some(Dialog::Curl {
                    parent,
                    text,
                    error: Some(e.to_string()),
                })
            }
        },
        Dialog::Rename { id, name } => tab.send_cmd(Cmd::Rename(id, name.trim().to_owned())),
        Dialog::Move { id, folder } => {
            if thunderapi_collection::tree::parent_id(&id) != folder {
                tab.send_cmd(Cmd::Move(id, folder));
            }
        }
        Dialog::Delete { id, .. } => tab.send_cmd(Cmd::Delete(id)),
        Dialog::ClosePage { index, .. } => {
            let previous = tab.active;
            tab.active = Some(index);
            tab.save_active();
            tab.active = previous;
            tab.close_page(index);
        }
        Dialog::Ask {
            key,
            questions,
            act,
        } => tab.answered(key, questions, act, cx),
        Dialog::Method { key, text } => {
            if let Some(super::Page::Request(r)) = tab.pages.iter_mut().find(|p| p.key() == key) {
                r.draft.method = text.trim().to_uppercase();
            }
        }
        Dialog::Find { query, at } => {
            let Some(c) = tab.collection.clone() else {
                return;
            };
            if let Some((node, _)) = matching(all_requests(&c), &query).get(at) {
                tab.selected = Some(node.id.clone());
                tab.open_request(&node.id);
            }
        }
        Dialog::Code { .. }
        | Dialog::Copy { .. }
        | Dialog::Cookies { .. }
        | Dialog::Variables { .. } => {}
    }
}

/// A name for a request imported from cURL: the last part of its path.
fn curl_name(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    let last = path
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default();
    if last.is_empty() || last.contains(':') {
        "Request".into()
    } else {
        last.to_owned()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn methods() {
        assert!(super::valid_method(" PURGE ") && super::valid_method("M-SEARCH"));
        assert!(!super::valid_method("") && !super::valid_method("GET /x"));
    }

    #[test]
    fn names_from_curl_urls() {
        assert_eq!(
            super::curl_name("https://api.example.com/v1/users?page=2"),
            "users"
        );
        assert_eq!(
            super::curl_name("https://api.example.com"),
            "api.example.com"
        );
        assert_eq!(super::curl_name("http://localhost:8080/"), "Request");
    }
}
