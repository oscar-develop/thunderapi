//! The editing pieces shared by requests, folders and the collection: tables of names and
//! values, text with `{{variables}}` in colour, the code editor and the authentication form.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use eframe::egui::{
    self, Color32, FontId, Galley, Response, RichText, TextBuffer, TextEdit, TextFormat, Ui,
    text::LayoutJob,
};
use thunderapi_collection::{
    Assertion, Auth, FieldKind, KeyValue, MultipartField, OPERATORS, Param, ParamKind, ResponseVar,
    Variable,
};

use crate::highlight::{self, Tok};
use crate::i18n::{self, tr};
use crate::theme::{self, Palette, palette};
use crate::widgets::choice::Choice;
use crate::widgets::controls;
use crate::widgets::icons::{self, icon_button};

/// The variables that exist where the text is used, to paint `{{name}}` green or red.
#[derive(Clone, Debug, Default)]
pub struct Names {
    pub known: HashSet<String>,
}

impl Names {
    pub fn knows(&self, name: &str) -> bool {
        let name = name.trim();
        name.starts_with('$') || name.starts_with("process.env.") || self.known.contains(name)
    }
}

/// Paints `{{name}}` in a line of text.
fn var_job(text: &str, names: &Names, p: &Palette, font: FontId, wrap: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap;
    let plain = TextFormat::simple(font.clone(), p.ink);
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let Some(len) = rest[start..].find("}}") else {
            break;
        };
        let end = start + len + 2;
        job.append(&rest[..start], 0.0, plain.clone());
        let name = &rest[start + 2..end - 2];
        let color = if names.knows(name) { p.ok } else { p.error };
        job.append(
            &rest[start..end],
            0.0,
            TextFormat::simple(font.clone(), color),
        );
        rest = &rest[end..];
    }
    job.append(rest, 0.0, plain);
    job
}

/// A one-line field where `{{variables}}` are painted by whether they exist.
pub fn var_line(ui: &mut Ui, text: &mut String, names: &Names, hint: &str, width: f32) -> Response {
    let p = palette(ui);
    let font = theme::mono();
    // One line, however narrow the field is: it scrolls sideways.
    let mut layouter = |ui: &Ui, buf: &dyn TextBuffer, _wrap: f32| -> Arc<Galley> {
        let job = var_job(buf.as_str(), names, p, font.clone(), f32::INFINITY);
        ui.fonts_mut(|f| f.layout_job(job))
    };
    ui.add(
        TextEdit::singleline(text)
            .font(theme::mono())
            .align(eframe::egui::Align2::LEFT_CENTER)
            .hint_text(hint)
            .desired_width(width)
            .layouter(&mut layouter),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    Json,
    Js,
    Xml,
    Graphql,
    Text,
}

impl Lang {
    fn file(self) -> Option<&'static str> {
        match self {
            Lang::Json => Some("x.json"),
            Lang::Js => Some("x.js"),
            Lang::Xml => Some("x.xml"),
            Lang::Graphql => Some("x.graphql"),
            Lang::Text => None,
        }
    }
}

/// Spans of a text by its hash and grammar.
type SpanCache = HashMap<(u64, Lang), Arc<Vec<highlight::LineSpans>>>;

thread_local! {
    /// The colours of the last texts painted, by their hash: a grammar on every frame of a big
    /// body would be slow.
    static SPANS: std::cell::RefCell<SpanCache> =
        std::cell::RefCell::new(HashMap::new());
}

