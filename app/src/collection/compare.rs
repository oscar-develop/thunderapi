//! The comparator: two respo.map(|n| (n.id.clone(), display_path(c, &n.id)))ses side by side, each one a request sent now with an
//! environment, or a capture saved earlier. Rules say what doesn't count (volatile headers,
//! JSON paths, order of lists, case, number tolerance, spaces).

use eframe::egui::{self, ComboBox, RichText, TextEdit, Ui};
use thunderapi_collection::tree::Collection;
use thunderapi_compare::capture::{Capture, Store};
use thunderapi_compare::{BodyDiff, Comparison, Kind, LineTag, Rules, Side, compare};
use thunderapi_core::settings::Settings;
use thunderapi_engine::exec::Outcome;
use tokio_util::sync::CancellationToken;

use super::response::{status_color, time_text};
use crate::i18n::{self, tr};
use crate::send;
use crate::theme::{self, palette};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Live,
    Capture,
}

pub struct SideCfg {
    pub source: Source,
    pub request: String,
    pub environment: String,
    pub capture: String,
}

pub struct ComparePage {
    pub key: u64,
    pub sides: [SideCfg; 2],
    results: [Option<Side>; 2],
    pending: usize,
    cancel: Option<CancellationToken>,
    rules: Rules,
    ignore_paths: String,
    ignore_headers: String,
    comparison: Option<Comparison>,
    captures: Option<Vec<Capture>>,
    error: Option<String>,
}

fn lines(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| l.trim().to_owned())
        .filter(|l| !l.is_empty())
        .collect()
}

impl ComparePage {
    pub fn new(key: u64) -> Self {
        let rules = Rules::default();
        let ignore_headers = rules.ignore_headers.join("\n");
        let side = || SideCfg {
            source: Source::Live,
            request: String::new(),
            environment: String::new(),
            capture: String::new(),
        };
        Self {
            key,
            sides: [side(), side()],
            results: [None, None],
            pending: 0,
            cancel: None,
            rules,
            ignore_paths: String::new(),
            ignore_headers,
            comparison: None,
            captures: None,
            error: None,
        }
    }

    pub fn busy(&self) -> bool {
        self.pending > 0
    }

    /// The live sides are about to be sent: forgets the old results.
    pub fn begin(&mut self) -> CancellationToken {
        if let Some(c) = &self.cancel {
            c.cancel();
        }
        let token = CancellationToken::new();
        self.cancel = Some(token.clone());
        self.comparison = None;
        self.pending = self
            .sides
            .iter()
            .filter(|s| s.source == Source::Live)
            .count();
        for (i, s) in self.sides.iter().enumerate() {
            if s.source == Source::Live {
                self.results[i] = None;
            }
        }
        token
    }

    /// A live side came back. Sensitive headers are hidden here too: the report can be copied.
    pub fn arrived(&mut self, side: usize, outcome: Outcome, redact: &[String]) {
        let cfg = &self.sides[side];
        let label = format!(
            "{} · {}",
            cfg.request,
            if cfg.environment.is_empty() {
                tr(i18n::NO_ENVIRONMENT)
            } else {
                cfg.environment.as_str()
            }
        );
        if let Some(slot) = self.results.get_mut(side) {
            *slot = Some(send::side(&label, &outcome).sanitized(redact, usize::MAX));
        }
        self.pending = self.pending.saturating_sub(1);
        if self.pending == 0 {
            self.run();
        }
    }

    fn sync_rules(&mut self) {
        self.rules.ignore_paths = lines(&self.ignore_paths);
        self.rules.ignore_headers = lines(&self.ignore_headers);
    }

    fn run(&mut self) {
        self.sync_rules();
        if let [Some(a), Some(b)] = &self.results {
            self.comparison = Some(compare(a, b, &self.rules));
        }
    }

