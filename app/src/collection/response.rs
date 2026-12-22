//! The response of a request: status, time and size, the body (pretty or raw, with a search and
//! a JSONPath filter), the headers, the cookies, the timeline and the results of tests and
//! assertions.

use std::ops::Range;
use std::time::Duration;

use eframe::egui::{self, Align, Key, Layout, Modifiers, RichText, TextEdit, Ui};
use serde_json::Value as Json;
use thunderapi_compare::path::Pattern;
use thunderapi_core::search::find_all;
use thunderapi_engine::exec::Outcome;
use thunderapi_engine::http::{self, SseEvent};
use thunderapi_engine::pretty;

use super::fields::{self, Found, Lang};
use super::request::Act;
use crate::i18n::{self, tr};
use crate::theme::{self, Palette, palette};
use crate::widgets::controls;
use crate::widgets::icons::{self, icon_button};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Body,
    Headers,
    Cookies,
    Timeline,
    Tests,
}

/// Over this, or with a longer line, a text is shown as lines that are laid out only when they
/// are in sight.
const BIG: usize = 256 * 1024;
const LONG_LINE: usize = 20_000;
/// Places marked by a search.
const MOST_HITS: usize = 5000;
/// Events of a stream drawn at once.
const EVENTS_SHOWN: usize = 500;

/// How the body is shown.
enum Kind {
    Text,
    /// A long text, as lines.
    Lines(Vec<Range<usize>>),
    Picture,
    Binary,
    Events(Vec<SseEvent>),
}

/// The body ready to be drawn: made once for each response, not on every frame.
struct Shown {
    raw: bool,
    filter: String,
    text: String,
    lang: Lang,
    kind: Kind,
    /// Why the filter gives nothing.
    problem: Option<String>,
}

#[derive(Default)]
struct Find {
    open: bool,
    focus: bool,
    query: String,
    /// A JSONPath: only what it points at is shown.
    filter: String,
    /// What the hits are of.
    searched: Option<String>,
    hits: Vec<Range<usize>>,
    current: usize,
    jump: bool,
}

#[derive(Default)]
pub struct ResponseView {
    pub tab: Tab,
    pub raw: bool,
    shown: Option<Shown>,
    find: Find,
    /// The picture of an image body, decoded once.
    picture: Option<Result<egui::TextureHandle, String>>,
}

pub fn status_color(p: &Palette, status: u16) -> egui::Color32 {
    match status {
        200..=299 => p.ok,
        300..=399 => p.key,
        400..=499 => p.number,
        _ => p.error,
    }
}

pub fn size_text(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / 1024.0 / 1024.0)
    }
}

pub fn time_text(d: Duration) -> String {
    let ms = d.as_millis();
    if ms < 1000 {
        format!("{ms} ms")
    } else {
        format!("{:.2} s", d.as_secs_f64())
    }
}

/// The body as text, after `res.setBody` if a script changed it.
pub fn body_text(outcome: &Outcome) -> String {
    match (&outcome.body_override, &outcome.response) {
        (Some(Json::String(s)), _) => s.clone(),
        (Some(other), _) => serde_json::to_string_pretty(other).unwrap_or_default(),
        (None, Some(r)) => r.text(),
        (None, None) => String::new(),
    }
}

fn language(content_type: &str, text: &str) -> Lang {
    let ct = content_type.to_ascii_lowercase();
    let start = text.trim_start();
    if ct.contains("json")
        || ((start.starts_with('{') || start.starts_with('[')) && !ct.contains("html"))
    {
        Lang::Json
    } else if ct.contains("xml") || ct.contains("html") || start.starts_with('<') {
        Lang::Xml
    } else if ct.contains("javascript") {
        Lang::Js
    } else {
        Lang::Text
    }
}

/// The answer to a JSONPath: the value it points at, or the list of them.
fn filtered(text: &str, filter: &str) -> Result<String, String> {
    let pattern = Pattern::parse(filter).map_err(|e| e.to_string())?;
    let value: Json = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let found = pattern.select(&value);
    let shown = match found[..] {
        [] => return Err(tr(i18n::FILTER_NOTHING).to_owned()),
        [one] if pattern.single() => serde_json::to_string_pretty(one),
        _ => serde_json::to_string_pretty(&found),
    };
    shown.map_err(|e| e.to_string())
}

