//! The connection of a WebSocket request: what is kept of it while it is open and the list of
//! what was sent and received.

use std::collections::VecDeque;

use eframe::egui::{self, Align, Layout, RichText, Sense, Ui};
use thunderapi_core::search::fold;
use thunderapi_engine::pretty;
use thunderapi_engine::ws::{Command, Event};
use tokio::sync::mpsc::UnboundedSender;
use tokio_util::sync::CancellationToken;

use super::fields::{self, Lang};
use super::response::size_text;
use crate::i18n::{self, tr};
use crate::theme::{self, palette};
use crate::widgets::controls;
use crate::widgets::icons::{self, Icon};

/// Lines kept, and bytes between all of them: a server may never stop talking.
const MOST_LINES: usize = 5000;
const MOST_BYTES: usize = 32 * 1024 * 1024;
const ROW: f32 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Sent,
    Received,
    Note,
    Problem,
}

struct Line {
    at: String,
    kind: Kind,
    text: String,
}

#[derive(Default)]
pub struct Socket {
    commands: Option<UnboundedSender<Command>>,
    cancel: CancellationToken,
    pub connected: bool,
    lines: VecDeque<Line>,
    bytes: usize,
    filter: String,
    /// The line opened below, by its place counting the ones already dropped.
    open: Option<usize>,
    dropped: usize,
}

impl Socket {
    /// A connection starts: the list goes on from the one before.
    pub fn begin(&mut self, commands: UnboundedSender<Command>, cancel: CancellationToken) {
        self.commands = Some(commands);
        self.cancel = cancel;
        self.connected = false;
    }

    /// Connecting or connected.
    pub fn active(&self) -> bool {
        self.commands.is_some()
    }

    pub fn send(&self, text: String) {
        if let Some(commands) = &self.commands {
            let _ = commands.send(Command::Send(text));
        }
    }

    /// Says goodbye to the server; before being connected, gives up.
    pub fn close(&self) {
        match &self.commands {
            Some(commands) if self.connected => {
                let _ = commands.send(Command::Close);
            }
            _ => self.cancel.cancel(),
        }
    }

    pub fn event(&mut self, event: Event) {
        match event {
            Event::Connected { sent, .. } => {
                self.connected = true;
                // It was asked for over HTTP, but nobody writes it like that.
                let url = match sent.url.strip_prefix("http") {
                    Some(rest) => format!("ws{rest}"),
                    None => sent.url,
                };
                self.push(Kind::Note, format!("{} {url}", tr(i18n::CONNECTED)));
            }
            Event::Sent(text) => self.push(Kind::Sent, text),
            Event::Received(text) => self.push(Kind::Received, text),
            Event::ReceivedBinary { size, start } => {
                let text = format!("{} · {}\n{start}", tr(i18n::BINARY), size_text(size));
                self.push(Kind::Received, text);
            }
            Event::Closed { reason, error } => {
                self.commands = None;
                self.connected = false;
                let kind = if error { Kind::Problem } else { Kind::Note };
                let mut text = tr(i18n::DISCONNECTED).to_owned();
                if !reason.is_empty() {
                    text = format!("{text}: {reason}");
                }
                self.push(kind, text);
            }
        }
    }

