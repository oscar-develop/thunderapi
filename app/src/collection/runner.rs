//! The runner: every request of a folder (or the collection) in order, with iterations, data
//! from CSV or JSON, tags, a delay and "stop at the first failure", and the results of each.

use std::time::{Duration, Instant};

use eframe::egui::{self, Align, Layout, RichText, TextEdit, Ui};
use thunderapi_collection::tree::Collection;
use thunderapi_engine::exec::Outcome;
use thunderapi_engine::report::{self, Entry, Format};
use thunderapi_engine::runner::{self, Event, Options, Summary};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use super::response::{ResponseView, status_color, time_text};
use crate::i18n::{self, tr};
use crate::system::PickedText;
use crate::theme::{self, palette};
use crate::widgets::controls;

/// Bytes of answers kept in a run; over this, only the ones of the requests that failed.
const MOST_BYTES: usize = 128 * 1024 * 1024;
/// Rows of data written in the field; a larger file is only named.
const DATA_SHOWN: usize = 20_000;
const ROW: f32 = 24.0;

/// What the page asks its collection to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunnerOut {
    Start,
    PickData,
    Export(Format),
}

pub struct Row {
    pub iteration: u32,
    pub id: String,
    pub name: String,
    pub outcome: Box<Outcome>,
}

pub struct RunnerPage {
    pub key: u64,
    pub folder: String,
    pub title: String,
    /// Only this request of the folder.
    pub only: Option<String>,
    iterations: u32,
    delay_ms: u64,
    data: String,
    /// The file the data comes from, when it is too long for the field.
    data_file: Option<String>,
    /// A file of data being picked.
    pub picking: Option<oneshot::Receiver<PickedText>>,
    /// The options read last and the text they are of: a file isn't read on every frame.
    rows_of_data: Option<(String, Result<usize, String>)>,
    /// The environment the run started with: its changes go there.
    pub environment: String,
    bytes: usize,
    include: String,
    exclude: String,
    bail: bool,
    pub running: Option<(CancellationToken, Instant)>,
    current: Option<String>,
    iteration: (u32, u32),
    total: usize,
    rows: Vec<Row>,
    summary: Option<Summary>,
    selected: Option<usize>,
    view: ResponseView,
    failed_only: bool,
}

fn tags(text: &str) -> Vec<String> {
    text.split(',')
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty())
        .collect()
}

impl RunnerPage {
    pub fn new(key: u64, folder: &str, title: String) -> Self {
        Self {
            key,
            folder: folder.to_owned(),
            title,
            only: None,
            iterations: 1,
            delay_ms: 0,
            data: String::new(),
            data_file: None,
            picking: None,
            rows_of_data: None,
            environment: String::new(),
            bytes: 0,
            include: String::new(),
            exclude: String::new(),
            bail: false,
            running: None,
            current: None,
            iteration: (0, 0),
            total: 0,
            rows: Vec::new(),
            summary: None,
            selected: None,
            view: ResponseView::default(),
            failed_only: false,
        }
    }

    pub fn options(&self) -> Result<Options, String> {
        let data = if self.data.trim().is_empty() {
            Vec::new()
        } else {
            runner::parse_data(&self.data)?
        };
        Ok(Options {
            iterations: self.iterations.max(1),
            delay: Duration::from_millis(self.delay_ms),
            data,
            tags_include: tags(&self.include),
            tags_exclude: tags(&self.exclude),
            bail: self.bail,
        })
    }

    /// The requests to run, after "only this one".
    pub fn filter(&self, ids: Vec<String>) -> Vec<String> {
        match &self.only {
            Some(only) => ids.into_iter().filter(|id| id == only).collect(),
            None => ids,
        }
    }

    /// How many rows the data has, or why it can't be read.
    fn data_rows(&mut self) -> Result<usize, String> {
        match &self.rows_of_data {
            Some((of, result)) if *of == self.data => result.clone(),
            _ => {
                let result = if self.data.trim().is_empty() {
                    Ok(0)
                } else {
                    runner::parse_data(&self.data).map(|rows| rows.len())
                };
                self.rows_of_data = Some((self.data.clone(), result.clone()));
                result
            }
        }
    }

    /// The results as a file, with its name. `None` before the end of a run.
    pub fn report(&self, format: Format) -> Option<(String, Vec<u8>)> {
        let summary = self.summary.as_ref()?;
        let entries: Vec<Entry<'_>> = self
            .rows
            .iter()
            .map(|r| Entry {
                iteration: r.iteration,
                id: &r.id,
                name: &r.name,
                outcome: &r.outcome,
            })
            .collect();
        let name = match format {
            Format::Json => "report.json",
            Format::Junit => "junit.xml",
        };
        let text = report::write(format, &self.title, &entries, summary);
        Some((name.to_owned(), text.into_bytes()))
    }

    pub fn begin(&mut self, cancel: CancellationToken, total: usize) {
        self.bytes = 0;
        self.running = Some((cancel, Instant::now()));
        self.rows.clear();
        self.summary = None;
        self.selected = None;
        self.total = total;
        self.current = None;
    }

