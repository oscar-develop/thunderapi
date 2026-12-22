//! An open request: the URL bar and the editor of its parts.

use std::time::Instant;

use eframe::egui::{self, Align, ComboBox, Key, Layout, Modifiers, RichText, TextEdit, Ui};
use thunderapi_collection::{
    Body, BodyMode, FileBody, Param, ParamKind, Request, RequestKind, Setting,
};
use thunderapi_engine::exec::Outcome;
use tokio_util::sync::CancellationToken;

use super::fields::{self, Lang, Names, RowAction};
use super::response::ResponseView;
use crate::i18n::{self, tr};
use crate::theme::{self, Palette, palette};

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
    /// A file being picked: the row of the multipart field, or `None` for the file body.
    pub picking: Option<(
        Option<usize>,
        tokio::sync::oneshot::Receiver<Option<std::path::PathBuf>>,
    )>,
}

impl RequestTab {
    pub fn new(key: u64, id: String, request: Request) -> Self {
        Self {
            key,
            id,
            draft: request.clone(),
            saved: request,
            section: Section::Params,
            after_script: false,
            response_vars: false,
            running: None,
            outcome: None,
            sent_env: String::new(),
            view: ResponseView::default(),
            picking: None,
        }
    }

    pub fn dirty(&self) -> bool {
        self.draft != self.saved
    }

    pub fn busy(&self) -> bool {
        self.running.is_some()
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &EditCx<'_>, acts: &mut Vec<Act>) {
        let focused_here = ui.memory(|m| m.focused().is_none()) || true;
        if focused_here {
            ui.input_mut(|i| {
                if i.consume_key(Modifiers::COMMAND, Key::Enter) {
                    acts.push(Act::Send);
                }
                if i.consume_key(Modifiers::COMMAND, Key::S) {
                    acts.push(Act::Save);
                }
            });
        }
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
        ui.horizontal(|ui| {
            let color = method_color(p, &self.draft.method);
            ComboBox::from_id_salt(("method", self.key))
                .width(86.0)
                .selected_text(
                    RichText::new(&self.draft.method)
                        .color(color)
                        .strong()
                        .monospace(),
                )
                .show_ui(ui, |ui| {
                    for m in METHODS {
                        ui.selectable_value(
                            &mut self.draft.method,
                            (*m).to_owned(),
                            RichText::new(*m).color(method_color(p, m)).monospace(),
                        );
                    }
                });
            let send_width = 92.0;
            let width = ui.available_width() - send_width - 8.0;
            let before = self.draft.url.clone();
            let url =
                fields::var_line(ui, &mut self.draft.url, cx.names, tr(i18n::URL_HINT), width);
            if url.changed() && self.draft.url != before {
                sync_from_url(&mut self.draft);
            }
            if url.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                acts.push(Act::Send);
            }
            if self.running.is_some() {
                if ui
                    .add_sized([send_width, 24.0], egui::Button::new(tr(i18n::CANCEL)))
                    .clicked()
                {
                    acts.push(Act::Cancel);
                }
            } else if ui
                .add_sized(
                    [send_width, 24.0],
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
        let p = palette(ui);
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
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (section, label) in [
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
                let selected = self.section == section;
                let text = if selected {
                    RichText::new(label).color(p.accent_ink).strong()
                } else {
                    RichText::new(label)
                };
                if ui.selectable_label(selected, text).clicked() {
                    self.section = section;
                }
            }
        });
        ui.separator();
    }

