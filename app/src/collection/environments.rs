//! The environments of a collection: a list on the left, the variables of the chosen one on
//! the right. Secret values are never written to the files: they go to the system keyring.

use std::collections::HashMap;

use eframe::egui::{self, Align, Layout, RichText, TextEdit};
use thunderapi_collection::Environment;
use thunderapi_collection::tree::Collection;

use super::fields::{self, Names};
use crate::i18n::{self, tr};
use crate::send;
use crate::theme::{self, dialog, palette};
use crate::widgets::controls;
use crate::widgets::icons;

pub enum Result {
    Open,
    Close,
    /// `old_name` empty creates it; `old` is how it was, to forget secrets no longer there.
    Save {
        old_name: String,
        env: Environment,
        old: Option<Environment>,
    },
    Delete(Environment),
    /// See the variables in use, or the cookies.
    Variables,
    Cookies,
}

pub struct EnvEditor {
    envs: Vec<Environment>,
    /// The one being edited: its name on disk (empty, a new one) and the draft.
    editing: Option<(String, Environment)>,
    confirm_delete: bool,
}

impl EnvEditor {
    pub fn new(c: &Collection, selected: &str, _secrets: &HashMap<String, String>) -> Self {
        let envs: Vec<Environment> = c.environments.iter().map(|f| f.env.clone()).collect();
        let editing = envs
            .iter()
            .find(|e| e.name == selected)
            .or_else(|| envs.first())
            .map(|e| (e.name.clone(), e.clone()));
        Self {
            envs,
            editing,
            confirm_delete: false,
        }
    }

    pub fn dirty(&self) -> bool {
        match &self.editing {
            Some((name, draft)) if name.is_empty() => !draft.variables.is_empty(),
            Some((name, draft)) => self.envs.iter().find(|e| &e.name == name) != Some(draft),
            None => false,
        }
    }

    /// The files changed: the list follows; the draft stays if it has changes.
    pub fn refresh(&mut self, c: &Collection) {
        let dirty = self.dirty();
        self.envs = c.environments.iter().map(|f| f.env.clone()).collect();
        if let Some((name, draft)) = &mut self.editing
            && !dirty
            && let Some(env) = self.envs.iter().find(|e| e.name == draft.name)
        {
            name.clone_from(&env.name);
            *draft = env.clone();
        }
    }

    pub fn secrets_arrived(&mut self, _secrets: &HashMap<String, String>) {}