fn prepare(outcome: &Outcome, raw: bool, filter: &str, pretty_limit: usize) -> Shown {
    let mut shown = Shown {
        raw,
        filter: filter.to_owned(),
        text: String::new(),
        lang: Lang::Text,
        kind: Kind::Text,
        problem: None,
    };
    let Some(r) = &outcome.response else {
        return shown;
    };
    let ct = r.content_type();
    let changed = outcome.body_override.is_some();
    if !raw && !changed && ct.starts_with("image/") && !ct.contains("svg") {
        shown.kind = Kind::Picture;
        return shown;
    }
    if !changed && r.is_binary() {
        shown.kind = Kind::Binary;
        shown.text = hex(&r.body);
        return shown;
    }
    shown.text = body_text(outcome);
    if !raw && ct.starts_with("text/event-stream") {
        shown.kind = Kind::Events(http::sse_events(&shown.text, true));
        return shown;
    }
    if !raw {
        shown.lang = language(&ct, &shown.text);
        if shown.lang == Lang::Json && !filter.trim().is_empty() {
            match filtered(&shown.text, filter) {
                Ok(text) => shown.text = text,
                Err(e) => shown.problem = Some(e),
            }
        } else if shown.text.len() <= pretty_limit {
            let better = match shown.lang {
                Lang::Json => pretty::json(&shown.text),
                Lang::Xml if ct.contains("xml") => pretty::xml(&shown.text),
                _ => None,
            };
            shown.text = better.unwrap_or(shown.text);
        }
    }
    if shown.text.len() > BIG || shown.text.split('\n').any(|l| l.len() > LONG_LINE) {
        shown.kind = Kind::Lines(fields::split_lines(&shown.text));
    }
    shown
}

/// The first bytes of a body that isn't text, as a hexadecimal dump.
fn hex(body: &[u8]) -> String {
    let mut out = String::new();
    for (i, line) in body.chunks(16).take(16).enumerate() {
        let bytes: Vec<String> = line.iter().map(|b| format!("{b:02x}")).collect();
        let text: String = line
            .iter()
            .map(|b| match b {
                0x20..=0x7e => *b as char,
                _ => '.',
            })
            .collect();
        out.push_str(&format!(
            "{:04x}  {:<47}  {text}\n",
            i * 16,
            bytes.join(" ")
        ));
    }
    out
}

/// The file name a body is saved with: the one the server says, or the end of the address.
pub fn file_name(outcome: &Outcome) -> String {
    let Some(r) = &outcome.response else {
        return "response.txt".into();
    };
    let clean = |name: &str| {
        let name: String = name
            .chars()
            .filter(|c| !c.is_control() && !"\\/:*?\"<>|".contains(*c))
            .take(120)
            .collect();
        let name = name.trim_matches(['.', ' ']).to_owned();
        (!name.is_empty()).then_some(name)
    };
    let given = r
        .header("content-disposition")
        .and_then(|d| {
            d.split(';')
                .find_map(|p| p.trim().strip_prefix("filename="))
        })
        .and_then(|name| clean(name.trim_matches('"')));
    if let Some(name) = given {
        return name;
    }
    let ct = r.content_type();
    let ct = ct.split(';').next().unwrap_or_default().trim();
    let extension = match ct {
        "text/plain" | "" => "txt",
        "image/jpeg" => "jpg",
        "image/svg+xml" => "svg",
        "application/octet-stream" => "bin",
        "text/javascript" | "application/javascript" => "js",
        "application/gzip" => "gz",
        other if other.ends_with("json") => "json",
        other if other.ends_with("xml") => "xml",
        other => other
            .rsplit('/')
            .next()
            .filter(|e| e.len() <= 5 && e.chars().all(|c| c.is_ascii_alphanumeric()))
            .unwrap_or("bin"),
    };
    let path = r.url.split(['?', '#']).next().unwrap_or_default();
    let path = path.split_once("://").map_or(path, |(_, rest)| rest);
    let last = path
        .split_once('/')
        .and_then(|(_, p)| p.trim_end_matches('/').rsplit('/').next())
        .and_then(clean);
    match last {
        Some(name) if name.contains('.') => name,
        Some(name) => format!("{name}.{extension}"),
        None => format!("response.{extension}"),
    }
}

