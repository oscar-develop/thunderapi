//! The small windows of a collection: new request or folder, from cURL, rename, move, delete,
//! close with unsaved changes, and the code of a request in other languages.

use eframe::egui::{self, Align, ComboBox, Layout, RichText, TextEdit, Ui};
use thunderapi_engine::codegen::{self, Language};
use thunderapi_engine::http::Outgoing;

use super::fields::{self, Lang};
use super::request::METHODS;
use super::{CollectionTab, TabCx, sidebar};
use crate::i18n::{self, tr};
use crate::theme::{self, dialog, palette};
use crate::worker::Cmd;

pub enum Dialog {
    NewRequest {
        parent: String,
        name: String,
        method: String,
        url: String,
        graphql: bool,
    },
    NewFolder {
        parent: String,
        name: String,
    },
    Curl {
        parent: String,
        text: String,
        error: Option<String>,
    },
    Rename {
        id: String,
        name: String,
    },
    Move {
        id: String,
        folder: String,
    },
    Delete {
        id: String,
        name: String,
    },
    ClosePage {
        index: usize,
        title: String,
    },
    Code {
        out: Box<Outgoing>,
        language: Language,
        text: String,
    },
    Copy {
        text: String,
    },
}

impl Dialog {
    pub fn new_request(parent: &str) -> Self {
        Dialog::NewRequest {
            parent: parent.to_owned(),
            name: String::new(),
            method: "GET".into(),
            url: String::new(),
            graphql: false,
        }
    }

    pub fn code(out: Outgoing) -> Self {
        let text = codegen::generate(&out, Language::Curl);
        Dialog::Code {
            out: Box::new(out),
            language: Language::Curl,
            text,
        }
    }

    pub fn copy(text: String) -> Self {
        Dialog::Copy { text }
    }
}

enum Answer {
    Open,
    Close,
    Ok,
}

/// Buttons at the bottom: OK (primary) and Cancel.
fn buttons(ui: &mut Ui, ok: &str, enabled: bool) -> Answer {
    let mut answer = Answer::Open;
    ui.add_space(12.0);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if ui
            .add_enabled(enabled, theme::primary_button(ui, ok))
            .clicked()
            || (enabled && theme::enter_submits(ui))
        {
            answer = Answer::Ok;
        }
        if ui.button(tr(i18n::CANCEL)).clicked() {
            answer = Answer::Close;
        }
    });
    answer
}

fn folders(c: &thunderapi_collection::tree::Collection) -> Vec<(String, String)> {
    fn walk(
        nodes: &[thunderapi_collection::tree::Node],
        prefix: &str,
        out: &mut Vec<(String, String)>,
    ) {
        for n in nodes.iter().filter(|n| n.is_folder()) {
            let shown = format!("{prefix}{}", n.name);
            out.push((n.id.clone(), shown.clone()));
            walk(n.children(), &format!("{shown} / "), out);
        }
    }
    let mut out = vec![(String::new(), c.name().to_owned())];
    walk(&c.items, "", &mut out);
    out
}

