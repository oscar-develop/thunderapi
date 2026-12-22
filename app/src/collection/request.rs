//! An open request: the URL bar and the editor of its parts.

use std::time::Instant;

use eframe::egui::{self, Key, Modifiers, RichText, TextEdit, Ui};
use thunderapi_collection::{
    Body, BodyMode, FieldKind, FileBody, KeyValue, MultipartField, Param, ParamKind, Request,
    RequestKind, Setting, WsMessage,
};
use thunderapi_engine::exec::Outcome;
use thunderapi_engine::{http, pretty};
use tokio_util::sync::CancellationToken;

use super::fields::{self, Lang, Names, RowAction};
use super::response::ResponseView;
use super::script;
use super::socket::Socket;
use crate::i18n::{self, tr};
use crate::theme::{self, Palette, palette};
use crate::widgets::choice::Choice;
use crate::widgets::controls;
use crate::widgets::icons;

pub const METHODS: &[&str] = &[
    "GET", "POST", "PUT", "PATCH", "DELETE", "OPTIONS", "HEAD", "TRACE", "CONNECT",
];

pub fn method_color(p: &Palette, method: &str) -> egui::Color32 {
    match method.to_ascii_uppercase().as_str() {
        "GET" => p.ok,
        "POST" => p.accent_ink,
        "PUT" => p.key,
        "PATCH" => p.number,
        "DELETE" => p.error,
        _ => p.muted,
    }
}

/// Short name of a method for the tree: `DEL`, `OPT`…
pub fn method_short(method: &str) -> String {
    match method.to_ascii_uppercase().as_str() {
        "DELETE" => "DEL".into(),
        "OPTIONS" => "OPT".into(),
        "PATCH" => "PATCH".into(),
        "CONNECT" => "CONN".into(),
        other => other.to_owned(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    /// Only WebSocket requests.
    Messages,
    Params,
    Body,
    Headers,
    Auth,
    Vars,
    Script,
    Assert,
    Tests,
    Docs,
    Settings,
}

pub struct Running {
    pub cancel: CancellationToken,
    pub started: Instant,
    /// What has arrived so far.
    pub live: http::Live,
}

/// What the request page asks its collection to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Send,
    Cancel,
    Save,
    GetToken,
    ForgetToken,
    /// Pick a file for a multipart field (by row) or, with `None`, for the file body.
    PickFile(Option<usize>),
    Code,
    Capture,
    CopyCurl,
    /// Write a method that isn't in the list.
    Method,
    SaveBody,
    /// See the cookies kept.
    Cookies,
    Connect,
    Disconnect,
    /// Send this message of a WebSocket request.
    SendMessage(usize),
}

/// What the editor needs from the collection around it.
pub struct EditCx<'a> {
    pub names: &'a Names,
    /// Headers added by the collection and the folders, with where they come from.
    pub inherited_headers: Vec<(String, String, String)>,
    /// What `inherit` resolves to, in words.
    pub inherited_auth: String,
    /// The OAuth 2.0 token kept for this request's credentials, if any.
    pub token: Option<String>,
}

pub struct RequestTab {
    pub key: u64,
    /// The node's id in the tree (`folder/name.yml`).
    pub id: String,
    pub draft: Request,
    /// As it is on disk.
    pub saved: Request,
    pub section: Section,
    pub after_script: bool,
    pub response_vars: bool,
    pub running: Option<Running>,
    pub outcome: Option<Box<Outcome>>,
    /// The environment the shown response was sent with.
    pub sent_env: String,
    pub view: ResponseView,
    pub socket: Socket,
    /// The message in sight, in a WebSocket request.
    pub message: usize,
    /// A file being picked: the row of the multipart field, or `None` for the file body.
    pub picking: Option<(
        Option<usize>,
        tokio::sync::oneshot::Receiver<Option<std::path::PathBuf>>,
    )>,
}

impl RequestTab {
    pub fn new(key: u64, id: String, request: Request) -> Self {
        let section = if request.kind == RequestKind::Websocket {
            Section::Messages
        } else {
            Section::Params
        };
        Self {
            key,
            id,
            draft: request.clone(),
            saved: request,
            section,
            after_script: false,
            response_vars: false,
            running: None,
            outcome: None,
            sent_env: String::new(),
            view: ResponseView::default(),
            socket: Socket::default(),
            message: 0,
            picking: None,
        }
    }

    pub fn dirty(&self) -> bool {
        self.draft != self.saved
    }

