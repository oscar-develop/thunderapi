//! Settings of a folder or of the whole collection: what every request inside inherits
//! (headers, authentication, variables, scripts, tests) and their docs.

use eframe::egui::{self, Key, Modifiers, RichText, TextEdit, Ui};
use thunderapi_collection::tree::{Collection, NodeKind};
use thunderapi_collection::{CollectionInfo, Defaults, Folder};

use super::fields::{self, Names};
use super::script;
use crate::i18n::{self, tr};
use crate::theme::{self, palette};
use crate::widgets::controls;
use crate::worker::Cmd;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    Headers,
    Auth,
    Vars,
    Script,
    Tests,
    Docs,
    Info,
}

enum Target {
    Collection {
        draft: Box<CollectionInfo>,
        saved: Box<CollectionInfo>,
    },
    Folder {
        draft: Box<Folder>,
        saved: Box<Folder>,
    },
}

pub struct FolderPage {
    pub key: u64,
    /// The folder's id; empty, the collection.
    pub id: String,
    pub name: String,
    target: Target,
    section: Section,
    after: bool,
    response_vars: bool,
}

impl FolderPage {
    pub fn new(key: u64, id: &str, c: &Collection) -> Option<Self> {
        let (target, name) = if id.is_empty() {
            (
                Target::Collection {
                    draft: Box::new(c.info.clone()),
                    saved: Box::new(c.info.clone()),
                },
                c.name().to_owned(),
            )
        } else {
            let node = c.find(id)?;
            let NodeKind::Folder { folder, .. } = &node.kind else {
                return None;
            };
            (
                Target::Folder {
                    draft: Box::new(folder.clone()),
                    saved: Box::new(folder.clone()),
                },
                node.name.clone(),
            )
        };
        Some(Self {
            key,
            id: id.to_owned(),
            name,
            target,
            section: Section::Headers,
            after: false,
            response_vars: false,
        })
    }

    pub fn dirty(&self) -> bool {
        match &self.target {
            Target::Collection { draft, saved } => draft != saved,
            Target::Folder { draft, saved } => draft != saved,
        }
    }

    pub fn refresh(&mut self, c: &Collection) {
        let dirty = self.dirty();
        match &mut self.target {
            Target::Collection { draft, saved } => {
                if !dirty {
                    **draft = c.info.clone();
                }
                **saved = c.info.clone();
            }
            Target::Folder { draft, saved } => {
                if let Some(node) = c.find(&self.id)
                    && let NodeKind::Folder { folder, .. } = &node.kind
                {
                    if !dirty {
                        **draft = folder.clone();
                    }
                    **saved = folder.clone();
                    self.name.clone_from(&node.name);
                }
            }
        }
    }

    pub fn save_cmd(&self) -> Option<Cmd> {
        if !self.dirty() {
            return None;
        }
        Some(match &self.target {
            Target::Collection { draft, .. } => Cmd::SaveInfo(draft.clone()),
            Target::Folder { draft, .. } => Cmd::SaveFolder(self.id.clone(), draft.clone()),
        })
    }

