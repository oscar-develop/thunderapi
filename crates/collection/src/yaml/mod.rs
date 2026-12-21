//! A YAML document as plain data: what the files of a collection hold.
//!
//! Reading uses yaml-rust2 (YAML 1.2, the same core schema as the `yaml` package Bruno uses).
//! Writing is ours, in `emit`, so that a file written by ThunderAPI is byte for byte what Bruno
//! would write for the same data.

pub mod emit;
pub mod merge;

use indexmap::IndexMap;
use yaml_rust2::{Yaml, YamlLoader};

pub type Map = IndexMap<String, Value>;

/// A YAML value. Keys are always text; numbers that are not integers keep the text they were
/// written with, so writing them back never changes them.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(String),
    Str(String),
    Seq(Vec<Value>),
    Map(Map),
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct ParseError(pub String);

/// Reads the first document of the text. An empty file is an empty map.
pub fn parse(text: &str) -> Result<Value, ParseError> {
    let docs = YamlLoader::load_from_str(text).map_err(|e| ParseError(e.to_string()))?;
    Ok(docs
        .into_iter()
        .next()
        .map_or_else(|| Value::Map(Map::new()), from_yaml))
}

fn from_yaml(yaml: Yaml) -> Value {
    match yaml {
        Yaml::Real(text) => Value::Float(text),
        Yaml::Integer(n) => Value::Int(n),
        Yaml::String(s) => Value::Str(s),
        Yaml::Boolean(b) => Value::Bool(b),
        Yaml::Array(items) => Value::Seq(items.into_iter().map(from_yaml).collect()),
        Yaml::Hash(hash) => Value::Map(
            hash.into_iter()
                .map(|(k, v)| (key_text(k), from_yaml(v)))
                .collect(),
        ),
        Yaml::Null | Yaml::BadValue | Yaml::Alias(_) => Value::Null,
        // yaml-rust2 may add more cases; any of them is kept as nothing rather than lost silently.
        #[allow(unreachable_patterns)]
        _ => Value::Null,
    }
}

fn key_text(key: Yaml) -> String {
    match key {
        Yaml::String(s) | Yaml::Real(s) => s,
        Yaml::Integer(n) => n.to_string(),
        Yaml::Boolean(b) => b.to_string(),
        Yaml::Null => String::new(),
        other => format!("{other:?}"),
    }
}

impl Value {
    pub fn map() -> Self {
        Value::Map(Map::new())
    }

    pub fn str(s: impl Into<String>) -> Self {
        Value::Str(s.into())
    }

    pub fn as_map(&self) -> Option<&Map> {
        match self {
            Value::Map(m) => Some(m),
            _ => None,
        }
    }

    pub fn as_map_mut(&mut self) -> Option<&mut Map> {
        match self {
            Value::Map(m) => Some(m),
            _ => None,
        }
    }

    pub fn as_seq(&self) -> Option<&[Value]> {
        match self {
            Value::Seq(s) => Some(s),
            _ => None,
        }
    }

    /// The value of a key, when this is a map.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.as_map().and_then(|m| m.get(key))
    }

    /// Text of a scalar: strings as they are, numbers and booleans written out. `None` for
    /// nothing, lists and maps.
    pub fn as_text(&self) -> Option<String> {
        match self {
            Value::Str(s) | Value::Float(s) => Some(s.clone()),
            Value::Int(n) => Some(n.to_string()),
            Value::Bool(b) => Some(b.to_string()),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Int(n) => Some(*n as f64),
            Value::Float(s) => s.parse().ok(),
            _ => None,
        }
    }

    /// Text at a key, or empty.
    pub fn text(&self, key: &str) -> String {
        self.get(key).and_then(Value::as_text).unwrap_or_default()
    }

    /// `true` only when the key holds the boolean `true`.
    pub fn flag(&self, key: &str) -> bool {
        self.get(key).and_then(Value::as_bool) == Some(true)
    }

    pub fn is_empty_collection(&self) -> bool {
        match self {
            Value::Seq(s) => s.is_empty(),
            Value::Map(m) => m.is_empty(),
            _ => false,
        }
    }

    /// From JSON, for tests and imports. Numbers that are not integers keep JavaScript's text.
    pub fn from_json(json: &serde_json::Value) -> Self {
        match json {
            serde_json::Value::Null => Value::Null,
            serde_json::Value::Bool(b) => Value::Bool(*b),
            serde_json::Value::Number(n) => match n.as_i64() {
                Some(i) => Value::Int(i),
                None => Value::Float(js_number(n)),
            },
            serde_json::Value::String(s) => Value::Str(s.clone()),
            serde_json::Value::Array(items) => {
                Value::Seq(items.iter().map(Value::from_json).collect())
            }
            serde_json::Value::Object(map) => Value::Map(
                map.iter()
                    .map(|(k, v)| (k.clone(), Value::from_json(v)))
                    .collect(),
            ),
        }
    }

    /// To JSON, for the scripts and the exports.
    pub fn to_json(&self) -> serde_json::Value {
        match self {
            Value::Null => serde_json::Value::Null,
            Value::Bool(b) => serde_json::Value::Bool(*b),
            Value::Int(n) => serde_json::Value::from(*n),
            Value::Float(s) => s
                .parse::<f64>()
                .ok()
                .and_then(serde_json::Number::from_f64)
                .map_or_else(
                    || serde_json::Value::String(s.clone()),
                    serde_json::Value::Number,
                ),
            Value::Str(s) => serde_json::Value::String(s.clone()),
            Value::Seq(items) => {
                serde_json::Value::Array(items.iter().map(Value::to_json).collect())
            }
            Value::Map(map) => serde_json::Value::Object(
                map.iter().map(|(k, v)| (k.clone(), v.to_json())).collect(),
            ),
        }
    }
}

/// How JavaScript writes a number that is not an integer (`1e+21`, `0.1`).
fn js_number(n: &serde_json::Number) -> String {
    let Some(f) = n.as_f64() else {
        return n.to_string();
    };
    if f.is_finite() && f.fract() == 0.0 && f.abs() < 1e21 {
        return format!("{f:.0}");
    }
    let text = format!("{f}");
    if f.abs() >= 1e21 {
        let exp = format!("{f:e}");
        return match exp.split_once('e') {
            Some((m, e)) if !e.starts_with('-') => format!("{m}e+{e}"),
            _ => exp,
        };
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scalars_follow_yaml_1_2() {
        let v = parse("a: yes\nb: 012\nc: 1.50\nd: ~\ne: 'x'\nf: true\n").unwrap();
        assert_eq!(v.get("a"), Some(&Value::str("yes")));
        assert_eq!(v.get("b"), Some(&Value::Int(12)));
        assert_eq!(v.get("c"), Some(&Value::Float("1.50".into())));
        assert_eq!(v.get("d"), Some(&Value::Null));
        assert_eq!(v.get("e"), Some(&Value::str("x")));
        assert_eq!(v.get("f"), Some(&Value::Bool(true)));
    }

    #[test]
    fn order_is_kept() {
        let v = parse("z: 1\na: 2\nm: 3\n").unwrap();
        let keys: Vec<&String> = v.as_map().unwrap().keys().collect();
        assert_eq!(keys, ["z", "a", "m"]);
    }

    #[test]
    fn empty_text_is_an_empty_map() {
        assert_eq!(parse("").unwrap(), Value::map());
        assert!(parse("a: [").is_err());
    }
}
