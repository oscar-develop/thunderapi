//! From the YAML of the files to the model and back.
//!
//! Reading accepts what Bruno accepts. Writing changes the document read from disk in place
//! (see [`crate::yaml::merge`]): keys are written in Bruno's order and with Bruno's rules
//! (what is left out when empty, what is always written), and every key ThunderAPI doesn't
//! know is kept.

use crate::model::*;
use crate::yaml::merge::{Obj, child, flag_opt, prune, put, seq_opt, text, text_opt, trimmed_opt};
use crate::yaml::{Map, Value};

const REQUEST_ORDER: &[&str] = &[
    "info",
    "http",
    "graphql",
    "websocket",
    "runtime",
    "settings",
    "examples",
    "docs",
    "app",
];
const INFO_ORDER: &[&str] = &["name", "type", "seq", "tags", "description"];
const HTTP_ORDER: &[&str] = &["method", "url", "headers", "params", "body", "auth"];
const WEBSOCKET_ORDER: &[&str] = &["url", "headers", "message", "auth"];
const RUNTIME_ORDER: &[&str] = &["variables", "scripts", "assertions", "actions"];
const SETTINGS_ORDER: &[&str] = &[
    "encodeUrl",
    "timeout",
    "followRedirects",
    "maxRedirects",
    "forwardAuthorizationHeader",
    "omitHeaders",
    "httpVersion",
    "keepAliveInterval",
];
const DEFAULTS_ORDER: &[&str] = &[
    "headers",
    "metadata",
    "auth",
    "variables",
    "actions",
    "scripts",
    "settings",
];
const FOLDER_ORDER: &[&str] = &["info", "items", "request", "docs"];
const COLLECTION_ORDER: &[&str] = &[
    "opencollection",
    "info",
    "config",
    "items",
    "request",
    "docs",
    "bundled",
    "extensions",
];
const ENV_ORDER: &[&str] = &[
    "name",
    "color",
    "description",
    "variables",
    "externalSecrets",
    "clientCertificates",
    "extends",
    "dotEnvFilePath",
];

// ---------------------------------------------------------------- reading

fn description(v: Option<&Value>) -> String {
    match v {
        Some(Value::Map(m)) => m
            .get("content")
            .and_then(Value::as_text)
            .unwrap_or_default(),
        Some(other) => other.as_text().unwrap_or_default(),
        None => String::new(),
    }
}

fn seq<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key).and_then(Value::as_seq).unwrap_or(&[])
}

fn tags(info: &Value) -> Vec<String> {
    seq(info, "tags")
        .iter()
        .filter_map(Value::as_text)
        .collect()
}

fn read_kv(v: &Value) -> KeyValue {
    KeyValue {
        name: v.text("name"),
        value: v.text("value"),
        enabled: !v.flag("disabled"),
        description: description(v.get("description")),
    }
}

fn read_params(v: &Value) -> Vec<Param> {
    seq(v, "params")
        .iter()
        .map(|p| Param {
            name: p.text("name"),
            value: p.text("value"),
            kind: if p.text("type") == "path" {
                ParamKind::Path
            } else {
                ParamKind::Query
            },
            enabled: !p.flag("disabled"),
            description: description(p.get("description")),
        })
        .collect()
}

/// The body to edit: the body itself or, with variants, the selected one.
fn body_value(http: &Value) -> Option<&Value> {
    match http.get("body")? {
        Value::Seq(variants) => variants
            .iter()
            .find(|v| v.flag("selected"))
            .or_else(|| variants.first())
            .and_then(|v| v.get("body")),
        other => Some(other),
    }
}

fn read_body(body: Option<&Value>) -> Body {
    let Some(body) = body else { return Body::None };
    let data = || body.text("data");
    match body.text("type").as_str() {
        "json" => Body::Json(data()),
        "text" => Body::Text(data()),
        "xml" => Body::Xml(data()),
        "sparql" => Body::Sparql(data()),
        "form-urlencoded" => Body::FormUrlEncoded(seq(body, "data").iter().map(read_kv).collect()),
        "multipart-form" => Body::Multipart(
            seq(body, "data")
                .iter()
                .map(|f| {
                    let kind = if f.text("type") == "file" {
                        FieldKind::File
                    } else {
                        FieldKind::Text
                    };
                    let (value, files) = match f.get("value") {
                        Some(Value::Seq(items)) => (
                            String::new(),
                            items.iter().filter_map(Value::as_text).collect(),
                        ),
                        Some(other) => {
                            let t = other.as_text().unwrap_or_default();
                            if kind == FieldKind::File && !t.is_empty() {
                                (String::new(), vec![t])
                            } else {
                                (t, Vec::new())
                            }
                        }
                        None => (String::new(), Vec::new()),
                    };
                    MultipartField {
                        name: f.text("name"),
                        kind,
                        value,
                        files,
                        content_type: f.text("contentType"),
                        enabled: !f.flag("disabled"),
                        description: description(f.get("description")),
                    }
                })
                .collect(),
        ),
        "file" => Body::File(
            seq(body, "data")
                .iter()
                .map(|f| FileBody {
                    path: f.text("filePath"),
                    content_type: f.text("contentType"),
                    selected: f.flag("selected"),
                    description: description(f.get("description")),
                })
                .collect(),
        ),
        _ => Body::None,
    }
}

