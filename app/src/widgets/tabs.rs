//! Tab bar (repositories and settings). Tabs are reordered by dragging, the right button opens
//! a menu with Rename and Duplicate (if the tab allows them) and Close, and the "+" after them
//! opens the repository list. A repository tab shows the commits to pull and push, so they are
//! seen without opening it.

use std::sync::Arc;

use super::icons::{self, Icon};

use crate::i18n::{self, tr};
use crate::theme::{self, palette};
use eframe::egui::{
    Color32, CornerRadius, CursorIcon, FontId, Galley, PointerButton, Rect, Role, ScrollArea,
    Sense, Stroke, Ui, WidgetInfo, pos2, scroll_area::ScrollBarVisibility, vec2,
};

/// Size of the pull and push icons in a tab.
const COUNT_ICON: f32 = 13.0;

const HEIGHT: f32 = 36.0;
const MAX_TITLE: f32 = 200.0;
/// Gap between tabs.
const GAP: f32 = 2.0;

pub struct Tab<'a> {
    pub title: &'a str,
    /// Small line above the title.
    pub subtitle: Option<&'a str>,
    pub icon: Option<Icon>,
    /// Status dot next to the title.
    pub dot: Option<Color32>,
    /// Commits to pull and to push: a badge each when not 0.
    pub pull: u32,
    pub push: u32,
    /// Shown when hovering the tab (the repository's folder).
    pub hint: Option<&'a str>,
    /// Offers "Rename" in the right-click menu.
    pub renamable: bool,
    /// Offers "Duplicate" in the right-click menu.
    pub duplicable: bool,
    /// Shows the close button; the repository list is always there.
    pub closable: bool,
}

impl<'a> Tab<'a> {
    pub fn new(title: &'a str) -> Self {
        Self {
            title,
            subtitle: None,
            icon: None,
            dot: None,
            pull: 0,
            push: 0,
            hint: None,
            renamable: false,
            duplicable: false,
            closable: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabEvent {
    Select(usize),
    Close(usize),
    Rename(usize),
    Duplicate(usize),
    /// The "+" after the tabs: opens the repository list to open another one.
    New,
    /// Dragged from `from` to `to` (final position, already without the tab in its old place).
    Move {
        from: usize,
        to: usize,
    },
}

pub fn tabs(ui: &mut Ui, salt: &str, items: &[Tab<'_>], active: usize) -> Option<TabEvent> {
    let p = palette(ui);
    let mut event = None;
    let bar = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), HEIGHT));
    ui.painter().rect_filled(bar, 0.0, p.panel);
    ui.painter()
        .hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, p.line));
    ScrollArea::horizontal()
        .id_salt(salt)
        .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            ui.horizontal(|ui| {
                ui.add_space(4.0);
                let mut rects = Vec::with_capacity(items.len());
                let mut dragging = None;
                let mut dropped = None;
                for (i, tab) in items.iter().enumerate() {
                    let (rect, response, e) = one(ui, tab, i, i == active);
                    rects.push(rect);
                    if response.dragged() {
                        dragging = Some(i);
                    }
                    if response.drag_stopped() {
                        dropped = Some(i);
                    }
                    if let Some(e) = e {
                        event = Some(e);
                    }
                }
                ui.add_space(4.0);
                ui.allocate_ui(vec2(24.0, HEIGHT), |ui| {
                    ui.centered_and_justified(|ui| {
                        if icons::icon_button(ui, &icons::PLUS, tr(i18n::OPEN_ANOTHER_REPO))
                            .clicked()
                        {
                            event = Some(TabEvent::New);
                        }
                    });
                });
                let pointer = ui.input(|i| i.pointer.latest_pos());
                if let (Some(from), Some(pointer)) = (dragging.or(dropped), pointer) {
                    let slot = rects.iter().filter(|r| r.center().x < pointer.x).count();
                    let to = if slot > from { slot - 1 } else { slot };
                    if dragging.is_some() {
                        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                        if to != from {
                            let x = match slot {
                                0 => rects[0].left() - GAP / 2.0,
                                n => rects[n - 1].right() + GAP / 2.0,
                            };
                            let y = rects[from].y_range().shrink(6.0);
                            ui.painter().vline(x, y, Stroke::new(2.0, p.accent));
                        }
                    } else if to != from {
                        event = Some(TabEvent::Move { from, to });
                    }
                }
            });
        });
    event
}