    fn section_ui(&mut self, ui: &mut Ui, cx: &EditCx<'_>, acts: &mut Vec<Act>) {
        let p = palette(ui);
        let key = self.key;
        let r = &mut self.draft;
        match self.section {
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
                    &mut r.headers,
                    cx.names,
                    tr(i18n::ADD_HEADER),
                );
                if !cx.inherited_headers.is_empty() {
                    ui.add_space(14.0);
                    ui.label(RichText::new(tr(i18n::INHERITED_HEADERS)).strong());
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
            Section::Vars => {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.response_vars, false, tr(i18n::PRE_REQUEST_VARS));
                    ui.selectable_value(
                        &mut self.response_vars,
                        true,
                        tr(i18n::POST_RESPONSE_VARS),
                    );
                });
                ui.add_space(6.0);
                if self.response_vars {
                    fields::response_vars(ui, &format!("rvars{key}"), &mut r.response_vars);
                } else {
                    fields::variables(ui, &format!("vars{key}"), &mut r.vars, cx.names, None);
                }
            }
            Section::Script => {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.after_script, false, tr(i18n::PRE_REQUEST));
                    ui.selectable_value(&mut self.after_script, true, tr(i18n::POST_RESPONSE));
                });
                ui.add_space(6.0);
                let text = if self.after_script {
                    &mut r.scripts.after
                } else {
                    &mut r.scripts.before
                };
                fields::code(
                    ui,
                    &format!("script{key}{}", self.after_script),
                    text,
                    Lang::Js,
                    18,
                    None,
                );
                ui.label(RichText::new(tr(i18n::SCRIPT_HELP)).small().color(p.muted));
            }
            Section::Assert => {
                fields::assertions(ui, &format!("assert{key}"), &mut r.assertions, cx.names);
            }
            Section::Tests => {
                fields::code(
                    ui,
                    &format!("tests{key}"),
                    &mut r.scripts.tests,
                    Lang::Js,
                    18,
                    None,
                );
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
        ui.label(RichText::new(tr(i18n::QUERY)).strong());
        fields::code(
            ui,
            &format!("gql{key}"),
            query,
            Lang::Graphql,
            12,
            Some(cx.names),
        );
        ui.add_space(8.0);
        ui.label(RichText::new(tr(i18n::VARIABLES)).strong());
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
        ComboBox::from_id_salt(("body-mode", key))
            .selected_text(mode_label(mode))
            .show_ui(ui, |ui| {
                for m in BodyMode::HTTP {
                    if ui.selectable_label(mode == m, mode_label(m)).clicked() && mode != m {
                        r.body = convert_body(&r.body, m);
                    }
                }
            });
        if let Some(text) = match &mut r.body {
            Body::Json(t) => Some(t),
            _ => None,
        } && ui.button(tr(i18n::PRETTIFY)).clicked()
            && let Ok(value) = serde_json::from_str::<serde_json::Value>(text)
            && let Ok(pretty) = serde_json::to_string_pretty(&value)
        {
            *text = pretty;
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
                    if crate::widgets::icons::icon_button(
                        ui,
                        &crate::widgets::icons::TRASH,
                        tr(i18n::DELETE),
                    )
                    .clicked()
                    {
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
            if ui.button(format!("+ {}", tr(i18n::PICK_FILE))).clicked() {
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

/// Another kind of body, keeping the text when both kinds have one.
pub fn convert_body(body: &Body, to: BodyMode) -> Body {
    let text = body.raw().unwrap_or_default().to_owned();
    match to {
        BodyMode::None => Body::None,
        BodyMode::Json => Body::Json(text),
        BodyMode::Text => Body::Text(text),
        BodyMode::Xml => Body::Xml(text),
        BodyMode::Sparql => Body::Sparql(text),
        BodyMode::FormUrlEncoded => Body::FormUrlEncoded(Vec::new()),
        BodyMode::Multipart => Body::Multipart(Vec::new()),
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
    let s = &mut r.settings;
    egui::Grid::new("request-settings")
        .num_columns(2)
        .spacing([16.0, 10.0])
        .show(ui, |ui| {
            ui.label(tr(i18n::ENCODE_URL));
            ui.checkbox(&mut s.encode_url, tr(i18n::ENCODE_URL_HELP));
            ui.end_row();
            ui.label(tr(i18n::TIMEOUT));
            ui.horizontal(|ui| {
                let mut inherit = matches!(s.timeout, Setting::Inherit);
                if ui.checkbox(&mut inherit, tr(i18n::USE_DEFAULT)).changed() {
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
            ui.label(tr(i18n::REDIRECTS));
            ui.horizontal(|ui| {
                ui.checkbox(&mut s.follow_redirects, tr(i18n::FOLLOW_REDIRECTS));
                ui.add_enabled(
                    s.follow_redirects,
                    egui::DragValue::new(&mut s.max_redirects)
                        .range(0..=100)
                        .prefix(format!("{} ", tr(i18n::MAX))),
                );
            });
            ui.end_row();
            ui.label("");
            ui.checkbox(&mut s.forward_auth, tr(i18n::FORWARD_AUTH));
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
    let _ = Layout::left_to_right(Align::Center);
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
            p
        })
        .collect();
    params.extend(disabled);
    for name in path_names(&r.url) {
        let value = old_path
            .iter()
            .find(|p| p.name == name)
            .map(|p| p.value.clone())
            .unwrap_or_default();
        params.push(Param {
            name,
            value,
            kind: ParamKind::Path,
            enabled: true,
            description: String::new(),
        });
    }
    r.params = params;
}

/// The query table changed: the URL takes the enabled parameters.
pub fn sync_to_url(r: &mut Request) {
    let (base, fragment) = match r.url.split_once('#') {
        Some((b, f)) => (b.to_owned(), Some(f.to_owned())),
        None => (r.url.clone(), None),
    };
    let base = base.split('?').next().unwrap_or_default().to_owned();
    let query: Vec<String> = r
        .params
        .iter()
        .filter(|p| p.kind == ParamKind::Query && p.enabled && !p.name.is_empty())
        .map(|p| {
            if p.value.is_empty() {
                p.name.clone()
            } else {
                format!("{}={}", p.name, p.value)
            }
        })
        .collect();
    let mut url = base;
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
        assert_eq!(r.url, "{{base}}/users/:id/posts(:post)?q=a b");
        // The disabled one stays in the table when the URL changes again.
        r.url.push_str("&n=1");
        sync_from_url(&mut r);
        assert!(r.params.iter().any(|p| p.name == "page" && !p.enabled));
        assert!(path_names("http://localhost:8080/a").is_empty());
    }
}
