//! Importers: collections of other tools turned into OpenCollection YAML.
//!
//! Each importer reads the file into an [`Imported`] tree (requests, folders, environments) with
//! a report of what could not be brought over; [`write`] saves it as a new collection. Nothing
//! of the imported files is run: not cURL commands, not scripts, not commands of the system.

pub mod har;
pub mod http_file;
pub mod insomnia;
pub mod openapi;
pub mod postman;

use std::path::Path;

use serde_json::Value as Json;
use thunderapi_collection::{Collection, CollectionInfo, Environment, Folder, Request};

#[derive(Clone, Debug, PartialEq)]
// A folder is larger than a boxed request; trees are small, so the size does not matter.
#[allow(clippy::large_enum_variant)]
pub enum Item {
    Folder { folder: Folder, children: Vec<Item> },
    Request(Box<Request>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Imported {
    pub info: CollectionInfo,
    pub items: Vec<Item>,
    pub environments: Vec<Environment>,
    pub report: Report,
}

/// What the import brought over and what it couldn't.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub format: String,
    pub requests: usize,
    pub folders: usize,
    pub environments: usize,
    pub warnings: Vec<String>,
}

impl Imported {
    pub fn count(&mut self) {
        fn walk(items: &[Item], r: &mut Report) {
            for i in items {
                match i {
                    Item::Folder { children, .. } => {
                        r.folders += 1;
                        walk(children, r);
                    }
                    Item::Request(_) => r.requests += 1,
                }
            }
        }
        self.report.requests = 0;
        self.report.folders = 0;
        walk(&self.items, &mut self.report);
        self.report.environments = self.environments.len();
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("the file is not valid JSON or YAML: {0}")]
    Parse(String),
    #[error("this file is not a collection ThunderAPI can import")]
    Unknown,
    #[error(
        "this is a Bruno collection in the old .bru format: open it in Bruno 2.x and save it as OpenCollection YAML (Collection settings → Format), then open the folder here"
    )]
    LegacyBruno,
    #[error("{0}")]
    Invalid(String),
    #[error(transparent)]
    Collection(#[from] thunderapi_collection::Error),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Postman,
    PostmanEnvironment,
    Insomnia,
    OpenApi,
    Har,
    Curl,
    HttpFile,
}

impl Format {
    pub fn label(self) -> &'static str {
        match self {
            Format::Postman => "Postman collection",
            Format::PostmanEnvironment => "Postman environment",
            Format::Insomnia => "Insomnia",
            Format::OpenApi => "OpenAPI / Swagger",
            Format::Har => "HAR",
            Format::Curl => "cURL",
            Format::HttpFile => ".http",
        }
    }
}

/// Reads JSON, or YAML when it isn't JSON.
pub fn parse_document(text: &str) -> Result<Json, ImportError> {
    let text = text.trim_start_matches('\u{feff}');
    match serde_json::from_str(text) {
        Ok(v) => Ok(v),
        Err(json_error) => match thunderapi_collection::yaml::parse(text) {
            Ok(v) if matches!(v, thunderapi_collection::yaml::Value::Map(_)) => Ok(v.to_json()),
            _ => Err(ImportError::Parse(json_error.to_string())),
        },
    }
}

/// Which format a file is.
pub fn detect(text: &str) -> Result<(Format, Json), ImportError> {
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    if trimmed.starts_with("curl ") || trimmed.starts_with("curl.exe ") {
        return Ok((Format::Curl, Json::Null));
    }
    if trimmed.starts_with("meta {") || trimmed.contains("\nmeta {") {
        return Err(ImportError::LegacyBruno);
    }
    if http_file::looks_like(trimmed) {
        return Ok((Format::HttpFile, Json::Null));
    }
    let doc = parse_document(text)?;
    let has = |k: &str| doc.get(k).is_some();
    let format = if doc
        .pointer("/info/schema")
        .and_then(Json::as_str)
        .is_some_and(|s| s.contains("schema.getpostman.com") || s.contains("schema.postman.com"))
        || (has("info") && has("item"))
    {
        Format::Postman
    } else if has("values")
        && has("name")
        && (has("_postman_variable_scope") || doc.get("values").is_some_and(Json::is_array))
    {
        Format::PostmanEnvironment
    } else if doc.get("_type").and_then(Json::as_str) == Some("export")
        || doc.get("type").and_then(Json::as_str).is_some_and(|t| {
            t.starts_with("collection.insomnia.rest") || t.starts_with("spec.insomnia.rest")
        })
    {
        Format::Insomnia
    } else if has("openapi") || has("swagger") {
        Format::OpenApi
    } else if doc.pointer("/log/entries").is_some() {
        Format::Har
    } else if has("opencollection") {
        return Err(ImportError::Invalid(
            "this is already an OpenCollection file: open its folder instead of importing it"
                .into(),
        ));
    } else {
        return Err(ImportError::Unknown);
    };
    Ok((format, doc))
}