    /// Returns the live sides to send (request id and environment), when "Compare" is pressed.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        c: &Collection,
        store: &Store,
        _settings: &Settings,
    ) -> Option<[Option<(String, String)>; 2]> {
        let p = palette(ui);
        let mut go = None;
        ui.label(RichText::new(tr(i18n::COMPARE)).size(16.0).strong());
        ui.label(RichText::new(tr(i18n::COMPARE_HELP)).small().color(p.muted));
        ui.add_space(6.0);
        let requests: Vec<(String, String)> = c
            .requests()
            .iter()
            .map(|n| (n.id.clone(), display_path(c, &n.id)))
            .collect();
        let envs: Vec<String> = c.environments.iter().map(|f| f.env.name.clone()).collect();
        if self.sides.iter().any(|s| s.source == Source::Capture) && self.captures.is_none() {
            self.captures = Some(store.list());
        }
        ui.columns(2, |cols| {
            for (i, ui) in cols.iter_mut().enumerate() {
                let cfg = &mut self.sides[i];
                ui.push_id(("side", i), |ui| {
                    ui.label(
                        RichText::new(if i == 0 {
                            tr(i18n::LEFT)
                        } else {
                            tr(i18n::RIGHT)
                        })
                        .strong(),
                    );
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut cfg.source, Source::Live, tr(i18n::SEND_NOW));
                        ui.selectable_value(
                            &mut cfg.source,
                            Source::Capture,
                            tr(i18n::SAVED_CAPTURE),
                        );
                    });
                    match cfg.source {
                        Source::Live => {
                            let shown = requests
                                .iter()
                                .find(|(id, _)| *id == cfg.request)
                                .map(|(_, n)| n.clone())
                                .unwrap_or_else(|| tr(i18n::PICK_REQUEST).to_owned());
                            ComboBox::from_id_salt("request")
                                .width(ui.available_width() - 8.0)
                                .selected_text(shown)
                                .show_ui(ui, |ui| {
                                    for (id, name) in &requests {
                                        ui.selectable_value(&mut cfg.request, id.clone(), name);
                                    }
                                });
                            let shown = if cfg.environment.is_empty() {
                                tr(i18n::NO_ENVIRONMENT).to_owned()
                            } else {
                                cfg.environment.clone()
                            };
                            ComboBox::from_id_salt("env")
                                .width(ui.available_width() - 8.0)
                                .selected_text(shown)
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut cfg.environment,
                                        String::new(),
                                        tr(i18n::NO_ENVIRONMENT),
                                    );
                                    for e in &envs {
                                        ui.selectable_value(&mut cfg.environment, e.clone(), e);
                                    }
                                });
                        }
                        Source::Capture => {
                            let list = self.captures.as_deref().unwrap_or(&[]);
                            let shown = list
                                .iter()
                                .find(|k| k.id == cfg.capture)
                                .map(|k| format!("{} · {}", k.name, k.created))
                                .unwrap_or_else(|| tr(i18n::PICK_CAPTURE).to_owned());
                            ComboBox::from_id_salt("capture")
                                .width(ui.available_width() - 8.0)
                                .selected_text(shown)
                                .show_ui(ui, |ui| {
                                    for k in list {
                                        let label = format!("{} · {}", k.name, k.created);
                                        if ui.selectable_label(cfg.capture == k.id, label).clicked()
                                        {
                                            cfg.capture = k.id.clone();
                                            self.results[i] = Some(k.side.clone());
                                        }
                                    }
                                });
                            if list.is_empty() {
                                ui.label(
                                    RichText::new(tr(i18n::NO_CAPTURES)).small().color(p.muted),
                                );
                            }
                        }
                    }
                    if let Some(side) = &self.results[i] {
                        side_summary(ui, side);
                    }
                });
            }
        });
        ui.add_space(6.0);
        egui::CollapsingHeader::new(tr(i18n::COMPARE_RULES))
            .id_salt(("rules", self.key))
            .show(ui, |ui| {
                ui.columns(2, |cols| {
                    cols[0].label(RichText::new(tr(i18n::IGNORE_PATHS)).small());
                    cols[0].add(
                        TextEdit::multiline(&mut self.ignore_paths)
                            .font(theme::mono())
                            .desired_rows(4)
                            .hint_text("$.meta.requestId\n$..updatedAt"),
                    );
                    cols[1].label(RichText::new(tr(i18n::IGNORE_HEADERS)).small());
                    cols[1].add(
                        TextEdit::multiline(&mut self.ignore_headers)
                            .font(theme::mono())
                            .desired_rows(4),
                    );
                });
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.rules.ignore_array_order, tr(i18n::IGNORE_ORDER));
                    ui.checkbox(&mut self.rules.ignore_case, tr(i18n::IGNORE_CASE));
                    ui.checkbox(&mut self.rules.ignore_whitespace, tr(i18n::IGNORE_SPACES));
                    ui.label(tr(i18n::NUMBER_TOLERANCE));
                    ui.add(
                        egui::DragValue::new(&mut self.rules.number_tolerance)
                            .speed(0.01)
                            .range(0.0..=1e9),
                    );
                    ui.label(tr(i18n::TIME_THRESHOLD));
                    ui.add(
                        egui::DragValue::new(&mut self.rules.time_threshold_ms)
                            .range(0..=600_000)
                            .suffix(" ms"),
                    );
                });
            });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let ready = self.sides.iter().enumerate().all(|(i, s)| match s.source {
                Source::Live => !s.request.is_empty(),
                Source::Capture => self.results[i].is_some(),
            });
            if self.busy() {
                ui.spinner();
                if ui.button(tr(i18n::CANCEL)).clicked()
                    && let Some(c) = &self.cancel
                {
                    c.cancel();
                }
            } else if ui
                .add_enabled(ready, theme::primary_button(ui, tr(i18n::COMPARE_NOW)))
                .clicked()
            {
                self.error = None;
                let live = |s: &SideCfg| {
                    (s.source == Source::Live).then(|| (s.request.clone(), s.environment.clone()))
                };
                let sides = [live(&self.sides[0]), live(&self.sides[1])];
                if sides.iter().all(Option::is_none) {
                    self.run();
                } else {
                    go = Some(sides);
                }
            }
            if self.comparison.is_some() && ui.button(tr(i18n::APPLY_RULES)).clicked() {
                self.run();
            }
            if ui.button(tr(i18n::REFRESH_CAPTURES)).clicked() {
                self.captures = Some(store.list());
            }
            if let Some(cmp) = &self.comparison
                && ui.button(tr(i18n::COPY_REPORT)).clicked()
            {
                ui.ctx().copy_text(cmp.to_json());
            }
        });
        if let Some(e) = &self.error {
            ui.label(RichText::new(e).color(p.error));
        }
        ui.separator();
        if let Some(cmp) = &self.comparison {
            egui::ScrollArea::vertical()
                .id_salt(("diff", self.key))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    report(ui, cmp);
                });
        }
        go
    }
}