impl ResponseView {
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        outcome: Option<&Outcome>,
        running: Option<(Duration, &http::Live)>,
        wrap: bool,
        pretty_limit: usize,
        acts: &mut Vec<Act>,
    ) {
        let p = palette(ui);
        if let Some((elapsed, live)) = running {
            progress(ui, elapsed, live, acts);
            return;
        }
        let Some(outcome) = outcome else {
            ui.vertical_centered(|ui| {
                ui.add_space(50.0);
                ui.label(RichText::new(tr(i18n::NO_RESPONSE_YET)).color(p.muted));
                ui.label(
                    RichText::new("Ctrl+Enter")
                        .small()
                        .monospace()
                        .color(p.muted),
                );
            });
            return;
        };
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            self.tab = Tab::Body;
            self.find.open = true;
            self.find.focus = true;
        }
        self.summary(ui, outcome, acts);
        ui.add_space(4.0);
        let tests = outcome.tests.len() + outcome.assertions.len();
        let failed = outcome.tests.iter().filter(|t| !t.passed).count()
            + outcome.assertions.iter().filter(|a| !a.passed).count()
            + outcome.script_errors.len();
        let headers = outcome.response.as_ref().map_or(0, |r| r.headers.len());
        let cookies = outcome
            .response
            .as_ref()
            .map_or(0, |r| http::response_cookies(r).len());
        // Wrapped: in a narrow panel the tabs go to a second line.
        ui.horizontal_wrapped(|ui| {
            for (tab, label) in [
                (Tab::Body, tr(i18n::BODY).to_owned()),
                (Tab::Headers, format!("{} {headers}", tr(i18n::HEADERS))),
                (Tab::Cookies, format!("{} {cookies}", tr(i18n::COOKIES))),
                (Tab::Timeline, tr(i18n::TIMELINE).to_owned()),
                (
                    Tab::Tests,
                    if failed > 0 {
                        format!(
                            "{} {}/{}",
                            tr(i18n::TESTS),
                            tests.saturating_sub(failed.min(tests)),
                            tests
                        )
                    } else {
                        format!("{} {tests}", tr(i18n::TESTS))
                    },
                ),
            ] {
                let color = (tab == Tab::Tests && failed > 0).then_some(p.error);
                if controls::text_tab(ui, &label, self.tab == tab, color).clicked() {
                    self.tab = tab;
                }
            }
        });
        if self.tab == Tab::Body {
            ui.horizontal(|ui| {
                controls::segmented(
                    ui,
                    "raw",
                    &mut self.raw,
                    &[(false, tr(i18n::PRETTY)), (true, tr(i18n::RAW))],
                );
                if icon_button(ui, &icons::SEARCH, tr(i18n::SEARCH_RESPONSE)).clicked() {
                    self.find.open = !self.find.open;
                    self.find.focus = self.find.open;
                }
            });
        }
        ui.separator();
        if self.tab == Tab::Body {
            self.body(ui, outcome, wrap, pretty_limit);
            return;
        }
        egui::ScrollArea::both()
            .id_salt("response-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| match self.tab {
                Tab::Body => {}
                Tab::Headers => headers_table(ui, outcome),
                Tab::Cookies => {
                    cookies_table(ui, outcome);
                    ui.add_space(10.0);
                    if ui.button(tr(i18n::ALL_COOKIES)).clicked() {
                        acts.push(Act::Cookies);
                    }
                }
                Tab::Timeline => timeline(ui, outcome),
                Tab::Tests => results(ui, outcome),
            });
    }

    fn summary(&self, ui: &mut Ui, outcome: &Outcome, acts: &mut Vec<Act>) {
        let p = palette(ui);
        let narrow = ui.available_width() < 440.0;
        let mut problem = None;
        ui.horizontal(|ui| {
            match (&outcome.response, &outcome.error) {
                (Some(r), _) => {
                    let color = status_color(p, r.status);
                    ui.label(
                        RichText::new(format!("{} {}", r.status, r.status_text))
                            .font(theme::semibold(13.5))
                            .color(color),
                    );
                    ui.label(RichText::new(time_text(r.time)).color(p.muted));
                    let mut size = size_text(r.body.len());
                    if r.truncated {
                        size.push_str(&format!(" ({})", tr(i18n::TRUNCATED)));
                    }
                    if r.stopped {
                        size.push_str(&format!(" ({})", tr(i18n::STREAM_STOPPED)));
                    }
                    ui.label(RichText::new(size).color(p.muted));
                }
                (None, Some(e)) => {
                    ui.label(
                        RichText::new(tr(i18n::REQUEST_FAILED))
                            .font(theme::semibold(13.5))
                            .color(p.error),
                    );
                    problem = Some(e);
                }
                (None, None) if outcome.skipped => {
                    ui.label(RichText::new(tr(i18n::SKIPPED)).color(p.muted));
                }
                _ => {}
            }
            if !narrow {
                self.buttons(ui, outcome, acts);
            }
        });
        if narrow {
            ui.horizontal(|ui| self.buttons(ui, outcome, acts));
        }
        if let Some(e) = problem {
            ui.add(egui::Label::new(RichText::new(e).color(p.error)).wrap());
        }
        if !outcome.missing.is_empty() {
            ui.label(
                RichText::new(format!(
                    "{} {}",
                    tr(i18n::MISSING_VARS),
                    outcome.missing.join(", ")
                ))
                .small()
                .color(p.number),
            );
        }
        for e in &outcome.script_errors {
            ui.label(
                RichText::new(format!("{}: {}", e.label, e.error))
                    .small()
                    .color(p.error),
            );
        }
    }

    fn buttons(&self, ui: &mut Ui, outcome: &Outcome, acts: &mut Vec<Act>) {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add(controls::small_button(tr(i18n::CAPTURE)))
                .on_hover_text(tr(i18n::CAPTURE_HELP))
                .clicked()
            {
                acts.push(Act::Capture);
            }
            let has_body = outcome
                .response
                .as_ref()
                .is_some_and(|r| !r.body.is_empty());
            if has_body
                && ui
                    .add(controls::small_button(tr(i18n::SAVE_BODY)))
                    .on_hover_text(tr(i18n::SAVE_BODY_HELP))
                    .clicked()
            {
                acts.push(Act::SaveBody);
            }
            if ui.add(controls::small_button(tr(i18n::COPY))).clicked() {
                // What is seen: with a filter, only what it left.
                let text = match &self.shown {
                    Some(shown) if !shown.filter.is_empty() => shown.text.clone(),
                    _ => body_text(outcome),
                };
                ui.ctx().copy_text(text);
            }
        });
    }

    /// An image body, decoded once with the `image` crate and drawn to fit.
    fn picture(&mut self, ui: &mut Ui, body: &[u8]) {
        if self.picture.is_none() {
            let decoded = image::load_from_memory(body)
                .map(|img| {
                    let rgba = img.to_rgba8();
                    let size = [rgba.width() as usize, rgba.height() as usize];
                    let pixels = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                    ui.ctx()
                        .load_texture("response-image", pixels, egui::TextureOptions::LINEAR)
                })
                .map_err(|e| e.to_string());
            self.picture = Some(decoded);
        }
        match &self.picture {
            Some(Ok(texture)) => {
                let size = texture.resolution_vec2();
                ui.label(
                    RichText::new(format!("{} × {} px", size.x, size.y))
                        .small()
                        .color(palette(ui).muted),
                );
                let scale = (ui.available_width() / size.x).min(1.0);
                ui.image((texture.id(), size * scale));
            }
            Some(Err(e)) => {
                ui.label(RichText::new(e).color(palette(ui).error));
            }
            None => {}
        }
    }

    fn body(&mut self, ui: &mut Ui, outcome: &Outcome, wrap: bool, pretty_limit: usize) {
        let p = palette(ui);
        let Some(r) = &outcome.response else {
            // The error is above already.
            return;
        };
        if r.body.is_empty() && outcome.body_override.is_none() {
            ui.label(RichText::new(tr(i18n::EMPTY_BODY)).color(p.muted));
            return;
        }
        let filter = if self.find.open && !self.raw {
            self.find.filter.trim()
        } else {
            ""
        };
        let fresh = match &self.shown {
            Some(s) => s.raw != self.raw || s.filter != filter,
            None => true,
        };
        if fresh {
            self.shown = Some(prepare(outcome, self.raw, filter, pretty_limit));
            self.find.searched = None;
        }
        if self.find.open {
            self.find_bar(ui);
        }
        let Some(shown) = &self.shown else { return };
        if let Some(problem) = &shown.problem {
            ui.label(RichText::new(problem).small().color(p.error));
        }
        let hits = if self.find.open {
            &self.find.hits[..]
        } else {
            &[]
        };
        let found = Found {
            hits,
            current: self.find.current,
            jump: std::mem::take(&mut self.find.jump),
        };
        let area = egui::ScrollArea::both()
            .id_salt("body-scroll")
            .auto_shrink([false, false]);
        match &shown.kind {
            Kind::Text => {
                area.show(ui, |ui| {
                    fields::searched_view(ui, "body", &shown.text, shown.lang, wrap, &found);
                });
            }
            Kind::Lines(lines) => {
                fields::big_view(ui, "big-body", &shown.text, lines, shown.lang, &found);
            }
            Kind::Binary => {
                ui.label(format!(
                    "{} · {}",
                    tr(i18n::BINARY_BODY),
                    size_text(r.body.len())
                ));
                ui.label(RichText::new(r.content_type()).color(p.muted));
                ui.add_space(8.0);
                area.show(ui, |ui| {
                    ui.label(
                        RichText::new(&shown.text)
                            .font(theme::mono())
                            .color(p.muted),
                    );
                });
            }
            Kind::Events(events) => {
                area.show(ui, |ui| events_ui(ui, events));
            }
            Kind::Picture => {
                area.show(ui, |ui| self.picture(ui, &r.body));
            }
        }
    }

    /// The search in the body and, for JSON, the filter.
    fn find_bar(&mut self, ui: &mut Ui) {
        let p = palette(ui);
        let json = self.shown.as_ref().is_some_and(|s| s.lang == Lang::Json);
        let mut close = false;
        ui.horizontal_wrapped(|ui| {
            let width = if json {
                ((ui.available_width() - 150.0) / 2.0).clamp(120.0, 260.0)
            } else {
                260.0
            };
            let hint = tr(i18n::SEARCH_RESPONSE);
            let field = controls::search_field(ui, &mut self.find.query, hint, width);
            if std::mem::take(&mut self.find.focus) {
                field.request_focus();
            }
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            let (back, escape) = ui.input(|i| (i.modifiers.shift, i.key_pressed(Key::Escape)));
            if escape && (field.has_focus() || field.lost_focus()) {
                close = true;
            }
            let n = self.find.hits.len();
            let mut step = 0isize;
            if enter {
                step = if back { -1 } else { 1 };
                field.request_focus();
            }
            if n > 0 {
                let of = if n == MOST_HITS {
                    format!("{}+", i18n::number(n))
                } else {
                    i18n::number(n)
                };
                let at = i18n::number(self.find.current + 1);
                ui.label(RichText::new(format!("{at}/{of}")).small().color(p.muted));
                if icon_button(ui, &icons::CHEVRON_UP, tr(i18n::PREVIOUS)).clicked() {
                    step = -1;
                }
                if icon_button(ui, &icons::CHEVRON_DOWN, tr(i18n::NEXT)).clicked() {
                    step = 1;
                }
                if step != 0 {
                    let to = self.find.current as isize + step;
                    self.find.current = to.rem_euclid(n as isize) as usize;
                    self.find.jump = true;
                }
            } else if !self.find.query.is_empty() {
                let none = RichText::new(tr(i18n::NO_MATCHES)).small();
                ui.label(none.color(p.muted));
            }
            if json {
                ui.add(
                    TextEdit::singleline(&mut self.find.filter)
                        .font(theme::mono())
                        .align(egui::Align2::LEFT_CENTER)
                        .hint_text("$.items[*].id")
                        .desired_width(width),
                )
                .on_hover_text(tr(i18n::FILTER_HELP));
            }
        });
        if close {
            self.find.open = false;
        }
        let Some(shown) = &self.shown else { return };
        if self.find.searched.as_deref() != Some(self.find.query.as_str()) {
            self.find.hits = find_all(&shown.text, &self.find.query, MOST_HITS);
            self.find.searched = Some(self.find.query.clone());
            self.find.current = 0;
            self.find.jump = !self.find.hits.is_empty();
        }
        ui.add_space(4.0);
    }

    /// Forget what was made of the last body (a new response arrived). The search stays, for
    /// sending the same request again.
    pub fn reset(&mut self) {
        self.shown = None;
        self.picture = None;
        self.find.searched = None;
    }
}

