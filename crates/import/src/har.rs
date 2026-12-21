//! HAR files (from the browser's network panel): each entry becomes a request.
//!
//! Cookies and sensitive headers recorded by the browser are left out: a HAR file often holds a
//! whole session.

use serde_json::Value as Json;
use thunderapi_collection::{Body, CollectionInfo, KeyValue, Request};

use crate::{ImportError, Imported, Item, Report, text};

const SKIPPED: &[&str] = &[
    "cookie",
    "authorization",
    "content-length",
    "host",
    "connection",
];

pub fn import(doc: &Json) -> Result<Imported, ImportError> {
    let entries = doc
        .pointer("/log/entries")
        .and_then(Json::as_array)
        .ok_or(ImportError::Unknown)?;
    let mut report = Report::default();
    let mut items = Vec::new();
    let mut dropped = false;
    for e in entries {
        let Some(r) = e.get("request") else { continue };
        let method = text(r.get("method")).to_uppercase();
        let url = text(r.get("url"));
        let path = url::Url::parse(&url)
            .map(|u| u.path().to_owned())
            .unwrap_or_else(|_| url.clone());
        let mut request = Request::new(format!("{method} {path}"), &method, url.clone());
        request.params = thunderapi_engine::curl::query_params(&url);
        for h in r
            .get("headers")
            .and_then(Json::as_array)
            .into_iter()
            .flatten()
        {
            let name = text(h.get("name"));
            if name.starts_with(':') {
                continue;
            }
            if SKIPPED.contains(&name.to_lowercase().as_str()) {
                dropped |= matches!(name.to_lowercase().as_str(), "cookie" | "authorization");
                continue;
            }
            request
                .headers
                .push(KeyValue::new(name, text(h.get("value"))));
        }
        if let Some(post) = r.get("postData") {
            let mime = text(post.get("mimeType")).to_lowercase();
            let body = text(post.get("text"));
            request.body = if mime.contains("json") {
                Body::Json(body)
            } else if mime.contains("x-www-form-urlencoded") {
                Body::FormUrlEncoded(
                    url::form_urlencoded::parse(body.as_bytes())
                        .map(|(k, v)| KeyValue::new(k, v))
                        .collect(),
                )
            } else if mime.contains("xml") {
                Body::Xml(body)
            } else if body.is_empty() {
                Body::None
            } else {
                Body::Text(body)
            };
            if matches!(request.body, Body::Json(_) | Body::FormUrlEncoded(_)) {
                request
                    .headers
                    .retain(|h| !h.name.eq_ignore_ascii_case("content-type"));
            }
        }
        items.push(Item::Request(Box::new(request)));
    }
    if dropped {
        report
            .warnings
            .push("the Cookie and Authorization headers of the browser were left out".into());
    }
    Ok(Imported {
        info: CollectionInfo {
            name: "HAR import".into(),
            ..CollectionInfo::default()
        },
        items,
        environments: Vec::new(),
        report,
    })
}
