//! Variables and `{{name}}` interpolation.
//!
//! The precedence is Bruno's, highest first: runtime variables (set by scripts), request
//! variables, folder variables (the nearest folder wins), environment variables, collection
//! variables and global variables. `{{process.env.NAME}}` reads the collection's `.env` file and
//! then the system; `{{$guid}}` and the other names with `$` are generated each time.

use std::collections::BTreeSet;

use serde_json::Value as Json;

use crate::dynamic;

/// The layers of variables of one run of a request.
#[derive(Clone, Debug, Default)]
pub struct Vars {
    /// Set by scripts or response variables; they last until the collection is closed.
    pub runtime: Vec<(String, Json)>,
    pub request: Vec<(String, String)>,
    /// From the root folder down to the request's folder.
    pub folder: Vec<(String, String)>,
    pub environment: Vec<(String, String)>,
    pub collection: Vec<(String, String)>,
    pub global: Vec<(String, String)>,
    /// The collection's `.env` file.
    pub dotenv: Vec<(String, String)>,
    /// The environment's name, for `bru.getEnvName()`.
    pub environment_name: String,
    /// OAuth 2.0 tokens for `{{$oauth2.<credentials id>.access_token}}`, keyed `id.field`.
    pub oauth2: Vec<(String, String)>,
    /// Answers to `{{?Question}}`, for this request only.
    pub answers: Vec<(String, String)>,
}

fn last<'a>(list: &'a [(String, String)], name: &str) -> Option<&'a str> {
    list.iter()
        .rev()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

/// Text of a value as it goes into a request: strings as they are, the rest as JSON.
pub fn json_text(v: &Json) -> String {
    match v {
        Json::String(s) => s.clone(),
        Json::Null => "null".into(),
        other => other.to_string(),
    }
}

impl Vars {
    /// The value of a variable, by precedence.
    pub fn get(&self, name: &str) -> Option<String> {
        if let Some(v) = self.runtime.iter().rev().find(|(k, _)| k == name) {
            return Some(json_text(&v.1));
        }
        last(&self.request, name)
            .or_else(|| last(&self.folder, name))
            .or_else(|| last(&self.environment, name))
            .or_else(|| last(&self.collection, name))
            .or_else(|| last(&self.global, name))
            .map(str::to_owned)
    }

    pub fn process_env(&self, name: &str) -> Option<String> {
        last(&self.dotenv, name)
            .map(str::to_owned)
            .or_else(|| std::env::var(name).ok())
    }

    pub fn set_runtime(&mut self, name: &str, value: Json) {
        self.runtime.retain(|(k, _)| k != name);
        self.runtime.push((name.to_owned(), value));
    }

    /// Replaces every `{{name}}` it knows, also inside the values (up to 10 levels). Unknown
    /// names stay as they are.
    pub fn interpolate(&self, text: &str) -> String {
        self.interpolate_with(text, &mut BTreeSet::new())
    }

    /// Also collects the names that couldn't be resolved.
    pub fn interpolate_with(&self, text: &str, missing: &mut BTreeSet<String>) -> String {
        let mut current = text.to_owned();
        for _ in 0..10 {
            let (next, replaced) = self.pass(&current, missing);
            current = next;
            if !replaced {
                break;
            }
        }
        current
    }

    fn pass(&self, text: &str, missing: &mut BTreeSet<String>) -> (String, bool) {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        let mut replaced = false;
        while let Some(start) = rest.find("{{") {
            out.push_str(&rest[..start]);
            let after = &rest[start + 2..];
            let Some(end) = after.find("}}") else {
                out.push_str(&rest[start..]);
                return (out, replaced);
            };
            let name = after[..end].trim();
            match self.resolve(name) {
                Some(value) => {
                    out.push_str(&value);
                    replaced = true;
                    missing.remove(name);
                }
                None => {
                    if !name.is_empty() {
                        missing.insert(name.to_owned());
                    }
                    out.push_str(&rest[start..start + 2 + end + 2]);
                }
            }
            rest = &after[end + 2..];
        }
        out.push_str(rest);
        (out, replaced)
    }

