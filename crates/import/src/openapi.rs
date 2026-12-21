//! OpenAPI 3.x and Swagger 2.0 (JSON or YAML) to a collection: a folder per tag, a request per
//! operation, the base URL as the collection's `baseUrl` variable and example bodies made from
//! the examples or the schemas.

use serde_json::{Map, Value as Json};
use thunderapi_collection::{
    Auth, Body, CollectionInfo, Defaults, FieldKind, Folder, KeyValue, MultipartField, Param,
    ParamKind, Request, Variable,
};

use crate::{ImportError, Imported, Item, Report, text};

const METHODS: &[&str] = &[
    "get", "put", "post", "delete", "options", "head", "patch", "trace",
];

struct Spec<'a> {
    doc: &'a Json,
    v2: bool,
}

impl<'a> Spec<'a> {
    /// Follows a local `$ref` (`#/components/schemas/User`); others are left as they are.
    fn resolve(&self, v: &'a Json) -> &'a Json {
        let mut current = v;
        for _ in 0..16 {
            match current.get("$ref").and_then(Json::as_str) {
                Some(r) if r.starts_with("#/") => {
                    match self.doc.pointer(&r[1..].replace("~1", "/")) {
                        Some(next) => current = next,
                        None => return current,
                    }
                }
                _ => return current,
            }
        }
        current
    }

    fn example(&self, schema: &Json, depth: usize) -> Json {
        if depth > 8 {
            return Json::Null;
        }
        let s = self.resolve(schema);
        if let Some(e) = s.get("example") {
            return e.clone();
        }
        if let Some(e) = s.get("default") {
            return e.clone();
        }
        if let Some(Json::Array(values)) = s.get("enum")
            && let Some(first) = values.first()
        {
            return first.clone();
        }
        if let Some(Json::Array(all)) = s.get("allOf") {
            let mut merged = Map::new();
            for part in all {
                if let Json::Object(m) = self.example(part, depth + 1) {
                    merged.extend(m);
                }
            }
            return Json::Object(merged);
        }
        for key in ["oneOf", "anyOf"] {
            if let Some(Json::Array(options)) = s.get(key)
                && let Some(first) = options.first()
            {
                return self.example(first, depth + 1);
            }
        }
        let kind = match s.get("type") {
            Some(Json::String(t)) => t.clone(),
            Some(Json::Array(types)) => types
                .iter()
                .filter_map(Json::as_str)
                .find(|t| *t != "null")
                .unwrap_or("string")
                .to_owned(),
            _ if s.get("properties").is_some() => "object".into(),
            _ if s.get("items").is_some() => "array".into(),
            _ => String::new(),
        };
        match kind.as_str() {
            "object" => {
                let mut out = Map::new();
                if let Some(Json::Object(props)) = s.get("properties") {
                    for (k, v) in props {
                        let resolved = self.resolve(v);
                        if resolved.get("readOnly").and_then(Json::as_bool) == Some(true) {
                            continue;
                        }
                        out.insert(k.clone(), self.example(v, depth + 1));
                    }
                }
                Json::Object(out)
            }
            "array" => match s.get("items") {
                Some(items) => Json::Array(vec![self.example(items, depth + 1)]),
                None => Json::Array(Vec::new()),
            },
            "integer" => Json::from(0),
            "number" => Json::from(0.0),
            "boolean" => Json::Bool(true),
            "string" => Json::String(
                match s.get("format").and_then(Json::as_str).unwrap_or("") {
                    "date-time" => "2025-01-01T00:00:00Z",
                    "date" => "2025-01-01",
                    "email" => "user@example.com",
                    "uuid" => "3fa85f64-5717-4562-b3fc-2c963f66afa6",
                    "uri" | "url" => "https://example.com",
                    "binary" => "",
                    _ => "string",
                }
                .to_owned(),
            ),
            _ => Json::Null,
        }
    }
}

fn base_url(doc: &Json, v2: bool) -> String {
    if v2 {
        let host = text(doc.get("host"));
        if host.is_empty() {
            return text(doc.get("basePath"));
        }
        let scheme = doc
            .get("schemes")
            .and_then(Json::as_array)
            .and_then(|s| s.first())
            .and_then(Json::as_str)
            .unwrap_or("https");
        return format!("{scheme}://{host}{}", text(doc.get("basePath")));
    }
    let Some(server) = doc
        .get("servers")
        .and_then(Json::as_array)
        .and_then(|s| s.first())
    else {
        return String::new();
    };
    let mut url = text(server.get("url"));
    if let Some(Json::Object(vars)) = server.get("variables") {
        for (k, v) in vars {
            url = url.replace(&format!("{{{k}}}"), &text(v.get("default")));
        }
    }
    url.trim_end_matches('/').to_owned()
}

fn auth_from(spec: &Spec<'_>, requirement: &Json, report: &mut Report) -> Option<Auth> {
    let list = requirement.as_array()?;
    if list.is_empty() {
        return Some(Auth::None);
    }
    let first = list.first()?.as_object()?;
    let name = first.keys().next()?;
    let schemes = if spec.v2 {
        spec.doc.get("securityDefinitions")
    } else {
        spec.doc.pointer("/components/securitySchemes")
    }?;
    let scheme = spec.resolve(schemes.get(name)?);
    let kind = text(scheme.get("type"));
    let auth = match kind.as_str() {
        "http" => match text(scheme.get("scheme")).to_lowercase().as_str() {
            "bearer" => {
                let mut a = Auth::new("bearer");
                a.set_field("token", "{{token}}");
                a
            }
            "basic" => basic(),
            "digest" => {
                let mut a = Auth::new("digest");
                a.set_field("username", "{{username}}");
                a.set_field("password", "{{password}}");
                a
            }
            other => {
                report.warnings.push(format!(
                    "the security scheme {name} (http {other}) was left out"
                ));
                return None;
            }
        },
        "basic" => basic(),
        "apiKey" => {
            let place = text(scheme.get("in"));
            if place == "cookie" {
                report.warnings.push(format!(
                    "the security scheme {name} sends the key in a cookie: add a Cookie header by hand"
                ));
                return None;
            }
            let mut a = Auth::new("apikey");
            a.set_field("key", &text(scheme.get("name")));
            a.set_field("value", "{{apiKey}}");
            a.set_field(
                "placement",
                if place == "query" { "query" } else { "header" },
            );
            a
        }
        "oauth2" => {
            let mut a = Auth::new("oauth2");
            let (flow, conf) = if spec.v2 {
                let f = match text(scheme.get("flow")).as_str() {
                    "accessCode" => "authorization_code",
                    "password" => "resource_owner_password_credentials",
                    "implicit" => "implicit",
                    _ => "client_credentials",
                };
                (f, scheme)
            } else {
                let flows = scheme.get("flows").and_then(Json::as_object);
                let pick = |k: &str| flows.and_then(|f| f.get(k));
                if let Some(c) = pick("authorizationCode") {
                    ("authorization_code", c)
                } else if let Some(c) = pick("clientCredentials") {
                    ("client_credentials", c)
                } else if let Some(c) = pick("password") {
                    ("resource_owner_password_credentials", c)
                } else if let Some(c) = pick("implicit") {
                    ("implicit", c)
                } else {
                    ("client_credentials", scheme)
                }
            };
            a.set_field("flow", flow);
            a.set_field("authorizationUrl", &text(conf.get("authorizationUrl")));
            a.set_field("accessTokenUrl", &text(conf.get("tokenUrl")));
            a.set_field("refreshTokenUrl", &text(conf.get("refreshUrl")));
            a.set_field("credentials.clientId", "{{clientId}}");
            if flow != "implicit" {
                a.set_field("credentials.clientSecret", "{{clientSecret}}");
            }
            if flow == "authorization_code" {
                a.set_field("pkce.method", "S256");
            }
            if let Some(Json::Object(scopes)) = conf.get("scopes") {
                let all: Vec<&str> = scopes.keys().map(String::as_str).collect();
                a.set_field("scope", &all.join(" "));
            }
            a
        }
        other => {
            report
                .warnings
                .push(format!("the security scheme {name} ({other}) was left out"));
            return None;
        }
    };
    Some(auth)
}

fn basic() -> Auth {
    let mut a = Auth::new("basic");
    a.set_field("username", "{{username}}");
    a.set_field("password", "{{password}}");
    a
}

fn pretty(v: &Json) -> String {
    serde_json::to_string_pretty(v).unwrap_or_default()
}

fn param_value(spec: &Spec<'_>, p: &Json) -> String {
    if let Some(e) = p.get("example") {
        return text(Some(e));
    }
    if let Some(Json::Object(examples)) = p.get("examples")
        && let Some(first) = examples.values().next()
    {
        return text(spec.resolve(first).get("value"));
    }
    let schema = p.get("schema").unwrap_or(p);
    match spec.example(schema, 0) {
        Json::Null => String::new(),
        v => text(Some(&v)),
    }
}

fn operation(
    spec: &Spec<'_>,
    path: &str,
    method: &str,
    item: &Json,
    op: &Json,
    report: &mut Report,
) -> Request {
    let name = {
        let summary = text(op.get("summary"));
        let id = text(op.get("operationId"));
        if !summary.is_empty() {
            summary
        } else if !id.is_empty() {
            id
        } else {
            format!("{} {path}", method.to_uppercase())
        }
    };
    // `{id}` → `:id`.
    let mut url_path = String::new();
    let mut rest = path;
    while let Some(start) = rest.find('{') {
        url_path.push_str(&rest[..start]);
        match rest[start..].find('}') {
            Some(end) => {
                url_path.push(':');
                url_path.push_str(&rest[start + 1..start + end]);
                rest = &rest[start + end + 1..];
            }
            None => {
                url_path.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    url_path.push_str(rest);
    let mut request = Request::new(
        name,
        &method.to_uppercase(),
        format!("{{{{baseUrl}}}}{url_path}"),
    );
    let mut description = text(op.get("description"));
    if description.is_empty() {
        description = text(op.get("summary"));
    }
    request.docs = description;
    if op.get("deprecated").and_then(Json::as_bool) == Some(true) {
        request.tags.push("deprecated".into());
    }
    let mut parameters: Vec<&Json> = Vec::new();
    for list in [item.get("parameters"), op.get("parameters")] {
        if let Some(Json::Array(ps)) = list {
            for p in ps {
                let p = spec.resolve(p);
                let key = (text(p.get("name")), text(p.get("in")));
                parameters.retain(|q| (text(q.get("name")), text(q.get("in"))) != key);
                parameters.push(p);
            }
        }
    }
    let mut query = Vec::new();
    let mut form_v2: Vec<&Json> = Vec::new();
    for p in &parameters {
        let pname = text(p.get("name"));
        let required = p.get("required").and_then(Json::as_bool).unwrap_or(false);
        let desc = text(p.get("description"));
        match text(p.get("in")).as_str() {
            "query" => {
                let value = param_value(spec, p);
                if required {
                    query.push(format!("{pname}={value}"));
                }
                request.params.push(Param {
                    name: pname,
                    value,
                    kind: ParamKind::Query,
                    enabled: required,
                    description: desc,
                });
            }
            "path" => request.params.push(Param {
                name: pname,
                value: param_value(spec, p),
                kind: ParamKind::Path,
                enabled: true,
                description: desc,
            }),
            "header" => {
                if !matches!(
                    pname.to_lowercase().as_str(),
                    "authorization" | "content-type" | "accept"
                ) {
                    request.headers.push(KeyValue {
                        enabled: required,
                        description: desc,
                        ..KeyValue::new(pname, param_value(spec, p))
                    });
                }
            }
            "body" => {
                let schema = p.get("schema").cloned().unwrap_or(Json::Null);
                request.body = Body::Json(pretty(&spec.example(&schema, 0)));
            }
            "formData" => form_v2.push(p),
            _ => {}
        }
    }
    if !query.is_empty() {
        request.url = format!("{}?{}", request.url, query.join("&"));
    }
    if !form_v2.is_empty() {
        let files = form_v2.iter().any(|p| text(p.get("type")) == "file");
        request.body = if files {
            Body::Multipart(
                form_v2
                    .iter()
                    .map(|p| {
                        let file = text(p.get("type")) == "file";
                        MultipartField {
                            name: text(p.get("name")),
                            kind: if file {
                                FieldKind::File
                            } else {
                                FieldKind::Text
                            },
                            value: if file {
                                String::new()
                            } else {
                                param_value(spec, p)
                            },
                            enabled: true,
                            ..MultipartField::default()
                        }
                    })
                    .collect(),
            )
        } else {
            Body::FormUrlEncoded(
                form_v2
                    .iter()
                    .map(|p| KeyValue::new(text(p.get("name")), param_value(spec, p)))
                    .collect(),
            )
        };
    }
    if let Some(body) = op.get("requestBody") {
        let body = spec.resolve(body);
        if let Some(Json::Object(content)) = body.get("content") {
            let pick = content
                .iter()
                .find(|(k, _)| k.contains("json"))
                .or_else(|| content.iter().next());
            if let Some((mime, media)) = pick {
                let example = media
                    .get("example")
                    .cloned()
                    .or_else(|| {
                        media
                            .get("examples")
                            .and_then(Json::as_object)
                            .and_then(|e| e.values().next())
                            .map(|e| spec.resolve(e).get("value").cloned().unwrap_or(Json::Null))
                    })
                    .unwrap_or_else(|| spec.example(media.get("schema").unwrap_or(&Json::Null), 0));
                let fields = |example: &Json| -> Vec<(String, String, bool)> {
                    let schema = spec.resolve(media.get("schema").unwrap_or(&Json::Null));
                    let props = schema.get("properties").and_then(Json::as_object);
                    match example {
                        Json::Object(m) => m
                            .iter()
                            .map(|(k, v)| {
                                let binary = props
                                    .and_then(|p| p.get(k))
                                    .map(|p| spec.resolve(p))
                                    .and_then(|p| p.get("format"))
                                    .and_then(Json::as_str)
                                    == Some("binary");
                                (k.clone(), text(Some(v)), binary)
                            })
                            .collect(),
                        _ => Vec::new(),
                    }
                };
                request.body = if mime.contains("json") {
                    Body::Json(pretty(&example))
                } else if mime.contains("x-www-form-urlencoded") {
                    Body::FormUrlEncoded(
                        fields(&example)
                            .into_iter()
                            .map(|(k, v, _)| KeyValue::new(k, v))
                            .collect(),
                    )
                } else if mime.contains("multipart") {
                    Body::Multipart(
                        fields(&example)
                            .into_iter()
                            .map(|(k, v, binary)| MultipartField {
                                name: k,
                                kind: if binary {
                                    FieldKind::File
                                } else {
                                    FieldKind::Text
                                },
                                value: if binary { String::new() } else { v },
                                enabled: true,
                                ..MultipartField::default()
                            })
                            .collect(),
                    )
                } else if mime.contains("xml") {
                    Body::Xml(text(Some(&example)))
                } else {
                    Body::Text(text(Some(&example)))
                };
                if !mime.contains("json")
                    && !mime.contains("form")
                    && !mime.contains("xml")
                    && !mime.starts_with("text/")
                {
                    request
                        .headers
                        .push(KeyValue::new("Content-Type", mime.clone()));
                }
            }
        }
    }
    request.auth = match op.get("security") {
        Some(req) => auth_from(spec, req, report).unwrap_or(Auth::Inherit),
        None => Auth::Inherit,
    };
    request
}

pub fn import(doc: &Json) -> Result<Imported, ImportError> {
    let v2 = doc.get("swagger").is_some();
    let spec = Spec { doc, v2 };
    let mut report = Report::default();
    let info = doc.get("info").cloned().unwrap_or(Json::Null);
    let title = {
        let t = text(info.get("title"));
        if t.is_empty() { "API".to_owned() } else { t }
    };
    let base = base_url(doc, v2);
    if base.is_empty() {
        report
            .warnings
            .push("the file has no server: set baseUrl in the collection's variables".into());
    }
    let mut defaults = Defaults {
        vars: vec![Variable::new("baseUrl", base)],
        ..Defaults::default()
    };
    if let Some(sec) = doc.get("security") {
        defaults.auth = auth_from(&spec, sec, &mut report).unwrap_or(Auth::None);
    }
    // Tags in the order the document gives them, then the ones only used by operations.
    let mut folders: Vec<(String, String, Vec<Item>)> = doc
        .get("tags")
        .and_then(Json::as_array)
        .map(|tags| {
            tags.iter()
                .map(|t| (text(t.get("name")), text(t.get("description")), Vec::new()))
                .collect()
        })
        .unwrap_or_default();
    let mut root: Vec<Item> = Vec::new();
    if let Some(Json::Object(paths)) = doc.get("paths") {
        for (path, item) in paths {
            let item = spec.resolve(item);
            for method in METHODS {
                let Some(op) = item.get(*method) else {
                    continue;
                };
                let request = operation(&spec, path, method, item, op, &mut report);
                let tag = op
                    .get("tags")
                    .and_then(Json::as_array)
                    .and_then(|t| t.first())
                    .map(|t| text(Some(t)));
                match tag {
                    Some(tag) if !tag.is_empty() => {
                        match folders.iter_mut().find(|(n, _, _)| *n == tag) {
                            Some((_, _, items)) => items.push(Item::Request(Box::new(request))),
                            None => folders.push((
                                tag,
                                String::new(),
                                vec![Item::Request(Box::new(request))],
                            )),
                        }
                    }
                    _ => root.push(Item::Request(Box::new(request))),
                }
            }
        }
    }
    let mut items: Vec<Item> = folders
        .into_iter()
        .filter(|(_, _, items)| !items.is_empty())
        .map(|(name, docs, children)| Item::Folder {
            folder: Folder {
                name,
                docs,
                defaults: Defaults {
                    auth: Auth::Inherit,
                    ..Defaults::default()
                },
                ..Folder::default()
            },
            children,
        })
        .collect();
    items.extend(root);
    Ok(Imported {
        info: CollectionInfo {
            name: title,
            version: text(info.get("version")),
            docs: text(info.get("description")),
            defaults,
            ..CollectionInfo::default()
        },
        items,
        environments: Vec::new(),
        report,
    })
}
