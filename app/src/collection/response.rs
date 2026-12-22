//! The response of a request: status, time and size, the body (pretty or raw), the headers,
//! the cookies, the timeline and the results of tests and assertions.

use eframe::egui::{self, Align, Layout, RichText, Ui};
use serde_json::Value as Json;
use thunderapi_engine::exec::Outcome;
use thunderapi_engine::http;

use super::fields::{self, Lang};
use super::request::Act;
use crate::i18n::{self, tr};
use crate::theme::{Palette, palette};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Body,
    Headers,
    Cookies,
    Timeline,
    Tests,
}

#[derive(Clone, Default)]
pub struct ResponseView {
    pub tab: Tab,
    pub raw: bool,
    /// The pretty text of the last body shown, by its length and status (cheap to compare).
    cache: Option<(usize, u16, String, Lang)>,
    /// The picture of the last image body, by its length: decoded once, not on every frame.
    picture: Option<(usize, Result<egui::TextureHandle, String>)>,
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

pub fn time_text(d: std::time::Duration) -> String {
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

impl ResponseView {
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        outcome: Option<&Outcome>,
        running: Option<std::time::Duration>,
        wrap: bool,
        pretty_limit: usize,
        acts: &mut Vec<Act>,
    ) {
        let p = palette(ui);
        if let Some(elapsed) = running {
            ui.vertical_centered(|ui| {
                ui.add_space(40.0);
                ui.spinner();
                ui.label(format!("{} {}", tr(i18n::SENDING), time_text(elapsed)));
            });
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
        // Wrapped: in a narrow panel the tabs go to a second line instead of under the toggle.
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
                let text = if tab == Tab::Tests && failed > 0 {
                    RichText::new(label).color(p.error)
                } else if self.tab == tab {
                    RichText::new(label).color(p.accent_ink).strong()
                } else {
                    RichText::new(label)
                };
                if ui.selectable_label(self.tab == tab, text).clicked() {
                    self.tab = tab;
                }
            }
            if self.tab == Tab::Body {
                ui.separator();
                ui.selectable_value(
                    &mut self.raw,
                    false,
                    RichText::new(tr(i18n::PRETTY)).small(),
                );
                ui.selectable_value(&mut self.raw, true, RichText::new(tr(i18n::RAW)).small());
            }
        });
        ui.separator();
        egui::ScrollArea::both()
            .id_salt("response-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| match self.tab {
                Tab::Body => self.body(ui, outcome, wrap, pretty_limit),
                Tab::Headers => headers_table(ui, outcome),
                Tab::Cookies => cookies_table(ui, outcome),
                Tab::Timeline => timeline(ui, outcome),
                Tab::Tests => results(ui, outcome),
            });
    }

    fn summary(&self, ui: &mut Ui, outcome: &Outcome, acts: &mut Vec<Act>) {
        let p = palette(ui);
        ui.horizontal(|ui| {
            match (&outcome.response, &outcome.error) {
                (Some(r), _) => {
                    let color = status_color(p, r.status);
                    ui.label(
                        RichText::new(format!("{} {}", r.status, r.status_text))
                            .color(color)
                            .strong(),
                    );
                    ui.label(RichText::new(time_text(r.time)).color(p.muted));
                    let mut size = size_text(r.body.len());
                    if r.truncated {
                        size.push_str(&format!(" ({})", tr(i18n::TRUNCATED)));
                    }
                    ui.label(RichText::new(size).color(p.muted));
                }
                (None, Some(e)) => {
                    ui.label(
                        RichText::new(tr(i18n::REQUEST_FAILED))
                            .color(p.error)
                            .strong(),
                    );
                    ui.label(RichText::new(e).color(p.error));
                }
                (None, None) if outcome.skipped => {
                    ui.label(RichText::new(tr(i18n::SKIPPED)).color(p.muted));
                }
                _ => {}
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .small_button(tr(i18n::CAPTURE))
                    .on_hover_text(tr(i18n::CAPTURE_HELP))
                    .clicked()
                {
                    acts.push(Act::Capture);
                }
                if ui.small_button(tr(i18n::COPY)).clicked() {
                    ui.ctx().copy_text(body_text(outcome));
                }
            });
        });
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

    /// An image body, decoded once with the `image` crate and drawn to fit.
    fn picture(&mut self, ui: &mut Ui, body: &[u8]) {
        if self.picture.as_ref().map(|(len, _)| *len) != Some(body.len()) {
            let decoded = image::load_from_memory(body)
                .map(|img| {
                    let rgba = img.to_rgba8();
                    let size = [rgba.width() as usize, rgba.height() as usize];
                    let pixels = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                    ui.ctx()
                        .load_texture("response-image", pixels, egui::TextureOptions::LINEAR)
                })
                .map_err(|e| e.to_string());
            self.picture = Some((body.len(), decoded));
        }
        match self.picture.as_ref().map(|(_, p)| p) {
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
            if let Some(e) = &outcome.error {
                ui.label(RichText::new(e).color(p.error));
            }
            return;
        };
        let text = body_text(outcome);
        if text.is_empty() {
            ui.label(RichText::new(tr(i18n::EMPTY_BODY)).color(p.muted));
            return;
        }
        let ct = r.content_type();
        if !self.raw && ct.starts_with("image/") && !ct.contains("svg") {
            self.picture(ui, &r.body);
            return;
        }
        let lang = language(&ct, &text);
        if self.raw || text.len() > pretty_limit {
            fields::code_view(ui, "raw-body", &text, Lang::Text, wrap);
            return;
        }
        let fresh = match &self.cache {
            Some((len, status, _, _)) => *len != text.len() || *status != r.status,
            None => true,
        };
        if fresh {
            let pretty = match lang {
                Lang::Json => serde_json::from_str::<Json>(&text)
                    .ok()
                    .and_then(|v| serde_json::to_string_pretty(&v).ok())
                    .unwrap_or_else(|| text.clone()),
                _ => text.clone(),
            };
            self.cache = Some((text.len(), r.status, pretty, lang));
        }
        if let Some((_, _, pretty, lang)) = &self.cache {
            fields::code_view(ui, "pretty-body", pretty, *lang, wrap);
        }
    }

    /// Forget the cached body (a new response arrived).
    pub fn reset(&mut self) {
        self.cache = None;
        self.picture = None;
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
            .strong(),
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
        ui.label(RichText::new(tr(i18n::ASSERTIONS)).strong());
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
        ui.label(RichText::new(tr(i18n::TESTS)).strong());
        for t in &outcome.tests {
            mark(ui, t.passed, t.name.clone(), t.error.as_ref());
        }
        ui.add_space(8.0);
    }
    for e in &outcome.script_errors {
        ui.label(RichText::new(format!("{}: {}", e.label, e.error)).color(p.error));
    }
    if !outcome.logs.is_empty() {
        ui.label(RichText::new(tr(i18n::CONSOLE)).strong());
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