pub fn read_auth(v: Option<&Value>) -> Auth {
    match v {
        None | Some(Value::Null) => Auth::None,
        Some(Value::Str(s)) if s == "inherit" => Auth::Inherit,
        Some(Value::Str(s)) if s == "none" => Auth::None,
        Some(Value::Map(m)) => {
            if m.get("type").and_then(Value::as_text).as_deref() == Some("none") {
                Auth::None
            } else {
                Auth::Mode(m.clone())
            }
        }
        Some(_) => Auth::None,
    }
}

fn variable_value(v: Option<&Value>) -> (String, String) {
    match v {
        Some(Value::Map(m)) if m.contains_key("data") => {
            let data = m.get("data").and_then(Value::as_text).unwrap_or_default();
            let kind = m.get("type").and_then(Value::as_text).unwrap_or_default();
            (
                data,
                if kind == "string" {
                    String::new()
                } else {
                    kind
                },
            )
        }
        Some(Value::Seq(variants)) => {
            let chosen = variants
                .iter()
                .find(|x| x.flag("selected"))
                .or_else(|| variants.first());
            variable_value(chosen.and_then(|x| x.get("value")))
        }
        Some(other) => (other.as_text().unwrap_or_default(), String::new()),
        None => (String::new(), String::new()),
    }
}

pub fn read_variables(list: &[Value]) -> Vec<Variable> {
    list.iter()
        .map(|v| {
            let (value, data_type) = variable_value(v.get("value"));
            let secret = v.flag("secret");
            Variable {
                name: v.text("name"),
                value,
                data_type: if secret { v.text("type") } else { data_type },
                enabled: !v.flag("disabled"),
                description: description(v.get("description")),
                secret,
            }
        })
        .collect()
}

fn read_actions(list: &[Value]) -> Vec<ResponseVar> {
    list.iter()
        .filter(|a| a.text("type") == "set-variable")
        .filter(|a| {
            let phase = a.text("phase");
            phase.is_empty() || phase == "after-response"
        })
        .map(|a| {
            let variable = a.get("variable");
            ResponseVar {
                name: variable.map(|v| v.text("name")).unwrap_or_default(),
                expression: a
                    .get("selector")
                    .map(|s| s.text("expression"))
                    .unwrap_or_default(),
                enabled: !a.flag("disabled"),
                description: description(a.get("description")),
                scope: variable
                    .map(|v| v.text("scope"))
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "runtime".into()),
            }
        })
        .collect()
}

fn read_scripts(list: &[Value]) -> Scripts {
    let mut scripts = Scripts::default();
    for s in list {
        let code = s.text("code");
        match s.text("type").as_str() {
            "before-request" => scripts.before = code,
            "after-response" => scripts.after = code,
            "tests" => scripts.tests = code,
            _ => scripts.other.push(s.clone()),
        }
    }
    scripts
}

fn read_assertions(list: &[Value]) -> Vec<Assertion> {
    list.iter()
        .map(|a| Assertion {
            expression: a.text("expression"),
            operator: {
                let op = a.text("operator");
                if op.is_empty() { "eq".into() } else { op }
            },
            value: a.text("value"),
            enabled: !a.flag("disabled"),
            description: description(a.get("description")),
        })
        .collect()
}

fn read_defaults(v: Option<&Value>) -> Defaults {
    let Some(v) = v else {
        return Defaults::default();
    };
    Defaults {
        headers: seq(v, "headers").iter().map(read_kv).collect(),
        auth: read_auth(v.get("auth")),
        vars: read_variables(seq(v, "variables")),
        response_vars: read_actions(seq(v, "actions")),
        scripts: read_scripts(seq(v, "scripts")),
    }
}

fn read_settings(v: Option<&Value>) -> RequestSettings {
    let mut s = RequestSettings::default();
    let Some(v) = v else { return s };
    if let Some(b) = v.get("encodeUrl").and_then(Value::as_bool) {
        s.encode_url = b;
    }
    s.timeout = match v.get("timeout") {
        Some(Value::Str(t)) if t == "inherit" => Setting::Inherit,
        Some(other) => Setting::Set(other.as_f64().filter(|n| *n > 0.0).map_or(0, |n| n as u64)),
        None => Setting::Set(0),
    };
    if let Some(b) = v.get("followRedirects").and_then(Value::as_bool) {
        s.follow_redirects = b;
    }
    if let Some(n) = v
        .get("maxRedirects")
        .and_then(Value::as_f64)
        .filter(|n| *n >= 0.0)
    {
        s.max_redirects = n as u32;
    }
    if let Some(b) = v.get("forwardAuthorizationHeader").and_then(Value::as_bool) {
        s.forward_auth = b;
    }
    s.keep_alive = v
        .get("keepAliveInterval")
        .and_then(Value::as_f64)
        .filter(|n| *n > 0.0)
        .map_or(0, |n| n as u64);
    s.omit_headers = seq(v, "omitHeaders")
        .iter()
        .filter_map(Value::as_text)
        .collect();
    s
}