/// A request on its way: how much has arrived and, of a stream, its events.
fn progress(ui: &mut Ui, elapsed: Duration, live: &http::Live, acts: &mut Vec<Act>) {
    let p = palette(ui);
    let now = live.lock().map(|l| l.clone()).unwrap_or_default();
    if now.status == 0 {
        ui.vertical_centered(|ui| {
            ui.add_space(40.0);
            ui.spinner();
            ui.label(format!("{} {}", tr(i18n::SENDING), time_text(elapsed)));
        });
        return;
    }
    ui.horizontal(|ui| {
        ui.spinner();
        ui.label(
            RichText::new(format!("{} {}", now.status, now.status_text))
                .font(theme::semibold(13.5))
                .color(status_color(p, now.status)),
        );
        ui.label(RichText::new(time_text(elapsed)).color(p.muted));
        let mut size = size_text(now.received);
        if let Some(total) = now.total {
            size.push_str(&format!(" / {}", size_text(total as usize)));
        }
        ui.label(RichText::new(size).color(p.muted));
        if http::is_stream(&now.content_type)
            && ui.add(controls::small_button(tr(i18n::STOP))).clicked()
        {
            acts.push(Act::Cancel);
        }
    });
    if let Some(total) = now.total.filter(|t| *t > 0) {
        let part = now.received as f32 / total as f32;
        ui.add(egui::ProgressBar::new(part).desired_height(6.0));
    }
    if now.stream.is_empty() {
        return;
    }
    ui.separator();
    let text = String::from_utf8_lossy(&now.stream);
    egui::ScrollArea::both()
        .id_salt("live-stream")
        .auto_shrink([false, false])
        .stick_to_bottom(true)
        .show(ui, |ui| {
            if now.content_type.starts_with("text/event-stream") {
                events_ui(ui, &http::sse_events(&text, false));
            } else {
                let from = text.len().saturating_sub(BIG);
                let from = text[..].ceil_char_boundary(from);
                ui.label(RichText::new(&text[from..]).font(theme::mono()));
            }
        });
}

