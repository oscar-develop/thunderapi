//! Confirmation of dangerous actions.

use eframe::egui::{Button, Context, RichText};

use crate::i18n::{self, tr};
use crate::theme::{dialog, palette};

pub struct Confirm {
    title: String,
    body: String,
    action: String,
    twice: bool,
    /// The first click of a two-click confirmation was given.
    armed: bool,
    /// A box that turns it into its forced form (`git branch -D`…), with its warning. The forced
    /// form always asks for the second click.
    force: Option<(String, String)>,
    pub forced: bool,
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
            twice: false,
            armed: false,
            force: None,
            forced: false,
        }
    }

    /// For what is truly irreversible: the button has to be clicked a second time.
    pub fn twice(mut self) -> Self {
        self.twice = true;
        self
    }

    /// Offers the forced form with a box labelled `label`.
    pub fn with_force(mut self, label: impl Into<String>, warning: impl Into<String>) -> Self {
        self.force = Some((label.into(), warning.into()));
        self
    }

    /// `Some(true)` if accepted, `Some(false)` if cancelled.
    pub fn show(&mut self, ctx: &Context) -> Option<bool> {
        let mut answer = None;
        let modal = dialog(ctx, "confirm").show(ctx, |ui| {
            ui.set_width(420.0);
            let p = palette(ui);
            ui.heading(&self.title);
            ui.label(&self.body);
            if let Some((label, warning)) = &self.force {
                ui.add_space(4.0);
                if ui.checkbox(&mut self.forced, label).changed() {
                    self.armed = false;
                }
                if self.forced {
                    ui.label(RichText::new(warning).color(p.error).small());
                }
            }
            let twice = self.twice || self.forced;
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let text = if self.armed {
                    tr(i18n::CLICK_AGAIN)
                } else {
                    &self.action
                };
                let accept = Button::new(RichText::new(text).color(p.bg)).fill(p.error);
                if ui.add(accept).clicked() {
                    if twice && !self.armed {
                        self.armed = true;
                    } else {
                        answer = Some(true);
                    }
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
