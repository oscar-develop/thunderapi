//! Help while writing `{{variables}}`: the list of the ones that exist under the cursor, and
//! what the one under the mouse is worth.

use std::collections::HashMap;

use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::text_edit::{TextEditOutput, TextEditState};
use eframe::egui::{
    Align2, Area, Frame, Id, Key, Modifiers, Order, Pos2, RichText, Sense, TextEdit, Ui, vec2,
};
use thunderapi_core::Text;
use thunderapi_core::search::fold;

use crate::i18n::{self, tr};
use crate::theme::{self, palette};
use crate::widgets::list::line_job;

/// Names shown at once.
const SHOWN: usize = 8;

/// A variable that exists, with what it is worth and where that comes from.
#[derive(Clone, Debug)]
pub struct Known {
    pub value: String,
    pub from: Text,
}

/// The variables that exist where the text is used.
#[derive(Clone, Debug, Default)]
pub struct Names {
    pub known: HashMap<String, Known>,
}

impl Names {
    pub fn knows(&self, name: &str) -> bool {
        let name = name.trim();
        name.starts_with(['$', '?'])
            || name.starts_with("process.env.")
            || self.known.contains_key(name)
    }

    /// Adds one, over the same name of a lesser level. Only the start of a long value is kept:
    /// it is to be shown.
    pub fn add(&mut self, name: &str, value: &str, from: Text) {
        let mut shown: String = value.chars().take(200).collect();
        if shown.len() < value.len() {
            shown.push('…');
        }
        self.known
            .insert(name.to_owned(), Known { value: shown, from });
    }

    /// The names that go on with `typed`: first the ones that start with it.
    fn matching(&self, typed: &str) -> Vec<String> {
        let typed = fold(typed.trim());
        let mut found: Vec<(bool, &str)> = self
            .known
            .keys()
            .map(String::as_str)
            .chain(
                thunderapi_engine::dynamic::NAMES
                    .iter()
                    .copied()
                    .filter(|_| typed.starts_with('$')),
            )
            .filter_map(|name| {
                let at = fold(name).find(&typed)?;
                Some((at > 0, name))
            })
            .collect();
        found.sort();
        found.truncate(SHOWN);
        found.into_iter().map(|(_, name)| name.to_owned()).collect()
    }
}

/// The list open under a field, kept from one frame to the next.
#[derive(Clone, Default)]
struct Open {
    options: Vec<String>,
    at: usize,
    /// Characters: after the `{{`, and where the cursor is.
    from: usize,
    to: usize,
}

pub fn byte_at(text: &str, chars: usize) -> usize {
    text.char_indices()
        .nth(chars)
        .map_or(text.len(), |(i, _)| i)
}

/// Where the name being written starts, in characters, and the name so far.
fn being_written(text: &str, cursor: usize) -> Option<(usize, &str)> {
    let end = byte_at(text, cursor);
    let before = &text[..end];
    let open = before.rfind("{{")?;
    let name = &before[open + 2..];
    if name.contains(['}', '{', '\n', '"']) || name.len() > 80 {
        return None;
    }
    Some((before[..open + 2].chars().count(), name))
}

/// Puts the name in the text and the cursor after it.
fn accept(ui: &Ui, id: Id, text: &mut String, open: &Open, name: &str) {
    let (from, to) = (byte_at(text, open.from), byte_at(text, open.to));
    let rest = &text[to..];
    let close = if rest.starts_with("}}") { "" } else { "}}" };
    text.replace_range(from..to, &format!("{name}{close}"));
    let cursor = CCursor::new(open.from + name.chars().count() + 2);
    if let Some(mut state) = TextEditState::load(ui.ctx(), id) {
        state.cursor.set_char_range(Some(CCursorRange::one(cursor)));
        state.store(ui.ctx(), id);
    }
}

