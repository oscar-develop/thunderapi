//! The editor of scripts: JavaScript in colour with its line numbers, suggestions while writing
//! (the API, the fields of the last answer, the variables that exist), the list of what can be
//! used and a warning when something is not well written.

use std::sync::{Arc, OnceLock};

use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::text_edit::{TextEditOutput, TextEditState};
use eframe::egui::{
    self, Align2, CursorIcon, Galley, Id, Key, Label, Modifiers, RichText, Role, Sense, TextBuffer,
    TextEdit, Ui, WidgetInfo, vec2,
};
use serde_json::Value as Json;
use thunderapi_core::Text;
use thunderapi_core::search::fold;
use thunderapi_engine::script::{Fault, check};

use crate::i18n::{self, tr};
use crate::theme::{self, palette};
use crate::widgets::controls;

use super::complete::{Names, byte_at, popup};
use super::fields::{Lang, code_job};
use super::script_api::{self, Entry};

/// An answer longer than this is not read to suggest its fields.
const LARGEST_SAMPLE: usize = 512 * 1024;
/// Suggestions kept; the list shows a few and scrolls.
const MOST: usize = 60;
/// Without writing for this long, the script is checked.
const IDLE: f64 = 0.6;

/// What the script works with.
#[derive(Clone, Copy)]
pub struct Cx<'a> {
    pub names: &'a Names,
    /// There is a response: false in the scripts that run before the request.
    pub after: bool,
    /// The body of the last answer, to suggest its fields.
    pub answer: Option<&'a [u8]>,
}

// ---------------------------------------------------------------------------- where the cursor is

/// What is being written at the cursor. Positions are in bytes.
#[derive(Clone, Debug, PartialEq)]
enum Spot {
    /// A name of the first level.
    Name { from: usize },
    /// Something after a dot, with what is before it: `res.body.items[0]`.
    Member { of: String, from: usize },
    /// The name of a variable, inside the quotes of `bru.getVar("…")`.
    Variable { call: String, from: usize },
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '$')
}

/// Where the word that ends at the end of `text` starts.
fn word_start(text: &str) -> usize {
    text.char_indices()
        .rev()
        .take_while(|(_, c)| is_word(*c))
        .last()
        .map_or(text.len(), |(i, _)| i)
}

#[derive(Clone, Copy, PartialEq)]
enum Inside {
    Code,
    Comment,
    /// A text, with where it starts, after its quote.
    Quotes(usize),
}

/// Whether the end of `text` is code, a comment or a text between quotes.
fn inside(text: &str) -> Inside {
    let mut chars = text.char_indices().peekable();
    // The braces open inside each `${…}` of a template.
    let mut templates: Vec<usize> = Vec::new();
    while let Some((i, c)) = chars.next() {
        let quote = match c {
            '"' | '\'' | '`' => c,
            '{' => {
                if let Some(open) = templates.last_mut() {
                    *open += 1;
                }
                continue;
            }
            '}' => match templates.last_mut() {
                Some(0) => {
                    templates.pop();
                    '`'
                }
                Some(open) => {
                    *open -= 1;
                    continue;
                }
                None => continue,
            },
            '/' if chars.peek().is_some_and(|(_, n)| *n == '/') => {
                if !chars.by_ref().any(|(_, c)| c == '\n') {
                    return Inside::Comment;
                }
                continue;
            }
            '/' if chars.peek().is_some_and(|(_, n)| *n == '*') => {
                match text[i + 2..].find("*/") {
                    Some(len) => {
                        let end = i + 2 + len + 2;
                        while chars.next_if(|(at, _)| *at < end).is_some() {}
                    }
                    None => return Inside::Comment,
                }
                continue;
            }
            _ => continue,
        };
        let mut closed = false;
        while let Some((_, c)) = chars.next() {
            match c {
                '\\' => drop(chars.next()),
                '$' if quote == '`' && chars.next_if(|(_, n)| *n == '{').is_some() => {
                    templates.push(0);
                    closed = true;
                    break;
                }
                // Only a template goes on to the next line.
                '\n' if quote != '`' => {
                    closed = true;
                    break;
                }
                c if c == quote => {
                    closed = true;
                    break;
                }
                _ => {}
            }
        }
        if !closed {
            return Inside::Quotes(i + 1);
        }
    }
    Inside::Code
}