/// Applies a `Move` to the list and keeps the same tab selected.
pub fn move_tab<T>(items: &mut Vec<T>, active: &mut usize, from: usize, to: usize) {
    if from >= items.len() || to >= items.len() || from == to {
        return;
    }
    let item = items.remove(from);
    items.insert(to, item);
    *active = if *active == from {
        to
    } else if from < *active && *active <= to {
        *active - 1
    } else if to <= *active && *active < from {
        *active + 1
    } else {
        *active
    };
}

fn one(
    ui: &mut Ui,
    tab: &Tab<'_>,
    index: usize,
    selected: bool,
) -> (Rect, eframe::egui::Response, Option<TabEvent>) {
    let p = palette(ui);
    let color = if selected { p.ink } else { p.muted };
    let galley = ui
        .painter()
        .layout_job(line_job(tab.title, theme::body(), color, MAX_TITLE));
    let sub = tab.subtitle.map(|s| {
        ui.painter()
            .layout_job(line_job(s, theme::small(), p.muted, MAX_TITLE))
    });
    let title = galley.size();
    let text_width = title.x.max(sub.as_ref().map_or(0.0, |s| s.size().x));
    let lead = if tab.icon.is_some() { 22.0 } else { 0.0 };
    let dot_width = if tab.dot.is_some() { 14.0 } else { 0.0 };
    let counts: Vec<(&Icon, Arc<Galley>)> = [(&icons::PULL, tab.pull), (&icons::PUSH, tab.push)]
        .into_iter()
        .filter(|(_, n)| *n > 0)
        .map(|(icon, n)| {
            let text =
                ui.painter()
                    .layout_no_wrap(count_text(n), FontId::proportional(10.0), p.on_accent);
            (icon, text)
        })
        .collect();
    let counts_width: f32 = counts
        .iter()
        .map(|(_, t)| 6.0 + COUNT_ICON + 1.0 + pill_width(t))
        .sum();
    let width = 12.0
        + lead
        + text_width
        + dot_width
        + counts_width
        + if tab.closable { 32.0 } else { 12.0 };
    let (rect, response) = ui.allocate_exact_size(vec2(width, HEIGHT), Sense::click_and_drag());
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, tab.title));
    let hovered = response.contains_pointer();
    let body = Rect::from_min_max(pos2(rect.left(), rect.top() + 4.0), rect.max);
    let corners = CornerRadius {
        nw: 7,
        ne: 7,
        sw: 0,
        se: 0,
    };

    let painter = ui.painter();
    if selected {
        painter.rect_filled(body, corners, p.bg);
        // The whole rounded border, in the brand colour, marks the open tab.
        painter.rect_stroke(
            body,
            corners,
            Stroke::new(0.75, p.accent.gamma_multiply(0.7)),
            eframe::egui::StrokeKind::Inside,
        );
        // No bottom border: the tab joins its content.
        painter.rect_filled(
            Rect::from_min_max(
                pos2(body.left() + 1.0, body.bottom() - 1.0),
                pos2(body.right() - 1.0, body.bottom()),
            ),
            0.0,
            p.bg,
        );
    } else if hovered || response.dragged() {
        painter.rect_filled(body.shrink2(vec2(0.0, 1.0)), corners, p.raised);
    }

    let mut x = rect.left() + 12.0;
    let y = body.center().y;
    if let Some(icon) = &tab.icon {
        let at = Rect::from_min_size(pos2(x, y - 8.0), vec2(16.0, 16.0));
        icons::paint(painter, at, icon, color);
        x += lead;
    }
    let title_y = match &sub {
        Some(sub) => {
            let total = sub.size().y + title.y - 2.0;
            let top = (y - total / 2.0).round();
            painter.galley(pos2(x, top), sub.clone(), p.muted);
            top + sub.size().y - 2.0
        }
        None => (y - title.y / 2.0).round(),
    };
    painter.galley(pos2(x, title_y), galley, color);
    if let Some(dot) = tab.dot {
        painter.circle_filled(pos2(x + text_width + 9.0, y), 3.0, dot);
    }
    // Pull and push, as in the repository's toolbar: the arrow and the number in an accent pill.
    let mut cx = x + text_width + dot_width;
    for (icon, text) in counts {
        cx += 6.0;
        let at = Rect::from_min_size(pos2(cx, y - COUNT_ICON / 2.0), vec2(COUNT_ICON, COUNT_ICON));
        icons::paint(painter, at, icon, p.accent);
        cx += COUNT_ICON + 1.0;
        let pill = Rect::from_min_size(pos2(cx, y - 8.0), vec2(pill_width(&text), 16.0));
        painter.rect_filled(pill, 8.0, p.accent);
        painter.galley(pill.center() - text.size() / 2.0, text, p.on_accent);
        cx = pill.right();
    }

    let close = Rect::from_center_size(pos2(rect.right() - 17.0, y), vec2(18.0, 18.0));
    let button = ui.interact(close, response.id.with("close"), Sense::click());
    button.widget_info(|| {
        let label = format!("{} {}", tr(i18n::CLOSE), tab.title);
        WidgetInfo::labeled(Role::Button, true, label)
    });
    if tab.closable && (selected || hovered) {
        if button.hovered() {
            ui.painter().circle_filled(close.center(), 9.0, p.hover);
        }
        icons::paint(ui.painter(), close.shrink(3.0), &icons::CLOSE, p.muted);
    }
    let response = match tab.hint {
        Some(hint) if !response.dragged() => response.on_hover_text(hint),
        _ => response,
    };
    let mut menu = None;
    response.context_menu(|ui| {
        if tab.renamable && ui.button(tr(i18n::RENAME)).clicked() {
            menu = Some(TabEvent::Rename(index));
        }
        if tab.duplicable && ui.button(tr(i18n::DUPLICATE)).clicked() {
            menu = Some(TabEvent::Duplicate(index));
        }
        if tab.closable && ui.button(tr(i18n::CLOSE)).clicked() {
            menu = Some(TabEvent::Close(index));
        }
    });
    let close_clicked = button.clicked() || response.clicked_by(PointerButton::Middle);
    let event = if tab.closable && close_clicked {
        Some(TabEvent::Close(index))
    } else if response.clicked() {
        Some(TabEvent::Select(index))
    } else {
        menu
    };
    (rect, response, event)
}