fn read_examples(list: &[Value]) -> Vec<Example> {
    list.iter()
        .map(|e| {
            let response = e.get("response");
            Example {
                name: e.text("name"),
                description: description(e.get("description")),
                status: response
                    .and_then(|r| r.get("status"))
                    .and_then(Value::as_f64)
                    .map(|n| n as u16),
                status_text: response.map(|r| r.text("statusText")).unwrap_or_default(),
                response_headers: response
                    .map(|r| seq(r, "headers").iter().map(read_kv).collect())
                    .unwrap_or_default(),
                body_type: response
                    .and_then(|r| r.get("body"))
                    .map(|b| b.text("type"))
                    .unwrap_or_default(),
                body: response
                    .and_then(|r| r.get("body"))
                    .map(|b| b.text("data"))
                    .unwrap_or_default(),
            }
        })
        .collect()
}

/// The kind of item a file holds, from `info.type`.
pub fn item_type(doc: &Value) -> String {
    doc.get("info").map(|i| i.text("type")).unwrap_or_default()
}

/// One message (`type` and `data`) or a list of them with a title.
fn read_messages(v: Option<&Value>) -> Vec<WsMessage> {
    let read = |m: Option<&Value>| WsMessage {
        kind: m
            .map(|m| m.text("type"))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "text".into()),
        data: m.map(|m| m.text("data")).unwrap_or_default(),
        ..WsMessage::default()
    };
    match v {
        Some(Value::Seq(list)) => list
            .iter()
            .map(|m| WsMessage {
                title: m.text("title"),
                selected: m.flag("selected"),
                ..read(m.get("message"))
            })
            .collect(),
        Some(m @ Value::Map(_)) => vec![read(Some(m))],
        _ => Vec::new(),
    }
}

fn messages_yaml(list: &[WsMessage]) -> Option<Value> {
    let message = |m: &WsMessage| {
        Obj::new()
            .set(
                "type",
                text(if m.kind.is_empty() { "text" } else { &m.kind }),
            )
            .set("data", text(&m.data))
            .value()
    };
    match list {
        [] => None,
        [only] if only.title.trim().is_empty() => {
            (!only.data.trim().is_empty()).then(|| message(only))
        }
        _ => Some(Value::Seq(
            list.iter()
                .enumerate()
                .map(|(i, m)| {
                    let title = if m.title.trim().is_empty() {
                        format!("message {}", i + 1)
                    } else {
                        m.title.clone()
                    };
                    Obj::new()
                        .set("title", text(&title))
                        .set("selected", Value::Bool(m.selected))
                        .set("message", message(m))
                        .value()
                })
                .collect(),
        )),
    }
}

/// A WebSocket request: it has no method, body nor query table, and settings of its own.
fn write_websocket(doc: &mut Map, r: &Request) {
    let section = child(doc, "websocket", REQUEST_ORDER);
    put(section, "url", Some(text(&r.url)), WEBSOCKET_ORDER);
    put(section, "headers", kv_list(&r.headers), WEBSOCKET_ORDER);
    put(
        section,
        "message",
        messages_yaml(&r.messages),
        WEBSOCKET_ORDER,
    );
    put(section, "auth", auth_yaml(&r.auth), WEBSOCKET_ORDER);
    let settings = child(doc, "settings", REQUEST_ORDER);
    let timeout = match r.settings.timeout {
        Setting::Inherit => 0,
        Setting::Set(ms) => ms as i64,
    };
    put(
        settings,
        "timeout",
        Some(Value::Int(timeout)),
        SETTINGS_ORDER,
    );
    put(
        settings,
        "keepAliveInterval",
        Some(Value::Int(r.settings.keep_alive as i64)),
        SETTINGS_ORDER,
    );
}

pub fn read_request(doc: &Value) -> Request {
    let empty = Value::map();
    let info = doc.get("info").unwrap_or(&empty);
    let kind = match item_type(doc).as_str() {
        "graphql" => RequestKind::Graphql,
        "websocket" => RequestKind::Websocket,
        _ => RequestKind::Http,
    };
    let section = doc.get(kind.key()).unwrap_or(&empty);
    let runtime = doc.get("runtime").unwrap_or(&empty);
    let body = match kind {
        RequestKind::Graphql => {
            let b = section.get("body");
            Body::Graphql {
                query: b.map(|b| b.text("query")).unwrap_or_default(),
                variables: b.map(|b| b.text("variables")).unwrap_or_default(),
            }
        }
        RequestKind::Http => read_body(body_value(section)),
        RequestKind::Websocket => Body::None,
    };
    let method = section.text("method");
    Request {
        kind,
        name: info.text("name"),
        seq: info.get("seq").and_then(Value::as_f64),
        tags: tags(info),
        description: description(info.get("description")),
        method: if method.is_empty() {
            if kind == RequestKind::Graphql {
                "POST"
            } else {
                "GET"
            }
            .into()
        } else {
            method
        },
        url: section.text("url"),
        headers: seq(section, "headers").iter().map(read_kv).collect(),
        params: read_params(section),
        body,
        auth: read_auth(section.get("auth")),
        vars: read_variables(seq(runtime, "variables")),
        response_vars: read_actions(seq(runtime, "actions")),
        scripts: read_scripts(seq(runtime, "scripts")),
        assertions: read_assertions(seq(runtime, "assertions")),
        settings: read_settings(doc.get("settings")),
        docs: description(doc.get("docs")),
        examples: read_examples(seq(doc, "examples")),
        messages: read_messages(section.get("message")),
    }
}