/// Server-sent events, the last ones if there are many.
fn events_ui(ui: &mut Ui, events: &[SseEvent]) {
    let p = palette(ui);
    let from = events.len().saturating_sub(EVENTS_SHOWN);
    ui.label(
        RichText::new(i18n::count(events.len(), i18n::EVENT_ONE, i18n::EVENT_MANY))
            .small()
            .color(p.muted),
    );
    for (i, e) in events.iter().enumerate().skip(from) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{}", i + 1)).small().color(p.muted));
            let name = if e.event.is_empty() {
                "message"
            } else {
                &e.event
            };
            ui.label(RichText::new(name).small().color(p.key));
            if !e.id.is_empty() {
                ui.label(RichText::new(&e.id).small().color(p.muted));
            }
        });
        let shown: String = e.data.chars().take(4000).collect();
        ui.label(RichText::new(shown).font(theme::mono()));
    }
}

fn kv_grid(ui: &mut Ui, salt: &str, rows: &[(String, String)]) {
    let p = palette(ui);
    egui::Grid::new(salt)
        .num_columns(2)
        .striped(true)
        .spacing([18.0, 4.0])
        .show(ui, |ui| {
            for (k, v) in rows {
                ui.label(RichText::new(k).monospace().color(p.key));
                ui.add(egui::Label::new(RichText::new(v).monospace()).wrap());
                ui.end_row();
            }
        });
}