    pub fn busy(&self) -> bool {
        self.running.is_some() || (self.socket.active() && !self.socket.connected)
    }

    pub fn is_socket(&self) -> bool {
        self.draft.kind == RequestKind::Websocket
    }

    /// What Ctrl+Enter does.
    fn go(&self) -> Act {
        match self.is_socket() {
            false => Act::Send,
            true if self.socket.connected => Act::SendMessage(self.message),
            true => Act::Connect,
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &EditCx<'_>, acts: &mut Vec<Act>) {
        ui.input_mut(|i| {
            if i.consume_key(Modifiers::COMMAND, Key::Enter) {
                acts.push(self.go());
            }
            if i.consume_key(Modifiers::COMMAND, Key::S) {
                acts.push(Act::Save);
            }
        });
        self.url_bar(ui, cx, acts);
        ui.add_space(6.0);
        self.sections_bar(ui);
        ui.add_space(6.0);
        egui::ScrollArea::vertical()
            .id_salt(("editor", self.key))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.section_ui(ui, cx, acts);
            });
    }

    fn url_bar(&mut self, ui: &mut Ui, cx: &EditCx<'_>, acts: &mut Vec<Act>) {
        let p = palette(ui);
        let socket = self.is_socket();
        ui.horizontal(|ui| {
            if socket {
                ui.label(
                    RichText::new("WS")
                        .font(theme::semibold(13.5))
                        .color(p.special),
                );
            } else {
                let color = method_color(p, &self.draft.method);
                let at = METHODS.iter().position(|m| *m == self.draft.method);
                let mut methods = METHODS.to_vec();
                methods.push(tr(i18n::OTHER_METHOD));
                let (_, picked) = Choice::new(("method", self.key), &self.draft.method)
                    .tint(color)
                    .width(112.0)
                    .show(ui, &methods, at);
                match picked {
                    Some(i) if i < METHODS.len() => self.draft.method = METHODS[i].to_owned(),
                    Some(_) => acts.push(Act::Method),
                    None => {}
                }
            }
            let send_width = if socket { 116.0 } else { 92.0 };
            let width = ui.available_width() - send_width - 8.0;
            let before = self.draft.url.clone();
            let url =
                fields::var_line(ui, &mut self.draft.url, cx.names, tr(i18n::URL_HINT), width);
            if url.changed() && self.draft.url != before && !socket {
                sync_from_url(&mut self.draft);
            }
            if url.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                acts.push(self.go());
            }
            if socket {
                let size = [send_width, theme::CONTROL];
                if self.socket.active() {
                    let button = egui::Button::new(tr(i18n::DISCONNECT));
                    if ui.add_sized(size, button).clicked() {
                        acts.push(Act::Disconnect);
                    }
                } else if ui
                    .add_sized(size, theme::primary_button(ui, tr(i18n::CONNECT)))
                    .on_hover_text("Ctrl+Enter")
                    .clicked()
                {
                    acts.push(Act::Connect);
                }
            } else if self.running.is_some() {
                if ui
                    .add_sized(
                        [send_width, theme::CONTROL],
                        egui::Button::new(tr(i18n::CANCEL)),
                    )
                    .clicked()
                {
                    acts.push(Act::Cancel);
                }
            } else if ui
                .add_sized(
                    [send_width, theme::CONTROL],
                    theme::primary_button(ui, tr(i18n::SEND)),
                )
                .on_hover_text("Ctrl+Enter")
                .clicked()
            {
                acts.push(Act::Send);
            }
        });
    }

    fn sections_bar(&mut self, ui: &mut Ui) {
        let r = &self.draft;
        let count = |n: usize| {
            if n > 0 {
                format!(" {n}")
            } else {
                String::new()
            }
        };
        let params = r
            .params
            .iter()
            .filter(|p| p.enabled && !p.name.is_empty())
            .count();
        let headers = r
            .headers
            .iter()
            .filter(|h| h.enabled && !h.name.is_empty())
            .count();
        let vars = r.vars.len() + r.response_vars.len();
        let asserts = r.assertions.iter().filter(|a| a.enabled).count();
        let script = !r.scripts.before.trim().is_empty() || !r.scripts.after.trim().is_empty();
        let tests = !r.scripts.tests.trim().is_empty();
        let body = r.body.mode() != BodyMode::None;
        let auth = !matches!(
            r.auth,
            thunderapi_collection::Auth::Inherit | thunderapi_collection::Auth::None
        );
        let docs = !r.docs.trim().is_empty();
        let dot = |on: bool| if on { " •" } else { "" };
        let socket = self.is_socket();
        let messages = count(r.messages.len());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (section, label) in [
                (
                    Section::Messages,
                    format!("{}{messages}", tr(i18n::MESSAGES)),
                ),
                (
                    Section::Params,
                    format!("{}{}", tr(i18n::PARAMS), count(params)),
                ),
                (Section::Body, format!("{}{}", tr(i18n::BODY), dot(body))),
                (
                    Section::Headers,
                    format!("{}{}", tr(i18n::HEADERS), count(headers)),
                ),
                (Section::Auth, format!("{}{}", tr(i18n::AUTH), dot(auth))),
                (Section::Vars, format!("{}{}", tr(i18n::VARS), count(vars))),
                (
                    Section::Script,
                    format!("{}{}", tr(i18n::SCRIPT), dot(script)),
                ),
                (
                    Section::Assert,
                    format!("{}{}", tr(i18n::ASSERT), count(asserts)),
                ),
                (Section::Tests, format!("{}{}", tr(i18n::TESTS), dot(tests))),
                (Section::Docs, format!("{}{}", tr(i18n::DOCS), dot(docs))),
                (Section::Settings, tr(i18n::SETTINGS).to_owned()),
            ] {
                let of_socket = matches!(
                    section,
                    Section::Messages
                        | Section::Headers
                        | Section::Auth
                        | Section::Vars
                        | Section::Docs
                        | Section::Settings
                );
                if (socket && !of_socket) || (!socket && section == Section::Messages) {
                    continue;
                }
                let selected = self.section == section;
                if controls::text_tab(ui, &label, selected, None).clicked() {
                    self.section = section;
                }
            }
        });
        ui.separator();
    }

    fn section_ui(&mut self, ui: &mut Ui, cx: &EditCx<'_>, acts: &mut Vec<Act>) {
        let p = palette(ui);
        let key = self.key;
        let answer = self.outcome.as_ref().and_then(|o| o.response.as_ref());
        let answer = answer.map(|r| &r.body[..]);
        let r = &mut self.draft;
        match self.section {
            Section::Messages => {
                let connected = self.socket.connected;
                messages(ui, key, r, &mut self.message, connected, cx, acts);
            }
            Section::Params => {
                if fields::params(ui, &format!("params{key}"), &mut r.params, cx.names) {
                    sync_to_url(r);
                }
            }
            Section::Body => body(ui, key, r, cx, acts),
            Section::Headers => {
                fields::key_values(
                    ui,
                    &format!("headers{key}"),
                    tr(i18n::HEADERS),
                    &mut r.headers,
                    cx.names,
                    tr(i18n::ADD_HEADER),
                );
                if !cx.inherited_headers.is_empty() {
                    ui.add_space(14.0);
                    ui.label(
                        RichText::new(tr(i18n::INHERITED_HEADERS)).font(theme::semibold(13.5)),
                    );
                    egui::Grid::new(("inherited", key))
                        .num_columns(3)
                        .spacing([16.0, 4.0])
                        .show(ui, |ui| {
                            for (name, value, from) in &cx.inherited_headers {
                                let omitted = r
                                    .settings
                                    .omit_headers
                                    .iter()
                                    .any(|h| h.eq_ignore_ascii_case(name));
                                let text = |s: &str| {
                                    let t = RichText::new(s).monospace().color(p.muted);
                                    if omitted { t.strikethrough() } else { t }
                                };
                                ui.label(text(name));
                                ui.label(text(value));
                                ui.label(RichText::new(from).small().color(p.muted));
                                ui.end_row();
                            }
                        });
                }
            }
            Section::Auth => {
                let out = fields::auth(
                    ui,
                    &mut r.auth,
                    true,
                    Some(&cx.inherited_auth),
                    cx.names,
                    cx.token.as_deref(),
                );
                if out.get_token {
                    acts.push(Act::GetToken);
                }
                if out.forget_token {
                    acts.push(Act::ForgetToken);
                }
            }
            Section::Vars if r.kind == RequestKind::Websocket => {
                fields::variables(ui, &format!("vars{key}"), &mut r.vars, cx.names, None);
            }
            Section::Vars => {
                controls::segmented(
                    ui,
                    "vars-when",
                    &mut self.response_vars,
                    &[
                        (false, tr(i18n::PRE_REQUEST_VARS)),
                        (true, tr(i18n::POST_RESPONSE_VARS)),
                    ],
                );
                ui.add_space(6.0);
                if self.response_vars {
                    fields::response_vars(ui, &format!("rvars{key}"), &mut r.response_vars);
                } else {
                    fields::variables(ui, &format!("vars{key}"), &mut r.vars, cx.names, None);
                }
            }
            Section::Script => {
                controls::segmented(
                    ui,
                    "script-when",
                    &mut self.after_script,
                    &[
                        (false, tr(i18n::PRE_REQUEST)),
                        (true, tr(i18n::POST_RESPONSE)),
                    ],
                );
                ui.add_space(6.0);
                let text = if self.after_script {
                    &mut r.scripts.after
                } else {
                    &mut r.scripts.before
                };
                let cx = script::Cx {
                    names: cx.names,
                    after: self.after_script,
                    answer,
                };
                let salt = format!("script{key}{}", self.after_script);
                script::editor(ui, &salt, text, 18, &cx);
                ui.label(RichText::new(tr(i18n::SCRIPT_HELP)).small().color(p.muted));
            }
            Section::Assert => {
                fields::assertions(ui, &format!("assert{key}"), &mut r.assertions, cx.names);
            }
            Section::Tests => {
                let cx = script::Cx {
                    names: cx.names,
                    after: true,
                    answer,
                };
                script::editor(ui, &format!("tests{key}"), &mut r.scripts.tests, 18, &cx);
                ui.label(RichText::new(tr(i18n::TESTS_HELP)).small().color(p.muted));
            }
            Section::Docs => {
                ui.add(
                    TextEdit::multiline(&mut r.docs)
                        .font(theme::mono())
                        .desired_rows(16)
                        .desired_width(f32::INFINITY)
                        .hint_text(tr(i18n::DOCS_HINT)),
                );
            }
            Section::Settings => settings(ui, r),
        }
    }
}