fn spans(text: &str, lang: Lang) -> Option<Arc<Vec<highlight::LineSpans>>> {
    use std::hash::{Hash, Hasher};
    let file = lang.file()?;
    if text.len() > 2 * 1024 * 1024 {
        return None;
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    let key = (h.finish(), lang);
    if let Some(found) = SPANS.with(|s| s.borrow().get(&key).cloned()) {
        return Some(found);
    }
    let lines: Vec<&str> = text.split('\n').collect();
    if lines.len() > highlight::MAX_LINES {
        return None;
    }
    let computed = Arc::new(highlight::lines(file, lines)?);
    SPANS.with(|s| {
        let mut s = s.borrow_mut();
        if s.len() > 64 {
            s.clear();
        }
        s.insert(key, Arc::clone(&computed));
    });
    Some(computed)
}

pub fn tok_color(p: &Palette, tok: Tok) -> Color32 {
    match tok {
        Tok::Plain => p.ink,
        Tok::Comment => p.muted,
        Tok::String => p.string,
        Tok::Number | Tok::Constant => p.number,
        Tok::Keyword => p.special,
        Tok::Type | Tok::Function => p.key,
    }
}

/// Text with the colours of its language and `{{variables}}`.
pub fn code_job(
    text: &str,
    lang: Lang,
    names: Option<&Names>,
    p: &Palette,
    wrap: f32,
) -> LayoutJob {
    let font = theme::mono();
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap;
    let Some(spans) = spans(text, lang) else {
        return match names {
            Some(n) => var_job(text, n, p, font, wrap),
            None => LayoutJob::simple(text.to_owned(), font, p.ink, wrap),
        };
    };
    let mut offset = 0;
    for (i, line) in text.split('\n').enumerate() {
        let mut at = 0;
        let line_spans = spans.get(i).map(Vec::as_slice).unwrap_or(&[]);
        let push = |job: &mut LayoutJob, range: std::ops::Range<usize>, color: Color32| {
            if range.is_empty() {
                return;
            }
            let piece = &line[range];
            match names {
                Some(n) if piece.contains("{{") => {
                    let mut inner = var_job(piece, n, p, font.clone(), wrap);
                    for section in &mut inner.sections {
                        if section.format.color == p.ink {
                            section.format.color = color;
                        }
                    }
                    let base = job.text.len();
                    job.text.push_str(&inner.text);
                    for mut section in inner.sections {
                        section.byte_range =
                            section.byte_range.start + base..section.byte_range.end + base;
                        job.sections.push(section);
                    }
                }
                _ => job.append(piece, 0.0, TextFormat::simple(font.clone(), color)),
            }
        };
        for (range, tok) in line_spans {
            let range = range.start.min(line.len())..range.end.min(line.len());
            if range.start > at {
                push(&mut job, at..range.start, p.ink);
            }
            push(&mut job, range.clone(), tok_color(p, *tok));
            at = range.end.max(at);
        }
        push(&mut job, at..line.len(), p.ink);
        offset += line.len() + 1;
        if offset <= text.len() {
            job.append("\n", 0.0, TextFormat::simple(font.clone(), p.ink));
        }
    }
    job
}

/// A multi-line code editor with colours. Returns whether the text changed.
pub fn code(
    ui: &mut Ui,
    salt: &str,
    text: &mut String,
    lang: Lang,
    rows: usize,
    names: Option<&Names>,
) -> bool {
    let p = palette(ui);
    let mut layouter = |ui: &Ui, buf: &dyn TextBuffer, wrap: f32| -> Arc<Galley> {
        let job = code_job(buf.as_str(), lang, names, p, wrap);
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let edit = TextEdit::multiline(text)
        .id_salt(salt)
        .font(theme::mono())
        .code_editor()
        .desired_rows(rows)
        .desired_width(f32::INFINITY)
        .lock_focus(true)
        .layouter(&mut layouter);
    ui.add(edit).changed()
}

/// Read-only text with colours, selectable.
pub fn code_view(ui: &mut Ui, salt: &str, text: &str, lang: Lang, wrap: bool) {
    let p = palette(ui);
    let mut layouter = |ui: &Ui, buf: &dyn TextBuffer, width: f32| -> Arc<Galley> {
        let job = code_job(
            buf.as_str(),
            lang,
            None,
            p,
            if wrap { width } else { f32::INFINITY },
        );
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let mut shown = text;
    ui.add(
        TextEdit::multiline(&mut shown)
            .id_salt(salt)
            .font(theme::mono())
            .code_editor()
            .desired_width(f32::INFINITY)
            .frame(egui::Frame::NONE)
            .layouter(&mut layouter),
    );
}

/// What a table row action asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowAction {
    None,
    Delete(usize),
    /// A file is to be picked for the row (multipart fields).
    PickFile(usize),
}

/// Header of a table: the titles over the columns, by fractions of the width.
fn header(ui: &mut Ui, titles: &[(&str, f32)]) {
    let p = palette(ui);
    let width = ui.available_width() - 60.0;
    ui.horizontal(|ui| {
        ui.add_space(26.0);
        for (title, frac) in titles {
            ui.add_sized(
                [width * frac, 18.0],
                egui::Label::new(RichText::new(*title).small().color(p.muted)),
            );
        }
    });
}

fn delete_button(ui: &mut Ui) -> bool {
    icon_button(ui, &icons::TRASH, tr(i18n::DELETE)).clicked()
}

fn add_button(ui: &mut Ui, label: &str) -> bool {
    ui.add_space(4.0);
    controls::icon_text_button(ui, &icons::PLUS, label, false).clicked()
}

/// Headers, form fields and other name/value lists.
pub fn key_values(
    ui: &mut Ui,
    salt: &str,
    rows: &mut Vec<KeyValue>,
    names: &Names,
    add: &str,
) -> bool {
    let mut changed = false;
    let mut delete = None;
    header(ui, &[(tr(i18n::NAME), 0.35), (tr(i18n::VALUE), 0.65)]);
    let width = ui.available_width() - 60.0;
    for (i, row) in rows.iter_mut().enumerate() {
        ui.push_id((salt, i), |ui| {
            ui.horizontal(|ui| {
                changed |= controls::check(ui, &mut row.enabled, "").changed();
                changed |= var_line(ui, &mut row.name, names, tr(i18n::NAME), width * 0.35 - 6.0)
                    .changed();
                changed |= var_line(
                    ui,
                    &mut row.value,
                    names,
                    tr(i18n::VALUE),
                    width * 0.65 - 6.0,
                )
                .changed();
                if delete_button(ui) {
                    delete = Some(i);
                }
            });
        });
    }
    if let Some(i) = delete {
        rows.remove(i);
        changed = true;
    }
    if add_button(ui, add) {
        rows.push(KeyValue::new("", ""));
        changed = true;
    }
    changed
}

/// Query parameters (in step with the URL) and path parameters (`:id`).
pub fn params(ui: &mut Ui, salt: &str, rows: &mut Vec<Param>, names: &Names) -> bool {
    let p = palette(ui);
    let mut changed = false;
    let width = ui.available_width() - 60.0;
    for kind in [ParamKind::Query, ParamKind::Path] {
        let title = match kind {
            ParamKind::Query => tr(i18n::QUERY_PARAMS),
            ParamKind::Path => tr(i18n::PATH_PARAMS),
        };
        ui.label(RichText::new(title).font(theme::semibold(13.5)));
        if kind == ParamKind::Path && !rows.iter().any(|r| r.kind == ParamKind::Path) {
            ui.label(
                RichText::new(tr(i18n::PATH_PARAMS_HELP))
                    .small()
                    .color(p.muted),
            );
            continue;
        }
        header(ui, &[(tr(i18n::NAME), 0.35), (tr(i18n::VALUE), 0.65)]);
        let mut delete = None;
        for (i, row) in rows.iter_mut().enumerate().filter(|(_, r)| r.kind == kind) {
            ui.push_id((salt, i), |ui| {
                ui.horizontal(|ui| {
                    if kind == ParamKind::Query {
                        changed |= controls::check(ui, &mut row.enabled, "").changed();
                    } else {
                        ui.add_space(22.0);
                    }
                    let name_edit = ui.add_enabled_ui(kind == ParamKind::Query, |ui| {
                        var_line(ui, &mut row.name, names, tr(i18n::NAME), width * 0.35 - 6.0)
                    });
                    changed |= name_edit.inner.changed();
                    changed |= var_line(
                        ui,
                        &mut row.value,
                        names,
                        tr(i18n::VALUE),
                        width * 0.65 - 6.0,
                    )
                    .changed();
                    if kind == ParamKind::Query && delete_button(ui) {
                        delete = Some(i);
                    }
                });
            });
        }
        if let Some(i) = delete {
            rows.remove(i);
            changed = true;
        }
        if kind == ParamKind::Query && add_button(ui, tr(i18n::ADD_PARAM)) {
            rows.push(Param {
                enabled: true,
                ..Param::default()
            });
            changed = true;
        }
        ui.add_space(12.0);
    }
    changed
}

/// Variables of a request, folder, collection or environment. With `secrets`, each row has a
/// "secret" box and secret values are edited in that map (they go to the keyring).
pub fn variables(
    ui: &mut Ui,
    salt: &str,
    rows: &mut Vec<Variable>,
    names: &Names,
    mut secrets: Option<(&str, &mut HashMap<String, String>)>,
) -> bool {
    let mut changed = false;
    let mut delete = None;
    let with_secret = secrets.is_some();
    let mut titles = vec![(tr(i18n::NAME), 0.35), (tr(i18n::VALUE), 0.55)];
    if with_secret {
        titles.push((tr(i18n::SECRET), 0.1));
    }
    header(ui, &titles);
    let width = ui.available_width() - 60.0;
    let value_width = if with_secret { 0.55 } else { 0.65 };
    for (i, row) in rows.iter_mut().enumerate() {
        ui.push_id((salt, i), |ui| {
            ui.horizontal(|ui| {
                changed |= controls::check(ui, &mut row.enabled, "").changed();
                changed |= ui
                    .add(
                        TextEdit::singleline(&mut row.name)
                            .font(theme::mono())
                            .align(eframe::egui::Align2::LEFT_CENTER)
                            .hint_text(tr(i18n::NAME))
                            .desired_width(width * 0.35 - 6.0),
                    )
                    .changed();
                match (&mut secrets, row.secret) {
                    (Some((env, map)), true) => {
                        let key = crate::send::local_key(env, &row.name);
                        let value = map.entry(key).or_default();
                        changed |= ui
                            .add(
                                TextEdit::singleline(value)
                                    .password(true)
                                    .font(theme::mono())
                                    .align(eframe::egui::Align2::LEFT_CENTER)
                                    .hint_text(tr(i18n::SECRET_HINT))
                                    .desired_width(width * value_width - 6.0),
                            )
                            .changed();
                    }
                    _ => {
                        changed |= var_line(
                            ui,
                            &mut row.value,
                            names,
                            tr(i18n::VALUE),
                            width * value_width - 6.0,
                        )
                        .changed();
                    }
                }
                if let Some((env, map)) = &mut secrets {
                    let was = row.secret;
                    if controls::check(ui, &mut row.secret, "")
                        .on_hover_text(tr(i18n::SECRET_HELP))
                        .changed()
                    {
                        changed = true;
                        let key = crate::send::local_key(env, &row.name);
                        // The value moves between the file and the keyring.
                        if row.secret && !was {
                            map.insert(key, std::mem::take(&mut row.value));
                        } else if !row.secret && was {
                            row.value = map.remove(&key).unwrap_or_default();
                        }
                    }
                }
                if delete_button(ui) {
                    delete = Some(i);
                }
            });
        });
    }
    if let Some(i) = delete {
        rows.remove(i);
        changed = true;
    }
    if add_button(ui, tr(i18n::ADD_VARIABLE)) {
        rows.push(Variable::new("", ""));
        changed = true;
    }
    changed
}

pub fn response_vars(ui: &mut Ui, salt: &str, rows: &mut Vec<ResponseVar>) -> bool {
    let p = palette(ui);
    let mut changed = false;
    let mut delete = None;
    ui.label(
        RichText::new(tr(i18n::RESPONSE_VARS_HELP))
            .small()
            .color(p.muted),
    );
    header(ui, &[(tr(i18n::NAME), 0.35), (tr(i18n::EXPRESSION), 0.65)]);
    let width = ui.available_width() - 60.0;
    for (i, row) in rows.iter_mut().enumerate() {
        ui.push_id((salt, i), |ui| {
            ui.horizontal(|ui| {
                changed |= controls::check(ui, &mut row.enabled, "").changed();
                changed |= ui
                    .add(
                        TextEdit::singleline(&mut row.name)
                            .font(theme::mono())
                            .align(eframe::egui::Align2::LEFT_CENTER)
                            .desired_width(width * 0.35 - 6.0),
                    )
                    .changed();
                changed |= ui
                    .add(
                        TextEdit::singleline(&mut row.expression)
                            .font(theme::mono())
                            .align(eframe::egui::Align2::LEFT_CENTER)
                            .hint_text("res.body.token")
                            .desired_width(width * 0.65 - 6.0),
                    )
                    .changed();
                if delete_button(ui) {
                    delete = Some(i);
                }
            });
        });
    }
    if let Some(i) = delete {
        rows.remove(i);
        changed = true;
    }
    if add_button(ui, tr(i18n::ADD_VARIABLE)) {
        rows.push(ResponseVar {
            enabled: true,
            scope: "runtime".into(),
            ..ResponseVar::default()
        });
        changed = true;
    }
    changed
}

pub fn assertions(ui: &mut Ui, salt: &str, rows: &mut Vec<Assertion>, names: &Names) -> bool {
    let mut changed = false;
    let mut delete = None;
    header(
        ui,
        &[
            (tr(i18n::EXPRESSION), 0.4),
            (tr(i18n::OPERATOR), 0.2),
            (tr(i18n::VALUE), 0.4),
        ],
    );
    let width = ui.available_width() - 60.0;
    for (i, row) in rows.iter_mut().enumerate() {
        ui.push_id((salt, i), |ui| {
            ui.horizontal(|ui| {
                changed |= controls::check(ui, &mut row.enabled, "").changed();
                changed |= ui
                    .add(
                        TextEdit::singleline(&mut row.expression)
                            .font(theme::mono())
                            .align(eframe::egui::Align2::LEFT_CENTER)
                            .hint_text("res.status")
                            .desired_width(width * 0.4 - 6.0),
                    )
                    .changed();
                let operators: Vec<(String, &str)> =
                    OPERATORS.iter().map(|op| ((*op).to_owned(), *op)).collect();
                changed |= controls::select(
                    ui,
                    "op",
                    Some(width * 0.2 - 6.0),
                    &mut row.operator,
                    &operators,
                )
                .changed();
                let unary = matches!(
                    row.operator.as_str(),
                    "isEmpty"
                        | "isNotEmpty"
                        | "isNull"
                        | "isUndefined"
                        | "isDefined"
                        | "isTruthy"
                        | "isFalsy"
                        | "isJson"
                        | "isNumber"
                        | "isString"
                        | "isBoolean"
                        | "isArray"
                );
                if unary {
                    ui.add_space(width * 0.4 - 2.0);
                } else {
                    changed |=
                        var_line(ui, &mut row.value, names, "200", width * 0.4 - 6.0).changed();
                }
                if delete_button(ui) {
                    delete = Some(i);
                }
            });
        });
    }
    if let Some(i) = delete {
        rows.remove(i);
        changed = true;
    }
    if add_button(ui, tr(i18n::ADD_ASSERTION)) {
        rows.push(Assertion {
            expression: "res.status".into(),
            operator: "eq".into(),
            value: "200".into(),
            enabled: true,
            description: String::new(),
        });
        changed = true;
    }
    changed
}

pub fn multipart(
    ui: &mut Ui,
    salt: &str,
    rows: &mut Vec<MultipartField>,
    names: &Names,
) -> (bool, RowAction) {
    let mut changed = false;
    let mut action = RowAction::None;
    header(
        ui,
        &[
            (tr(i18n::NAME), 0.3),
            (tr(i18n::VALUE), 0.55),
            (tr(i18n::KIND), 0.15),
        ],
    );
    let width = ui.available_width() - 60.0;
    for (i, row) in rows.iter_mut().enumerate() {
        ui.push_id((salt, i), |ui| {
            ui.horizontal(|ui| {
                changed |= controls::check(ui, &mut row.enabled, "").changed();
                changed |=
                    var_line(ui, &mut row.name, names, tr(i18n::NAME), width * 0.3 - 6.0).changed();
                if row.kind == FieldKind::File {
                    let shown = if row.files.is_empty() {
                        tr(i18n::NO_FILE).to_owned()
                    } else {
                        row.files.join(", ")
                    };
                    if ui
                        .add_sized(
                            [width * 0.55 - 6.0, theme::CONTROL],
                            egui::Button::new(shown).truncate(),
                        )
                        .on_hover_text(tr(i18n::PICK_FILE))
                        .clicked()
                    {
                        action = RowAction::PickFile(i);
                    }
                } else {
                    changed |= var_line(
                        ui,
                        &mut row.value,
                        names,
                        tr(i18n::VALUE),
                        width * 0.55 - 6.0,
                    )
                    .changed();
                }
                let kinds = [
                    (FieldKind::Text, tr(i18n::TEXT)),
                    (FieldKind::File, tr(i18n::FILE)),
                ];
                changed |=
                    controls::select(ui, "kind", Some(width * 0.15 - 6.0), &mut row.kind, &kinds)
                        .changed();
                if delete_button(ui) {
                    action = RowAction::Delete(i);
                }
            });
        });
    }
    if let RowAction::Delete(i) = action {
        rows.remove(i);
        changed = true;
        action = RowAction::None;
    }
    if add_button(ui, tr(i18n::ADD_FIELD)) {
        rows.push(MultipartField {
            enabled: true,
            ..MultipartField::default()
        });
        changed = true;
    }
    (changed, action)
}

/// Authentication modes, with the name OpenCollection gives them.
pub const AUTH_MODES: &[(&str, &str)] = &[
    ("inherit", ""),
    ("none", ""),
    ("basic", "Basic Auth"),
    ("bearer", "Bearer Token"),
    ("digest", "Digest Auth"),
    ("apikey", "API Key"),
    ("oauth2", "OAuth 2.0"),
    ("oauth1", "OAuth 1.0"),
    ("awsv4", "AWS Sig v4"),
    ("wsse", "WSSE"),
    ("ntlm", "NTLM"),
    ("akamai-edgegrid", "Akamai EdgeGrid"),
];

pub fn auth_label(kind: &str) -> String {
    match kind {
        "inherit" => tr(i18n::INHERIT).to_owned(),
        "none" => tr(i18n::NO_AUTH).to_owned(),
        other => AUTH_MODES
            .iter()
            .find(|(k, _)| *k == other)
            .map_or_else(|| other.to_owned(), |(_, l)| (*l).to_owned()),
    }
}

/// What the authentication form asks the request tab to do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AuthOut {
    pub changed: bool,
    pub get_token: bool,
    pub forget_token: bool,
}

/// One labelled field of the authentication form.
fn auth_field(
    ui: &mut Ui,
    auth: &mut Auth,
    path: &str,
    label: &str,
    names: &Names,
    secret: bool,
) -> bool {
    let mut value = auth.field(path);
    let mut changed = false;
    ui.label(RichText::new(label).color(palette(ui).muted));
    let width = ui.available_width().min(560.0);
    let response = if secret && !value.contains("{{") {
        ui.add(
            TextEdit::singleline(&mut value)
                .password(true)
                .font(theme::mono())
                .align(eframe::egui::Align2::LEFT_CENTER)
                .desired_width(width),
        )
    } else {
        var_line(ui, &mut value, names, "", width)
    };
    if response.changed() {
        auth.set_field(path, &value);
        changed = true;
    }
    ui.end_row();
    changed
}

fn auth_choice(
    ui: &mut Ui,
    auth: &mut Auth,
    path: &str,
    label: &str,
    options: &[(&str, &str)],
) -> bool {
    let current = auth.field(path);
    let mut changed = false;
    ui.label(RichText::new(label).color(palette(ui).muted));
    let names: Vec<&str> = options.iter().map(|(_, name)| *name).collect();
    let at = options.iter().position(|(k, _)| *k == current);
    // A value the form doesn't know is shown as it is.
    let shown = at.map_or(current.as_str(), |i| names[i]);
    let (_, picked) = Choice::new(path, shown).search(false).show(ui, &names, at);
    if let Some((key, _)) = picked.and_then(|i| options.get(i)) {
        auth.set_field(path, key);
        changed = true;
    }
    ui.end_row();
    changed
}

fn auth_flag(ui: &mut Ui, auth: &mut Auth, path: &str, label: &str, default: bool) -> bool {
    let mut on = auth.flag(path).unwrap_or(default);
    ui.label("");
    let changed = controls::check(ui, &mut on, label).changed();
    if changed {
        auth.set_flag(path, Some(on));
    }
    ui.end_row();
    changed
}

/// The authentication form. `inherited` describes what `inherit` resolves to.
pub fn auth(
    ui: &mut Ui,
    auth: &mut Auth,
    allow_inherit: bool,
    inherited: Option<&str>,
    names: &Names,
    token: Option<&str>,
) -> AuthOut {
    let p = palette(ui);
    let mut out = AuthOut::default();
    let kind = auth.kind();
    ui.horizontal(|ui| {
        ui.label(tr(i18n::AUTH_MODE));
        let modes: Vec<&str> = AUTH_MODES
            .iter()
            .map(|(mode, _)| *mode)
            .filter(|mode| allow_inherit || *mode != "inherit")
            .collect();
        let labels: Vec<String> = modes.iter().map(|mode| auth_label(mode)).collect();
        let at = modes.iter().position(|mode| *mode == kind);
        let (_, picked) = Choice::new("auth-mode", auth_label(&kind)).show(ui, &labels, at);
        if let Some(mode) = picked.map(|i| modes[i])
            && mode != kind
        {
            *auth = Auth::new(mode);
            out.changed = true;
        }
    });
    ui.add_space(10.0);
    let kind = auth.kind();
    match kind.as_str() {
        "inherit" => {
            ui.label(RichText::new(inherited.unwrap_or(tr(i18n::INHERIT_HELP))).color(p.muted));
            return out;
        }
        "none" => {
            ui.label(RichText::new(tr(i18n::NO_AUTH_HELP)).color(p.muted));
            return out;
        }
        "ntlm" | "akamai-edgegrid" => {
            ui.label(RichText::new(tr(i18n::AUTH_UNSUPPORTED)).color(p.error));
        }
        _ => {}
    }
    let g = |ui: &mut Ui, add: &mut dyn FnMut(&mut Ui) -> bool| -> bool {
        egui::Grid::new("auth-grid")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| add(ui))
            .inner
    };
    let u = tr(i18n::USERNAME);
    let pw = tr(i18n::PASSWORD);
    out.changed |= match kind.as_str() {
        "basic" | "digest" | "wsse" | "ntlm" => g(ui, &mut |ui| {
            let mut c = auth_field(ui, auth, "username", u, names, false);
            c |= auth_field(ui, auth, "password", pw, names, true);
            if kind == "ntlm" {
                c |= auth_field(ui, auth, "domain", tr(i18n::DOMAIN), names, false);
            }
            c
        }),
        "bearer" => g(ui, &mut |ui| {
            auth_field(ui, auth, "token", "Token", names, true)
        }),
        "apikey" => g(ui, &mut |ui| {
            let mut c = auth_field(ui, auth, "key", tr(i18n::KEY), names, false);
            c |= auth_field(ui, auth, "value", tr(i18n::VALUE), names, true);
            c |= auth_choice(
                ui,
                auth,
                "placement",
                tr(i18n::ADD_TO),
                &[("header", "Header"), ("query", "Query params")],
            );
            c
        }),
        "awsv4" => g(ui, &mut |ui| {
            let mut c = false;
            for (path, label, secret) in [
                ("accessKeyId", "Access Key ID", false),
                ("secretAccessKey", "Secret Access Key", true),
                ("sessionToken", "Session Token", true),
                ("service", "Service", false),
                ("region", "Region", false),
                ("profileName", "Profile", false),
            ] {
                c |= auth_field(ui, auth, path, label, names, secret);
            }
            c
        }),
        "oauth1" => g(ui, &mut |ui| {
            let mut c = false;
            for (path, label, secret) in [
                ("consumerKey", "Consumer Key", false),
                ("consumerSecret", "Consumer Secret", true),
                ("accessToken", "Access Token", true),
                ("accessTokenSecret", "Token Secret", true),
                ("callbackUrl", "Callback URL", false),
                ("verifier", "Verifier", false),
                ("realm", "Realm", false),
                ("nonce", "Nonce", false),
                ("timestamp", "Timestamp", false),
                ("version", "Version", false),
            ] {
                c |= auth_field(ui, auth, path, label, names, secret);
            }
            c |= auth_choice(
                ui,
                auth,
                "signatureMethod",
                tr(i18n::SIGNATURE),
                &[
                    ("HMAC-SHA1", "HMAC-SHA1"),
                    ("HMAC-SHA256", "HMAC-SHA256"),
                    ("HMAC-SHA512", "HMAC-SHA512"),
                    ("PLAINTEXT", "PLAINTEXT"),
                ],
            );
            c |= auth_choice(
                ui,
                auth,
                "placement",
                tr(i18n::ADD_TO),
                &[
                    ("header", "Header"),
                    ("query", "Query params"),
                    ("body", "Body"),
                ],
            );
            c |= auth_flag(ui, auth, "includeBodyHash", tr(i18n::BODY_HASH), false);
            c
        }),
        "oauth2" => oauth2(ui, auth, names, token, &mut out),
        _ => false,
    };
    out
}

