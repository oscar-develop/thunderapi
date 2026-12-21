//! Differences between two JSON documents, two texts and two lists of headers, after the rules.

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use similar::{ChangeTag, TextDiff};

use crate::path::{Path, Pattern, Seg};

/// What to leave out or treat as equal.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    /// JSONPath of parts of the body that don't count (`$.meta.requestId`, `$..updatedAt`).
    pub ignore_paths: Vec<String>,
    /// Headers that don't count, in any case.
    pub ignore_headers: Vec<String>,
    /// Lists with the same items in another order are equal.
    pub ignore_array_order: bool,
    /// Texts that differ only in upper and lower case are equal.
    pub ignore_case: bool,
    /// Numbers closer than this are equal.
    pub number_tolerance: f64,
    /// In text bodies, spaces at the ends of lines and repeated spaces don't count.
    pub ignore_whitespace: bool,
    /// Items of these lists are paired by a field (`$.users` by `id`), not by position.
    pub array_keys: Vec<ArrayKey>,
    /// Response times that differ by more than this (ms) are reported; 0, never.
    pub time_threshold_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArrayKey {
    pub path: String,
    pub key: String,
}

/// Headers that change on every response and say nothing about the API.
pub const VOLATILE_HEADERS: &[&str] = &[
    "date",
    "age",
    "expires",
    "last-modified",
    "etag",
    "x-request-id",
    "x-correlation-id",
    "x-trace-id",
    "traceparent",
    "cf-ray",
    "server-timing",
    "x-runtime",
    "x-response-time",
    "x-amzn-requestid",
    "x-amzn-trace-id",
    "x-amz-cf-id",
    "x-amz-request-id",
    "report-to",
    "nel",
    "content-length",
];

impl Default for Rules {
    fn default() -> Self {
        Self {
            ignore_paths: Vec::new(),
            ignore_headers: VOLATILE_HEADERS.iter().map(|s| (*s).to_owned()).collect(),
            ignore_array_order: false,
            ignore_case: false,
            number_tolerance: 0.0,
            ignore_whitespace: false,
            array_keys: Vec::new(),
            time_threshold_ms: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Added,
    Removed,
    Changed,
    /// Same place, another type (a number became a text…).
    TypeChanged,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub path: String,
    pub kind: Kind,
    pub left: Option<Json>,
    pub right: Option<Json>,
}

/// Rules ready to use (the patterns read once).
pub struct Compiled<'a> {
    pub rules: &'a Rules,
    ignore: Vec<Pattern>,
    keys: Vec<(Pattern, String)>,
    /// Rules that could not be read.
    pub errors: Vec<String>,
}

impl<'a> Compiled<'a> {
    pub fn new(rules: &'a Rules) -> Self {
        let mut errors = Vec::new();
        let mut ignore = Vec::new();
        for p in rules.ignore_paths.iter().filter(|p| !p.trim().is_empty()) {
            match Pattern::parse(p) {
                Ok(p) => ignore.push(p),
                Err(e) => errors.push(e.to_string()),
            }
        }
        let mut keys = Vec::new();
        for k in &rules.array_keys {
            match Pattern::parse(&k.path) {
                Ok(p) => keys.push((p, k.key.clone())),
                Err(e) => errors.push(e.to_string()),
            }
        }
        Self {
            rules,
            ignore,
            keys,
            errors,
        }
    }

    fn ignored(&self, path: &Path) -> bool {
        self.ignore.iter().any(|p| p.covers(path))
    }

    fn array_key(&self, path: &Path) -> Option<&str> {
        // An exact match: the rule's path must end at this list.
        self.keys
            .iter()
            .find(|(p, _)| p.matches(path))
            .map(|(_, k)| k.as_str())
    }
}

fn type_name(v: &Json) -> &'static str {
    match v {
        Json::Null => "null",
        Json::Bool(_) => "boolean",
        Json::Number(_) => "number",
        Json::String(_) => "string",
        Json::Array(_) => "array",
        Json::Object(_) => "object",
    }
}