/// The messages kept in a WebSocket request: one in sight, to edit it and send it.
fn messages(
    ui: &mut Ui,
    key: u64,
    r: &mut Request,
    at: &mut usize,
    connected: bool,
    cx: &EditCx<'_>,
    acts: &mut Vec<Act>,
) {
    let p = palette(ui);
    let new = || WsMessage {
        kind: "json".into(),
        ..WsMessage::default()
    };
    if r.messages.is_empty() {
        ui.label(RichText::new(tr(i18n::MESSAGES_HELP)).color(p.muted));
        if controls::icon_text_button(ui, &icons::PLUS, tr(i18n::NEW_MESSAGE), false).clicked() {
            r.messages.push(new());
        }
        return;
    }
    *at = (*at).min(r.messages.len() - 1);
    ui.horizontal_wrapped(|ui| {
        for (i, m) in r.messages.iter().enumerate() {
            let title = if m.title.trim().is_empty() {
                format!("{} {}", tr(i18n::MESSAGE), i + 1)
            } else {
                m.title.clone()
            };
            if controls::text_tab(ui, &title, i == *at, None).clicked() {
                *at = i;
            }
        }
        if icons::icon_button(ui, &icons::PLUS, tr(i18n::NEW_MESSAGE)).clicked() {
            r.messages.push(new());
            *at = r.messages.len() - 1;
        }
    });
    ui.add_space(4.0);
    let mut delete = false;
    let Some(m) = r.messages.get_mut(*at) else {
        return;
    };
    ui.horizontal(|ui| {
        ui.add(
            TextEdit::singleline(&mut m.title)
                .hint_text(tr(i18n::NAME))
                .align(egui::Align2::LEFT_CENTER)
                .desired_width(160.0),
        );
        let mut kind = m.kind.clone();
        let kinds = [
            ("text".to_owned(), tr(i18n::TEXT)),
            ("json".to_owned(), "JSON"),
            ("xml".to_owned(), "XML"),
        ];
        if controls::segmented(ui, ("message-kind", key), &mut kind, &kinds) {
            m.kind = kind;
        }
        prettify(ui, &mut m.data, &m.kind);
        delete = icons::icon_button(ui, &icons::TRASH, tr(i18n::DELETE)).clicked();
    });
    ui.add_space(4.0);
    let lang = match m.kind.as_str() {
        "json" => Lang::Json,
        "xml" => Lang::Xml,
        _ => Lang::Text,
    };
    let salt = format!("message{key}-{at}");
    fields::code(ui, &salt, &mut m.data, lang, 12, Some(cx.names));
    ui.add_space(6.0);
    let send = theme::primary_button(ui, tr(i18n::SEND_MESSAGE));
    if ui
        .add_enabled(connected, send)
        .on_hover_text("Ctrl+Enter")
        .on_disabled_hover_text(tr(i18n::CONNECT_FIRST))
        .clicked()
    {
        acts.push(Act::SendMessage(*at));
    }
    if delete {
        r.messages.remove(*at);
        *at = at.saturating_sub(1);
    }
}