    fn resolve(&self, name: &str) -> Option<String> {
        if let Some(env) = name.strip_prefix("process.env.") {
            return self.process_env(env);
        }
        if let Some(key) = name.strip_prefix("$oauth2.") {
            return last(&self.oauth2, key).map(str::to_owned);
        }
        if let Some(question) = name.strip_prefix('?') {
            return last(&self.answers, question.trim()).map(str::to_owned);
        }
        if let Some(dynamic) = name.strip_prefix('$') {
            return dynamic::value(dynamic);
        }
        self.get(name)
    }

    /// Every variable visible to the request, with where it comes from (for the variables view
    /// and the tooltips). The one that wins is the last for each name.
    pub fn visible(&self) -> Vec<(String, String, Scope)> {
        let mut out: Vec<(String, String, Scope)> = Vec::new();
        let mut add = |list: &[(String, String)], scope: Scope| {
            for (k, v) in list {
                out.retain(|(name, _, _)| name != k);
                out.push((k.clone(), v.clone(), scope));
            }
        };
        add(&self.global, Scope::Global);
        add(&self.collection, Scope::Collection);
        add(&self.environment, Scope::Environment);
        add(&self.folder, Scope::Folder);
        add(&self.request, Scope::Request);
        let runtime: Vec<(String, String)> = self
            .runtime
            .iter()
            .map(|(k, v)| (k.clone(), json_text(v)))
            .collect();
        add(&runtime, Scope::Runtime);
        out.sort_by_key(|a| a.0.to_lowercase());
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Global,
    Collection,
    Environment,
    Folder,
    Request,
    Runtime,
}

/// Names of the `{{variables}}` in a text.
pub fn names(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else { break };
        let name = after[..end].trim();
        if !name.is_empty() && !out.iter().any(|n| n == name) {
            out.push(name.to_owned());
        }
        rest = &after[end + 2..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars() -> Vars {
        Vars {
            collection: vec![
                ("host".into(), "c.example".into()),
                ("v".into(), "collection".into()),
            ],
            environment: vec![
                ("v".into(), "env".into()),
                ("base".into(), "https://{{host}}".into()),
            ],
            folder: vec![("v".into(), "outer".into()), ("v".into(), "inner".into())],
            dotenv: vec![("KEY".into(), "k".into())],
            ..Vars::default()
        }
    }

    #[test]
    fn precedence() {
        let mut v = vars();
        assert_eq!(v.get("v").as_deref(), Some("inner"));
        v.request.push(("v".into(), "request".into()));
        assert_eq!(v.get("v").as_deref(), Some("request"));
        v.set_runtime("v", Json::from(7));
        assert_eq!(v.get("v").as_deref(), Some("7"));
    }

    #[test]
    fn nested_and_unknown() {
        let v = vars();
        let mut missing = BTreeSet::new();
        let out = v.interpolate_with("{{base}}/x?k={{process.env.KEY}}&n={{nope}}", &mut missing);
        assert_eq!(out, "https://c.example/x?k=k&n={{nope}}");
        assert_eq!(missing.into_iter().collect::<Vec<_>>(), ["nope"]);
    }

    #[test]
    fn loops_end() {
        let v = Vars {
            collection: vec![("a".into(), "{{a}}x".into())],
            ..Vars::default()
        };
        assert!(v.interpolate("{{a}}").starts_with("{{a}}x"));
    }

    #[test]
    fn dynamic_values_change() {
        let v = Vars::default();
        let a = v.interpolate("{{$guid}}");
        let b = v.interpolate("{{$guid}}");
        assert_eq!(a.len(), 36);
        assert_ne!(a, b);
    }

    #[test]
    fn variable_names() {
        assert_eq!(names("{{a}}/{{ b }}/{{a}}/{{"), ["a", "b"]);
    }
}