    pub fn ui(&mut self, ui: &mut Ui, _c: &Collection, names: &Names) -> Option<Cmd> {
        let p = palette(ui);
        let mut save = ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S));
        let is_collection = matches!(self.target, Target::Collection { .. });
        ui.horizontal(|ui| {
            let title = if is_collection {
                tr(i18n::COLLECTION_SETTINGS).to_owned()
            } else {
                format!("{} · {}", tr(i18n::FOLDER_SETTINGS), self.name)
            };
            ui.label(RichText::new(title).font(theme::semibold(16.0)));
            if self.dirty() {
                ui.label(RichText::new(tr(i18n::UNSAVED)).small().color(p.muted));
                if ui
                    .add(theme::primary_button(ui, tr(i18n::SAVE)))
                    .on_hover_text("Ctrl+S")
                    .clicked()
                {
                    save = true;
                }
            }
        });
        ui.label(
            RichText::new(tr(i18n::INHERIT_HELP_FOLDER))
                .small()
                .color(p.muted),
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let mut sections = vec![
                (Section::Headers, tr(i18n::HEADERS)),
                (Section::Auth, tr(i18n::AUTH)),
                (Section::Vars, tr(i18n::VARS)),
                (Section::Script, tr(i18n::SCRIPT)),
                (Section::Tests, tr(i18n::TESTS)),
                (Section::Docs, tr(i18n::DOCS)),
            ];
            if is_collection {
                sections.push((Section::Info, tr(i18n::INFO)));
            }
            for (s, label) in sections {
                if controls::text_tab(ui, label, self.section == s, None).clicked() {
                    self.section = s;
                }
            }
        });
        ui.separator();
        let key = self.key;
        let section = self.section;
        let (after, response_vars) = (&mut self.after, &mut self.response_vars);
        egui::ScrollArea::vertical()
            .id_salt(("folder", key))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if section == Section::Info
                    && let Target::Collection { draft, .. } = &mut self.target
                {
                    egui::Grid::new("collection-info")
                        .num_columns(2)
                        .spacing([16.0, 8.0])
                        .show(ui, |ui| {
                            ui.label(tr(i18n::NAME));
                            ui.add(TextEdit::singleline(&mut draft.name).desired_width(320.0));
                            ui.end_row();
                            ui.label(tr(i18n::VERSION));
                            ui.add(TextEdit::singleline(&mut draft.version).desired_width(120.0));
                            ui.end_row();
                        });
                    return;
                }
                let (defaults, docs): (&mut Defaults, &mut String) = match &mut self.target {
                    Target::Collection { draft, .. } => (&mut draft.defaults, &mut draft.docs),
                    Target::Folder { draft, .. } => (&mut draft.defaults, &mut draft.docs),
                };
                match section {
                    Section::Headers => {
                        fields::key_values(
                            ui,
                            &format!("fh{key}"),
                            tr(i18n::HEADERS),
                            &mut defaults.headers,
                            names,
                            tr(i18n::ADD_HEADER),
                        );
                    }
                    Section::Auth => {
                        let allow_inherit = !is_collection;
                        let help = tr(i18n::INHERIT_PARENT_HELP);
                        fields::auth(
                            ui,
                            &mut defaults.auth,
                            allow_inherit,
                            Some(help),
                            names,
                            None,
                        );
                    }
                    Section::Vars => {
                        controls::segmented(
                            ui,
                            "vars-when",
                            response_vars,
                            &[
                                (false, tr(i18n::PRE_REQUEST_VARS)),
                                (true, tr(i18n::POST_RESPONSE_VARS)),
                            ],
                        );
                        ui.add_space(6.0);
                        if *response_vars {
                            fields::response_vars(
                                ui,
                                &format!("frv{key}"),
                                &mut defaults.response_vars,
                            );
                        } else {
                            fields::variables(
                                ui,
                                &format!("fv{key}"),
                                &mut defaults.vars,
                                names,
                                None,
                            );
                        }
                    }
                    Section::Script => {
                        controls::segmented(
                            ui,
                            "script-when",
                            after,
                            &[
                                (false, tr(i18n::PRE_REQUEST)),
                                (true, tr(i18n::POST_RESPONSE)),
                            ],
                        );
                        ui.add_space(6.0);
                        let text = if *after {
                            &mut defaults.scripts.after
                        } else {
                            &mut defaults.scripts.before
                        };
                        let cx = script::Cx {
                            names,
                            after: *after,
                            answer: None,
                        };
                        script::editor(ui, &format!("fs{key}{after}"), text, 18, &cx);
                    }
                    Section::Tests => {
                        let cx = script::Cx {
                            names,
                            after: true,
                            answer: None,
                        };
                        let text = &mut defaults.scripts.tests;
                        script::editor(ui, &format!("ft{key}"), text, 18, &cx);
                    }
                    Section::Docs => {
                        ui.add(
                            TextEdit::multiline(docs)
                                .font(theme::mono())
                                .desired_rows(16)
                                .desired_width(f32::INFINITY)
                                .hint_text(tr(i18n::DOCS_HINT)),
                        );
                    }
                    Section::Info => {}
                }
            });
        if save { self.save_cmd() } else { None }
    }
}