fn scalars_equal(a: &Json, b: &Json, rules: &Rules) -> bool {
    match (a, b) {
        (Json::Number(x), Json::Number(y)) => {
            if x == y {
                return true;
            }
            match (x.as_f64(), y.as_f64()) {
                (Some(x), Some(y)) => (x - y).abs() <= rules.number_tolerance,
                _ => false,
            }
        }
        (Json::String(x), Json::String(y)) if rules.ignore_case => {
            x.to_lowercase() == y.to_lowercase()
        }
        _ => a == b,
    }
}

/// A canonical text of a value, to sort lists when their order doesn't count.
fn canonical(v: &Json, rules: &Rules) -> String {
    match v {
        Json::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let inner: Vec<String> = keys
                .iter()
                .map(|k| {
                    format!(
                        "{}:{}",
                        Json::String((*k).clone()),
                        canonical(&map[*k], rules)
                    )
                })
                .collect();
            format!("{{{}}}", inner.join(","))
        }
        Json::Array(list) => {
            let mut items: Vec<String> = list.iter().map(|x| canonical(x, rules)).collect();
            if rules.ignore_array_order {
                items.sort();
            }
            format!("[{}]", items.join(","))
        }
        Json::String(s) if rules.ignore_case => Json::String(s.to_lowercase()).to_string(),
        other => other.to_string(),
    }
}

pub fn json(a: &Json, b: &Json, compiled: &Compiled<'_>) -> Vec<Change> {
    let mut out = Vec::new();
    walk(a, b, &Path::default(), compiled, &mut out);
    out
}

fn push(out: &mut Vec<Change>, path: &Path, kind: Kind, left: Option<&Json>, right: Option<&Json>) {
    out.push(Change {
        path: path.to_string(),
        kind,
        left: left.cloned(),
        right: right.cloned(),
    });
}

fn walk(a: &Json, b: &Json, path: &Path, c: &Compiled<'_>, out: &mut Vec<Change>) {
    if c.ignored(path) {
        return;
    }
    match (a, b) {
        (Json::Object(x), Json::Object(y)) => {
            for (k, va) in x {
                let p = path.child(Seg::Key(k.clone()));
                match y.get(k) {
                    Some(vb) => walk(va, vb, &p, c, out),
                    None if !c.ignored(&p) => push(out, &p, Kind::Removed, Some(va), None),
                    None => {}
                }
            }
            for (k, vb) in y {
                if !x.contains_key(k) {
                    let p = path.child(Seg::Key(k.clone()));
                    if !c.ignored(&p) {
                        push(out, &p, Kind::Added, None, Some(vb));
                    }
                }
            }
        }
        (Json::Array(x), Json::Array(y)) => {
            if let Some(key) = c.array_key(path) {
                by_key(x, y, key, path, c, out);
            } else if c.rules.ignore_array_order {
                let mut xs: Vec<&Json> = x.iter().collect();
                let mut ys: Vec<&Json> = y.iter().collect();
                xs.sort_by_key(|v| canonical(v, c.rules));
                ys.sort_by_key(|v| canonical(v, c.rules));
                by_index(&xs, &ys, path, c, out);
            } else {
                let xs: Vec<&Json> = x.iter().collect();
                let ys: Vec<&Json> = y.iter().collect();
                by_index(&xs, &ys, path, c, out);
            }
        }
        _ if type_name(a) != type_name(b) => push(out, path, Kind::TypeChanged, Some(a), Some(b)),
        _ => {
            if !scalars_equal(a, b, c.rules) {
                push(out, path, Kind::Changed, Some(a), Some(b));
            }
        }
    }
}

fn by_index(x: &[&Json], y: &[&Json], path: &Path, c: &Compiled<'_>, out: &mut Vec<Change>) {
    for i in 0..x.len().max(y.len()) {
        let p = path.child(Seg::Index(i));
        match (x.get(i), y.get(i)) {
            (Some(a), Some(b)) => walk(a, b, &p, c, out),
            (Some(a), None) if !c.ignored(&p) => push(out, &p, Kind::Removed, Some(a), None),
            (None, Some(b)) if !c.ignored(&p) => push(out, &p, Kind::Added, None, Some(b)),
            _ => {}
        }
    }
}