fn side_summary(ui: &mut Ui, side: &Side) {
    let p = palette(ui);
    ui.horizontal(|ui| {
        if let Some(e) = &side.error {
            ui.label(RichText::new(e).small().color(p.error));
        } else {
            ui.label(
                RichText::new(format!("{} {}", side.status, side.status_text))
                    .color(status_color(p, side.status)),
            );
            ui.label(
                RichText::new(time_text(std::time::Duration::from_millis(side.time_ms)))
                    .small()
                    .color(p.muted),
            );
            ui.label(
                RichText::new(super::response::size_text(side.size as usize))
                    .small()
                    .color(p.muted),
            );
        }
    });
    ui.label(
        RichText::new(format!("{} {}", side.method, side.url))
            .small()
            .monospace()
            .color(p.muted),
    );
}

fn kind_text(kind: Kind) -> &'static str {
    match kind {
        Kind::Added => tr(i18n::ADDED),
        Kind::Removed => tr(i18n::REMOVED),
        Kind::Changed => tr(i18n::CHANGED),
        Kind::TypeChanged => tr(i18n::TYPE_CHANGED),
    }
}

fn report(ui: &mut Ui, cmp: &Comparison) {
    let p = palette(ui);
    if cmp.same() {
        ui.label(RichText::new(tr(i18n::SAME)).color(p.ok).strong());
    } else {
        ui.label(
            RichText::new(format!("{} {}", cmp.differences(), tr(i18n::DIFFERENCES)))
                .color(p.number)
                .strong(),
        );
    }
    for e in &cmp.rule_errors {
        ui.label(RichText::new(e).small().color(p.error));
    }
    if cmp.status_changed {
        ui.label(format!(
            "{}: {} → {}",
            tr(i18n::STATUS),
            cmp.left.status,
            cmp.right.status
        ));
    }
    if cmp.time_changed {
        ui.label(format!(
            "{}: {} ms → {} ms",
            tr(i18n::TIME),
            cmp.left.time_ms,
            cmp.right.time_ms
        ));
    }
    if cmp.left.error != cmp.right.error {
        ui.label(format!(
            "{}: {} → {}",
            tr(i18n::ERROR),
            cmp.left.error.as_deref().unwrap_or("—"),
            cmp.right.error.as_deref().unwrap_or("—")
        ));
    }
    if !cmp.headers.is_empty() {
        ui.add_space(6.0);
        ui.label(RichText::new(tr(i18n::HEADERS)).strong());
        egui::Grid::new("header-changes")
            .num_columns(4)
            .striped(true)
            .spacing([14.0, 4.0])
            .show(ui, |ui| {
                for h in &cmp.headers {
                    ui.label(RichText::new(&h.name).monospace().color(p.key));
                    ui.label(RichText::new(kind_text(h.kind)).small().color(p.muted));
                    ui.label(
                        RichText::new(h.left.as_deref().unwrap_or("—"))
                            .monospace()
                            .color(p.error),
                    );
                    ui.label(
                        RichText::new(h.right.as_deref().unwrap_or("—"))
                            .monospace()
                            .color(p.ok),
                    );
                    ui.end_row();
                }
            });
    }
    ui.add_space(6.0);
    ui.label(RichText::new(tr(i18n::BODY)).strong());
    match &cmp.body {
        BodyDiff::Json { changes } => {
            if changes.is_empty() {
                ui.label(RichText::new(tr(i18n::SAME_BODY)).color(p.muted));
            }
            egui::Grid::new("json-changes")
                .num_columns(4)
                .striped(true)
                .spacing([14.0, 4.0])
                .show(ui, |ui| {
                    for ch in changes {
                        let show = |v: &Option<serde_json::Value>| {
                            v.as_ref().map_or("—".to_owned(), |v| v.to_string())
                        };
                        ui.label(RichText::new(&ch.path).monospace().color(p.key));
                        ui.label(RichText::new(kind_text(ch.kind)).small().color(p.muted));
                        ui.add(
                            egui::Label::new(
                                RichText::new(show(&ch.left)).monospace().color(p.error),
                            )
                            .truncate(),
                        );
                        ui.add(
                            egui::Label::new(
                                RichText::new(show(&ch.right)).monospace().color(p.ok),
                            )
                            .truncate(),
                        );
                        ui.end_row();
                    }
                });
        }
        BodyDiff::Text { lines } => {
            for line in lines {
                let (mark, color) = match line.tag {
                    LineTag::Same => (" ", p.muted),
                    LineTag::Added => ("+", p.ok),
                    LineTag::Removed => ("-", p.error),
                };
                ui.label(
                    RichText::new(format!("{mark} {}", line.text))
                        .monospace()
                        .color(color),
                );
            }
        }
    }
}

/// A request as the tree shows it: its folders' names and its own, not the file path.
fn display_path(c: &Collection, id: &str) -> String {
    let mut names = Vec::new();
    let mut at = String::new();
    for part in id.split('/') {
        if !at.is_empty() {
            at.push('/');
        }
        at.push_str(part);
        names.push(c.find(&at).map_or_else(
            || part.trim_end_matches(".yml").to_owned(),
            |n| n.name.clone(),
        ));
    }
    names.join(" / ")
}