pub fn read_folder(doc: &Value) -> Folder {
    let empty = Value::map();
    let info = doc.get("info").unwrap_or(&empty);
    Folder {
        name: info.text("name"),
        seq: info.get("seq").and_then(Value::as_f64),
        tags: tags(info),
        description: description(info.get("description")),
        defaults: read_defaults(doc.get("request")),
        docs: description(doc.get("docs")),
    }
}

pub fn read_collection(doc: &Value) -> CollectionInfo {
    let empty = Value::map();
    let info = doc.get("info").unwrap_or(&empty);
    let config = doc.get("config").unwrap_or(&empty);
    let bruno = doc.get("extensions").and_then(|e| e.get("bruno"));
    CollectionInfo {
        spec_version: doc.text("opencollection"),
        name: info.text("name"),
        version: info.text("version"),
        defaults: read_defaults(doc.get("request")),
        docs: description(doc.get("docs")),
        proxy: config.get("proxy").and_then(Value::as_map).cloned(),
        client_certificates: seq(config, "clientCertificates")
            .iter()
            .filter_map(Value::as_map)
            .cloned()
            .collect(),
        ignore: bruno
            .map(|b| seq(b, "ignore").iter().filter_map(Value::as_text).collect())
            .unwrap_or_default(),
    }
}

pub fn read_environment(doc: &Value) -> Environment {
    Environment {
        name: doc.text("name"),
        color: doc.text("color"),
        variables: read_variables(seq(doc, "variables")),
        extends: doc.text("extends"),
    }
}

// ---------------------------------------------------------------- writing

fn kv_value(kv: &KeyValue) -> Value {
    Obj::new()
        .set("name", text(&kv.name))
        .set("value", text(&kv.value))
        .set("description", trimmed_opt(&kv.description))
        .set("disabled", flag_opt(!kv.enabled))
        .value()
}

fn kv_list(list: &[KeyValue]) -> Option<Value> {
    seq_opt(list.iter().map(kv_value).collect())
}

fn params_list(list: &[Param]) -> Option<Value> {
    seq_opt(
        list.iter()
            .map(|p| {
                Obj::new()
                    .set("name", text(&p.name))
                    .set("value", text(&p.value))
                    .set(
                        "type",
                        text(match p.kind {
                            ParamKind::Query => "query",
                            ParamKind::Path => "path",
                        }),
                    )
                    .set("description", trimmed_opt(&p.description))
                    .set("disabled", flag_opt(!p.enabled))
                    .value()
            })
            .collect(),
    )
}

pub fn body_yaml(body: &Body) -> Option<Value> {
    let raw = |kind: &str, data: &str| {
        Obj::new()
            .set("type", text(kind))
            .set("data", text(data))
            .value()
    };
    match body {
        Body::None | Body::Graphql { .. } => None,
        Body::Json(s) => Some(raw("json", s)),
        Body::Text(s) => Some(raw("text", s)),
        Body::Xml(s) => Some(raw("xml", s)),
        Body::Sparql(s) => Some(raw("sparql", s)),
        Body::FormUrlEncoded(rows) => Some(
            Obj::new()
                .set("type", text("form-urlencoded"))
                .set("data", kv_list(rows))
                .value(),
        ),
        Body::Multipart(fields) => Some(
            Obj::new()
                .set("type", text("multipart-form"))
                .set(
                    "data",
                    seq_opt(
                        fields
                            .iter()
                            .map(|f| {
                                let value = match f.kind {
                                    FieldKind::Text => text(&f.value),
                                    FieldKind::File => {
                                        Value::Seq(f.files.iter().map(|p| text(p)).collect())
                                    }
                                };
                                Obj::new()
                                    .set("name", text(&f.name))
                                    .set(
                                        "type",
                                        text(match f.kind {
                                            FieldKind::Text => "text",
                                            FieldKind::File => "file",
                                        }),
                                    )
                                    .set("value", value)
                                    .set("contentType", trimmed_opt(&f.content_type))
                                    .set("description", trimmed_opt(&f.description))
                                    .set("disabled", flag_opt(!f.enabled))
                                    .value()
                            })
                            .collect(),
                    ),
                )
                .value(),
        ),
        Body::File(files) => Some(
            Obj::new()
                .set("type", text("file"))
                .set(
                    "data",
                    seq_opt(
                        files
                            .iter()
                            .map(|f| {
                                Obj::new()
                                    .set("filePath", text(&f.path))
                                    .set("contentType", text(&f.content_type))
                                    .set("selected", Value::Bool(f.selected))
                                    .set("description", trimmed_opt(&f.description))
                                    .value()
                            })
                            .collect(),
                    ),
                )
                .value(),
        ),
    }
}

