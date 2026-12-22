//! Confirmation of actions that lose work.

use eframe::egui::{Button, Context, RichText};

use crate::i18n::{self, tr};
use crate::theme::{self, dialog, palette};

pub struct Confirm {
    title: String,
    body: String,
    action: String,
}

impl Confirm {
    pub fn new(
        title: impl Into<String>,
        body: impl Into<String>,
        action: impl Into<String>,
    ) -> Self {
        Self {
            title: title.into(),
            body: body.into(),
            action: action.into(),
        }
    }

    /// `Some(true)` if accepted, `Some(false)` if cancelled.
    pub fn show(&mut self, ctx: &Context) -> Option<bool> {
        let mut answer = None;
        let modal = dialog(ctx, "confirm").show(ctx, |ui| {
            ui.set_width(420.0);
            let p = palette(ui);
            ui.heading(&self.title);
            ui.label(&self.body);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let accept = Button::new(
                    RichText::new(&self.action)
                        .font(theme::semibold(13.5))
                        .color(p.bg),
                )
                .fill(p.error);
                if ui.add(accept).clicked() {
                    answer = Some(true);
                }
                let cancel = ui.button(tr(i18n::CANCEL));
                if cancel.clicked() {
                    answer = Some(false);
                }
                // Focus starts on Cancel: an Enter out of habit runs nothing.
                if ui.memory(|m| m.focused().is_none()) {
                    cancel.request_focus();
                }
            });
        });
        if answer.is_none() && modal.should_close() {
            answer = Some(false);
        }
        answer
    }
}
