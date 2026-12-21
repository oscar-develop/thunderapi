//! Virtualized list with selection and keyboard. The table, the tree and the viewers build on it.

use eframe::egui::{
    Event, EventFilter, FontId, Id, Key, Modifiers, Painter, Pos2, Rect, Response, Sense, Ui,
    text::{LayoutJob, TextFormat, TextWrapping},
};

use std::collections::BTreeSet;

use super::scroll::{Viewport, VirtualScroll};
use crate::theme::palette;

#[derive(Default)]
pub struct ListState {
    pub scroll: VirtualScroll,
    pub selected: Option<usize>,
    /// With `multi`, Ctrl+click adds or removes rows and Shift+click (or Shift+arrows) takes a
    /// range; `marked` are the rows chosen, the `selected` one among them.
    pub multi: bool,
    pub marked: BTreeSet<usize>,
    anchor: Option<usize>,
}

pub struct ListOutput {
    pub viewport: Viewport,
    pub response: Response,
    /// Row clicked and the mouse position.
    pub clicked: Option<(usize, Pos2)>,
    /// Double click or Enter.
    pub opened: Option<usize>,
    /// `opened` came from a double click, not from Enter.
    pub double: bool,
    pub copy: bool,
}

pub struct ListSpec {
    pub rect: Rect,
    pub row_height: f32,
    pub total: usize,
    pub content_width: f32,
    /// Paints the background of the selected row and the one under the mouse.
    pub highlight: bool,
}

impl ListSpec {
    /// List that fills all the available space, without horizontal scrolling.
    pub fn fill(ui: &Ui, row_height: f32, total: usize) -> Self {
        Self {
            rect: ui.available_rect_before_wrap(),
            row_height,
            total,
            content_width: 0.0,
            highlight: true,
        }
    }
}

impl ListState {
    /// Handles the input and calls `draw` once per visible row.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        id: Id,
        spec: &ListSpec,
        mut draw: impl FnMut(&Painter, &Viewport, usize),
    ) -> ListOutput {
        let total = spec.total;
        ui.allocate_rect(spec.rect, Sense::hover());
        // The list may have shrunk since the last frame.
        self.selected = self.selected.filter(|s| *s < total);
        self.marked.retain(|s| *s < total);

        let has_focus = ui.memory(|m| m.has_focus(id));
        let (mut opened, mut copy, mut double) = (None, false, false);
        if has_focus {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    id,
                    EventFilter {
                        vertical_arrows: true,
                        horizontal_arrows: true,
                        ..Default::default()
                    },
                );
            });
            if let Some((row, shift)) = self.keyboard(ui, total) {
                self.choose(row, false, shift);
                self.scroll.reveal(row);
            }
            if self.multi && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::A)) {
                self.marked = (0..total).collect();
            }
            if ui.input(|i| i.key_pressed(Key::Enter)) {
                opened = self.selected;
            }
            copy = ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Copy)));
        }

        let viewport = self.scroll.show(
            ui,
            id.with("scroll"),
            spec.rect,
            spec.row_height,
            total,
            spec.content_width,
        );
        let response = ui.interact(viewport.rect, id, Sense::click());
        let mut clicked = None;
        if let Some(pos) = response.interact_pointer_pos()
            && (response.clicked() || response.secondary_clicked())
        {
            response.request_focus();
            if let Some(row) = viewport.row_at(pos.y) {
                let mods = ui.input(|i| i.modifiers);
                // A right click on a row already chosen keeps the choice, for its menu.
                if !(response.secondary_clicked() && self.marked.contains(&row)) {
                    self.choose(row, mods.command, mods.shift);
                }
                clicked = Some((row, pos));
                if response.double_clicked() {
                    opened = Some(row);
                    double = true;
                }
            }
        }

        let painter = ui.painter_at(viewport.rect);
        let hovered = response.hover_pos().and_then(|p| viewport.row_at(p.y));
        let p = palette(ui);
        for row in viewport.rows.clone() {
            if spec.highlight {
                let rect = viewport.row_rect(row);
                let chosen = if self.marked.is_empty() {
                    self.selected == Some(row)
                } else {
                    self.marked.contains(&row)
                };
                if chosen {
                    painter.rect_filled(rect, 0.0, p.selection);
                } else if hovered == Some(row) {
                    painter.rect_filled(rect, 0.0, p.raised);
                }
            }
            draw(&painter, &viewport, row);
        }
        ListOutput {
            viewport,
            response,
            clicked,
            opened,
            double,
            copy,
        }
    }

    /// Moves the selection to `row`: alone, adding or removing it (`toggle`) or as the end of a
    /// range from the last row chosen (`range`). Without `multi` it is always alone.
    pub fn choose(&mut self, row: usize, toggle: bool, range: bool) {
        self.selected = Some(row);
        if !self.multi {
            self.marked.clear();
            return;
        }
        if range {
            let anchor = self.anchor.unwrap_or(row);
            self.marked = (anchor.min(row)..=anchor.max(row)).collect();
        } else if toggle {
            // The first Ctrl+click keeps the row that was open.
            if self.marked.is_empty()
                && let Some(anchor) = self.anchor
            {
                self.marked.insert(anchor);
            }
            if !self.marked.remove(&row) {
                self.marked.insert(row);
            }
            self.anchor = Some(row);
        } else {
            self.marked = BTreeSet::from([row]);
            self.anchor = Some(row);
        }
    }

    /// The row the keyboard moves to, and whether Shift was held.
    fn keyboard(&self, ui: &Ui, total: usize) -> Option<(usize, bool)> {
        let last = total.checked_sub(1)?;
        let page = self.scroll.page();
        let at = self.selected;
        let multi = self.multi;
        let mut shift = false;
        ui.input_mut(|i| {
            let mut press = |key| {
                if i.consume_key(Modifiers::NONE, key) {
                    true
                } else if multi && i.consume_key(Modifiers::SHIFT, key) {
                    shift = true;
                    true
                } else {
                    false
                }
            };
            if press(Key::ArrowDown) {
                Some(at.map_or(0, |r| r + 1))
            } else if press(Key::ArrowUp) {
                Some(at.map_or(0, |r| r.saturating_sub(1)))
            } else if press(Key::PageDown) {
                Some(at.unwrap_or(0) + page)
            } else if press(Key::PageUp) {
                Some(at.unwrap_or(0).saturating_sub(page))
            } else if press(Key::Home) {
                Some(0)
            } else if press(Key::End) {
                Some(last)
            } else {
                None
            }
        })
        .map(|row| (row.min(last), shift))
    }
}