    pub fn event(&mut self, event: Event) {
        match event {
            Event::Iteration { number, of } => self.iteration = (number, of),
            Event::Started { name, .. } => self.current = Some(name),
            Event::Finished {
                id,
                name,
                iteration,
                mut outcome,
                ..
            } => {
                // A long run must not take all the memory.
                let passed = outcome.passed();
                if let Some(r) = &mut outcome.response {
                    if passed && self.bytes + r.body.len() > MOST_BYTES {
                        r.body = Default::default();
                    }
                    self.bytes += r.body.len();
                }
                self.rows.push(Row {
                    iteration,
                    id,
                    name,
                    outcome,
                });
                self.current = None;
            }
            Event::Done(summary) => {
                self.summary = Some(summary);
                self.running = None;
            }
        }
    }

    /// The file of data picked, once it is read. `Err`, it couldn't be.
    pub fn poll_data(&mut self) -> Result<(), String> {
        let Some(rx) = &mut self.picking else {
            return Ok(());
        };
        match rx.try_recv() {
            Ok(picked) => {
                self.picking = None;
                if let Some((name, text)) = picked.transpose()? {
                    self.data_file = (text.len() > DATA_SHOWN).then_some(name);
                    self.data = text;
                }
            }
            Err(oneshot::error::TryRecvError::Closed) => self.picking = None,
            Err(oneshot::error::TryRecvError::Empty) => {}
        }
        Ok(())
    }

