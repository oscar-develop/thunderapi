//! Paths inside a JSON document, and the subset of JSONPath used by ignore rules:
//! `$.a.b`, `$['a b']`, `$.items[0]`, `$.items[*].id` and `$..updatedAt`.

use std::fmt;

use serde::{Deserialize, Serialize};

/// One step of a concrete path.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Seg {
    Index(usize),
    Key(String),
}

/// A concrete path, like `$.items[2].id`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Path(pub Vec<Seg>);

impl Path {
    pub fn child(&self, seg: Seg) -> Path {
        let mut v = self.0.clone();
        v.push(seg);
        Path(v)
    }
}

fn plain_key(k: &str) -> bool {
    !k.is_empty()
        && k.chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-' || c == '$')
        && !k.starts_with(|c: char| c.is_ascii_digit())
}

impl fmt::Display for Path {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("$")?;
        for seg in &self.0 {
            match seg {
                Seg::Index(i) => write!(f, "[{i}]")?,
                Seg::Key(k) if plain_key(k) => write!(f, ".{k}")?,
                Seg::Key(k) => write!(f, "[{}]", serde_json::Value::String(k.clone()))?,
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Step {
    Key(String),
    Index(usize),
    /// `*` or `[*]`.
    Any,
    /// `..name`: at any depth.
    Deep(String),
    /// `..*`
    DeepAny,
}

/// A JSONPath pattern of an ignore rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pattern {
    steps: Vec<Step>,
    text: String,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("\"{0}\" is not a JSONPath this comparator understands ($.a.b, $.items[*].id, $..id)")]
pub struct PatternError(pub String);

impl Pattern {
    pub fn parse(text: &str) -> Result<Self, PatternError> {
        let bad = || PatternError(text.to_owned());
        let t = text.trim();
        let rest = t.strip_prefix('$').unwrap_or(t);
        let rest = if !t.starts_with('$') && !rest.starts_with(['.', '[']) {
            format!(".{rest}")
        } else {
            rest.to_owned()
        };
        let chars: Vec<char> = rest.chars().collect();
        let mut i = 0;
        let mut steps = Vec::new();
        let read_name = |i: &mut usize| {
            let start = *i;
            while *i < chars.len() && chars[*i] != '.' && chars[*i] != '[' {
                *i += 1;
            }
            chars[start..*i].iter().collect::<String>()
        };
        while i < chars.len() {
            match chars[i] {
                '.' if chars.get(i + 1) == Some(&'.') => {
                    i += 2;
                    let name = read_name(&mut i);
                    match name.as_str() {
                        "" => return Err(bad()),
                        "*" => steps.push(Step::DeepAny),
                        n => steps.push(Step::Deep(n.to_owned())),
                    }
                }
                '.' => {
                    i += 1;
                    let name = read_name(&mut i);
                    match name.as_str() {
                        "" => return Err(bad()),
                        "*" => steps.push(Step::Any),
                        n => steps.push(Step::Key(n.to_owned())),
                    }
                }
                '[' => {
                    let end = chars[i..].iter().position(|c| *c == ']').ok_or_else(bad)? + i;
                    let inner: String = chars[i + 1..end].iter().collect();
                    let inner = inner.trim();
                    if inner == "*" {
                        steps.push(Step::Any);
                    } else if let Ok(n) = inner.parse::<usize>() {
                        steps.push(Step::Index(n));
                    } else if (inner.starts_with('\'') && inner.ends_with('\'') && inner.len() >= 2)
                        || (inner.starts_with('"') && inner.ends_with('"') && inner.len() >= 2)
                    {
                        steps.push(Step::Key(inner[1..inner.len() - 1].to_owned()));
                    } else {
                        return Err(bad());
                    }
                    i = end + 1;
                }
                _ => return Err(bad()),
            }
        }
        Ok(Self {
            steps,
            text: t.to_owned(),
        })
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The pattern points at this path or at one of its parents (so the whole subtree is
    /// covered).
    pub fn covers(&self, path: &Path) -> bool {
        walk(&self.steps, &path.0, false)
    }

    /// Whether it points at one place at most: no `*` nor `..`.
    pub fn single(&self) -> bool {
        self.steps
            .iter()
            .all(|s| matches!(s, Step::Key(_) | Step::Index(_)))
    }

    /// The values of a document it points at, in their order.
    pub fn select<'a>(&self, value: &'a serde_json::Value) -> Vec<&'a serde_json::Value> {
        let mut out = Vec::new();
        select(&self.steps, value, &mut out);
        out
    }

    /// The pattern points exactly at this path.
    pub fn matches(&self, path: &Path) -> bool {
        walk(&self.steps, &path.0, true)
    }
}

fn seg_is_key(seg: &Seg, name: &str) -> bool {
    match seg {
        Seg::Key(k) => k == name,
        Seg::Index(i) => name.parse::<usize>().ok() == Some(*i),
    }
}

fn children(value: &serde_json::Value) -> Vec<&serde_json::Value> {
    match value {
        serde_json::Value::Array(list) => list.iter().collect(),
        serde_json::Value::Object(map) => map.values().collect(),
        _ => Vec::new(),
    }
}

fn select<'a>(steps: &[Step], value: &'a serde_json::Value, out: &mut Vec<&'a serde_json::Value>) {
    let Some((step, rest)) = steps.split_first() else {
        out.push(value);
        return;
    };
    match step {
        Step::Key(k) => {
            let found = match value {
                serde_json::Value::Array(list) => k.parse::<usize>().ok().and_then(|i| list.get(i)),
                other => other.get(k),
            };
            if let Some(v) = found {
                select(rest, v, out);
            }
        }
        Step::Index(i) => {
            if let Some(v) = value.get(*i) {
                select(rest, v, out);
            }
        }
        Step::Any => children(value)
            .into_iter()
            .for_each(|v| select(rest, v, out)),
        Step::Deep(k) => {
            if let Some(v) = value.get(k) {
                select(rest, v, out);
            }
            for v in children(value) {
                select(steps, v, out);
            }
        }
        Step::DeepAny => {
            for v in children(value) {
                select(rest, v, out);
                select(steps, v, out);
            }
        }
    }
}

fn walk(steps: &[Step], path: &[Seg], exact: bool) -> bool {
    let Some((step, rest)) = steps.split_first() else {
        return !exact || path.is_empty();
    };
    match step {
        Step::Key(k) => {
            path.first().is_some_and(|s| seg_is_key(s, k)) && walk(rest, &path[1..], exact)
        }
        Step::Index(n) => path.first() == Some(&Seg::Index(*n)) && walk(rest, &path[1..], exact),
        Step::Any => !path.is_empty() && walk(rest, &path[1..], exact),
        Step::Deep(k) => {
            (0..path.len()).any(|i| seg_is_key(&path[i], k) && walk(rest, &path[i + 1..], exact))
        }
        Step::DeepAny => (0..path.len()).any(|i| walk(rest, &path[i + 1..], exact)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(segs: &[&str]) -> Path {
        Path(
            segs.iter()
                .map(|s| match s.parse::<usize>() {
                    Ok(n) => Seg::Index(n),
                    Err(_) => Seg::Key((*s).to_owned()),
                })
                .collect(),
        )
    }

    #[test]
    fn patterns() {
        let cases = [
            ("$.meta", vec!["meta", "time"], true),
            ("$.meta.time", vec!["meta"], false),
            ("$.items[*].id", vec!["items", "3", "id"], true),
            ("$.items[*].id", vec!["items", "3", "name"], false),
            ("$..updatedAt", vec!["a", "0", "b", "updatedAt"], true),
            ("$..updatedAt", vec!["updatedAt"], true),
            ("$['a b'].c", vec!["a b", "c"], true),
            ("items[1]", vec!["items", "1", "x"], true),
            ("$..*", vec!["x"], true),
        ];
        for (pattern, path, expected) in cases {
            assert_eq!(
                Pattern::parse(pattern).unwrap().covers(&p(&path)),
                expected,
                "{pattern} {path:?}"
            );
        }
        assert!(Pattern::parse("$.a[").is_err());
        assert!(Pattern::parse("$.a[?(@.x)]").is_err());
    }

    #[test]
    fn selecting() {
        let doc: serde_json::Value = serde_json::from_str(
            r#"{"items":[{"id":1,"sub":{"id":2}},{"id":3}],"id":0,"a b":{"c":true}}"#,
        )
        .unwrap();
        let get = |p: &str| {
            let found = Pattern::parse(p).unwrap();
            serde_json::to_string(&found.select(&doc)).unwrap()
        };
        assert_eq!(get("$.items[*].id"), "[1,3]");
        assert_eq!(get("$..id"), "[0,1,2,3]");
        assert_eq!(get("$.items[1].id"), "[3]");
        assert_eq!(get("$['a b'].c"), "[true]");
        assert_eq!(get("$.nope"), "[]");
        assert!(Pattern::parse("$.items[0]").unwrap().single());
        assert!(!Pattern::parse("$..id").unwrap().single());
    }

    #[test]
    fn display() {
        assert_eq!(p(&["items", "2", "id"]).to_string(), "$.items[2].id");
        assert_eq!(Path(vec![Seg::Key("a b".into())]).to_string(), "$[\"a b\"]");
    }
}