    fn push(&mut self, kind: Kind, text: String) {
        self.bytes += text.len();
        self.lines.push_back(Line {
            at: jiff::ZonedDateTime::now().strftime("%H:%M:%S").to_string(),
            kind,
            text,
        });
        while self.lines.len() > MOST_LINES || (self.bytes > MOST_BYTES && self.lines.len() > 1) {
            if let Some(old) = self.lines.pop_front() {
                self.bytes -= old.text.len();
                self.dropped += 1;
            }
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, wrap: bool) {
        let p = palette(ui);
        ui.horizontal(|ui| {
            let (text, color) = if self.connected {
                (tr(i18n::CONNECTED), p.ok)
            } else if self.active() {
                (tr(i18n::CONNECTING), p.number)
            } else {
                (tr(i18n::DISCONNECTED), p.muted)
            };
            ui.label(RichText::new("●").color(color));
            ui.label(RichText::new(text).font(theme::semibold(13.5)));
            let count = i18n::count(self.lines.len(), i18n::LINE_ONE, i18n::LINE_MANY);
            ui.label(RichText::new(count).small().color(p.muted));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(controls::small_button(tr(i18n::CLEAR))).clicked() {
                    self.lines.clear();
                    self.bytes = 0;
                    self.open = None;
                }
                let width = (ui.available_width() - 10.0).clamp(80.0, 220.0);
                controls::search_field(ui, &mut self.filter, tr(i18n::SEARCH), width);
            });
        });
        ui.separator();
        if self.lines.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(50.0);
                ui.label(RichText::new(tr(i18n::NO_MESSAGES_YET)).color(p.muted));
            });
            return;
        }
        let filter = fold(self.filter.trim());
        let shown: Vec<usize> = (0..self.lines.len())
            .filter(|i| filter.is_empty() || fold(&self.lines[*i].text).contains(&filter))
            .collect();
        let open = self
            .open
            .and_then(|n| n.checked_sub(self.dropped))
            .filter(|i| *i < self.lines.len());
        let height = ui.available_height();
        let mut clicked = None;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::ScrollArea::vertical()
                .id_salt("socket-lines")
                .max_height(if open.is_some() { height * 0.5 } else { height })
                .auto_shrink([false, open.is_some()])
                .stick_to_bottom(true)
                .show_rows(ui, ROW, shown.len(), |ui, rows| {
                    for i in &shown[rows] {
                        if self.line(ui, *i, open == Some(*i)) {
                            clicked = Some(*i);
                        }
                    }
                });
        });
        if let Some(i) = clicked {
            self.open = (open != Some(i)).then_some(i + self.dropped);
        }
        let Some(line) = open.and_then(|i| self.lines.get(i)) else {
            return;
        };
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(RichText::new(&line.at).small().monospace().color(p.muted));
            ui.label(
                RichText::new(size_text(line.text.len()))
                    .small()
                    .color(p.muted),
            );
            if ui.add(controls::small_button(tr(i18n::COPY))).clicked() {
                ui.ctx().copy_text(line.text.clone());
            }
        });
        let better = line
            .text
            .trim_start()
            .starts_with(['{', '['])
            .then(|| pretty::json(&line.text))
            .flatten();
        let (text, lang) = match &better {
            Some(text) => (text.as_str(), Lang::Json),
            None => (line.text.as_str(), Lang::Text),
        };
        egui::ScrollArea::both()
            .id_salt("socket-line")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                fields::code_view(ui, "socket-text", text, lang, wrap);
            });
    }

    /// One line of the list. `true`, clicked.
    fn line(&self, ui: &mut Ui, index: usize, open: bool) -> bool {
        let p = palette(ui);
        let Some(line) = self.lines.get(index) else {
            return false;
        };
        let size = egui::vec2(ui.available_width(), ROW);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::ListItem, true, open, &line.text)
        });
        if open {
            ui.painter().rect_filled(rect, 5.0, p.selection);
        } else if response.hovered() {
            ui.painter().rect_filled(rect, 5.0, p.hover);
        }
        let (icon, color): (&Icon, _) = match line.kind {
            Kind::Sent => (&icons::PUSH, p.accent_ink),
            Kind::Received => (&icons::PULL, p.ok),
            Kind::Note => (&icons::INFO, p.muted),
            Kind::Problem => (&icons::INFO, p.error),
        };
        let mid = rect.center().y;
        let at = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 13.0, mid),
            egui::vec2(14.0, 14.0),
        );
        icons::paint(ui.painter(), at, icon, color);
        ui.painter().text(
            egui::pos2(rect.left() + 28.0, mid),
            egui::Align2::LEFT_CENTER,
            &line.at,
            egui::FontId::monospace(10.5),
            p.muted,
        );
        // Only its start is laid out: a message may be long.
        let start: String = line
            .text
            .chars()
            .take(300)
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        let ink = match line.kind {
            Kind::Sent | Kind::Received => p.ink,
            Kind::Note => p.muted,
            Kind::Problem => p.error,
        };
        let room = rect.width() - 96.0;
        let job = crate::widgets::list::line_job(&start, theme::mono(), ink, room);
        let galley = ui.painter().layout_job(job);
        let top = mid - galley.size().y / 2.0;
        ui.painter()
            .galley(egui::pos2(rect.left() + 90.0, top), galley, ink);
        response.clicked()
    }
}

impl Drop for Socket {
    /// Closing the tab closes the connection.
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_has_a_limit() {
        let mut s = Socket::default();
        for i in 0..MOST_LINES + 10 {
            s.event(Event::Received(format!("{i}")));
        }
        assert_eq!(s.lines.len(), MOST_LINES);
        assert_eq!(s.lines[0].text, "10");
        assert_eq!(s.dropped, 10);
        s.event(Event::Received("x".repeat(MOST_BYTES)));
        assert_eq!(s.lines.len(), 1);
        assert!(!s.active());
    }
}