/// Where the bracket that closes at the end of `text` opens.
fn opening(text: &str) -> Option<usize> {
    let mut open = 0;
    for (i, c) in text.char_indices().rev() {
        match c {
            ')' | ']' | '}' => open += 1,
            '(' | '[' | '{' => {
                open -= 1;
                if open == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// The expression at the end of `text`, short: `expect().to`, `res.body.items[0]`; and where it
/// starts.
fn chain(text: &str) -> Option<(String, usize)> {
    let mut parts: Vec<String> = Vec::new();
    let mut rest = text.trim_end();
    loop {
        let mut tail = String::new();
        while let Some(last) = rest.chars().last().filter(|c| matches!(c, ')' | ']')) {
            let at = opening(rest)?;
            let piece = if last == ')' { "()" } else { &rest[at..] };
            tail.insert_str(0, piece);
            rest = rest[..at].trim_end();
        }
        let start = word_start(rest);
        if start == rest.len() {
            return None;
        }
        parts.push(format!("{}{tail}", &rest[start..]));
        let before = rest[..start].trim_end();
        let Some(before) = before.strip_suffix('.') else {
            parts.reverse();
            return Some((parts.join("."), start));
        };
        rest = before.strip_suffix('?').unwrap_or(before).trim_end();
    }
}

/// `data.items` as `res.body.items` when the script says `const data = res.body`.
fn follow(of: String, text: &str) -> String {
    let mut of = of;
    for _ in 0..3 {
        let end = of.find(['.', '[', '(']).unwrap_or(of.len());
        let root = &of[..end];
        if script_api::entries().any(|e| e.of.is_empty() && e.name == root) {
            break;
        }
        let value = ["const", "let", "var"].iter().find_map(|word| {
            let start = format!("{word} {root} = ");
            let at = text.rfind(&start)? + start.len();
            let line = text[at..].split(['\n', ';']).next()?.trim();
            let line = line.strip_prefix("await ").unwrap_or(line);
            chain(line).filter(|(_, from)| *from == 0)
        });
        let Some((value, _)) = value else { break };
        of = format!("{value}{}", &of[end..]);
    }
    of
}

fn spot(text: &str, cursor: usize) -> Option<Spot> {
    let before = &text[..cursor];
    match inside(before) {
        Inside::Comment => None,
        Inside::Quotes(from) => {
            let call = before[..from - 1].trim_end().strip_suffix('(')?;
            let (call, _) = chain(call)?;
            let takes = call
                .strip_prefix("bru.")
                .is_some_and(|n| n.ends_with("Var"));
            takes.then_some(Spot::Variable { call, from })
        }
        Inside::Code => {
            let from = word_start(before);
            if before[from..].starts_with(|c: char| c.is_ascii_digit()) {
                return None;
            }
            let rest = before[..from].trim_end();
            match rest.strip_suffix('.') {
                Some(rest) => {
                    let rest = rest.strip_suffix('?').unwrap_or(rest);
                    let (of, _) = chain(rest)?;
                    let of = follow(of, before);
                    Some(Spot::Member { of, from })
                }
                None => Some(Spot::Name { from }),
            }
        }
    }
}

// ---------------------------------------------------------------------------- what is suggested

#[derive(Clone, Debug, PartialEq)]
struct Item {
    label: String,
    /// Shown at the right.
    detail: String,
    /// What is written, with a `|` where the cursor goes.
    snippet: String,
    /// How it is called and what it does.
    help: Option<(String, Text)>,
}

impl Item {
    fn word(label: &str, detail: String) -> Self {
        Self {
            label: label.to_owned(),
            detail,
            snippet: format!("{label}|"),
            help: None,
        }
    }

    fn api(e: &Entry) -> Self {
        Self {
            label: e.name.to_owned(),
            detail: e.args.to_owned(),
            snippet: e.snippet(),
            help: Some((e.shown(), e.help)),
        }
    }
}

/// What a value of the answer is, in a few letters.
fn brief(value: &Json) -> String {
    match value {
        Json::Array(list) => format!("[{}]", list.len()),
        Json::Object(map) => format!("{{{}}}", map.len()),
        Json::String(text) => {
            let start: String = text.chars().take(24).collect();
            let cut = if start.len() < text.len() { "…" } else { "" };
            format!("\"{start}{cut}\"")
        }
        other => other.to_string(),
    }
}

/// The value of `items[0].name` inside the answer.
fn inside_answer<'a>(answer: &'a Json, path: &str) -> Option<&'a Json> {
    let mut at = answer;
    for piece in path.split(['.', '[']).filter(|p| !p.is_empty()) {
        at = match piece.strip_suffix(']') {
            Some(index) => {
                let index = index.trim_matches(['"', '\'']);
                match index.parse::<usize>() {
                    Ok(n) => at.get(n)?,
                    // `list[i]`: any of them says what fields there are.
                    Err(_) if at.is_array() => at.get(0)?,
                    Err(_) => at.get(index)?,
                }
            }
            None => at.get(piece)?,
        };
    }
    Some(at)
}

fn members(of: &str, answer: Option<&Json>, out: &mut Vec<Item>) {
    if of.starts_with("expect()") {
        out.extend(
            script_api::entries()
                .filter(|e| e.of == "expect()")
                .map(Item::api),
        );
        out.extend(
            script_api::JOINING
                .iter()
                .filter(|w| **w != "not")
                .map(|w| Item::word(w, String::new())),
        );
        return;
    }
    let path = ["res.body", "res.getBody()"]
        .iter()
        .find_map(|start| of.strip_prefix(start));
    if let Some(value) = path.and_then(|path| inside_answer(answer?, path)) {
        match value {
            Json::Object(map) => out.extend(
                map.iter()
                    .filter(|(k, _)| {
                        k.chars().all(is_word) && !k.starts_with(|c: char| c.is_ascii_digit())
                    })
                    .map(|(k, v)| Item::word(k, brief(v))),
            ),
            Json::Array(list) => {
                out.push(Item::word("length", list.len().to_string()));
                for name in ["map", "filter", "find", "some", "every", "forEach"] {
                    out.push(Item {
                        snippet: format!("{name}((x) => |)"),
                        ..Item::word(name, "((x) => …)".into())
                    });
                }
            }
            _ => {}
        }
        return;
    }
    out.extend(
        script_api::entries()
            .filter(|e| !e.of.is_empty() && e.of == of)
            .map(Item::api),
    );
}

/// The names used in the script, besides the one being written.
fn own_words(text: &str, from: usize, out: &mut Vec<Item>) {
    let mut at = 0;
    for piece in text.split(|c: char| !is_word(c)) {
        let start = piece.as_ptr() as usize - text.as_ptr() as usize;
        at = at.max(start);
        let good = piece.chars().count() > 2
            && start != from
            && !piece.starts_with(|c: char| c.is_ascii_digit());
        if good && !out.iter().any(|o| o.label == piece) {
            out.push(Item::word(piece, String::new()));
        }
    }
}

/// The variables a function of `bru` can read.
fn variables(call: &str, names: &Names, out: &mut Vec<Item>) {
    let from: &[Text] = match call {
        c if c.contains("GlobalEnvVar") => &[i18n::FROM_GLOBAL, i18n::FROM_GLOBAL_SESSION],
        c if c.contains("EnvVar") => &[
            i18n::FROM_ENVIRONMENT,
            i18n::FROM_ENVIRONMENT_SESSION,
            i18n::FROM_SECRET,
        ],
        c if c.contains("Request") => &[i18n::FROM_REQUEST],
        c if c.contains("Folder") => &[i18n::FROM_FOLDER],
        c if c.contains("Collection") => &[i18n::FROM_COLLECTION],
        _ => &[i18n::FROM_RUNTIME, i18n::FROM_RESPONSE],
    };
    let mut found: Vec<_> = names
        .known
        .iter()
        .filter(|(_, k)| from.contains(&k.from))
        .collect();
    found.sort_by_key(|(name, _)| *name);
    out.extend(
        found
            .into_iter()
            .map(|(n, k)| Item::word(n, k.value.clone())),
    );
}

/// What can go at the cursor, the best first. `asked`: also before writing anything.
fn suggest(
    text: &str,
    cursor: usize,
    cx: &Cx<'_>,
    answer: Option<&Json>,
    asked: bool,
) -> Option<(usize, Vec<Item>)> {
    let spot = spot(text, cursor)?;
    let mut all = Vec::new();
    let from = match &spot {
        Spot::Name { from } => {
            if cursor == *from && !asked {
                return None;
            }
            let first = script_api::entries().filter(|e| e.of.is_empty());
            all.extend(first.filter(|e| cx.after || e.name != "res").map(Item::api));
            all.extend(
                script_api::WORDS
                    .iter()
                    .map(|w| Item::word(w, String::new())),
            );
            if cursor - from > 1 {
                own_words(text, *from, &mut all);
            }
            *from
        }
        Spot::Member { of, from } => {
            members(of, answer, &mut all);
            *from
        }
        Spot::Variable { call, from } => {
            variables(call, cx.names, &mut all);
            *from
        }
    };
    let typed = fold(&text[from..cursor]);
    let mut ranked: Vec<(bool, Item)> = all
        .into_iter()
        .filter_map(|item| {
            let at = fold(&item.label).find(&typed)?;
            (at == 0 || typed.chars().count() > 1).then_some((at > 0, item))
        })
        .collect();
    // The order of the API is kept: the most used go first.
    ranked.sort_by_key(|(inside, _)| *inside);
    ranked.truncate(MOST);
    let items: Vec<Item> = ranked.into_iter().map(|(_, item)| item).collect();
    // Already written whole: nothing to add.
    let written = &text[from..cursor];
    let whole = matches!(&items[..], [only] if only.snippet.strip_suffix('|') == Some(written));
    (!items.is_empty() && !whole).then_some((from, items))
}

// ---------------------------------------------------------------------------- writing

/// The list open under the cursor, kept from one frame to the next.
#[derive(Clone, Default)]
struct Open {
    items: Vec<Item>,
    at: usize,
    /// Bytes: where the word starts and where the cursor is.
    from: usize,
    to: usize,
}

fn set_cursor(ui: &Ui, id: Id, chars: usize) {
    let mut state = TextEditState::load(ui.ctx(), id).unwrap_or_default();
    let range = CCursorRange::one(CCursor::new(chars));
    state.cursor.set_char_range(Some(range));
    state.store(ui.ctx(), id);
}

/// Puts `snippet` over `from..to`, with the lines after the first as indented as the one it goes
/// in, and the cursor where its `|` is.
fn insert(ui: &Ui, id: Id, text: &mut String, from: usize, to: usize, snippet: &str) {
    let (from, to) = (from.min(text.len()), to.min(text.len()));
    if !(text.is_char_boundary(from) && text.is_char_boundary(to) && from <= to) {
        return;
    }
    let line = text[..from].rfind('\n').map_or(0, |i| i + 1);
    let indent: String = text[line..from]
        .chars()
        .take_while(|c| matches!(c, ' ' | '\t'))
        .collect();
    let mut snippet = snippet.replace('\n', &format!("\n{indent}"));
    let mut cursor = snippet.len();
    if let Some(at) = snippet.find('|') {
        snippet.remove(at);
        cursor = at;
    }
    // The bracket already there is used.
    if text[to..].starts_with('(')
        && let Some(at) = snippet.find('(')
    {
        snippet.truncate(at);
        cursor = cursor.min(at);
    }
    // The same for the quote that closes the name of a variable.
    text.replace_range(from..to, &snippet);
    set_cursor(ui, id, text[..from + cursor].chars().count());
}

/// The selection, in bytes.
fn selection(ui: &Ui, id: Id, text: &str) -> Option<(usize, usize)> {
    let range = TextEditState::load(ui.ctx(), id)?.cursor.char_range()?;
    let (a, b) = (range.primary.index.0, range.secondary.index.0);
    Some((byte_at(text, a.min(b)), byte_at(text, a.max(b))))
}

/// A new line as indented as the last one, and more after an open bracket.
fn new_line(ui: &Ui, id: Id, text: &mut String) -> bool {
    let Some((from, to)) = selection(ui, id, text) else {
        return false;
    };
    let line = text[..from].rfind('\n').map_or(0, |i| i + 1);
    let mut indent: String = text[line..from]
        .chars()
        .take_while(|c| matches!(c, ' ' | '\t'))
        .collect();
    let mut after = String::new();
    if let Some(open) = text[..from].chars().last().filter(|c| "{[(".contains(*c)) {
        let close = match open {
            '{' => '}',
            '[' => ']',
            _ => ')',
        };
        if text[to..].starts_with(close) {
            after = format!("\n{indent}");
        }
        indent.push_str("  ");
    }
    text.replace_range(from..to, &format!("\n{indent}{after}"));
    let at = from + 1 + indent.len();
    set_cursor(ui, id, text[..at].chars().count());
    true
}

// ---------------------------------------------------------------------------- the answer

/// The last answer read as JSON, by where it is in memory.
#[derive(Clone)]
struct Sample {
    of: (usize, usize),
    value: Option<Arc<Json>>,
}

fn sample(ui: &Ui, id: Id, answer: Option<&[u8]>) -> Option<Arc<Json>> {
    let body = answer.filter(|b| b.len() <= LARGEST_SAMPLE)?;
    let of = (body.as_ptr() as usize, body.len());
    let key = id.with("sample");
    if let Some(known) = ui
        .data(|d| d.get_temp::<Sample>(key))
        .filter(|s| s.of == of)
    {
        return known.value;
    }
    let value = serde_json::from_slice(body).ok().map(Arc::new);
    ui.data_mut(|d| {
        d.insert_temp(
            key,
            Sample {
                of,
                value: value.clone(),
            },
        );
    });
    value
}

// ---------------------------------------------------------------------------- checking

#[derive(Clone, Default)]
struct Checked {
    text: u64,
    since: f64,
    /// Filled by the thread that reads the script.
    fault: Option<Arc<OnceLock<Option<Fault>>>>,
}

/// What is wrong in the script, once it has not changed for a moment.
fn fault(ui: &Ui, id: Id, text: &str) -> Option<Fault> {
    let key = id.with("checked");
    let hash = egui::util::hash(text);
    let now = ui.input(|i| i.time);
    let mut state: Checked = ui.data(|d| d.get_temp(key)).unwrap_or_default();
    if state.text != hash {
        state = Checked {
            text: hash,
            since: now,
            fault: None,
        };
    }
    if state.fault.is_none() && !text.trim().is_empty() {
        let left = IDLE - (now - state.since);
        if left > 0.0 {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(left));
        } else {
            let slot = Arc::new(OnceLock::new());
            state.fault = Some(Arc::clone(&slot));
            let (code, ctx) = (text.to_owned(), ui.ctx().clone());
            // Its own thread, with room for a script with many brackets one inside another.
            let started = std::thread::Builder::new()
                .name("script check".into())
                .stack_size(16 * 1024 * 1024)
                .spawn(move || {
                    let _ = slot.set(check(&code));
                    ctx.request_repaint();
                });
            drop(started);
        }
    }
    let found = state.fault.as_ref().and_then(|f| f.get()?.clone());
    ui.data_mut(|d| d.insert_temp(key, state));
    found
}

// ---------------------------------------------------------------------------- the editor

/// The editor with its buttons. Returns whether the text changed.
pub fn editor(ui: &mut Ui, salt: &str, text: &mut String, rows: usize, cx: &Cx<'_>) -> bool {
    let id = ui.make_persistent_id(salt);
    let mut changed = false;
    // One for every script: who opens the list wants it everywhere.
    let listed = Id::unique("script-reference");
    let mut open: bool = ui.data(|d| d.get_temp(listed)).unwrap_or(false);
    ui.horizontal_wrapped(|ui| {
        let label = tr(i18n::SCRIPT_REFERENCE);
        let button = controls::small_button(label).selected(open);
        if ui.add(button).clicked() {
            open = !open;
            ui.data_mut(|d| d.insert_temp(listed, open));
        }
        let examples = ui.add(controls::small_button(tr(i18n::SCRIPT_EXAMPLES)));
        egui::Popup::menu(&examples).show(|ui| {
            for example in script_api::EXAMPLES
                .iter()
                .filter(|e| cx.after || !e.after)
                .filter(|e| !cx.after || e.after)
            {
                if ui.button(tr(example.title)).clicked() {
                    add_whole(ui, id, text, example.code);
                    changed = true;
                    ui.close();
                }
            }
        });
        ui.label(
            RichText::new(tr(i18n::SCRIPT_KEYS))
                .small()
                .color(palette(ui).muted),
        );
    });
    ui.add_space(4.0);
    changed |= field(ui, id, text, if open { rows.min(10) } else { rows }, cx);
    // Choosing from the list the script is always half written.
    let choosing = ui
        .data(|d| d.get_temp::<Open>(id.with("suggestions")))
        .is_some_and(|o| !o.items.is_empty());
    if let Some(fault) = fault(ui, id, text).filter(|_| !choosing) {
        let p = palette(ui);
        let message = if fault.message.contains("abrupt end") {
            tr(i18n::SCRIPT_CUT)
        } else {
            &fault.message
        };
        let line = format!("{} {}: {message}", tr(i18n::LINE), fault.line);
        ui.label(RichText::new(line).small().color(p.error));
    }
    if open {
        ui.add_space(6.0);
        if let Some(code) = reference(ui, id, cx.after) {
            let (from, to) = selection(ui, id, text).unwrap_or((text.len(), text.len()));
            insert(ui, id, text, from, to, &code);
            ui.memory_mut(|m| m.request_focus(id));
            changed = true;
        }
    }
    changed
}

/// Adds an example in lines of its own: after the line of the cursor.
fn add_whole(ui: &Ui, id: Id, text: &mut String, code: &str) {
    let at = selection(ui, id, text).map_or(text.len(), |(_, to)| to);
    let end = text[at..].find('\n').map_or(text.len(), |i| at + i + 1);
    let start = if end > 0 && !text[..end].ends_with('\n') {
        "\n"
    } else {
        ""
    };
    text.insert_str(end, &format!("{start}{code}"));
    let cursor = end + start.len() + code.len();
    set_cursor(ui, id, text[..cursor].chars().count());
    ui.memory_mut(|m| m.request_focus(id));
}

fn field(ui: &mut Ui, id: Id, text: &mut String, rows: usize, cx: &Cx<'_>) -> bool {
    let p = palette(ui);
    let key = id.with("suggestions");
    let mut open: Open = ui.data(|d| d.get_temp(key)).unwrap_or_default();
    let mut changed = false;
    let mut asked = false;
    if ui.memory(|m| m.has_focus(id)) {
        let list = !open.items.is_empty();
        // The keys of the list are taken before the field sees them.
        let take = |ui: &mut Ui, key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        asked = ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Space));
        if list {
            let n = open.items.len();
            if take(ui, Key::ArrowDown) {
                open.at = (open.at + 1) % n;
            } else if take(ui, Key::ArrowUp) {
                open.at = (open.at + n - 1) % n;
            } else if take(ui, Key::Escape) {
                open = Open::default();
            } else if take(ui, Key::Enter) || take(ui, Key::Tab) {
                let snippet = open.items[open.at.min(n - 1)].snippet.clone();
                insert(ui, id, text, open.from, open.to, &snippet);
                open = Open::default();
                changed = true;
            }
        } else if take(ui, Key::Enter) {
            changed |= new_line(ui, id, text);
        }
    }
    let picked = changed;
    let mut layouter = |ui: &Ui, buf: &dyn TextBuffer, wrap: f32| -> Arc<Galley> {
        let job = code_job(buf.as_str(), Lang::Js, None, p, wrap);
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let digits = text.split('\n').count().to_string().len().max(2);
    let output = ui
        .horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(digits as f32 * 8.0 + 8.0);
            TextEdit::multiline(text)
                .id(id)
                .font(theme::mono())
                .code_editor()
                .desired_rows(rows)
                .desired_width(f32::INFINITY)
                .lock_focus(true)
                .layouter(&mut layouter)
                .show(ui)
        })
        .inner;
    line_numbers(ui, &output);
    let response = &output.response.response;
    let written = response.changed();
    changed |= written;

    let cursor = output
        .cursor_range
        .filter(|r| r.is_empty())
        .map(|r| byte_at(text, r.primary.index.0));
    let was_open = !open.items.is_empty();
    // In the frame of a click on the list the field has already lost the focus.
    let focused = response.has_focus() || (response.lost_focus() && was_open);
    let found = match cursor {
        Some(cursor) if focused && !picked && (written || asked || was_open) => {
            let answer = sample(ui, id, cx.answer);
            suggest(text, cursor, cx, answer.as_deref(), asked || was_open)
                .map(|(from, items)| (from, cursor, items))
        }
        _ => None,
    };
    match found {
        Some((from, to, items)) => {
            let at = if items == open.items { open.at } else { 0 };
            open = Open {
                items,
                at,
                from,
                to,
            };
            let shown: Vec<(&str, &str)> = open
                .items
                .iter()
                .map(|i| (i.label.as_str(), i.detail.as_str()))
                .collect();
            let help = open.items[open.at].help.clone();
            let below = {
                let caret = CCursor::new(text[..from].chars().count());
                let caret = output.galley.pos_from_cursor(caret);
                output.galley_pos + caret.left_bottom().to_vec2() + vec2(-8.0, 6.0)
            };
            let row = popup(ui, key, below, &shown, open.at, |ui| {
                if let Some((form, help)) = help {
                    ui.label(RichText::new(form).font(theme::mono()).color(p.key));
                    ui.add(Label::new(RichText::new(tr(help)).small().color(p.muted)).wrap());
                }
            });
            if let Some(row) = row {
                let snippet = open.items[row].snippet.clone();
                insert(ui, id, text, open.from, open.to, &snippet);
                ui.memory_mut(|m| m.request_focus(id));
                open = Open::default();
                changed = true;
            }
        }
        None => {
            open = Open::default();
            tooltip(text, cx, &output);
        }
    }
    ui.data_mut(|d| d.insert_temp(key, open));
    changed
}

