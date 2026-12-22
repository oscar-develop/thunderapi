//! What ThunderAPI works with in memory: requests, folders, the collection and environments.
//!
//! These types are only a working model. They are read from the YAML of the collection and
//! written back to it ([`crate::convert`]); they are never saved in a format of their own.

use crate::yaml::{Map, Value};

/// A row of a table: headers, form fields, variables of a request.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeyValue {
    pub name: String,
    pub value: String,
    pub enabled: bool,
    pub description: String,
}

impl KeyValue {
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
            enabled: true,
            description: String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ParamKind {
    #[default]
    Query,
    Path,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Param {
    pub name: String,
    pub value: String,
    pub kind: ParamKind,
    pub enabled: bool,
    pub description: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FieldKind {
    #[default]
    Text,
    File,
}

/// A field of a `multipart/form-data` body. Files hold one or more paths.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MultipartField {
    pub name: String,
    pub kind: FieldKind,
    pub value: String,
    pub files: Vec<String>,
    pub content_type: String,
    pub enabled: bool,
    pub description: String,
}

/// One of the files offered as the whole body; the selected one is sent.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileBody {
    pub path: String,
    pub content_type: String,
    pub selected: bool,
    pub description: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Body {
    #[default]
    None,
    Json(String),
    Text(String),
    Xml(String),
    Sparql(String),
    FormUrlEncoded(Vec<KeyValue>),
    Multipart(Vec<MultipartField>),
    File(Vec<FileBody>),
    /// Only in GraphQL requests.
    Graphql {
        query: String,
        variables: String,
    },
}

impl Body {
    /// The kind, for the selector and the `Content-Type` sent by default.
    pub fn mode(&self) -> BodyMode {
        match self {
            Body::None => BodyMode::None,
            Body::Json(_) => BodyMode::Json,
            Body::Text(_) => BodyMode::Text,
            Body::Xml(_) => BodyMode::Xml,
            Body::Sparql(_) => BodyMode::Sparql,
            Body::FormUrlEncoded(_) => BodyMode::FormUrlEncoded,
            Body::Multipart(_) => BodyMode::Multipart,
            Body::File(_) => BodyMode::File,
            Body::Graphql { .. } => BodyMode::Graphql,
        }
    }

    /// Text of the raw kinds.
    pub fn raw(&self) -> Option<&str> {
        match self {
            Body::Json(s) | Body::Text(s) | Body::Xml(s) | Body::Sparql(s) => Some(s),
            _ => None,
        }
    }

    /// Changes the kind keeping what can be kept (the text between raw kinds).
    pub fn switch(&self, mode: BodyMode) -> Body {
        let text = self.raw().unwrap_or_default().to_owned();
        match mode {
            BodyMode::None => Body::None,
            BodyMode::Json => Body::Json(text),
            BodyMode::Text => Body::Text(text),
            BodyMode::Xml => Body::Xml(text),
            BodyMode::Sparql => Body::Sparql(text),
            BodyMode::FormUrlEncoded => match self {
                Body::FormUrlEncoded(rows) => Body::FormUrlEncoded(rows.clone()),
                _ => Body::FormUrlEncoded(Vec::new()),
            },
            BodyMode::Multipart => match self {
                Body::Multipart(rows) => Body::Multipart(rows.clone()),
                _ => Body::Multipart(Vec::new()),
            },
            BodyMode::File => match self {
                Body::File(rows) => Body::File(rows.clone()),
                _ => Body::File(Vec::new()),
            },
            BodyMode::Graphql => match self {
                Body::Graphql { query, variables } => Body::Graphql {
                    query: query.clone(),
                    variables: variables.clone(),
                },
                _ => Body::Graphql {
                    query: String::new(),
                    variables: String::new(),
                },
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyMode {
    None,
    Json,
    Text,
    Xml,
    Sparql,
    FormUrlEncoded,
    Multipart,
    File,
    Graphql,
}

impl BodyMode {
    pub const HTTP: [BodyMode; 8] = [
        BodyMode::None,
        BodyMode::Json,
        BodyMode::Xml,
        BodyMode::Text,
        BodyMode::Sparql,
        BodyMode::FormUrlEncoded,
        BodyMode::Multipart,
        BodyMode::File,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BodyMode::None => "No body",
            BodyMode::Json => "JSON",
            BodyMode::Text => "Text",
            BodyMode::Xml => "XML",
            BodyMode::Sparql => "SPARQL",
            BodyMode::FormUrlEncoded => "Form URL encoded",
            BodyMode::Multipart => "Multipart form",
            BodyMode::File => "File",
            BodyMode::Graphql => "GraphQL",
        }
    }
}

/// Authentication of a request, a folder or the collection.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Auth {
    /// What the folder or the collection says.
    Inherit,
    #[default]
    None,
    /// Any other mode. Its fields stay as they are in the YAML (`type: bearer`, `token: …`),
    /// so modes and fields ThunderAPI doesn't know yet are kept as they are.
    Mode(Map),
}

impl Auth {
    /// `basic`, `bearer`, `apikey`, `digest`, `oauth2`, `awsv4`…; `inherit` and `none` too.
    pub fn kind(&self) -> String {
        match self {
            Auth::Inherit => "inherit".into(),
            Auth::None => "none".into(),
            Auth::Mode(map) => map.get("type").and_then(Value::as_text).unwrap_or_default(),
        }
    }

    pub fn new(kind: &str) -> Self {
        match kind {
            "inherit" => Auth::Inherit,
            "none" | "" => Auth::None,
            other => {
                let mut map = Map::new();
                map.insert("type".into(), Value::Str(other.into()));
                if other == "oauth2" {
                    map.insert("flow".into(), Value::Str("client_credentials".into()));
                }
                if other == "apikey" {
                    map.insert("placement".into(), Value::Str("header".into()));
                }
                Auth::Mode(map)
            }
        }
    }

    /// A field by its path (`credentials.clientId`); empty if it isn't there.
    pub fn field(&self, path: &str) -> String {
        let Auth::Mode(map) = self else {
            return String::new();
        };
        let mut current: Option<&Value> = None;
        for (i, part) in path.split('.').enumerate() {
            current = if i == 0 {
                map.get(part)
            } else {
                current.and_then(|v| v.get(part))
            };
        }
        current.and_then(Value::as_text).unwrap_or_default()
    }

    pub fn flag(&self, path: &str) -> Option<bool> {
        let Auth::Mode(map) = self else { return None };
        let mut current: Option<&Value> = None;
        for (i, part) in path.split('.').enumerate() {
            current = if i == 0 {
                map.get(part)
            } else {
                current.and_then(|v| v.get(part))
            };
        }
        current.and_then(Value::as_bool)
    }

    /// Sets a field; an empty text removes it (as Bruno writes them).
    pub fn set_field(&mut self, path: &str, value: &str) {
        let v = (!value.is_empty()).then(|| Value::Str(value.to_owned()));
        self.set_value(path, v);
    }

    pub fn set_flag(&mut self, path: &str, value: Option<bool>) {
        self.set_value(path, value.map(Value::Bool));
    }

    pub fn set_value(&mut self, path: &str, value: Option<Value>) {
        let Auth::Mode(map) = self else { return };
        let parts: Vec<&str> = path.split('.').collect();
        set_path(map, &parts, value);
    }
}

fn set_path(map: &mut Map, parts: &[&str], value: Option<Value>) {
    let Some((first, rest)) = parts.split_first() else {
        return;
    };
    if rest.is_empty() {
        match value {
            Some(v) => {
                map.insert((*first).to_owned(), v);
            }
            None => {
                map.shift_remove(*first);
            }
        }
        return;
    }
    if value.is_none() && !map.contains_key(*first) {
        return;
    }
    let entry = map
        .entry((*first).to_owned())
        .or_insert_with(|| Value::Map(Map::new()));
    if !matches!(entry, Value::Map(_)) {
        *entry = Value::Map(Map::new());
    }
    if let Value::Map(inner) = entry {
        set_path(inner, rest, value);
        if inner.is_empty() {
            map.shift_remove(*first);
        }
    }
}

/// A variable of a request, folder, collection or environment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Variable {
    pub name: String,
    pub value: String,
    /// `number`, `boolean`, `null`, `object`; empty for text.
    pub data_type: String,
    pub enabled: bool,
    pub description: String,
    /// Environments only: the value is kept in the system keyring, never in the file.
    pub secret: bool,
}

impl Variable {
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
            enabled: true,
            ..Self::default()
        }
    }
}

/// A variable set after the response from an expression (`res.body.token`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ResponseVar {
    pub name: String,
    pub expression: String,
    pub enabled: bool,
    pub description: String,
    /// `runtime` (the usual), `request`, `folder`, `collection` or `environment`.
    pub scope: String,
}