pub fn show(tab: &mut CollectionTab, mut d: Dialog, ctx: &egui::Context, _cx: &TabCx<'_>) {
    let Some(c) = tab.collection.clone() else {
        return;
    };
    let mut answer = Answer::Open;
    let modal = dialog(ctx, "collection-dialog").show(ctx, |ui| {
        ui.set_width(460.0);
        let p = palette(ui);
        match &mut d {
            Dialog::NewRequest {
                name,
                method,
                url,
                graphql,
                ..
            } => {
                ui.heading(tr(i18n::NEW_REQUEST));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.selectable_value(graphql, false, "HTTP");
                    ui.selectable_value(graphql, true, "GraphQL");
                });
                ui.add_space(6.0);
                ui.label(tr(i18n::NAME));
                ui.add(TextEdit::singleline(name).desired_width(f32::INFINITY))
                    .request_focus();
                ui.add_space(6.0);
                ui.label("URL");
                ui.horizontal(|ui| {
                    if !*graphql {
                        ComboBox::from_id_salt("new-method")
                            .width(80.0)
                            .selected_text(method.as_str())
                            .show_ui(ui, |ui| {
                                for m in METHODS {
                                    ui.selectable_value(method, (*m).to_owned(), *m);
                                }
                            });
                    }
                    ui.add(
                        TextEdit::singleline(url)
                            .font(theme::mono())
                            .hint_text(tr(i18n::URL_HINT))
                            .desired_width(f32::INFINITY),
                    );
                });
                ui.label(
                    RichText::new(tr(i18n::PASTE_CURL_HINT))
                        .small()
                        .color(p.muted),
                );
                answer = buttons(ui, tr(i18n::CREATE), !name.trim().is_empty());
            }
            Dialog::NewFolder { name, .. } => {
                ui.heading(tr(i18n::NEW_FOLDER));
                ui.add_space(8.0);
                ui.label(tr(i18n::NAME));
                ui.add(TextEdit::singleline(name).desired_width(f32::INFINITY))
                    .request_focus();
                answer = buttons(ui, tr(i18n::CREATE), !name.trim().is_empty());
            }
            Dialog::Curl { text, error, .. } => {
                ui.heading(tr(i18n::FROM_CURL));
                ui.add_space(6.0);
                ui.label(RichText::new(tr(i18n::CURL_HELP)).small().color(p.muted));
                ui.add(
                    TextEdit::multiline(text)
                        .font(theme::mono())
                        .desired_rows(8)
                        .desired_width(f32::INFINITY),
                );
                if let Some(e) = error {
                    ui.label(RichText::new(e.as_str()).color(p.error));
                }
                answer = buttons(ui, tr(i18n::IMPORT), !text.trim().is_empty());
            }
            Dialog::Rename { name, .. } => {
                ui.heading(tr(i18n::RENAME));
                ui.add_space(8.0);
                ui.add(TextEdit::singleline(name).desired_width(f32::INFINITY))
                    .request_focus();
                answer = buttons(ui, tr(i18n::RENAME), !name.trim().is_empty());
            }
            Dialog::Move { folder, .. } => {
                ui.heading(tr(i18n::MOVE_TO));
                ui.add_space(8.0);
                let list = folders(&c);
                let shown = list
                    .iter()
                    .find(|(id, _)| id == folder)
                    .map(|(_, n)| n.clone())
                    .unwrap_or_default();
                ComboBox::from_id_salt("move-to")
                    .width(400.0)
                    .selected_text(shown)
                    .show_ui(ui, |ui| {
                        for (id, name) in &list {
                            ui.selectable_value(folder, id.clone(), name);
                        }
                    });
                answer = buttons(ui, tr(i18n::MOVE), true);
            }
            Dialog::Delete { name, .. } => {
                ui.heading(tr(i18n::DELETE));
                ui.add_space(8.0);
                ui.label(format!("{} «{name}»", tr(i18n::DELETE_BODY)));
                ui.label(
                    RichText::new(tr(i18n::DELETE_FILES_HELP))
                        .small()
                        .color(p.muted),
                );
                answer = buttons(ui, tr(i18n::DELETE), true);
            }
            Dialog::ClosePage { title, .. } => {
                ui.heading(tr(i18n::UNSAVED_CHANGES));
                ui.add_space(8.0);
                ui.label(format!("«{title}» {}", tr(i18n::UNSAVED_BODY)));
                ui.add_space(12.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(theme::primary_button(ui, tr(i18n::SAVE_AND_CLOSE)))
                        .clicked()
                    {
                        answer = Answer::Ok;
                    }
                    if ui.button(tr(i18n::DISCARD)).clicked() {
                        if let Dialog::ClosePage { index, .. } = &d {
                            tab.close_page(*index);
                        }
                        answer = Answer::Close;
                    }
                    if ui.button(tr(i18n::CANCEL)).clicked() {
                        answer = Answer::Close;
                    }
                });
            }
            Dialog::Code {
                out,
                language,
                text,
            } => {
                ui.set_width(640.0);
                ui.heading(tr(i18n::CODE));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    for l in Language::ALL {
                        if ui.selectable_label(*language == l, l.label()).clicked() {
                            *language = l;
                            *text = codegen::generate(out, l);
                        }
                    }
                });
                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .max_height(420.0)
                    .show(ui, |ui| {
                        fields::code_view(ui, "code-snippet", text, Lang::Text, false);
                    });
                ui.label(RichText::new(tr(i18n::CODE_HELP)).small().color(p.muted));
                ui.add_space(8.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(theme::primary_button(ui, tr(i18n::COPY))).clicked() {
                        ui.ctx().copy_text(text.clone());
                        answer = Answer::Close;
                    }
                    if ui.button(tr(i18n::CLOSE)).clicked() {
                        answer = Answer::Close;
                    }
                });
            }
            Dialog::Copy { text } => {
                ui.set_width(640.0);
                ui.heading("cURL");
                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .max_height(360.0)
                    .show(ui, |ui| {
                        fields::code_view(ui, "curl-copy", text, Lang::Text, true);
                    });
                ui.ctx().copy_text(text.clone());
                ui.label(RichText::new(tr(i18n::COPIED)).small().color(p.ok));
                ui.add_space(8.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(tr(i18n::CLOSE)).clicked() {
                        answer = Answer::Close;
                    }
                });
            }
        }
    });
    if matches!(answer, Answer::Open) && modal.should_close() {
        answer = Answer::Close;
    }
    match answer {
        Answer::Open => tab.dialog = Some(d),
        Answer::Close => {}
        Answer::Ok => accept(tab, d),
    }
}