fn key_of(v: &Json, key: &str) -> Option<String> {
    v.get(key).map(|k| match k {
        Json::String(s) => s.clone(),
        other => other.to_string(),
    })
}

fn by_key(x: &[Json], y: &[Json], key: &str, path: &Path, c: &Compiled<'_>, out: &mut Vec<Change>) {
    let mut used = vec![false; y.len()];
    for (i, a) in x.iter().enumerate() {
        let p = path.child(Seg::Index(i));
        let found = key_of(a, key).and_then(|k| {
            y.iter()
                .enumerate()
                .position(|(j, b)| !used[j] && key_of(b, key).as_deref() == Some(k.as_str()))
        });
        match found {
            Some(j) => {
                used[j] = true;
                walk(a, &y[j], &p, c, out);
            }
            None if !c.ignored(&p) => push(out, &p, Kind::Removed, Some(a), None),
            None => {}
        }
    }
    for (j, b) in y.iter().enumerate() {
        let p = path.child(Seg::Index(j));
        if !used[j] && !c.ignored(&p) {
            push(out, &p, Kind::Added, None, Some(b));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LineTag {
    Same,
    Added,
    Removed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub tag: LineTag,
    pub text: String,
    pub left: Option<usize>,
    pub right: Option<usize>,
}

fn normalize_text(text: &str, rules: &Rules) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let mut l = if rules.ignore_whitespace {
            line.split_whitespace().collect::<Vec<_>>().join(" ")
        } else {
            line.to_owned()
        };
        if rules.ignore_case {
            l = l.to_lowercase();
        }
        out.push_str(&l);
        out.push('\n');
    }
    out
}

/// Lines of the two texts, as a unified diff without context limits.
pub fn text(a: &str, b: &str, rules: &Rules) -> Vec<Line> {
    let na = normalize_text(a, rules);
    let nb = normalize_text(b, rules);
    let diff = TextDiff::from_lines(&na, &nb);
    let mut out = Vec::new();
    for change in diff.iter_all_changes() {
        let tag = match change.tag() {
            ChangeTag::Equal => LineTag::Same,
            ChangeTag::Insert => LineTag::Added,
            ChangeTag::Delete => LineTag::Removed,
        };
        out.push(Line {
            tag,
            text: change.value().trim_end_matches(['\n', '\r']).to_owned(),
            left: change.old_index().map(|i| i + 1),
            right: change.new_index().map(|i| i + 1),
        });
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeaderChange {
    pub name: String,
    pub kind: Kind,
    pub left: Option<String>,
    pub right: Option<String>,
}

fn header_map(list: &[(String, String)], rules: &Rules) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (k, v) in list {
        let name = k.to_lowercase();
        if rules
            .ignore_headers
            .iter()
            .any(|h| h.eq_ignore_ascii_case(&name))
        {
            continue;
        }
        match out.iter_mut().find(|(n, _)| *n == name) {
            Some((_, prev)) => {
                prev.push_str(", ");
                prev.push_str(v);
            }
            None => out.push((name, v.clone())),
        }
    }
    out
}

pub fn headers(a: &[(String, String)], b: &[(String, String)], rules: &Rules) -> Vec<HeaderChange> {
    let x = header_map(a, rules);
    let y = header_map(b, rules);
    let mut out = Vec::new();
    for (name, va) in &x {
        match y.iter().find(|(n, _)| n == name) {
            Some((_, vb)) if va == vb => {}
            Some((_, vb)) => out.push(HeaderChange {
                name: name.clone(),
                kind: Kind::Changed,
                left: Some(va.clone()),
                right: Some(vb.clone()),
            }),
            None => out.push(HeaderChange {
                name: name.clone(),
                kind: Kind::Removed,
                left: Some(va.clone()),
                right: None,
            }),
        }
    }
    for (name, vb) in &y {
        if !x.iter().any(|(n, _)| n == name) {
            out.push(HeaderChange {
                name: name.clone(),
                kind: Kind::Added,
                left: None,
                right: Some(vb.clone()),
            });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn changes(a: Json, b: Json, rules: &Rules) -> Vec<(String, Kind)> {
        let c = Compiled::new(rules);
        json(&a, &b, &c)
            .into_iter()
            .map(|c| (c.path, c.kind))
            .collect()
    }

    #[test]
    fn json_changes() {
        let a = json!({"id": 1, "name": "Ana", "tags": ["a", "b"], "meta": {"at": 1}, "n": 1});
        let b = json!({"id": 1, "name": "ana", "tags": ["a"], "meta": {"at": 2}, "n": "1", "new": true});
        assert_eq!(
            changes(a.clone(), b.clone(), &Rules::default()),
            [
                ("$.name".to_owned(), Kind::Changed),
                ("$.tags[1]".to_owned(), Kind::Removed),
                ("$.meta.at".to_owned(), Kind::Changed),
                ("$.n".to_owned(), Kind::TypeChanged),
                ("$.new".to_owned(), Kind::Added),
            ]
        );
        let rules = Rules {
            ignore_paths: vec!["$.meta".into(), "$..new".into()],
            ignore_case: true,
            ..Rules::default()
        };
        assert_eq!(
            changes(a, b, &rules),
            [
                ("$.tags[1]".to_owned(), Kind::Removed),
                ("$.n".to_owned(), Kind::TypeChanged)
            ]
        );
    }

    #[test]
    fn lists_by_order_and_by_key() {
        let a = json!({"users": [{"id": 1, "v": "a"}, {"id": 2, "v": "b"}]});
        let b = json!({"users": [{"id": 2, "v": "b"}, {"id": 1, "v": "z"}]});
        assert_eq!(changes(a.clone(), b.clone(), &Rules::default()).len(), 4);
        let rules = Rules {
            array_keys: vec![ArrayKey {
                path: "$.users".into(),
                key: "id".into(),
            }],
            ..Rules::default()
        };
        assert_eq!(
            changes(a, b, &rules),
            [("$.users[0].v".to_owned(), Kind::Changed)]
        );
        let rules = Rules {
            ignore_array_order: true,
            ..Rules::default()
        };
        assert!(changes(json!([3, 1, 2]), json!([1, 2, 3]), &rules).is_empty());
        let rules = Rules {
            number_tolerance: 0.01,
            ..Rules::default()
        };
        assert!(changes(json!(1.0), json!(1.005), &rules).is_empty());
    }

    #[test]
    fn texts_and_headers() {
        let lines = text("a\nb  c\nd", "a\nb c\ne", &Rules::default());
        let tags: Vec<LineTag> = lines.iter().map(|l| l.tag).collect();
        assert_eq!(
            tags,
            [
                LineTag::Same,
                LineTag::Removed,
                LineTag::Removed,
                LineTag::Added,
                LineTag::Added
            ]
        );
        let rules = Rules {
            ignore_whitespace: true,
            ..Rules::default()
        };
        assert_eq!(
            text("a\nb  c", "a\nb c", &rules)
                .iter()
                .filter(|l| l.tag != LineTag::Same)
                .count(),
            0
        );
        let h = headers(
            &[
                ("Date".into(), "x".into()),
                ("Content-Type".into(), "a".into()),
                ("X-Old".into(), "1".into()),
            ],
            &[
                ("date".into(), "y".into()),
                ("content-type".into(), "b".into()),
                ("X-New".into(), "2".into()),
            ],
            &Rules::default(),
        );
        let kinds: Vec<(&str, Kind)> = h.iter().map(|c| (c.name.as_str(), c.kind)).collect();
        assert_eq!(
            kinds,
            [
                ("content-type", Kind::Changed),
                ("x-new", Kind::Added),
                ("x-old", Kind::Removed)
            ]
        );
    }
}
