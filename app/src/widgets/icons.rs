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
pub const CHEVRON_UP: Icon = Icon {
    strokes: &[&[(5.5, 15.5), (12.0, 9.0), (18.5, 15.5)]],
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

pub const FOLD_ALL: Icon = Icon {
    strokes: &[
        &[(6.5, 4.5), (12.0, 10.0), (17.5, 4.5)],
        &[(6.5, 19.5), (12.0, 14.0), (17.5, 19.5)],
    ],
};
pub const UNFOLD_ALL: Icon = Icon {
    strokes: &[
        &[(6.5, 9.5), (12.0, 4.0), (17.5, 9.5)],
        &[(6.5, 14.5), (12.0, 20.0), (17.5, 14.5)],
    ],
};
/// A magnifying glass.
pub const SEARCH: Icon = Icon {
    strokes: &[
        &[
            (16.5, 10.5),
            (15.7, 13.5),
            (13.5, 15.7),
            (10.5, 16.5),
            (7.5, 15.7),
            (5.3, 13.5),
            (4.5, 10.5),
            (5.3, 7.5),
            (7.5, 5.3),
            (10.5, 4.5),
            (13.5, 5.3),
            (15.7, 7.5),
            (16.5, 10.5),
        ],
        &[(15.0, 15.0), (20.0, 20.0)],
    ],
};
/// A tick.
pub const CHECK: Icon = Icon {
    strokes: &[&[(5.0, 12.5), (10.0, 17.5), (19.0, 7.0)]],
};
/// Opens outside.
pub const EXTERNAL: Icon = Icon {
    strokes: &[
        &[(13.0, 4.0), (20.0, 4.0), (20.0, 11.0)],
        &[(20.0, 4.0), (11.0, 13.0)],
        &[
            (17.0, 14.0),
            (17.0, 20.0),
            (4.0, 20.0),
            (4.0, 7.0),
            (10.0, 7.0),
        ],
    ],
};
/// A sun: the appearance.
pub const SUN: Icon = Icon {
    strokes: &[
        &[
            (16.2, 12.0),
            (15.9, 13.6),
            (15.0, 15.0),
            (13.6, 15.9),
            (12.0, 16.2),
            (10.4, 15.9),
            (9.0, 15.0),
            (8.1, 13.6),
            (7.8, 12.0),
            (8.1, 10.4),
            (9.0, 9.0),
            (10.4, 8.1),
            (12.0, 7.8),
            (13.6, 8.1),
            (15.0, 9.0),
            (15.9, 10.4),
            (16.2, 12.0),
        ],
        &[(19.2, 12.0), (21.6, 12.0)],
        &[(17.1, 17.1), (18.8, 18.8)],
        &[(12.0, 19.2), (12.0, 21.6)],
        &[(6.9, 17.1), (5.2, 18.8)],
        &[(4.8, 12.0), (2.4, 12.0)],
        &[(6.9, 6.9), (5.2, 5.2)],
        &[(12.0, 4.8), (12.0, 2.4)],
        &[(17.1, 6.9), (18.8, 5.2)],
    ],
};
/// An i in a circle.
pub const INFO: Icon = Icon {
    strokes: &[
        &[
            (21.0, 12.0),
            (20.7, 14.3),
            (19.8, 16.5),
            (18.4, 18.4),
            (16.5, 19.8),
            (14.3, 20.7),
            (12.0, 21.0),
            (9.7, 20.7),
            (7.5, 19.8),
            (5.6, 18.4),
            (4.2, 16.5),
            (3.3, 14.3),
            (3.0, 12.0),
            (3.3, 9.7),
            (4.2, 7.5),
            (5.6, 5.6),
            (7.5, 4.2),
            (9.7, 3.3),
            (12.0, 3.0),
            (14.3, 3.3),
            (16.5, 4.2),
            (18.4, 5.6),
            (19.8, 7.5),
            (20.7, 9.7),
            (21.0, 12.0),
        ],
        &[(12.0, 11.0), (12.0, 16.5)],
        &[(12.0, 7.3), (12.0, 8.1)],
    ],
};
/// A question mark in a circle: the help.
pub const HELP: Icon = Icon {
    strokes: &[
        &[
            (21.0, 12.0),
            (20.7, 14.3),
            (19.8, 16.5),
            (18.4, 18.4),
            (16.5, 19.8),
            (14.3, 20.7),
            (12.0, 21.0),
            (9.7, 20.7),
            (7.5, 19.8),
            (5.6, 18.4),
            (4.2, 16.5),
            (3.3, 14.3),
            (3.0, 12.0),
            (3.3, 9.7),
            (4.2, 7.5),
            (5.6, 5.6),
            (7.5, 4.2),
            (9.7, 3.3),
            (12.0, 3.0),
            (14.3, 3.3),
            (16.5, 4.2),
            (18.4, 5.6),
            (19.8, 7.5),
            (20.7, 9.7),
            (21.0, 12.0),
        ],
        &[
            (9.2, 9.6),
            (9.6, 8.2),
            (10.7, 7.3),
            (12.1, 7.0),
            (13.6, 7.4),
            (14.6, 8.4),
            (14.7, 9.8),
            (14.0, 11.0),
            (12.6, 12.0),
            (12.0, 13.0),
            (12.0, 14.0),
        ],
        &[(12.0, 16.4), (12.0, 17.2)],
    ],
};
/// Curly brackets: the variables.
pub const BRACES: Icon = Icon {
    strokes: &[
        &[
            (9.0, 4.5),
            (7.2, 5.2),
            (6.8, 7.0),
            (6.8, 10.0),
            (4.5, 12.0),
            (6.8, 14.0),
            (6.8, 17.0),
            (7.2, 18.8),
            (9.0, 19.5),
        ],
        &[
            (15.0, 4.5),
            (16.8, 5.2),
            (17.2, 7.0),
            (17.2, 10.0),
            (19.5, 12.0),
            (17.2, 14.0),
            (17.2, 17.0),
            (16.8, 18.8),
            (15.0, 19.5),
        ],
    ],
};
/// A globe.
pub const GLOBE: Icon = Icon {
    strokes: &[
        &[
            (21.0, 12.0),
            (20.7, 14.3),
            (19.8, 16.5),
            (18.4, 18.4),
            (16.5, 19.8),
            (14.3, 20.7),
            (12.0, 21.0),
            (9.7, 20.7),
            (7.5, 19.8),
            (5.6, 18.4),
            (4.2, 16.5),
            (3.3, 14.3),
            (3.0, 12.0),
            (3.3, 9.7),
            (4.2, 7.5),
            (5.6, 5.6),
            (7.5, 4.2),
            (9.7, 3.3),
            (12.0, 3.0),
            (14.3, 3.3),
            (16.5, 4.2),
            (18.4, 5.6),
            (19.8, 7.5),
            (20.7, 9.7),
            (21.0, 12.0),
        ],
        &[(3.0, 12.0), (21.0, 12.0)],
        &[
            (16.0, 12.0),
            (15.7, 15.4),
            (14.8, 18.4),
            (13.5, 20.3),
            (12.0, 21.0),
            (10.5, 20.3),
            (9.2, 18.4),
            (8.3, 15.4),
            (8.0, 12.0),
            (8.3, 8.6),
            (9.2, 5.6),
            (10.5, 3.7),
            (12.0, 3.0),
            (13.5, 3.7),
            (14.8, 5.6),
            (15.7, 8.6),
            (16.0, 12.0),
        ],
    ],
};
/// A closed padlock.
pub const LOCK: Icon = Icon {
    strokes: &[
        &[
            (5.0, 11.0),
            (19.0, 11.0),
            (19.0, 21.0),
            (5.0, 21.0),
            (5.0, 11.0),
        ],
        &[
            (8.0, 11.0),
            (8.0, 7.5),
            (8.2, 6.3),
            (8.8, 5.1),
            (9.6, 4.3),
            (10.8, 3.7),
            (12.0, 3.5),
            (13.2, 3.7),
            (14.4, 4.3),
            (15.2, 5.1),
            (15.8, 6.3),
            (16.0, 7.5),
            (16.0, 11.0),
        ],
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