/// The number in a badge: up to 99, then "99+".
pub fn count_text(n: u32) -> String {
    if n > 99 {
        "99+".to_owned()
    } else {
        n.to_string()
    }
}

fn pill_width(text: &Galley) -> f32 {
    (text.size().x + 8.0).max(16.0)
}

/// One line of text cut to `width`, with no line breaks or control characters: titles of any
/// size cost the same to lay out.
fn line_job(
    text: &str,
    font: eframe::egui::FontId,
    color: eframe::egui::Color32,
    width: f32,
) -> eframe::egui::text::LayoutJob {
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
    let mut job = eframe::egui::text::LayoutJob::single_section(
        shown,
        eframe::egui::TextFormat::simple(font, color),
    );
    job.wrap = eframe::egui::text::TextWrapping::truncate_at_width(width.max(1.0));
    job.break_on_newline = false;
    job
}
#[cfg(test)]
mod tests {
    use super::{count_text, move_tab};

    #[test]
    fn counts_are_capped() {
        assert_eq!(count_text(3), "3");
        assert_eq!(count_text(120), "99+");
    }

    #[test]
    fn moving_keeps_the_active_tab() {
        let mut items = vec!['a', 'b', 'c', 'd'];
        let mut active = 1; // b
        move_tab(&mut items, &mut active, 0, 2);
        assert_eq!(items, ['b', 'c', 'a', 'd']);
        assert_eq!(items[active], 'b');
        move_tab(&mut items, &mut active, 3, 0);
        assert_eq!(items, ['d', 'b', 'c', 'a']);
        assert_eq!(items[active], 'b');
        move_tab(&mut items, &mut active, 1, 3);
        assert_eq!(items, ['d', 'c', 'a', 'b']);
        assert_eq!((items[active], active), ('b', 3));
        move_tab(&mut items, &mut active, 9, 0);
        assert_eq!(items, ['d', 'c', 'a', 'b']);
    }
}