    pub fn show(&mut self, ctx: &egui::Context, secrets: &mut HashMap<String, String>) -> Result {
        let mut result = Result::Open;
        let modal = dialog(ctx, "environments").show(ctx, |ui| {
            ui.set_width(860.0_f32.min(ctx.content_rect().width() - 80.0));
            ui.set_min_height(460.0_f32.min(theme::dialog_height(ctx, 80.0)));
            let p = palette(ui);
            ui.horizontal(|ui| {
                ui.heading(tr(i18n::ENVIRONMENTS));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(tr(i18n::CLOSE)).clicked() {
                        result = Result::Close;
                    }
                    if !self.dirty() {
                        if ui.button(tr(i18n::COOKIES)).clicked() {
                            result = Result::Cookies;
                        }
                        if ui.button(tr(i18n::VARIABLES_IN_USE)).clicked() {
                            result = Result::Variables;
                        }
                    }
                });
            });
            ui.add_space(8.0);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(200.0);
                    let dirty = self.dirty();
                    for env in &self.envs {
                        let selected = self.editing.as_ref().is_some_and(|(n, _)| *n == env.name);
                        if controls::nav_item(ui, &icons::GLOBE, &env.name, selected).clicked()
                            && !selected
                        {
                            if dirty {
                                // Changes not saved are kept until saved or discarded.
                                continue;
                            }
                            self.editing = Some((env.name.clone(), env.clone()));
                            self.confirm_delete = false;
                        }
                    }
                    ui.add_space(8.0);
                    let new = tr(i18n::NEW_ENVIRONMENT);
                    if controls::icon_text_button(ui, &icons::PLUS, new, false).clicked() {
                        self.editing = Some((
                            String::new(),
                            Environment {
                                name: unique(&self.envs, tr(i18n::NEW_ENVIRONMENT_NAME)),
                                ..Environment::default()
                            },
                        ));
                    }
                    if let Some((name, draft)) = &self.editing
                        && !name.is_empty()
                        && ui.button(tr(i18n::CLONE)).clicked()
                    {
                        let mut copy = draft.clone();
                        let old = copy.name.clone();
                        copy.name = unique(&self.envs, &format!("{old} {}", tr(i18n::COPY_SUFFIX)));
                        for v in copy.variables.iter().filter(|v| v.secret) {
                            if let Some(value) =
                                secrets.get(&send::local_key(&old, &v.name)).cloned()
                            {
                                secrets.insert(send::local_key(&copy.name, &v.name), value);
                            }
                        }
                        self.editing = Some((String::new(), copy));
                    }
                    if self.dirty() {
                        ui.add_space(8.0);
                        ui.label(RichText::new(tr(i18n::UNSAVED)).small().color(p.muted));
                    }
                });
                ui.separator();
                ui.vertical(|ui| {
                    let Some((old_name, draft)) = &mut self.editing else {
                        ui.label(RichText::new(tr(i18n::NO_ENVIRONMENTS)).color(p.muted));
                        return;
                    };
                    ui.horizontal(|ui| {
                        ui.label(tr(i18n::NAME));
                        ui.add(TextEdit::singleline(&mut draft.name).desired_width(240.0));
                        ui.label(tr(i18n::EXTENDS));
                        let mut parents = vec![(String::new(), "—")];
                        parents.extend(
                            self.envs
                                .iter()
                                .filter(|e| e.name != *old_name)
                                .map(|e| (e.name.clone(), e.name.as_str())),
                        );
                        controls::select(ui, "extends", Some(200.0), &mut draft.extends, &parents);
                    });
                    ui.add_space(8.0);
                    theme::dialog_scroll(ctx, 260.0).show(ui, |ui| {
                        let env_name = draft.name.clone();
                        fields::variables(
                            ui,
                            "env-vars",
                            &mut draft.variables,
                            &Names::default(),
                            Some((&env_name, secrets)),
                        );
                    });
                    ui.label(RichText::new(tr(i18n::SECRETS_HELP)).small().color(p.muted));
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        let valid = !draft.name.trim().is_empty()
                            && !self
                                .envs
                                .iter()
                                .any(|e| e.name == draft.name.trim() && e.name != *old_name);
                        if ui
                            .add_enabled(valid, theme::primary_button(ui, tr(i18n::SAVE)))
                            .clicked()
                        {
                            draft.name = draft.name.trim().to_owned();
                            // Secret values follow a renamed environment.
                            if !old_name.is_empty() && *old_name != draft.name {
                                for v in draft.variables.iter().filter(|v| v.secret) {
                                    if let Some(value) =
                                        secrets.get(&send::local_key(old_name, &v.name)).cloned()
                                    {
                                        secrets
                                            .insert(send::local_key(&draft.name, &v.name), value);
                                    }
                                }
                            }
                            let old = self.envs.iter().find(|e| e.name == *old_name).cloned();
                            result = Result::Save {
                                old_name: old_name.clone(),
                                env: draft.clone(),
                                old,
                            };
                            *old_name = draft.name.clone();
                        }
                        if !old_name.is_empty() {
                            if ui.button(tr(i18n::DISCARD)).clicked()
                                && let Some(env) = self.envs.iter().find(|e| e.name == *old_name)
                            {
                                *draft = env.clone();
                            }
                            if self.confirm_delete {
                                if ui
                                    .button(RichText::new(tr(i18n::CONFIRM_DELETE)).color(p.error))
                                    .clicked()
                                    && let Some(env) =
                                        self.envs.iter().find(|e| e.name == *old_name)
                                {
                                    result = Result::Delete(env.clone());
                                    self.confirm_delete = false;
                                }
                            } else if ui.button(tr(i18n::DELETE)).clicked() {
                                self.confirm_delete = true;
                            }
                        }
                    });
                });
            });
        });
        if let Result::Delete(env) = &result {
            self.envs.retain(|e| e.name != env.name);
            self.editing = self.envs.first().map(|e| (e.name.clone(), e.clone()));
        }
        if matches!(result, Result::Open) && modal.should_close() && !self.dirty() {
            result = Result::Close;
        }
        result
    }
}

/// The environments to choose from, with "none" first.
pub fn environment_choices<'a>(names: impl Iterator<Item = &'a String>) -> Vec<(String, &'a str)> {
    let mut out = vec![(String::new(), tr(i18n::NO_ENVIRONMENT))];
    out.extend(names.map(|n| (n.clone(), n.as_str())));
    out
}

fn unique(envs: &[Environment], base: &str) -> String {
    if !envs.iter().any(|e| e.name == base) {
        return base.to_owned();
    }
    (2..)
        .map(|n| format!("{base} {n}"))
        .find(|name| !envs.iter().any(|e| e.name == *name))
        .unwrap_or_else(|| base.to_owned())
}
