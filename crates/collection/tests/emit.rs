//! The writer against files written by the `yaml` npm package with Bruno's options.
//! The fixtures were made with `yaml` 2.9.1, the version Bruno uses.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use thunderapi_collection::yaml::{Value, emit, parse};

fn fixtures() -> Vec<(String, String, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/emit");
    let mut out = Vec::new();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "json") {
            let json = std::fs::read_to_string(&path).unwrap();
            let yml = std::fs::read_to_string(path.with_extension("yml")).unwrap();
            out.push((
                path.file_stem().unwrap().to_string_lossy().into_owned(),
                json,
                yml,
            ));
        }
    }
    assert!(out.len() >= 10);
    out
}

#[test]
fn output_matches_bruno_byte_for_byte() {
    for (name, json, expected) in fixtures() {
        let value = Value::from_json(&serde_json::from_str(&json).unwrap());
        assert_eq!(emit::bruno(&value), expected, "fixture {name}");
    }
}

#[test]
fn what_is_written_reads_back_the_same() {
    for (name, json, _) in fixtures() {
        let value = Value::from_json(&serde_json::from_str(&json).unwrap());
        let back = parse(&emit::bruno(&value)).unwrap();
        assert_eq!(back.to_json(), value.to_json(), "fixture {name}");
    }
}