/// Auth as written: `inherit`, nothing for none, or its map with `type` first.
pub fn auth_yaml(auth: &Auth) -> Option<Value> {
    match auth {
        Auth::Inherit => Some(text("inherit")),
        Auth::None => None,
        Auth::Mode(map) => {
            let mut out = Map::new();
            if let Some(t) = map.get("type") {
                out.insert("type".into(), t.clone());
            }
            for (k, v) in map {
                if k != "type" {
                    out.insert(k.clone(), v.clone());
                }
            }
            Some(Value::Map(out))
        }
    }
}

fn typed_value(value: &str, data_type: &str) -> Value {
    if data_type.is_empty() || data_type == "string" {
        text(value)
    } else {
        Obj::new()
            .set("type", text(data_type))
            .set("data", text(value))
            .value()
    }
}

/// Variables of requests, folders and the collection: `name, value, description, disabled`.
pub fn variables_yaml(vars: &[Variable]) -> Option<Value> {
    seq_opt(
        vars.iter()
            .map(|v| {
                Obj::new()
                    .set("name", text(&v.name))
                    .set("value", typed_value(&v.value, &v.data_type))
                    .set("description", trimmed_opt(&v.description))
                    .set("disabled", flag_opt(!v.enabled))
                    .value()
            })
            .collect(),
    )
}

/// Variables of an environment: `name, value, disabled, description`; secrets without value.
pub fn env_variables_yaml(vars: &[Variable]) -> Option<Value> {
    seq_opt(
        vars.iter()
            .map(|v| {
                if v.secret {
                    Obj::new()
                        .set("secret", Value::Bool(true))
                        .set("name", text(&v.name))
                        .set(
                            "type",
                            (!v.data_type.is_empty() && v.data_type != "string")
                                .then(|| text(&v.data_type)),
                        )
                        .value()
                } else {
                    Obj::new()
                        .set("name", text(&v.name))
                        .set("value", typed_value(&v.value, &v.data_type))
                        .set("disabled", flag_opt(!v.enabled))
                        .set("description", trimmed_opt(&v.description))
                        .value()
                }
            })
            .collect(),
    )
}

fn actions_yaml(vars: &[ResponseVar]) -> Option<Value> {
    seq_opt(
        vars.iter()
            .map(|v| {
                Obj::new()
                    .set("type", text("set-variable"))
                    .set("phase", text("after-response"))
                    .set(
                        "selector",
                        Obj::new()
                            .set("expression", text(&v.expression))
                            .set("method", text("jsonq"))
                            .value(),
                    )
                    .set(
                        "variable",
                        Obj::new()
                            .set("name", text(&v.name))
                            .set(
                                "scope",
                                text(if v.scope.is_empty() {
                                    "runtime"
                                } else {
                                    &v.scope
                                }),
                            )
                            .value(),
                    )
                    .set("description", trimmed_opt(&v.description))
                    .set("disabled", flag_opt(!v.enabled))
                    .value()
            })
            .collect(),
    )
}

fn scripts_yaml(s: &Scripts) -> Option<Value> {
    let script = |kind: &str, code: &str| {
        (!code.is_empty()).then(|| {
            Obj::new()
                .set("type", text(kind))
                .set("code", text(code))
                .value()
        })
    };
    let mut list: Vec<Value> = Vec::new();
    list.extend(script("before-request", &s.before));
    list.extend(script("after-response", &s.after));
    list.extend(s.other.iter().cloned());
    list.extend(script("tests", &s.tests));
    seq_opt(list)
}

fn assertions_yaml(list: &[Assertion]) -> Option<Value> {
    seq_opt(
        list.iter()
            .map(|a| {
                Obj::new()
                    .set("expression", text(&a.expression))
                    .set("operator", text(&a.operator))
                    .set("value", (!unary(&a.operator)).then(|| text(&a.value)))
                    .set("description", trimmed_opt(&a.description))
                    .set("disabled", flag_opt(!a.enabled))
                    .value()
            })
            .collect(),
    )
}

fn seq_number(seq: Option<f64>) -> Option<Value> {
    seq.filter(|n| n.is_finite()).map(|n| {
        if n.fract() == 0.0 {
            Value::Int(n as i64)
        } else {
            Value::Float(n.to_string())
        }
    })
}

fn write_defaults(target: &mut Map, d: &Defaults, auth_none_means_absent: bool) {
    put(target, "headers", kv_list(&d.headers), DEFAULTS_ORDER);
    let auth = match (&d.auth, auth_none_means_absent) {
        (Auth::None, _) => None,
        (other, _) => auth_yaml(other),
    };
    put(target, "auth", auth, DEFAULTS_ORDER);
    put(target, "variables", variables_yaml(&d.vars), DEFAULTS_ORDER);
    put(
        target,
        "actions",
        actions_yaml(&d.response_vars),
        DEFAULTS_ORDER,
    );
    put(target, "scripts", scripts_yaml(&d.scripts), DEFAULTS_ORDER);
}