/// Shows a text field with this help. Returns its output and whether the text changed.
pub fn show(
    ui: &mut Ui,
    id: Id,
    text: &mut String,
    names: Option<&Names>,
    field: impl FnOnce(&mut Ui, &mut String) -> TextEditOutput,
) -> (TextEditOutput, bool) {
    let mut changed = false;
    let key = id.with("complete");
    let open: Open = ui.data(|d| d.get_temp(key)).unwrap_or_default();
    // The keys of the list are taken before the field sees them.
    if !open.options.is_empty() && ui.memory(|m| m.has_focus(id)) {
        let (up, down, enter) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::Enter)
                    || i.consume_key(Modifiers::NONE, Key::Tab),
            )
        });
        let n = open.options.len();
        if enter {
            accept(ui, id, text, &open, &open.options[open.at.min(n - 1)]);
            changed = true;
        } else if up || down {
            let at = if down {
                (open.at + 1) % n
            } else {
                (open.at + n - 1) % n
            };
            ui.data_mut(|d| d.insert_temp(key, Open { at, ..open }));
        }
    }
    let output = field(ui, text);
    changed |= output.response.response.changed();
    if let Some(names) = names {
        changed |= list(ui, id, text, names, &output);
        tooltip(text, names, &output);
    }
    (output, changed)
}

/// A list under the text being written: each row with its name and, at the right, a detail. Only
/// the rows around the one in turn are drawn. Returns the one clicked.
pub fn popup(
    ui: &Ui,
    key: Id,
    at: Pos2,
    rows: &[(&str, &str)],
    current: usize,
    footer: impl FnOnce(&mut Ui),
) -> Option<usize> {
    let p = palette(ui);
    let mut picked = None;
    let first = current
        .saturating_sub(SHOWN / 2)
        .min(rows.len().saturating_sub(SHOWN));
    Area::new(key)
        .order(Order::Foreground)
        .pivot(Align2::LEFT_TOP)
        .constrain(true)
        .fixed_pos(at)
        .show(ui.ctx(), |ui| {
            Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_max_width(340.0);
                ui.spacing_mut().item_spacing.y = 1.0;
                for (i, (name, detail)) in rows.iter().enumerate().skip(first).take(SHOWN) {
                    let (rect, row) = ui.allocate_exact_size(vec2(340.0, 24.0), Sense::click());
                    if i == current {
                        ui.painter().rect_filled(rect, 5.0, p.selection);
                    } else if row.hovered() {
                        ui.painter().rect_filled(rect, 5.0, p.hover);
                    }
                    let job = line_job(name, theme::mono(), p.ink, 190.0);
                    let galley = ui.painter().layout_job(job);
                    let y = rect.center().y - galley.size().y / 2.0;
                    let left = rect.left() + 8.0;
                    let end = left + galley.size().x;
                    ui.painter().galley((left, y).into(), galley, p.ink);
                    if !detail.is_empty() {
                        let room = rect.right() - 8.0 - end - 16.0;
                        let job = line_job(detail, theme::small(), p.muted, room);
                        let galley = ui.painter().layout_job(job);
                        let at = rect.right() - 8.0 - galley.size().x;
                        let y = rect.center().y - galley.size().y / 2.0;
                        ui.painter().galley((at, y).into(), galley, p.muted);
                    }
                    if row.is_pointer_button_down_on() {
                        picked = Some(i);
                    }
                }
                footer(ui);
            });
        });
    picked
}