/// A check on the response without code: `res.status` `eq` `200`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Assertion {
    pub expression: String,
    pub operator: String,
    pub value: String,
    pub enabled: bool,
    pub description: String,
}

pub const OPERATORS: &[&str] = &[
    "eq",
    "neq",
    "gt",
    "gte",
    "lt",
    "lte",
    "in",
    "notIn",
    "contains",
    "notContains",
    "length",
    "matches",
    "notMatches",
    "startsWith",
    "endsWith",
    "between",
    "isEmpty",
    "isNotEmpty",
    "isNull",
    "isUndefined",
    "isDefined",
    "isTruthy",
    "isFalsy",
    "isJson",
    "isNumber",
    "isString",
    "isBoolean",
    "isArray",
];

/// Operators without a value.
pub fn unary(operator: &str) -> bool {
    matches!(
        operator,
        "isEmpty"
            | "isNotEmpty"
            | "isNull"
            | "isUndefined"
            | "isDefined"
            | "isTruthy"
            | "isFalsy"
            | "isJson"
            | "isNumber"
            | "isString"
            | "isBoolean"
            | "isArray"
    )
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scripts {
    pub before: String,
    pub after: String,
    pub tests: String,
    /// Scripts of other kinds (gRPC, hooks) kept as they are.
    pub other: Vec<Value>,
}

impl Scripts {
    pub fn is_empty(&self) -> bool {
        self.before.is_empty()
            && self.after.is_empty()
            && self.tests.is_empty()
            && self.other.is_empty()
    }
}

/// What a folder or the collection passes down to its requests.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Defaults {
    pub headers: Vec<KeyValue>,
    pub auth: Auth,
    pub vars: Vec<Variable>,
    pub response_vars: Vec<ResponseVar>,
    pub scripts: Scripts,
}