fn root_map(original: Option<&Value>) -> Map {
    original
        .and_then(Value::as_map)
        .cloned()
        .unwrap_or_default()
}

/// The document of a request: the one read from disk with this request's data.
pub fn write_request(r: &Request, original: Option<&Value>) -> Value {
    let mut doc = root_map(original);
    let kind = r.kind.key();
    let info = child(&mut doc, "info", REQUEST_ORDER);
    put(
        info,
        "name",
        Some(text(if r.name.is_empty() {
            "Untitled Request"
        } else {
            &r.name
        })),
        INFO_ORDER,
    );
    put(info, "type", Some(text(kind)), INFO_ORDER);
    put(
        info,
        "seq",
        seq_number(r.seq).filter(|v| *v != Value::Int(0)),
        INFO_ORDER,
    );
    put(
        info,
        "tags",
        seq_opt(r.tags.iter().map(|t| text(t)).collect()),
        INFO_ORDER,
    );
    put(info, "description", text_opt(&r.description), INFO_ORDER);

    // The other kinds' sections, if the request changed kind.
    for other in ["http", "graphql", "websocket"] {
        if other != kind {
            doc.shift_remove(other);
        }
    }
    if r.kind == RequestKind::Websocket {
        write_websocket(&mut doc, r);
        let runtime = child(&mut doc, "runtime", REQUEST_ORDER);
        put(runtime, "variables", variables_yaml(&r.vars), RUNTIME_ORDER);
        prune(&mut doc, "runtime");
        put(&mut doc, "docs", text_opt(&r.docs), REQUEST_ORDER);
        return Value::Map(doc);
    }
    let section = child(&mut doc, kind, REQUEST_ORDER);
    let default_method = if r.kind == RequestKind::Graphql {
        "POST"
    } else {
        "GET"
    };
    put(
        section,
        "method",
        Some(text(if r.method.is_empty() {
            default_method
        } else {
            &r.method
        })),
        HTTP_ORDER,
    );
    put(section, "url", Some(text(&r.url)), HTTP_ORDER);
    put(section, "headers", kv_list(&r.headers), HTTP_ORDER);
    put(section, "params", params_list(&r.params), HTTP_ORDER);
    match &r.body {
        Body::Graphql { query, variables } => {
            let body = Obj::new()
                .set("query", text_opt(query))
                .set("variables", trimmed_opt(variables))
                .value();
            put(
                section,
                "body",
                (!body.is_empty_collection()).then_some(body),
                HTTP_ORDER,
            );
        }
        other => {
            let new_body = body_yaml(other);
            // With variants, only the selected one changes.
            if let Some(Value::Seq(variants)) = section.get_mut("body") {
                let at = variants
                    .iter()
                    .position(|v| v.flag("selected"))
                    .unwrap_or(0);
                if let Some(Value::Map(variant)) = variants.get_mut(at) {
                    put(variant, "body", new_body, &["title", "selected", "body"]);
                }
            } else {
                put(section, "body", new_body, HTTP_ORDER);
            }
        }
    }
    put(section, "auth", auth_yaml(&r.auth), HTTP_ORDER);

    let runtime = child(&mut doc, "runtime", REQUEST_ORDER);
    put(runtime, "variables", variables_yaml(&r.vars), RUNTIME_ORDER);
    put(runtime, "scripts", scripts_yaml(&r.scripts), RUNTIME_ORDER);
    put(
        runtime,
        "assertions",
        assertions_yaml(&r.assertions),
        RUNTIME_ORDER,
    );
    put(
        runtime,
        "actions",
        actions_yaml(&r.response_vars),
        RUNTIME_ORDER,
    );
    prune(&mut doc, "runtime");

    let s = &r.settings;
    let settings = child(&mut doc, "settings", REQUEST_ORDER);
    put(
        settings,
        "encodeUrl",
        Some(Value::Bool(s.encode_url)),
        SETTINGS_ORDER,
    );
    put(
        settings,
        "timeout",
        Some(match s.timeout {
            Setting::Inherit => text("inherit"),
            Setting::Set(ms) => Value::Int(ms as i64),
        }),
        SETTINGS_ORDER,
    );
    put(
        settings,
        "followRedirects",
        Some(Value::Bool(s.follow_redirects)),
        SETTINGS_ORDER,
    );
    put(
        settings,
        "maxRedirects",
        Some(Value::Int(i64::from(s.max_redirects))),
        SETTINGS_ORDER,
    );
    put(
        settings,
        "forwardAuthorizationHeader",
        Some(Value::Bool(s.forward_auth)),
        SETTINGS_ORDER,
    );
    if r.kind == RequestKind::Http {
        put(
            settings,
            "omitHeaders",
            seq_opt(s.omit_headers.iter().map(|h| text(h)).collect()),
            SETTINGS_ORDER,
        );
    }

    if !doc.contains_key("examples") && !r.examples.is_empty() {
        put(
            &mut doc,
            "examples",
            Some(examples_yaml(&r.examples)),
            REQUEST_ORDER,
        );
    }
    put(&mut doc, "docs", text_opt(&r.docs), REQUEST_ORDER);
    Value::Map(doc)
}