fn line_numbers(ui: &Ui, output: &TextEditOutput) {
    let p = palette(ui);
    let right = output.response.response.rect.left() - 6.0;
    let mut number = 1;
    let mut starts = true;
    let clip = ui.clip_rect();
    for row in &output.galley.rows {
        let y = output.galley_pos.y + row.pos.y + row.size.y / 2.0;
        if starts && y > clip.top() - 20.0 && y < clip.bottom() + 20.0 {
            ui.painter().text(
                egui::pos2(right, y),
                Align2::RIGHT_CENTER,
                number,
                theme::mono(),
                p.muted.gamma_multiply(0.7),
            );
        }
        starts = row.ends_with_newline;
        if starts {
            number += 1;
        }
    }
}

/// Over a name of the API, what it does; over a field of the answer, its value.
fn tooltip(text: &str, cx: &Cx<'_>, output: &TextEditOutput) {
    let response = &output.response.response;
    let Some(pointer) = response.hover_pos() else {
        return;
    };
    let local = pointer - output.galley_pos;
    let cursor = output.galley.cursor_from_pos(local);
    let caret = output.galley.pos_from_cursor(cursor);
    if (caret.center().x - local.x).abs() > 12.0 || (caret.center().y - local.y).abs() > 16.0 {
        return;
    }
    let at = byte_at(text, cursor.index.0);
    let end = text[at..]
        .find(|c| !is_word(c))
        .map_or(text.len(), |n| at + n);
    let (of, from) = match spot(text, end) {
        Some(Spot::Name { from }) => (String::new(), from),
        Some(Spot::Member { of, from }) => (of, from),
        _ => return,
    };
    let name = &text[from..end];
    let of = if of.starts_with("expect()") {
        "expect()".to_owned()
    } else {
        of
    };
    if name.is_empty() {
        return;
    }
    let entry = script_api::entries().find(|e| e.of == of && e.name == name);
    let Some(entry) = entry.filter(|e| cx.after || e.of != "res") else {
        return;
    };
    response.clone().on_hover_ui_at_pointer(|ui| {
        let p = palette(ui);
        ui.set_max_width(420.0);
        ui.label(
            RichText::new(entry.shown())
                .font(theme::mono())
                .color(p.key),
        );
        ui.label(tr(entry.help));
    });
}