fn list(ui: &mut Ui, id: Id, text: &mut String, names: &Names, output: &TextEditOutput) -> bool {
    let key = id.with("complete");
    let response = &output.response.response;
    let old: Open = ui.data(|d| d.get_temp(key)).unwrap_or_default();
    // In the frame of a click on the list the field has already lost the focus.
    let focused = response.has_focus() || (response.lost_focus() && !old.options.is_empty());
    let cursor = output.cursor_range.map(|r| r.primary.index.0);
    let written = cursor
        .filter(|_| focused)
        .and_then(|c| Some((c, being_written(text, c)?)));
    let Some((cursor, (from, typed))) = written else {
        if !old.options.is_empty() {
            ui.data_mut(|d| d.remove::<Open>(key));
        }
        return false;
    };
    let options = names.matching(typed);
    let at = if options == old.options { old.at } else { 0 };
    let open = Open {
        options,
        at,
        from,
        to: cursor,
    };
    ui.data_mut(|d| d.insert_temp(key, open.clone()));
    if open.options.is_empty() {
        return false;
    }
    let caret = output.galley.pos_from_cursor(CCursor::new(from));
    let below = output.galley_pos + caret.left_bottom().to_vec2() + vec2(-8.0, 6.0);
    let rows: Vec<(&str, &str)> = open
        .options
        .iter()
        .map(|name| {
            let value = names.known.get(name).map_or("", |k| k.value.as_str());
            (name.as_str(), value)
        })
        .collect();
    let picked = popup(ui, key, below, &rows, open.at, |_| {});
    let Some(row) = picked else { return false };
    accept(ui, id, text, &open, &open.options[row]);
    ui.data_mut(|d| d.remove::<Open>(key));
    ui.memory_mut(|m| m.request_focus(id));
    true
}

/// Over a `{{name}}`, its value and where it comes from.
fn tooltip(text: &str, names: &Names, output: &TextEditOutput) {
    let response = &output.response.response;
    let Some(pointer) = response.hover_pos().filter(|_| text.contains("{{")) else {
        return;
    };
    let local = pointer - output.galley_pos;
    // Right of the end of a line there is nothing under the mouse.
    let cursor = output.galley.cursor_from_pos(local);
    let caret = output.galley.pos_from_cursor(cursor);
    if (caret.center().x - local.x).abs() > 12.0 || (caret.center().y - local.y).abs() > 16.0 {
        return;
    }
    let at = byte_at(text, cursor.index.0);
    let Some(open) = text[..at].rfind("{{") else {
        return;
    };
    let Some(end) = text[open..].find("}}").map(|e| open + e) else {
        return;
    };
    if at > end + 2 {
        return;
    }
    let name = text[open + 2..end].trim().to_owned();
    let known = names.known.get(&name).cloned();
    response.clone().on_hover_ui_at_pointer(|ui| {
        let p = palette(ui);
        ui.set_max_width(420.0);
        match known {
            Some(known) => {
                ui.label(RichText::new(known.value).monospace());
                ui.label(RichText::new(tr(known.from)).small().color(p.muted));
            }
            None if name.starts_with('$') => {
                ui.label(tr(i18n::VAR_GENERATED));
            }
            None if name.starts_with('?') => {
                ui.label(tr(i18n::VAR_ASKED));
            }
            None if name.starts_with("process.env.") => {
                ui.label(tr(i18n::VAR_PROCESS));
            }
            None => {
                ui.label(RichText::new(tr(i18n::VAR_UNKNOWN)).color(p.error));
            }
        }
    });
}

/// The id of the next text field of `ui`, known before drawing it.
pub fn next_id(ui: &Ui) -> Id {
    ui.next_auto_id().with("variables")
}

/// A one-line field, ready for [`show`].
pub fn line<'t>(text: &'t mut String, id: Id) -> TextEdit<'t> {
    TextEdit::singleline(text)
        .id(id)
        .font(theme::mono())
        .align(Align2::LEFT_CENTER)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_being_written() {
        assert_eq!(being_written("a/{{ba", 6), Some((4, "ba")));
        assert_eq!(being_written("ñ {{ba}} x", 10), None);
        assert_eq!(being_written("{{a}}{{", 7), Some((7, "")));
        assert_eq!(being_written("{\"a\": {{", 8), Some((8, "")));
        assert_eq!(being_written("plain", 3), None);
    }

    #[test]
    fn the_ones_that_start_like_it_go_first() {
        let mut names = Names::default();
        for name in ["apiBase", "baseUrl", "Basé", "other"] {
            names.add(name, "x", i18n::NAME);
        }
        assert_eq!(names.matching("base"), ["Basé", "baseUrl", "apiBase"]);
        assert!(names.matching("$gu") == ["$guid"]);
        assert!(names.knows("$guid") && names.knows(" other ") && !names.knows("nope"));
    }
}