fn examples_yaml(examples: &[Example]) -> Value {
    Value::Seq(
        examples
            .iter()
            .map(|e| {
                let mut response = Obj::new()
                    .set("status", e.status.map(|s| Value::Int(i64::from(s))))
                    .set("statusText", text_opt(&e.status_text))
                    .set("headers", kv_list(&e.response_headers));
                if !e.body.is_empty() || !e.body_type.is_empty() {
                    response = response.set(
                        "body",
                        Obj::new()
                            .set(
                                "type",
                                text(if e.body_type.is_empty() {
                                    "text"
                                } else {
                                    &e.body_type
                                }),
                            )
                            .set("data", text(&e.body))
                            .value(),
                    );
                }
                Obj::new()
                    .set(
                        "name",
                        text(if e.name.is_empty() {
                            "Untitled Example"
                        } else {
                            &e.name
                        }),
                    )
                    .set("description", text_opt(&e.description))
                    .set("response", response.value())
                    .value()
            })
            .collect(),
    )
}

fn markdown(docs: &str) -> Option<Value> {
    (!docs.trim().is_empty()).then(|| {
        Obj::new()
            .set("content", text(docs))
            .set("type", text("text/markdown"))
            .value()
    })
}

pub fn write_folder(f: &Folder, original: Option<&Value>) -> Value {
    let mut doc = root_map(original);
    let info = child(&mut doc, "info", FOLDER_ORDER);
    put(
        info,
        "name",
        Some(text(if f.name.is_empty() {
            "Untitled Folder"
        } else {
            &f.name
        })),
        INFO_ORDER,
    );
    put(info, "type", Some(text("folder")), INFO_ORDER);
    put(info, "seq", seq_number(f.seq), INFO_ORDER);
    put(
        info,
        "tags",
        seq_opt(f.tags.iter().map(|t| text(t)).collect()),
        INFO_ORDER,
    );
    put(info, "description", text_opt(&f.description), INFO_ORDER);
    let request = child(&mut doc, "request", FOLDER_ORDER);
    write_defaults(request, &f.defaults, true);
    prune(&mut doc, "request");
    put(&mut doc, "docs", markdown(&f.docs), FOLDER_ORDER);
    Value::Map(doc)
}

pub fn write_collection(c: &CollectionInfo, original: Option<&Value>) -> Value {
    let mut doc = root_map(original);
    put(
        &mut doc,
        "opencollection",
        Some(text(if c.spec_version.is_empty() {
            "1.0.0"
        } else {
            &c.spec_version
        })),
        COLLECTION_ORDER,
    );
    let info = child(&mut doc, "info", COLLECTION_ORDER);
    put(
        info,
        "name",
        Some(text(if c.name.is_empty() {
            "Untitled Collection"
        } else {
            &c.name
        })),
        &["name", "summary", "version", "authors"],
    );
    put(
        info,
        "version",
        text_opt(&c.version),
        &["name", "summary", "version", "authors"],
    );
    let config_order = &["environments", "protobuf", "proxy", "clientCertificates"];
    let config = child(&mut doc, "config", COLLECTION_ORDER);
    put(
        config,
        "proxy",
        c.proxy.clone().map(Value::Map),
        config_order,
    );
    put(
        config,
        "clientCertificates",
        seq_opt(
            c.client_certificates
                .iter()
                .cloned()
                .map(Value::Map)
                .collect(),
        ),
        config_order,
    );
    prune(&mut doc, "config");
    let request = child(&mut doc, "request", COLLECTION_ORDER);
    write_defaults(request, &c.defaults, true);
    prune(&mut doc, "request");
    put(&mut doc, "docs", markdown(&c.docs), COLLECTION_ORDER);
    if !doc.contains_key("bundled") {
        put(
            &mut doc,
            "bundled",
            Some(Value::Bool(false)),
            COLLECTION_ORDER,
        );
    }
    let extensions = child(&mut doc, "extensions", COLLECTION_ORDER);
    let has_bruno = extensions.contains_key("bruno");
    if !c.ignore.is_empty() || has_bruno {
        let bruno = child(
            extensions,
            "bruno",
            &["ignore", "presets", "scripts", "openapi"],
        );
        put(
            bruno,
            "ignore",
            seq_opt(c.ignore.iter().map(|i| text(i)).collect()),
            &["ignore", "presets", "scripts", "openapi"],
        );
        prune(extensions, "bruno");
    }
    Value::Map(doc)
}