/// The button that lays out JSON or XML; it says so if the text can't be read.
fn prettify(ui: &mut Ui, text: &mut String, kind: &str) {
    if !matches!(kind, "json" | "xml") {
        return;
    }
    let key = egui::Id::unique("prettify-failed");
    if ui.button(tr(i18n::PRETTIFY)).clicked() {
        let better = if kind == "json" {
            pretty::json(text)
        } else {
            pretty::xml(text)
        };
        let failed = better.is_none();
        if let Some(better) = better {
            *text = better;
        }
        ui.data_mut(|d| d.insert_temp(key, (failed, text.clone())));
    }
    // Until the text changes.
    let failed: Option<(bool, String)> = ui.data(|d| d.get_temp(key));
    if failed.is_some_and(|(failed, of)| failed && of == *text) {
        ui.label(
            RichText::new(tr(i18n::PRETTIFY_FAILED))
                .small()
                .color(palette(ui).error),
        );
    }
}

fn body(ui: &mut Ui, key: u64, r: &mut Request, cx: &EditCx<'_>, acts: &mut Vec<Act>) {
    let p = palette(ui);
    if r.kind == RequestKind::Graphql {
        let (query, variables) = match &mut r.body {
            Body::Graphql { query, variables } => (query, variables),
            other => {
                *other = Body::Graphql {
                    query: String::new(),
                    variables: String::new(),
                };
                return;
            }
        };
        ui.label(RichText::new(tr(i18n::QUERY)).font(theme::semibold(13.5)));
        fields::code(
            ui,
            &format!("gql{key}"),
            query,
            Lang::Graphql,
            12,
            Some(cx.names),
        );
        ui.add_space(8.0);
        ui.label(RichText::new(tr(i18n::VARIABLES)).font(theme::semibold(13.5)));
        fields::code(
            ui,
            &format!("gqlvars{key}"),
            variables,
            Lang::Json,
            6,
            Some(cx.names),
        );
        return;
    }
    let mode = r.body.mode();
    ui.horizontal(|ui| {
        ui.label(tr(i18n::BODY_MODE));
        let labels = BodyMode::HTTP.map(mode_label);
        let at = BodyMode::HTTP.iter().position(|m| *m == mode);
        let (_, picked) = Choice::new(("body-mode", key), mode_label(mode))
            .search(false)
            .show(ui, &labels, at);
        if let Some(m) = picked.map(|i| BodyMode::HTTP[i])
            && m != mode
        {
            r.body = convert_body(&r.body, m);
        }
        match &mut r.body {
            Body::Json(text) => prettify(ui, text, "json"),
            Body::Xml(text) => prettify(ui, text, "xml"),
            _ => {}
        }
    });
    ui.add_space(6.0);
    match &mut r.body {
        Body::None => {
            ui.label(RichText::new(tr(i18n::NO_BODY_HELP)).color(p.muted));
        }
        Body::Json(t) => {
            fields::code(ui, &format!("body{key}"), t, Lang::Json, 18, Some(cx.names));
        }
        Body::Xml(t) => {
            fields::code(ui, &format!("body{key}"), t, Lang::Xml, 18, Some(cx.names));
        }
        Body::Text(t) | Body::Sparql(t) => {
            fields::code(ui, &format!("body{key}"), t, Lang::Text, 18, Some(cx.names));
        }
        Body::FormUrlEncoded(rows) => {
            fields::key_values(
                ui,
                &format!("form{key}"),
                tr(i18n::FIELDS),
                rows,
                cx.names,
                tr(i18n::ADD_FIELD),
            );
        }
        Body::Multipart(rows) => {
            let (_, action) = fields::multipart(ui, &format!("multipart{key}"), rows, cx.names);
            if let RowAction::PickFile(i) = action {
                acts.push(Act::PickFile(Some(i)));
            }
        }
        Body::File(files) => {
            ui.label(
                RichText::new(tr(i18n::FILE_BODY_HELP))
                    .small()
                    .color(p.muted),
            );
            let mut remove = None;
            for (i, f) in files.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    if ui.radio(f.selected, "").clicked() {
                        f.selected = true;
                    }
                    ui.label(RichText::new(&f.path).monospace());
                    ui.add(
                        TextEdit::singleline(&mut f.content_type)
                            .hint_text("Content-Type")
                            .desired_width(200.0),
                    );
                    if icons::icon_button(ui, &icons::TRASH, tr(i18n::DELETE)).clicked() {
                        remove = Some(i);
                    }
                });
            }
            // Only one file is sent: the last one clicked.
            if let Some(chosen) = files.iter().rposition(|f| f.selected)
                && files.iter().filter(|f| f.selected).count() > 1
            {
                for (i, f) in files.iter_mut().enumerate() {
                    f.selected = i == chosen;
                }
            }
            if let Some(i) = remove {
                files.remove(i);
            }
            if controls::icon_text_button(ui, &icons::PLUS, tr(i18n::PICK_FILE), false).clicked() {
                acts.push(Act::PickFile(None));
            }
        }
        Body::Graphql { .. } => {}
    }
}