    /// Returns what is to be done.
    pub fn ui(&mut self, ui: &mut Ui, c: &Collection, environment: &str) -> Option<RunnerOut> {
        let p = palette(ui);
        let mut out = None;
        let rows_of_data = self.data_rows();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("{} · {}", tr(i18n::RUNNER), self.title))
                    .font(theme::semibold(16.0)),
            );
            if let Some(only) = &self.only {
                ui.label(RichText::new(super::node_name(c, only)).color(p.muted));
            }
            ui.label(
                RichText::new(if environment.is_empty() {
                    tr(i18n::NO_ENVIRONMENT)
                } else {
                    environment
                })
                .small()
                .color(p.muted),
            );
        });
        ui.add_space(6.0);
        let count = match &rows_of_data {
            Ok(_) => {
                let options = Options {
                    tags_include: tags(&self.include),
                    tags_exclude: tags(&self.exclude),
                    ..Options::default()
                };
                self.filter(runner::selection(c, &self.folder, &options))
                    .len()
            }
            Err(_) => 0,
        };
        egui::CollapsingHeader::new(tr(i18n::RUN_OPTIONS))
            .default_open(self.rows.is_empty())
            .show(ui, |ui| {
                egui::Grid::new(("runner-options", self.key))
                    .num_columns(2)
                    .spacing([16.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(tr(i18n::ITERATIONS));
                        ui.add(egui::DragValue::new(&mut self.iterations).range(1..=10_000));
                        ui.end_row();
                        ui.label(tr(i18n::DELAY));
                        ui.add(
                            egui::DragValue::new(&mut self.delay_ms)
                                .range(0..=600_000)
                                .suffix(" ms"),
                        );
                        ui.end_row();
                        ui.label(tr(i18n::TAGS_INCLUDE));
                        ui.add(
                            TextEdit::singleline(&mut self.include)
                                .hint_text("smoke, users")
                                .desired_width(320.0),
                        );
                        ui.end_row();
                        ui.label(tr(i18n::TAGS_EXCLUDE));
                        ui.add(
                            TextEdit::singleline(&mut self.exclude)
                                .hint_text("slow")
                                .desired_width(320.0),
                        );
                        ui.end_row();
                        ui.label("");
                        controls::check(ui, &mut self.bail, tr(i18n::BAIL));
                        ui.end_row();
                        ui.label(tr(i18n::DATA));
                        ui.vertical(|ui| {
                            if let Some(name) = &self.data_file {
                                ui.label(RichText::new(name).font(theme::mono()));
                            } else {
                                egui::ScrollArea::vertical()
                                    .id_salt("data")
                                    .max_height(110.0)
                                    .auto_shrink([true, true])
                                    .show(ui, |ui| {
                                        ui.add(
                                            TextEdit::multiline(&mut self.data)
                                                .font(theme::mono())
                                                .desired_rows(4)
                                                .desired_width(420.0)
                                                .hint_text("name,email\nAna,ana@example.com"),
                                        );
                                    });
                            }
                            ui.horizontal(|ui| {
                                let pick = controls::small_button(tr(i18n::LOAD_DATA));
                                if ui.add(pick).clicked() {
                                    out = Some(RunnerOut::PickData);
                                }
                                if !self.data.is_empty() {
                                    let clear = controls::small_button(tr(i18n::CLEAR));
                                    if ui.add(clear).clicked() {
                                        self.data.clear();
                                        self.data_file = None;
                                    }
                                    if let Ok(n) = &rows_of_data {
                                        let rows = i18n::count(*n, i18n::ROW_ONE, i18n::ROW_MANY);
                                        ui.label(RichText::new(rows).small().color(p.muted));
                                    }
                                }
                            });
                            ui.label(RichText::new(tr(i18n::DATA_HELP)).small().color(p.muted));
                            if let Err(e) = &rows_of_data {
                                ui.label(RichText::new(e).small().color(p.error));
                            }
                        });
                        ui.end_row();
                    });
            });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if let Some((cancel, started)) = &self.running {
                if ui.button(tr(i18n::STOP)).clicked() {
                    cancel.cancel();
                }
                ui.spinner();
                let (n, of) = self.iteration;
                let mut text = format!(
                    "{}/{} · {}",
                    self.rows.len(),
                    self.total * of.max(1) as usize,
                    time_text(started.elapsed())
                );
                if of > 1 {
                    text.push_str(&format!(" · {} {n}/{of}", tr(i18n::ITERATION)));
                }
                if let Some(current) = &self.current {
                    text.push_str(&format!(" · {current}"));
                }
                ui.label(RichText::new(text).color(p.muted));
            } else {
                let label = format!("{} ({count})", tr(i18n::RUN));
                if ui
                    .add_enabled(count > 0, theme::primary_button(ui, &label))
                    .clicked()
                {
                    out = Some(RunnerOut::Start);
                }
            }
            if let Some(s) = &self.summary {
                let color = if s.failed > 0 { p.error } else { p.ok };
                ui.label(
                    RichText::new(format!(
                        "{} {} · {} {} · {} {} · {}: {}/{} · {}",
                        s.passed,
                        tr(i18n::PASSED),
                        s.failed,
                        tr(i18n::FAILED),
                        s.skipped,
                        tr(i18n::SKIPPED_MANY),
                        tr(i18n::TESTS),
                        s.tests_passed + s.assertions_passed,
                        s.tests_passed + s.tests_failed + s.assertions_passed + s.assertions_failed,
                        time_text(s.duration)
                    ))
                    .color(color),
                );
                if s.stopped {
                    ui.label(RichText::new(tr(i18n::STOPPED)).color(p.number));
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                controls::check(ui, &mut self.failed_only, tr(i18n::FAILED_ONLY));
                if self.summary.is_some() {
                    for (format, name) in [(Format::Junit, "JUnit"), (Format::Json, "JSON")] {
                        if ui
                            .add(controls::small_button(name))
                            .on_hover_text(tr(i18n::EXPORT_REPORT))
                            .clicked()
                        {
                            out = Some(RunnerOut::Export(format));
                        }
                    }
                }
            });
        });
        ui.separator();
        let height = ui.available_height();
        let rows_height = if self.selected.is_some() {
            height * 0.4
        } else {
            height
        };
        let shown: Vec<usize> = (0..self.rows.len())
            .filter(|i| !self.failed_only || !self.rows[*i].outcome.passed())
            .collect();
        egui::ScrollArea::vertical()
            .id_salt(("runner-rows", self.key))
            .max_height(rows_height)
            .auto_shrink([false, true])
            .show_rows(ui, ROW, shown.len(), |ui, visible| {
                for i in &shown[visible] {
                    let i = *i;
                    let row = &self.rows[i];
                    let passed = row.outcome.passed();
                    let selected = self.selected == Some(i);
                    let r = ui
                        .horizontal(|ui| {
                            ui.set_height(ROW);
                            let (mark, color) = if row.outcome.skipped {
                                ("–", p.muted)
                            } else if passed {
                                ("●", p.ok)
                            } else {
                                ("×", p.error)
                            };
                            ui.label(RichText::new(mark).color(color));
                            if self.iteration.1 > 1 {
                                ui.label(
                                    RichText::new(format!("#{}", row.iteration))
                                        .small()
                                        .color(p.muted),
                                );
                            }
                            let resp = ui.selectable_label(selected, &row.name);
                            if let Some(response) = &row.outcome.response {
                                ui.label(
                                    RichText::new(response.status.to_string())
                                        .color(status_color(p, response.status)),
                                );
                                ui.label(
                                    RichText::new(time_text(response.time))
                                        .small()
                                        .color(p.muted),
                                );
                            } else if let Some(e) = &row.outcome.error {
                                ui.label(RichText::new(e).small().color(p.error));
                            }
                            let tests = row.outcome.tests.len() + row.outcome.assertions.len();
                            if tests > 0 {
                                let ok = row.outcome.tests.iter().filter(|t| t.passed).count()
                                    + row.outcome.assertions.iter().filter(|a| a.passed).count();
                                ui.label(
                                    RichText::new(format!("{ok}/{tests}"))
                                        .small()
                                        .color(if ok == tests { p.ok } else { p.error }),
                                );
                            }
                            resp
                        })
                        .inner;
                    if r.clicked() {
                        self.selected = if selected { None } else { Some(i) };
                        self.view.reset();
                    }
                }
            });
        if let Some(row) = self.selected.and_then(|i| self.rows.get(i)) {
            ui.separator();
            ui.label(
                RichText::new(format!("{} · {}", row.name, row.id))
                    .small()
                    .color(p.muted),
            );
            let mut acts = Vec::new();
            self.view.ui(
                ui,
                Some(&row.outcome),
                None,
                true,
                4 * 1024 * 1024,
                &mut acts,
            );
        }
        out
    }
}