/// Imports a file of any known format.
pub fn import(text: &str) -> Result<Imported, ImportError> {
    let (format, doc) = detect(text)?;
    let mut imported = match format {
        Format::Postman => postman::collection(&doc)?,
        Format::PostmanEnvironment => Imported {
            info: CollectionInfo {
                name: "Imported environment".into(),
                ..CollectionInfo::default()
            },
            environments: vec![postman::environment(&doc)],
            ..Imported::default()
        },
        Format::Insomnia => insomnia::import(&doc)?,
        Format::OpenApi => openapi::import(&doc)?,
        Format::Har => har::import(&doc)?,
        Format::Curl => curl(text)?,
        Format::HttpFile => http_file::import(text.trim_start_matches('\u{feff}')),
    };
    imported.report.format = format.label().into();
    imported.count();
    Ok(imported)
}

fn curl(text: &str) -> Result<Imported, ImportError> {
    let parsed =
        thunderapi_engine::curl::parse(text).map_err(|e| ImportError::Invalid(e.to_string()))?;
    Ok(Imported {
        info: CollectionInfo {
            name: "cURL".into(),
            ..CollectionInfo::default()
        },
        items: vec![Item::Request(Box::new(parsed.request))],
        report: Report {
            warnings: parsed.warnings,
            ..Report::default()
        },
        ..Imported::default()
    })
}

/// A name that works as a file name, unique among `taken` (in any case, as Windows sees them).
fn unique(name: &str, taken: &mut Vec<String>, fallback: &str) -> String {
    let base = if thunderapi_collection::tree::sanitize(name).is_some() {
        name.trim().to_owned()
    } else {
        let cleaned: String = name
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' {
                    c
                } else {
                    ' '
                }
            })
            .collect();
        let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
        if thunderapi_collection::tree::sanitize(&cleaned).is_some() {
            cleaned
        } else {
            fallback.to_owned()
        }
    };
    let file_of = |n: &str| {
        thunderapi_collection::tree::sanitize(n)
            .unwrap_or_default()
            .to_lowercase()
    };
    let mut candidate = base.clone();
    let mut n = 2;
    while taken.contains(&file_of(&candidate)) {
        candidate = format!("{base} ({n})");
        n += 1;
    }
    taken.push(file_of(&candidate));
    candidate
}

/// Saves an import as a new collection in `dir` (which must not hold one).
pub fn write(dir: &Path, imported: &Imported) -> Result<Collection, ImportError> {
    let name = if imported.info.name.trim().is_empty() {
        "Imported".to_owned()
    } else {
        imported.info.name.clone()
    };
    let mut collection = thunderapi_collection::tree::create(dir, &name)?;
    let mut info = imported.info.clone();
    info.name = name;
    collection.save_info(info)?;
    write_items(&mut collection, "", &imported.items)?;
    let mut taken = Vec::new();
    for env in &imported.environments {
        let mut env = env.clone();
        env.name = unique(&env.name, &mut taken, "Environment");
        collection.save_environment("", env)?;
    }
    Ok(collection)
}

fn write_items(
    collection: &mut Collection,
    parent: &str,
    items: &[Item],
) -> Result<(), ImportError> {
    let mut taken = Vec::new();
    for (i, item) in items.iter().enumerate() {
        match item {
            Item::Folder { folder, children } => {
                let name = unique(&folder.name, &mut taken, "Folder");
                let id = collection.create_folder(parent, &name)?;
                let mut f = folder.clone();
                f.name = name;
                if f.seq.is_none() {
                    f.seq = Some((i + 1) as f64);
                }
                collection.save_folder(&id, f)?;
                write_items(collection, &id, children)?;
            }
            Item::Request(request) => {
                let mut r = (**request).clone();
                r.name = unique(&r.name, &mut taken, "Request");
                if r.seq.is_none() {
                    r.seq = Some((i + 1) as f64);
                }
                collection.create_request(parent, r)?;
            }
        }
    }
    Ok(())
}

/// `{{ _.name }}` and `{{name}}` with spaces, as `{{name}}`.
pub(crate) fn normalize_vars(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            out.push_str(&rest[start..]);
            return out;
        };
        let inner = after[..end].trim();
        let inner = inner.strip_prefix("_.").unwrap_or(inner);
        out.push_str("{{");
        out.push_str(inner);
        out.push_str("}}");
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

pub(crate) fn text(v: Option<&Json>) -> String {
    match v {
        Some(Json::String(s)) => s.clone(),
        Some(Json::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_and_valid() {
        let mut taken = Vec::new();
        assert_eq!(unique("Get user", &mut taken, "R"), "Get user");
        assert_eq!(unique("get user", &mut taken, "R"), "get user (2)");
        assert_eq!(unique("CON", &mut taken, "R"), "R");
        assert_eq!(
            normalize_vars("{{ _.base }}/x/{{ id }}"),
            "{{base}}/x/{{id}}"
        );
    }

    #[test]
    fn formats_are_detected() {
        assert!(matches!(
            detect("meta {\n  name: x\n}"),
            Err(ImportError::LegacyBruno)
        ));
        assert_eq!(detect("curl http://x").unwrap().0, Format::Curl);
        assert_eq!(
            detect("openapi: 3.0.0\ninfo:\n  title: x\npaths: {}\n")
                .unwrap()
                .0,
            Format::OpenApi
        );
        assert!(matches!(detect("{\"a\":1}"), Err(ImportError::Unknown)));
    }
}
