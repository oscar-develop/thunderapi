//! Vector icons drawn with strokes: sharp at any scale and without a separate font.

use eframe::egui::{Color32, Painter, Rect, Response, Role, Sense, Stroke, Ui, WidgetInfo, vec2};

use crate::theme::palette;

/// An icon as polylines in a 24×24 box.
#[derive(Clone, Copy, Debug)]
pub struct Icon {
    pub strokes: &'static [&'static [(f32, f32)]],
}

pub const PLUS: Icon = Icon {
    strokes: &[&[(12.0, 5.0), (12.0, 19.0)], &[(5.0, 12.0), (19.0, 12.0)]],
};
pub const CLOSE: Icon = Icon {
    strokes: &[&[(6.5, 6.5), (17.5, 17.5)], &[(17.5, 6.5), (6.5, 17.5)]],
};
pub const CHEVRON_RIGHT: Icon = Icon {
    strokes: &[&[(9.0, 5.5), (15.5, 12.0), (9.0, 18.5)]],
};
pub const CHEVRON_DOWN: Icon = Icon {
    strokes: &[&[(5.5, 9.0), (12.0, 15.5), (18.5, 9.0)]],
};
pub const TRASH: Icon = Icon {
    strokes: &[
        &[(4.5, 7.0), (19.5, 7.0)],
        &[(9.0, 7.0), (9.0, 4.0), (15.0, 4.0), (15.0, 7.0)],
        &[(6.5, 7.0), (7.5, 20.0), (16.5, 20.0), (17.5, 7.0)],
    ],
};
/// Two sheets, one on top of the other.
/// A sheet with a plus: another one like it.
pub const SLIDERS: Icon = Icon {
    strokes: &[
        &[(4.0, 8.0), (20.0, 8.0)],
        &[(4.0, 16.0), (20.0, 16.0)],
        &[(9.0, 5.0), (9.0, 11.0)],
        &[(15.0, 13.0), (15.0, 19.0)],
    ],
};

/// The GitHub mark: the cat's head and its tail.
pub const GITHUB: Icon = Icon {
    strokes: &[
        &[
            (15.0, 22.0),
            (15.0, 18.0),
            (14.8, 16.2),
            (14.0, 14.5),
            (17.0, 14.3),
            (19.2, 12.6),
            (20.0, 9.0),
            (19.8, 7.0),
            (19.0, 5.5),
            (19.3, 3.8),
            (19.0, 2.0),
            (16.0, 3.5),
            (12.0, 3.1),
            (8.0, 3.5),
            (5.0, 2.0),
            (4.7, 3.8),
            (5.0, 5.5),
            (4.2, 7.2),
            (4.0, 9.0),
            (4.8, 12.6),
            (7.0, 14.3),
            (10.0, 14.5),
            (9.4, 15.3),
            (9.1, 16.3),
            (9.0, 18.0),
            (9.0, 22.0),
        ],
        &[
            (9.0, 18.0),
            (6.5, 18.8),
            (4.5, 18.3),
            (3.5, 16.8),
            (2.0, 16.0),
        ],
    ],
};

/// A commit: a dot on a line.
/// Arrow down into a tray.
pub const PULL: Icon = Icon {
    strokes: &[
        &[(12.0, 3.5), (12.0, 15.0)],
        &[(7.0, 10.5), (12.0, 15.0), (17.0, 10.5)],
        &[(4.0, 15.0), (4.0, 20.0), (20.0, 20.0), (20.0, 15.0)],
    ],
};
/// Arrow up out of a tray.
pub const PUSH: Icon = Icon {
    strokes: &[
        &[(12.0, 15.0), (12.0, 3.5)],
        &[(7.0, 8.0), (12.0, 3.5), (17.0, 8.0)],
        &[(4.0, 15.0), (4.0, 20.0), (20.0, 20.0), (20.0, 15.0)],
    ],
};
/// Arrow down to a line.
/// A line that forks.
/// Two lines that join.
/// A box with its lid.
/// Undo arrow.
/// A price tag.
/// A prompt in a window.
/// A folder.
pub const FOLDER: Icon = Icon {
    strokes: &[&[
        (3.0, 6.0),
        (9.0, 6.0),
        (11.0, 8.5),
        (21.0, 8.5),
        (21.0, 19.0),
        (3.0, 19.0),
        (3.0, 6.0),
    ]],
};
/// A sheet with a folded corner.
/// A clock.
/// A magnifying glass.
/// A list with ticks.
/// A circular arrow.
/// A globe.
/// A box inside a box.
/// A triangle with an exclamation mark.
/// A tick.
/// A keyboard.
pub const KEYBOARD: Icon = Icon {
    strokes: &[
        &[
            (2.5, 6.0),
            (21.5, 6.0),
            (21.5, 18.0),
            (2.5, 18.0),
            (2.5, 6.0),
        ],
        &[(6.0, 10.0), (7.0, 10.0)],
        &[(10.0, 10.0), (11.0, 10.0)],
        &[(14.0, 10.0), (15.0, 10.0)],
        &[(17.5, 10.0), (18.5, 10.0)],
        &[(7.0, 14.5), (17.0, 14.5)],
    ],
};
/// A book: a repository.
pub const REPO: Icon = Icon {
    strokes: &[
        &[(6.0, 3.0), (19.0, 3.0), (19.0, 21.0), (6.0, 21.0)],
        &[
            (6.0, 3.0),
            (4.2, 3.7),
            (3.5, 5.5),
            (4.2, 7.3),
            (6.0, 8.0),
            (6.0, 18.5),
        ],
        &[
            (3.5, 5.5),
            (3.5, 18.5),
            (3.8, 19.8),
            (4.8, 20.7),
            (6.0, 21.0),
        ],
        &[(9.5, 7.5), (15.5, 7.5)],
    ],
};

pub fn paint(painter: &Painter, rect: Rect, icon: &Icon, color: Color32) {
    let scale = rect.width() / 24.0;
    let stroke = Stroke::new((1.7 * scale).max(1.2), color);
    for path in icon.strokes {
        let points = path
            .iter()
            .map(|(x, y)| rect.min + vec2(*x, *y) * scale)
            .collect();
        painter.line(points, stroke);
    }
}

/// Square button with an icon. `label` is the accessible name and the tooltip.
pub fn icon_button(ui: &mut Ui, icon: &Icon, label: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    let p = palette(ui);
    let active = response.hovered() || response.has_focus();
    if active {
        ui.painter().rect_filled(rect, 5.0, p.hover);
    }
    let color = if active { p.ink } else { p.muted };
    paint(ui.painter(), rect.shrink(4.5), icon, color);
    response.on_hover_text(label)
}