fn headers_table(ui: &mut Ui, outcome: &Outcome) {
    if let Some(r) = &outcome.response {
        kv_grid(ui, "response-headers", &r.headers);
    }
}

fn cookies_table(ui: &mut Ui, outcome: &Outcome) {
    let p = palette(ui);
    let Some(r) = &outcome.response else { return };
    let list = http::response_cookies(r);
    if list.is_empty() {
        ui.label(RichText::new(tr(i18n::NO_COOKIES)).color(p.muted));
        return;
    }
    egui::Grid::new("response-cookies")
        .num_columns(3)
        .striped(true)
        .spacing([18.0, 4.0])
        .show(ui, |ui| {
            ui.label(RichText::new(tr(i18n::NAME)).small().color(p.muted));
            ui.label(RichText::new(tr(i18n::VALUE)).small().color(p.muted));
            ui.label(RichText::new(tr(i18n::ATTRIBUTES)).small().color(p.muted));
            ui.end_row();
            for (name, value, attrs) in list {
                ui.label(RichText::new(name).monospace().color(p.key));
                ui.label(RichText::new(value).monospace());
                ui.label(RichText::new(attrs).small().color(p.muted));
                ui.end_row();
            }
        });
}

fn timeline(ui: &mut Ui, outcome: &Outcome) {
    let p = palette(ui);
    let Some(sent) = &outcome.sent else {
        ui.label(RichText::new(tr(i18n::NOT_SENT)).color(p.muted));
        return;
    };
    ui.label(
        RichText::new(format!("{} {}", sent.method, sent.url))
            .monospace()
            .font(theme::semibold(13.5)),
    );
    ui.add_space(4.0);
    kv_grid(ui, "sent-headers", &sent.headers);
    let body = crate::send::body_text(sent);
    if !body.is_empty() {
        ui.add_space(6.0);
        ui.label(RichText::new(tr(i18n::REQUEST_BODY)).small().color(p.muted));
        fields::code_view(ui, "sent-body", &body, Lang::Text, true);
    }
    if let Some(r) = &outcome.response {
        ui.add_space(10.0);
        for redirect in &r.redirects {
            ui.label(
                RichText::new(format!(
                    "↪ {} {} → {}",
                    redirect.status, redirect.from, redirect.to
                ))
                .monospace()
                .color(p.key),
            );
        }
        ui.add_space(6.0);
        egui::Grid::new("timing")
            .num_columns(2)
            .spacing([18.0, 4.0])
            .show(ui, |ui| {
                ui.label(RichText::new(tr(i18n::FIRST_BYTE)).color(p.muted));
                ui.label(time_text(r.ttfb));
                ui.end_row();
                ui.label(RichText::new(tr(i18n::TOTAL_TIME)).color(p.muted));
                ui.label(time_text(r.time));
                ui.end_row();
                ui.label(RichText::new(tr(i18n::PROTOCOL)).color(p.muted));
                ui.label(&r.version);
                ui.end_row();
                if let Some(remote) = &r.remote {
                    ui.label(RichText::new(tr(i18n::REMOTE_ADDRESS)).color(p.muted));
                    ui.label(remote);
                    ui.end_row();
                }
                ui.label(RichText::new("URL").color(p.muted));
                ui.label(&r.url);
                ui.end_row();
            });
    }
}