// ---------------------------------------------------------------------------- the list

/// The entries of the list for what is searched.
fn listed(query: &str, after: bool) -> Vec<(Text, Vec<&'static Entry>)> {
    let query = fold(query.trim());
    script_api::GROUPS
        .iter()
        .filter_map(|group| {
            let entries: Vec<&Entry> = group
                .entries
                .iter()
                .filter(|e| after || (e.of != "res" && e.name != "res"))
                .filter(|e| {
                    query.is_empty()
                        || fold(&e.shown()).contains(&query)
                        || fold(tr(e.help)).contains(&query)
                })
                .collect();
            (!entries.is_empty()).then_some((group.title, entries))
        })
        .collect()
}

/// Everything a script can use, with a search. Returns what was chosen, to write it.
fn reference(ui: &mut Ui, id: Id, after: bool) -> Option<String> {
    let p = palette(ui);
    let mut chosen = None;
    let key = Id::unique("script-reference-query");
    let mut query: String = ui.data(|d| d.get_temp(key)).unwrap_or_default();
    ui.horizontal_wrapped(|ui| {
        let hint = tr(i18n::SCRIPT_SEARCH);
        if controls::search_field(ui, &mut query, hint, 260.0).changed() {
            ui.data_mut(|d| d.insert_temp(key, query.clone()));
        }
        ui.label(
            RichText::new(tr(i18n::SCRIPT_REFERENCE_HELP))
                .small()
                .color(p.muted),
        );
    });
    let groups = listed(&query, after);
    if groups.is_empty() {
        ui.label(RichText::new(tr(i18n::NO_MATCHES)).color(p.muted));
    }
    for (title, entries) in groups {
        ui.add_space(8.0);
        ui.label(RichText::new(tr(title)).font(theme::semibold(13.5)));
        for (i, entry) in entries.into_iter().enumerate() {
            let id = id.with((title.en, i));
            if row(ui, id, entry) {
                chosen = Some(entry.whole());
            }
        }
    }
    chosen
}

