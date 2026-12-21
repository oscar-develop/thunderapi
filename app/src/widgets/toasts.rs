//! Short confirmations in the top right corner that go away by themselves: a refresh done with
//! F5, an operation that finished. Errors that need reading stay in `notices`.

use std::time::{Duration, Instant};

use eframe::egui::{Align2, Area, Color32, Context, Frame, Id, Margin, RichText, Stroke, vec2};

use crate::theme::palette;

const SHOWN_FOR: Duration = Duration::from_secs(3);
const FADE: Duration = Duration::from_millis(400);
const MAX_SHOWN: usize = 4;

struct Toast {
    text: String,
    ok: bool,
    born: Instant,
}

#[derive(Default)]
pub struct Toasts {
    items: Vec<Toast>,
}

impl Toasts {
    pub fn push(&mut self, text: String, ok: bool) {
        // The same text again restarts its time instead of stacking a copy.
        self.items.retain(|t| t.text != text);
        self.items.push(Toast {
            text,
            ok,
            born: Instant::now(),
        });
        if self.items.len() > MAX_SHOWN {
            self.items.remove(0);
        }
    }

    pub fn show(&mut self, ctx: &Context) {
        self.items.retain(|t| t.born.elapsed() < SHOWN_FOR + FADE);
        if self.items.is_empty() {
            return;
        }
        Area::new(Id::unique("toasts"))
            .anchor(Align2::RIGHT_TOP, vec2(-16.0, 46.0))
            // Never in the way: clicks go through to what is underneath.
            .interactable(false)
            .show(ctx, |ui| {
                let p = palette(ui);
                for toast in self.items.iter().rev() {
                    let age = toast.born.elapsed();
                    let alpha = if age > SHOWN_FOR {
                        1.0 - (age - SHOWN_FOR).as_secs_f32() / FADE.as_secs_f32()
                    } else {
                        1.0
                    };
                    let accent = if toast.ok { p.ok } else { p.error };
                    let fade = |c: Color32| c.gamma_multiply(alpha.clamp(0.0, 1.0));
                    Frame::new()
                        .fill(fade(p.raised))
                        .stroke(Stroke::new(1.0, fade(accent)))
                        .corner_radius(8.0)
                        .inner_margin(Margin::symmetric(14, 10))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("●").color(fade(accent)));
                                ui.label(RichText::new(&toast.text).color(fade(p.ink)));
                            });
                        });
                    ui.add_space(6.0);
                }
            });
        ctx.request_repaint_after(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_text_is_not_stacked_and_old_ones_drop() {
        let mut toasts = Toasts::default();
        toasts.push("a".into(), true);
        toasts.push("a".into(), true);
        assert_eq!(toasts.items.len(), 1);
        for i in 0..10 {
            toasts.push(format!("{i}"), true);
        }
        assert_eq!(toasts.items.len(), MAX_SHOWN);
    }
}