fn mode_label(mode: BodyMode) -> String {
    match mode {
        BodyMode::None => tr(i18n::NO_BODY).to_owned(),
        BodyMode::FormUrlEncoded => "Form URL Encoded".into(),
        BodyMode::Multipart => "Multipart Form".into(),
        BodyMode::File => tr(i18n::FILE).to_owned(),
        other => other.label().to_owned(),
    }
}

/// Another kind of body, keeping the text or the fields when both kinds have them.
pub fn convert_body(body: &Body, to: BodyMode) -> Body {
    let text = body.raw().unwrap_or_default().to_owned();
    match to {
        BodyMode::None => Body::None,
        BodyMode::Json => Body::Json(text),
        BodyMode::Text => Body::Text(text),
        BodyMode::Xml => Body::Xml(text),
        BodyMode::Sparql => Body::Sparql(text),
        BodyMode::FormUrlEncoded => Body::FormUrlEncoded(match body {
            Body::Multipart(rows) => rows
                .iter()
                .filter(|r| r.kind == FieldKind::Text)
                .map(|r| KeyValue {
                    enabled: r.enabled,
                    description: r.description.clone(),
                    ..KeyValue::new(&r.name, &r.value)
                })
                .collect(),
            _ => Vec::new(),
        }),
        BodyMode::Multipart => Body::Multipart(match body {
            Body::FormUrlEncoded(rows) => rows
                .iter()
                .map(|r| MultipartField {
                    name: r.name.clone(),
                    value: r.value.clone(),
                    enabled: r.enabled,
                    description: r.description.clone(),
                    ..MultipartField::default()
                })
                .collect(),
            _ => Vec::new(),
        }),
        BodyMode::File => Body::File(Vec::new()),
        BodyMode::Graphql => Body::Graphql {
            query: text,
            variables: String::new(),
        },
    }
}