/// A setting of a request that may be `inherit`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Setting<T> {
    #[default]
    Inherit,
    Set(T),
}

impl<T: Copy> Setting<T> {
    pub fn or(self, default: T) -> T {
        match self {
            Setting::Inherit => default,
            Setting::Set(v) => v,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RequestSettings {
    pub encode_url: bool,
    /// In milliseconds; `Set(0)` means no limit.
    pub timeout: Setting<u64>,
    pub follow_redirects: bool,
    pub max_redirects: u32,
    pub forward_auth: bool,
    /// Headers not to send even if the folder or the collection add them.
    pub omit_headers: Vec<String>,
    /// WebSocket only: how often a ping is sent, in milliseconds; 0, never.
    pub keep_alive: u64,
}

impl Default for RequestSettings {
    fn default() -> Self {
        Self {
            encode_url: true,
            timeout: Setting::Set(0),
            follow_redirects: true,
            max_redirects: 5,
            forward_auth: true,
            omit_headers: Vec::new(),
            keep_alive: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RequestKind {
    #[default]
    Http,
    Graphql,
    /// A connection that stays open: its messages are in [`Request::messages`].
    Websocket,
}

impl RequestKind {
    pub fn key(self) -> &'static str {
        match self {
            RequestKind::Http => "http",
            RequestKind::Graphql => "graphql",
            RequestKind::Websocket => "websocket",
        }
    }
}

/// A message kept in a WebSocket request, to send it when wanted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WsMessage {
    pub title: String,
    /// `text`, `json`, `xml`: how it is edited.
    pub kind: String,
    pub data: String,
    pub selected: bool,
}

/// A request of the collection.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Request {
    pub kind: RequestKind,
    pub name: String,
    pub seq: Option<f64>,
    pub tags: Vec<String>,
    pub description: String,
    pub method: String,
    pub url: String,
    pub headers: Vec<KeyValue>,
    pub params: Vec<Param>,
    pub body: Body,
    pub auth: Auth,
    pub vars: Vec<Variable>,
    pub response_vars: Vec<ResponseVar>,
    pub scripts: Scripts,
    pub assertions: Vec<Assertion>,
    pub settings: RequestSettings,
    pub docs: String,
    /// Saved examples (from imports or Bruno). Kept, shown and sent like the request.
    pub examples: Vec<Example>,
    /// Only in WebSocket requests.
    pub messages: Vec<WsMessage>,
}

impl Request {
    pub fn new(name: impl Into<String>, method: &str, url: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            method: method.to_owned(),
            url: url.into(),
            auth: Auth::Inherit,
            ..Self::default()
        }
    }

    pub fn websocket(name: impl Into<String>, url: impl Into<String>) -> Self {
        Self {
            kind: RequestKind::Websocket,
            messages: vec![WsMessage {
                kind: "json".into(),
                ..WsMessage::default()
            }],
            ..Self::new(name, "GET", url)
        }
    }

    pub fn graphql(name: impl Into<String>, url: impl Into<String>) -> Self {
        Self {
            kind: RequestKind::Graphql,
            body: Body::Graphql {
                query: String::new(),
                variables: String::new(),
            },
            ..Self::new(name, "POST", url)
        }
    }
}

/// A saved example of a request and its response.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Example {
    pub name: String,
    pub description: String,
    pub status: Option<u16>,
    pub status_text: String,
    pub response_headers: Vec<KeyValue>,
    pub body_type: String,
    pub body: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Folder {
    pub name: String,
    pub seq: Option<f64>,
    pub tags: Vec<String>,
    pub description: String,
    pub defaults: Defaults,
    pub docs: String,
}

/// The root of the collection (`opencollection.yml`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CollectionInfo {
    pub spec_version: String,
    pub name: String,
    pub version: String,
    pub defaults: Defaults,
    pub docs: String,
    /// Proxy of the collection, as Bruno writes it (`inherit`, `config`…).
    pub proxy: Option<Map>,
    /// Client certificates by domain, as in the YAML.
    pub client_certificates: Vec<Map>,
    /// Files and folders Bruno doesn't show (`extensions.bruno.ignore`).
    pub ignore: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Environment {
    pub name: String,
    pub color: String,
    pub variables: Vec<Variable>,
    /// Name of another environment whose variables this one takes first.
    pub extends: String,
}