fn results(ui: &mut Ui, outcome: &Outcome) {
    let p = palette(ui);
    let mark = |ui: &mut Ui, passed: bool, text: String, error: Option<&String>| {
        ui.horizontal(|ui| {
            let (m, c) = if passed {
                ("●", p.ok)
            } else {
                ("×", p.error)
            };
            ui.label(RichText::new(m).color(c));
            ui.label(text);
        });
        if let Some(e) = error {
            ui.label(RichText::new(format!("    {e}")).small().color(p.error));
        }
    };
    if outcome.tests.is_empty()
        && outcome.assertions.is_empty()
        && outcome.logs.is_empty()
        && outcome.script_errors.is_empty()
    {
        ui.label(RichText::new(tr(i18n::NO_TESTS)).color(p.muted));
        return;
    }
    if !outcome.assertions.is_empty() {
        ui.label(RichText::new(tr(i18n::ASSERTIONS)).font(theme::semibold(13.5)));
        for a in &outcome.assertions {
            let mut text = format!("{} {} {}", a.expression, a.operator, a.value);
            if let Some(actual) = &a.actual
                && !a.passed
            {
                text.push_str(&format!("  ({} {actual})", tr(i18n::GOT)));
            }
            mark(ui, a.passed, text, a.error.as_ref());
        }
        ui.add_space(8.0);
    }
    if !outcome.tests.is_empty() {
        ui.label(RichText::new(tr(i18n::TESTS)).font(theme::semibold(13.5)));
        for t in &outcome.tests {
            mark(ui, t.passed, t.name.clone(), t.error.as_ref());
        }
        ui.add_space(8.0);
    }
    for e in &outcome.script_errors {
        ui.label(RichText::new(format!("{}: {}", e.label, e.error)).color(p.error));
    }
    if !outcome.logs.is_empty() {
        ui.label(RichText::new(tr(i18n::CONSOLE)).font(theme::semibold(13.5)));
        for line in &outcome.logs {
            let color = match line.level.as_str() {
                "error" => p.error,
                "warn" => p.number,
                _ => p.ink,
            };
            ui.label(RichText::new(&line.text).monospace().color(color));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use thunderapi_engine::http::Response;

    fn outcome(ct: &str, body: &str) -> Outcome {
        Outcome {
            response: Some(Response {
                status: 200,
                url: "https://api.test/v1/users?page=2".into(),
                headers: vec![("Content-Type".into(), ct.into())],
                body: body.to_owned().into(),
                ..Response::default()
            }),
            ..Outcome::default()
        }
    }

    #[test]
    fn bodies_are_shown_by_what_they_are() {
        let json = outcome("application/json", r#"{"a":[1,2]}"#);
        let shown = prepare(&json, false, "", 1024);
        assert_eq!(shown.text, "{\n  \"a\": [\n    1,\n    2\n  ]\n}");
        assert_eq!(prepare(&json, true, "", 1024).text, r#"{"a":[1,2]}"#);
        assert_eq!(prepare(&json, false, "$.a[1]", 1024).text, "2");
        assert!(prepare(&json, false, "$.b", 1024).problem.is_some());
        let long = format!("[{}1]", "1,".repeat(20_000));
        let shown = prepare(&outcome("application/json", &long), true, "", 1024);
        assert!(matches!(shown.kind, Kind::Lines(_)));
        let shown = prepare(&outcome("application/pdf", "%PDF\0\u{1}"), false, "", 1024);
        assert!(matches!(shown.kind, Kind::Binary));
        assert!(shown.text.starts_with("0000  25 50 44 46 00 01"));
        let shown = prepare(
            &outcome("text/event-stream", "data: a\n\ndata: b\n\n"),
            false,
            "",
            1024,
        );
        assert!(matches!(shown.kind, Kind::Events(e) if e.len() == 2));
    }

    #[test]
    fn names_for_saved_bodies() {
        let mut o = outcome("application/json; charset=utf-8", "{}");
        assert_eq!(file_name(&o), "users.json");
        if let Some(r) = &mut o.response {
            r.headers.push((
                "Content-Disposition".into(),
                "attachment; filename=\"../a:b.csv\"".into(),
            ));
        }
        assert_eq!(file_name(&o), "ab.csv");
        let mut o = outcome("image/png", "x");
        if let Some(r) = &mut o.response {
            r.url = "https://api.test".into();
        }
        assert_eq!(file_name(&o), "response.png");
    }
}