pub fn write_environment(e: &Environment, original: Option<&Value>) -> Value {
    let mut doc = root_map(original);
    put(&mut doc, "name", Some(text(&e.name)), ENV_ORDER);
    put(&mut doc, "color", text_opt(&e.color), ENV_ORDER);
    put(
        &mut doc,
        "variables",
        env_variables_yaml(&e.variables),
        ENV_ORDER,
    );
    put(&mut doc, "extends", text_opt(&e.extends), ENV_ORDER);
    Value::Map(doc)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::yaml::{emit, parse};

    const BRUNO_REQUEST: &str = "info:
  name: Get user
  type: http
  seq: 2

http:
  method: GET
  url: \"{{baseUrl}}/users/{{id}}\"
  headers:
    - name: Accept
      value: application/json
  params:
    - name: id
      value: \"1\"
      type: path
  auth: inherit

runtime:
  assertions:
    - expression: res.status
      operator: eq
      value: \"200\"

settings:
  encodeUrl: true
  timeout: 0
  followRedirects: true
  maxRedirects: 5
  forwardAuthorizationHeader: true
";

    #[test]
    fn a_request_written_by_bruno_comes_out_the_same() {
        let doc = parse(BRUNO_REQUEST).unwrap();
        let request = read_request(&doc);
        assert_eq!(request.name, "Get user");
        assert_eq!(request.auth, Auth::Inherit);
        assert_eq!(request.params[0].kind, ParamKind::Path);
        assert_eq!(request.assertions[0].value, "200");
        let written = write_request(&request, Some(&doc));
        assert_eq!(emit::bruno(&written), BRUNO_REQUEST);
    }

    #[test]
    fn unknown_keys_survive_an_edit() {
        let source = BRUNO_REQUEST.replace("  auth: inherit\n", "  auth: inherit\n  x-future: 7\n")
            + "x-tool:\n  keep: me\n";
        let doc = parse(&source).unwrap();
        let mut request = read_request(&doc);
        request.url = "{{baseUrl}}/people".into();
        let out = emit::bruno(&write_request(&request, Some(&doc)));
        assert!(out.contains("x-future: 7"));
        assert!(out.contains("x-tool:\n  keep: me"));
        assert!(out.contains("url: \"{{baseUrl}}/people\""));
    }

    #[test]
    fn a_new_request_has_bruno_s_shape() {
        let mut r = Request::new("Create", "POST", "https://example.com/items");
        r.body = Body::Json("{\n  \"a\": 1\n}".into());
        r.scripts.tests = "test(\"ok\", () => {});".into();
        let out = emit::bruno(&write_request(&r, None));
        assert_eq!(
            out,
            "info:\n  name: Create\n  type: http\n\nhttp:\n  method: POST\n  url: https://example.com/items\n  body:\n    type: json\n    data: |-\n      {\n        \"a\": 1\n      }\n  auth: inherit\n\nruntime:\n  scripts:\n    - type: tests\n      code: test(\"ok\", () => {});\n\nsettings:\n  encodeUrl: true\n  timeout: 0\n  followRedirects: true\n  maxRedirects: 5\n  forwardAuthorizationHeader: true\n"
        );
    }

    #[test]
    fn secrets_never_reach_the_file() {
        let env = Environment {
            name: "Prod".into(),
            variables: vec![
                Variable::new("host", "api.example.com"),
                Variable {
                    secret: true,
                    ..Variable::new("token", "s3cret")
                },
            ],
            ..Environment::default()
        };
        let out = emit::bruno(&write_environment(&env, None));
        assert!(!out.contains("s3cret"));
        assert_eq!(
            out,
            "name: Prod\nvariables:\n  - name: host\n    value: api.example.com\n  - secret: true\n    name: token\n"
        );
        let back = read_environment(&parse(&out).unwrap());
        assert!(back.variables[1].secret);
    }

    #[test]
    fn auth_modes_keep_their_fields() {
        let doc = parse("type: oauth2\nflow: client_credentials\naccessTokenUrl: https://x/token\ncredentials:\n  clientId: abc\n  placement: body\n").unwrap();
        let mut auth = read_auth(Some(&doc));
        assert_eq!(auth.kind(), "oauth2");
        assert_eq!(auth.field("credentials.clientId"), "abc");
        auth.set_field("credentials.clientSecret", "{{secret}}");
        auth.set_field("credentials.placement", "");
        assert_eq!(auth.field("credentials.clientSecret"), "{{secret}}");
        let out = emit::to_string(&auth_yaml(&auth).unwrap());
        assert!(out.contains("clientSecret: \"{{secret}}\"") && !out.contains("placement"));
    }

    #[test]
    fn body_variants_change_only_the_selected_one() {
        let src = "info:\n  name: v\n  type: http\n\nhttp:\n  method: POST\n  url: /x\n  body:\n    - title: A\n      body:\n        type: text\n        data: a\n    - title: B\n      selected: true\n      body:\n        type: text\n        data: b\n";
        let doc = parse(src).unwrap();
        let mut r = read_request(&doc);
        assert_eq!(r.body, Body::Text("b".into()));
        r.body = Body::Text("bb".into());
        let out = emit::bruno(&write_request(&r, Some(&doc)));
        assert!(out.contains("data: a\n") && out.contains("data: bb\n"));
    }
}