fn accept(tab: &mut CollectionTab, d: Dialog) {
    match d {
        Dialog::NewRequest {
            parent,
            name,
            method,
            url,
            graphql,
        } => {
            // A cURL command pasted as the URL becomes the request.
            if url.trim_start().starts_with("curl ") {
                match thunderapi_engine::curl::parse(&url) {
                    Ok(parsed) => {
                        let mut r = parsed.request;
                        r.name = name.trim().to_owned();
                        tab.create_request(&parent, r);
                    }
                    Err(e) => {
                        tab.dialog = Some(Dialog::Curl {
                            parent,
                            text: url,
                            error: Some(e.to_string()),
                        });
                    }
                }
                return;
            }
            tab.create_request(&parent, sidebar::new_request(&name, &method, &url, graphql));
        }
        Dialog::NewFolder { parent, name } => tab.create_folder(&parent, name.trim()),
        Dialog::Curl { parent, text, .. } => match thunderapi_engine::curl::parse(&text) {
            Ok(parsed) => {
                for warning in &parsed.warnings {
                    tab.out.push(super::Out::Toast(warning.clone(), false));
                }
                let mut r = parsed.request;
                if r.name.trim().is_empty() {
                    r.name = curl_name(&r.url);
                }
                tab.create_request(&parent, r);
            }
            Err(e) => {
                tab.dialog = Some(Dialog::Curl {
                    parent,
                    text,
                    error: Some(e.to_string()),
                })
            }
        },
        Dialog::Rename { id, name } => tab.send_cmd(Cmd::Rename(id, name.trim().to_owned())),
        Dialog::Move { id, folder } => {
            if thunderapi_collection::tree::parent_id(&id) != folder {
                tab.send_cmd(Cmd::Move(id, folder));
            }
        }
        Dialog::Delete { id, .. } => tab.send_cmd(Cmd::Delete(id)),
        Dialog::ClosePage { index, .. } => {
            let previous = tab.active;
            tab.active = Some(index);
            tab.save_active();
            tab.active = previous;
            tab.close_page(index);
        }
        Dialog::Code { .. } | Dialog::Copy { .. } => {}
    }
}

/// A name for a request imported from cURL: the last part of its path.
fn curl_name(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    let last = path
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default();
    if last.is_empty() || last.contains(':') {
        "Request".into()
    } else {
        last.to_owned()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_from_curl_urls() {
        assert_eq!(
            super::curl_name("https://api.example.com/v1/users?page=2"),
            "users"
        );
        assert_eq!(
            super::curl_name("https://api.example.com"),
            "api.example.com"
        );
        assert_eq!(super::curl_name("http://localhost:8080/"), "Request");
    }
}