/// Adds a picked file to the body or to a multipart field.
pub fn add_file(r: &mut Request, row: Option<usize>, path: String) {
    match (&mut r.body, row) {
        (Body::Multipart(rows), Some(i)) => {
            if let Some(field) = rows.get_mut(i) {
                field.files = vec![path];
            }
        }
        (Body::File(files), None) => {
            for f in files.iter_mut() {
                f.selected = false;
            }
            files.push(FileBody {
                path,
                content_type: String::new(),
                selected: true,
                description: String::new(),
            });
        }
        _ => {}
    }
}

fn settings(ui: &mut Ui, r: &mut Request) {
    let p = palette(ui);
    let socket = r.kind == RequestKind::Websocket;
    let s = &mut r.settings;
    egui::Grid::new("request-settings")
        .num_columns(2)
        .spacing([16.0, 10.0])
        .show(ui, |ui| {
            if !socket {
                ui.label(tr(i18n::ENCODE_URL));
                controls::check(ui, &mut s.encode_url, tr(i18n::ENCODE_URL_HELP));
                ui.end_row();
            }
            ui.label(tr(i18n::TIMEOUT));
            ui.horizontal(|ui| {
                let mut inherit = matches!(s.timeout, Setting::Inherit);
                if controls::check(ui, &mut inherit, tr(i18n::USE_DEFAULT)).changed() {
                    s.timeout = if inherit {
                        Setting::Inherit
                    } else {
                        Setting::Set(30_000)
                    };
                }
                if let Setting::Set(ms) = &mut s.timeout {
                    ui.add(egui::DragValue::new(ms).range(0..=3_600_000).suffix(" ms"));
                    ui.label(
                        RichText::new(tr(i18n::ZERO_NO_LIMIT))
                            .small()
                            .color(p.muted),
                    );
                }
            });
            ui.end_row();
            if socket {
                ui.label(tr(i18n::KEEP_ALIVE));
                ui.horizontal(|ui| {
                    ui.add(
                        egui::DragValue::new(&mut s.keep_alive)
                            .range(0..=3_600_000)
                            .suffix(" ms"),
                    );
                    let help = RichText::new(tr(i18n::KEEP_ALIVE_HELP)).small();
                    ui.label(help.color(p.muted));
                });
                ui.end_row();
                return;
            }
            ui.label(tr(i18n::REDIRECTS));
            ui.horizontal(|ui| {
                controls::check(ui, &mut s.follow_redirects, tr(i18n::FOLLOW_REDIRECTS));
                ui.add_enabled(
                    s.follow_redirects,
                    egui::DragValue::new(&mut s.max_redirects)
                        .range(0..=100)
                        .prefix(format!("{} ", tr(i18n::MAX))),
                );
            });
            ui.end_row();
            ui.label("");
            controls::check(ui, &mut s.forward_auth, tr(i18n::FORWARD_AUTH));
            ui.end_row();
            ui.label(tr(i18n::OMIT_HEADERS));
            let mut text = s.omit_headers.join(", ");
            if ui
                .add(
                    TextEdit::singleline(&mut text)
                        .hint_text("User-Agent, Accept")
                        .desired_width(360.0),
                )
                .changed()
            {
                s.omit_headers = text
                    .split(',')
                    .map(|h| h.trim().to_owned())
                    .filter(|h| !h.is_empty())
                    .collect();
            }
            ui.end_row();
            ui.label(tr(i18n::TAGS));
            let mut tags = r.tags.join(", ");
            if ui
                .add(
                    TextEdit::singleline(&mut tags)
                        .hint_text("smoke, users")
                        .desired_width(360.0),
                )
                .changed()
            {
                r.tags = tags
                    .split(',')
                    .map(|t| t.trim().to_owned())
                    .filter(|t| !t.is_empty())
                    .collect();
            }
            ui.end_row();
        });
}

