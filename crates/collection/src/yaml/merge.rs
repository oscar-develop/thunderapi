//! Changes a document in place without losing what ThunderAPI doesn't know.
//!
//! Saving never rebuilds a file from scratch: the keys ThunderAPI handles are set or removed in
//! the map read from disk, and everything else (keys of newer versions of the format, Bruno's
//! extensions, other tools' data) stays where it was. A key that wasn't there goes where Bruno
//! would write it, after the keys that come before it in Bruno's order.

use super::{Map, Value};

/// Sets `key` to `value`, or removes it with `None`.
pub fn put(map: &mut Map, key: &str, value: Option<Value>, order: &[&str]) {
    match value {
        Some(value) => {
            if let Some(slot) = map.get_mut(key) {
                *slot = value;
            } else {
                let at = position(map, key, order);
                map.shift_insert(at, key.to_owned(), value);
            }
        }
        None => {
            map.shift_remove(key);
        }
    }
}

/// The map at `key`, created (in its place) if it isn't there or isn't a map.
pub fn child<'a>(map: &'a mut Map, key: &str, order: &[&str]) -> &'a mut Map {
    let index = match map.get_index_of(key) {
        Some(i) => i,
        None => {
            let at = position(map, key, order);
            map.shift_insert(at, key.to_owned(), Value::map());
            at
        }
    };
    let slot = &mut map[index];
    if !matches!(slot, Value::Map(_)) {
        *slot = Value::map();
    }
    match slot {
        Value::Map(m) => m,
        _ => unreachable!("the slot was just made a map"),
    }
}

/// Removes `key` when it holds an empty map (nothing left after the changes).
pub fn prune(map: &mut Map, key: &str) {
    if map
        .get(key)
        .is_some_and(|v| matches!(v, Value::Map(m) if m.is_empty()))
    {
        map.shift_remove(key);
    }
}

/// Where a new key goes: after the last present key that comes before it in `order`; if none
/// does, before the first present key that comes after it; otherwise at the end.
fn position(map: &Map, key: &str, order: &[&str]) -> usize {
    let Some(rank) = order.iter().position(|k| *k == key) else {
        return map.len();
    };
    let before = &order[..rank];
    let after = &order[rank + 1..];
    if let Some(i) = map
        .keys()
        .enumerate()
        .filter(|(_, k)| before.contains(&k.as_str()))
        .map(|(i, _)| i)
        .next_back()
    {
        return i + 1;
    }
    if let Some(i) = map.keys().position(|k| after.contains(&k.as_str())) {
        return i;
    }
    map.len()
}

/// Shorthands for the values written.
pub fn text(s: &str) -> Value {
    Value::Str(s.to_owned())
}

/// Text, or nothing when it is empty.
pub fn text_opt(s: &str) -> Option<Value> {
    (!s.is_empty()).then(|| text(s))
}

/// Text, or nothing when it is only blanks.
pub fn trimmed_opt(s: &str) -> Option<Value> {
    (!s.trim().is_empty()).then(|| text(s))
}

pub fn flag_opt(on: bool) -> Option<Value> {
    on.then_some(Value::Bool(true))
}

pub fn seq_opt(items: Vec<Value>) -> Option<Value> {
    (!items.is_empty()).then_some(Value::Seq(items))
}

/// A map built in Bruno's order.
#[derive(Default)]
pub struct Obj(pub Map);

impl Obj {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(mut self, key: &str, value: impl Into<Option<Value>>) -> Self {
        if let Some(v) = value.into() {
            self.0.insert(key.to_owned(), v);
        }
        self
    }

    pub fn value(self) -> Value {
        Value::Map(self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::yaml::parse;

    const ORDER: &[&str] = &["info", "http", "runtime", "settings", "docs"];

    #[test]
    fn new_keys_go_in_bruno_order_and_unknown_ones_stay() {
        let mut doc = parse("info:\n  name: x\nmine: 1\nsettings:\n  timeout: 0\n").unwrap();
        let map = doc.as_map_mut().unwrap();
        put(map, "runtime", Some(text("r")), ORDER);
        put(map, "docs", Some(text("d")), ORDER);
        put(map, "http", Some(text("h")), ORDER);
        let keys: Vec<&str> = map.keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            ["info", "http", "runtime", "mine", "settings", "docs"]
        );
        put(map, "runtime", None, ORDER);
        assert!(!map.contains_key("runtime"));
    }

    #[test]
    fn child_keeps_unknown_inner_keys() {
        let mut doc = parse("http:\n  method: GET\n  x-extra: 1\n").unwrap();
        let map = doc.as_map_mut().unwrap();
        let http = child(map, "http", ORDER);
        put(http, "method", Some(text("POST")), &["method", "url"]);
        put(http, "url", Some(text("/a")), &["method", "url"]);
        let keys: Vec<&str> = http.keys().map(String::as_str).collect();
        assert_eq!(keys, ["method", "url", "x-extra"]);
    }
}