/// Single-line text clipped to the width. Only what can be seen is laid out, so
/// a value of several megabytes costs the same as a short one.
pub fn line_job(text: &str, font: FontId, color: eframe::egui::Color32, width: f32) -> LayoutJob {
    let max_chars = (width / 3.0).max(1.0) as usize + 1;
    let mut shown = String::with_capacity(max_chars.min(text.len()));
    for c in text.chars().take(max_chars) {
        shown.push(match c {
            '\n' => '↵',
            '\t' => ' ',
            c if c.is_control() => '·',
            c => c,
        });
    }
    let mut job = LayoutJob::single_section(shown, TextFormat::simple(font, color));
    job.wrap = TextWrapping::truncate_at_width(width.max(1.0));
    job.break_on_newline = false;
    job
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::Harness;
    use std::ops::Range;

    const TOTAL: usize = 10_000_000;

    #[test]
    fn ten_million_rows_stay_exact_and_only_visible_ones_are_drawn() {
        let id = Id::unique("list");
        let mut h = Harness::builder()
            .with_size(eframe::egui::vec2(300.0, 400.0))
            .build_ui_state(
                move |ui, (list, drawn): &mut (ListState, Range<usize>)| {
                    let spec = ListSpec::fill(ui, 20.0, TOTAL);
                    let out = list.show(ui, id, &spec, |_, view, row| {
                        // Contiguous rows exactly 20 points apart, also at the end of the list.
                        let next = view.row_rect(row + 1).top();
                        assert_eq!(next - view.row_rect(row).top(), 20.0);
                    });
                    *drawn = out.viewport.rows;
                },
                (ListState::default(), 0..0),
            );
        h.run_steps(2);
        assert!(h.state().1.len() <= 21, "{:?}", h.state().1);

        h.hover_at(Pos2::new(100.0, 50.0));
        h.drag_at(Pos2::new(100.0, 50.0));
        h.drop_at(Pos2::new(100.0, 50.0));
        h.run_steps(2);
        assert!(h.state().0.selected.is_some_and(|row| row < 5));

        h.key_press(Key::End);
        h.run_steps(2);
        assert_eq!(h.state().0.selected, Some(TOTAL - 1));
        assert_eq!(h.state().1.end, TOTAL);

        // One row up and down doesn't move the view.
        let top = h.state().0.scroll.top();
        h.key_press(Key::ArrowUp);
        h.run_steps(2);
        assert_eq!(h.state().0.selected, Some(TOTAL - 2));
        assert_eq!(h.state().0.scroll.top(), top);

        h.key_press(Key::Home);
        h.run_steps(2);
        assert_eq!(h.state().0.selected, Some(0));
        assert_eq!(h.state().1.start, 0);
    }
}