fn oauth2(
    ui: &mut Ui,
    auth: &mut Auth,
    names: &Names,
    token: Option<&str>,
    out: &mut AuthOut,
) -> bool {
    let p = palette(ui);
    let flow = auth.field("flow");
    let mut changed = egui::Grid::new("oauth2-grid")
        .num_columns(2)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            let mut c = auth_choice(
                ui,
                auth,
                "flow",
                tr(i18n::GRANT_TYPE),
                &[
                    ("authorization_code", "Authorization Code"),
                    ("client_credentials", "Client Credentials"),
                    ("password", "Password Credentials"),
                    ("implicit", "Implicit"),
                ],
            );
            let browser = matches!(flow.as_str(), "authorization_code" | "implicit");
            if browser {
                c |= auth_field(
                    ui,
                    auth,
                    "authorizationUrl",
                    "Authorization URL",
                    names,
                    false,
                );
                c |= auth_field(ui, auth, "callbackUrl", "Callback URL", names, false);
            }
            if flow != "implicit" {
                c |= auth_field(ui, auth, "accessTokenUrl", "Access Token URL", names, false);
            }
            c |= auth_field(ui, auth, "credentials.clientId", "Client ID", names, false);
            if flow != "implicit" {
                c |= auth_field(
                    ui,
                    auth,
                    "credentials.clientSecret",
                    "Client Secret",
                    names,
                    true,
                );
                c |= auth_choice(
                    ui,
                    auth,
                    "credentials.placement",
                    tr(i18n::SEND_CREDENTIALS),
                    &[
                        ("body", tr(i18n::IN_BODY)),
                        ("basic_auth_header", tr(i18n::AS_BASIC)),
                    ],
                );
            }
            if flow == "password" {
                c |= auth_field(
                    ui,
                    auth,
                    "resourceOwner.username",
                    tr(i18n::USERNAME),
                    names,
                    false,
                );
                c |= auth_field(
                    ui,
                    auth,
                    "resourceOwner.password",
                    tr(i18n::PASSWORD),
                    names,
                    true,
                );
            }
            c |= auth_field(ui, auth, "scope", "Scope", names, false);
            if browser {
                c |= auth_field(ui, auth, "state", "State", names, false);
            }
            if flow == "authorization_code" {
                let mut pkce = auth.flag("pkce.disabled") != Some(true)
                    && !auth.field("pkce.method").is_empty();
                ui.label("");
                if controls::check(ui, &mut pkce, "PKCE").changed() {
                    if pkce {
                        auth.set_field("pkce.method", "S256");
                        auth.set_flag("pkce.disabled", None);
                    } else {
                        auth.set_value("pkce", None);
                    }
                    c = true;
                }
                ui.end_row();
            }
            c |= auth_field(ui, auth, "refreshTokenUrl", "Refresh URL", names, false);
            c |= auth_field(ui, auth, "tokenConfig.id", tr(i18n::TOKEN_ID), names, false);
            c |= auth_field(
                ui,
                auth,
                "tokenConfig.placement.header",
                tr(i18n::TOKEN_PREFIX),
                names,
                false,
            );
            c |= auth_flag(
                ui,
                auth,
                "settings.autoFetchToken",
                tr(i18n::AUTO_FETCH_TOKEN),
                true,
            );
            c |= auth_flag(
                ui,
                auth,
                "settings.autoRefreshToken",
                tr(i18n::AUTO_REFRESH_TOKEN),
                true,
            );
            c
        })
        .inner;
    ui.add_space(12.0);
    ui.separator();
    ui.add_space(6.0);
    ui.label(RichText::new(tr(i18n::TOKEN)).font(theme::semibold(13.5)));
    match token {
        Some(t) => {
            ui.label(RichText::new(t).monospace().small());
        }
        None => {
            ui.label(RichText::new(tr(i18n::NO_TOKEN)).color(p.muted));
        }
    }
    ui.horizontal(|ui| {
        if ui
            .add(theme::primary_button(ui, tr(i18n::GET_TOKEN)))
            .clicked()
        {
            out.get_token = true;
        }
        if token.is_some() && ui.button(tr(i18n::FORGET_TOKEN)).clicked() {
            out.forget_token = true;
        }
    });
    ui.label(RichText::new(tr(i18n::TOKEN_MEMORY)).small().color(p.muted));
    changed |= false;
    changed
}