/// The URL changed: its query goes to the parameters table, and its `:names` to the path ones.
pub fn sync_from_url(r: &mut Request) {
    let query = thunderapi_engine::curl::query_params(&r.url);
    let disabled: Vec<Param> = r
        .params
        .iter()
        .filter(|p| p.kind == ParamKind::Query && !p.enabled)
        .cloned()
        .collect();
    let old_path: Vec<Param> = r
        .params
        .iter()
        .filter(|p| p.kind == ParamKind::Path)
        .cloned()
        .collect();
    let mut params: Vec<Param> = query
        .into_iter()
        .map(|mut p| {
            p.enabled = true;
            p.kind = ParamKind::Query;
            // What the URL doesn't say stays.
            if let Some(old) = r
                .params
                .iter()
                .find(|o| o.kind == ParamKind::Query && o.enabled && o.name == p.name)
            {
                p.description.clone_from(&old.description);
            }
            p
        })
        .collect();
    params.extend(disabled);
    for name in path_names(&r.url) {
        let old = old_path.iter().find(|p| p.name == name).cloned();
        params.push(Param {
            name,
            kind: ParamKind::Path,
            enabled: true,
            ..old.unwrap_or_default()
        });
    }
    r.params = params;
}

/// Writes in a query what would end the value or the name it is in, outside `{{variables}}`.
/// The rest (spaces, accents) stays readable: it is encoded when sending.
fn escape_query(text: &str, name: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if rest.starts_with("{{")
            && let Some(end) = rest.find("}}")
        {
            out.push_str(&rest[..end + 2]);
            rest = &rest[end + 2..];
            continue;
        }
        let bytes = rest.as_bytes();
        let hex = |i: usize| bytes.get(i).is_some_and(u8::is_ascii_hexdigit);
        match c {
            '&' => out.push_str("%26"),
            '#' => out.push_str("%23"),
            '+' => out.push_str("%2B"),
            '%' if hex(1) && hex(2) => out.push_str("%25"),
            '=' if name => out.push_str("%3D"),
            c => out.push(c),
        }
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// The query table changed: the URL takes the enabled parameters. The ones that haven't changed
/// stay written as they were.
pub fn sync_to_url(r: &mut Request) {
    let (base, fragment) = match r.url.split_once('#') {
        Some((b, f)) => (b.to_owned(), Some(f.to_owned())),
        None => (r.url.clone(), None),
    };
    let (base, old) = base
        .split_once('?')
        .map_or((base.as_str(), ""), |(b, q)| (b, q));
    let mut written: Vec<(&str, Param)> = old
        .split('&')
        .filter_map(|raw| {
            let read = thunderapi_engine::curl::query_params(&format!("?{raw}"));
            Some((raw, read.into_iter().next()?))
        })
        .collect();
    let query: Vec<String> = r
        .params
        .iter()
        .filter(|p| p.kind == ParamKind::Query && p.enabled && !p.name.is_empty())
        .map(|p| {
            let same = written
                .iter()
                .position(|(_, w)| w.name == p.name && w.value == p.value);
            if let Some(i) = same {
                return written.remove(i).0.to_owned();
            }
            let name = escape_query(&p.name, true);
            if p.value.is_empty() {
                name
            } else {
                format!("{name}={}", escape_query(&p.value, false))
            }
        })
        .collect();
    let mut url = base.to_owned();
    if !query.is_empty() {
        url.push('?');
        url.push_str(&query.join("&"));
    }
    if let Some(f) = fragment {
        url.push('#');
        url.push_str(&f);
    }
    r.url = url;
}

/// `:name` segments of the path (and OData's `(:name)`), in order.
pub fn path_names(url: &str) -> Vec<String> {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    let mut out = Vec::new();
    let bytes = path.as_bytes();
    for (i, c) in path.char_indices() {
        if c != ':' || i == 0 {
            continue;
        }
        let prev = bytes[i - 1];
        if prev != b'/' && prev != b'(' {
            continue;
        }
        let name: String = path[i + 1..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-' || *c == '.')
            .collect();
        if !name.is_empty() && !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_url_and_the_params_stay_in_step() {
        let mut r = Request::new("x", "GET", "{{base}}/users/:id/posts(:post)?page=2&q=a%20b");
        sync_from_url(&mut r);
        let names: Vec<_> = r.params.iter().map(|p| (p.name.as_str(), p.kind)).collect();
        assert_eq!(
            names,
            [
                ("page", ParamKind::Query),
                ("q", ParamKind::Query),
                ("id", ParamKind::Path),
                ("post", ParamKind::Path)
            ]
        );
        assert_eq!(r.params[1].value, "a b");
        r.params[0].enabled = false;
        sync_to_url(&mut r);
        assert_eq!(r.url, "{{base}}/users/:id/posts(:post)?q=a%20b");
        // The disabled one stays in the table when the URL changes again.
        r.url.push_str("&n=1");
        sync_from_url(&mut r);
        assert!(r.params.iter().any(|p| p.name == "page" && !p.enabled));
        assert!(path_names("http://localhost:8080/a").is_empty());
    }

    #[test]
    fn values_with_the_signs_of_a_query_go_and_come_back() {
        let mut r = Request::new("x", "GET", "http://x.test/a#top");
        r.params = [
            ("a&b", "1&2=3"),
            ("plus", "1+1 %41 100%"),
            ("var", "{{a&b}}#"),
        ]
        .into_iter()
        .map(|(name, value)| Param {
            name: name.into(),
            value: value.into(),
            enabled: true,
            description: format!("about {name}"),
            ..Param::default()
        })
        .collect();
        let before = r.params.clone();
        sync_to_url(&mut r);
        assert_eq!(
            r.url,
            "http://x.test/a?a%26b=1%262=3&plus=1%2B1 %2541 100%&var={{a&b}}%23#top"
        );
        r.url = r.url.replace("{{a&b}}", "{{ab}}");
        sync_from_url(&mut r);
        assert_eq!(r.params[..2], before[..2]);
        assert_eq!(r.params[2].value, "{{ab}}#");
    }

    #[test]
    fn fields_survive_a_change_of_form() {
        let form = Body::FormUrlEncoded(vec![KeyValue::new("a", "1")]);
        let multipart = convert_body(&form, BodyMode::Multipart);
        assert!(matches!(&multipart, Body::Multipart(f) if f[0].name == "a" && f[0].value == "1"));
        assert_eq!(convert_body(&multipart, BodyMode::FormUrlEncoded), form);
    }
}