fn row(ui: &mut Ui, id: Id, entry: &Entry) -> bool {
    let p = palette(ui);
    let shown = entry.shown();
    // The background goes under the text, once its height is known.
    let background = ui.painter().add(egui::Shape::Noop);
    let inner = ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.vertical(|ui| {
                let form = RichText::new(&shown).font(theme::mono()).color(p.key);
                ui.add(Label::new(form).selectable(false).wrap());
                let help = RichText::new(tr(entry.help)).small().color(p.muted);
                ui.add(Label::new(help).selectable(false).wrap());
            });
        });
        ui.add_space(4.0);
        ui.set_min_width(ui.available_width());
    });
    let response = ui.interact(inner.response.rect, id, Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, &shown));
    if response.hovered() || response.has_focus() {
        let shape = egui::Shape::rect_filled(response.rect, 6.0, p.hover);
        ui.painter().set(background, shape);
    }
    response.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft() -> thunderapi_engine::prepare::Draft {
        thunderapi_engine::prepare::Draft {
            name: "x".into(),
            method: "GET".into(),
            url: "http://localhost".into(),
            headers: vec![],
            body: thunderapi_engine::prepare::DraftBody::None,
            path_params: vec![],
            timeout_ms: 0,
            follow_redirects: true,
            max_redirects: 5,
            forward_auth: true,
            encode_url: true,
            omit_headers: vec![],
            auth: thunderapi_collection::Auth::None,
            auth_source: None,
            auth_mode: "none".into(),
            tags: vec![],
        }
    }

    fn labels(text: &str, after: bool, answer: Option<&Json>) -> Vec<String> {
        let mut names = Names::default();
        names.add("token", "x", i18n::FROM_ENVIRONMENT);
        names.add("other", "x", i18n::FROM_RUNTIME);
        let cx = Cx {
            names: &names,
            after,
            answer: None,
        };
        suggest(text, text.len(), &cx, answer, false)
            .map(|(_, items)| items.into_iter().map(|i| i.label).collect())
            .unwrap_or_default()
    }

    #[test]
    fn the_api_is_suggested() {
        assert_eq!(
            labels("res.he", true, None),
            ["headers", "getHeader", "getHeaders"]
        );
        assert_eq!(labels("res.getH", true, None), ["getHeader", "getHeaders"]);
        assert_eq!(labels("bru.runner.sk", true, None), ["skipRequest"]);
        assert!(labels("bru.cookies.jar().", true, None).contains(&"getCookie".to_owned()));
        assert_eq!(
            labels("expect(res.body.a(1)).to.have.len", true, None),
            ["lengthOf"]
        );
        assert_eq!(labels("const x = tes", true, None)[0], "test");
        // There is no response before the request.
        assert!(!labels("re", false, None).contains(&"res".to_owned()));
        assert_eq!(labels("res", true, None), Vec::<String>::new());
    }

    #[test]
    fn nothing_is_suggested_in_texts_and_comments() {
        for text in [
            "// res.",
            "/* res.",
            "\"res.",
            "'a' + 'res.",
            "1.",
            "`a ${b} res.",
        ] {
            assert_eq!(labels(text, true, None), Vec::<String>::new(), "{text}");
        }
        for text in [
            "/* a */ res.he",
            "// a\nres.he",
            "`a ${res.he",
            "'it\\'s'; res.he",
        ] {
            assert_eq!(labels(text, true, None)[0], "headers", "{text}");
        }
    }

    #[test]
    fn the_variables_that_exist_are_suggested() {
        assert_eq!(labels("bru.getEnvVar(\"", true, None), ["token"]);
        assert_eq!(labels("bru.setVar('ot", true, None), ["other"]);
        assert_eq!(labels("bru.sleep(\"", true, None), Vec::<String>::new());
    }

    #[test]
    fn the_fields_of_the_answer_are_suggested() {
        let answer = serde_json::json!({"items": [{"id": 1, "name": "ñ", "a-b": 1}], "total": 3});
        let answer = Some(&answer);
        assert_eq!(labels("res.body.", true, answer), ["items", "total"]);
        assert_eq!(labels("res.body.items[0].", true, answer), ["id", "name"]);
        assert_eq!(labels("res.body.items[i]?.na", true, answer), ["name"]);
        assert!(labels("res.body.items.", true, answer).contains(&"length".to_owned()));
        assert_eq!(
            labels("const data = res.getBody();\ndata.it", true, answer),
            ["items"]
        );
        assert_eq!(
            labels("res.body.total.", true, answer),
            Vec::<String>::new()
        );
    }

    #[test]
    fn odd_texts_are_no_problem() {
        for text in [
            "", ".", ")", "]).", "a)).b", "x?.", "ñ.", "${", "}", "`${`${", "((", "/", "\\",
        ] {
            for end in 0..=text.len() {
                if text.is_char_boundary(end) {
                    let _ = labels(&text[..end], true, None);
                }
            }
        }
    }

    /// The list says what there is: every entry exists and everything there is is listed.
    #[test]
    fn the_list_is_the_real_api() {
        use thunderapi_engine::script::{Limits, Program, ScriptResponse, State, StateVars, run};
        let mut code = String::from(
            "const seen = (n, f) => { try { if (!f()) console.log(n); } catch (e) { console.log(n + ' ' + e); } };\n",
        );
        for e in script_api::entries() {
            let (of, name) = (e.of, e.name);
            let exists = match of {
                "" => format!("typeof {name} !== 'undefined'"),
                "expect()" => format!("'{name}' in expect(1)"),
                _ => format!("'{name}' in Object({of})"),
            };
            code.push_str(&format!("seen({:?}, () => {exists});\n", e.shown()));
        }
        for w in script_api::JOINING {
            code.push_str(&format!("seen('{w}', () => '{w}' in expect(1));\n"));
        }
        for of in [
            "req",
            "res",
            "bru",
            "bru.runner",
            "bru.cookies",
            "bru.cookies.jar()",
        ] {
            let listed: Vec<&str> = script_api::entries()
                .filter(|e| e.of == of)
                .map(|e| e.name)
                .collect();
            code.push_str(&format!(
                "for (const k of Object.getOwnPropertyNames({of})) if (!{listed:?}.includes(k) && !['length', 'name', 'prototype', 'arguments', 'caller'].includes(k)) console.log('not listed: {of}.' + k);\n"
            ));
        }
        let program = Program {
            scripts: vec![("x".into(), code)],
            ..Program::default()
        };
        let mut state = State::new(draft(), StateVars::default());
        state.res = Some(ScriptResponse::default());
        let out = run(
            &program,
            state,
            Box::new(|_, _| Err("no".into())),
            Limits::default(),
        );
        let out = out.unwrap();
        let logs: Vec<&str> = out.logs.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(logs, Vec::<&str>::new());
        assert!(out.errors.is_empty(), "{:?}", out.errors);
    }

    #[test]
    fn what_is_written_is_javascript() {
        for e in script_api::EXAMPLES {
            assert_eq!(check(e.code), None, "{}", e.title.en);
        }
        for e in script_api::entries() {
            let code = e.whole().replace('|', "");
            assert_eq!(check(&code), None, "{code}");
        }
    }
}
