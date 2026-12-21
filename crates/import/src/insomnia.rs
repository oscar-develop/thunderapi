//! Insomnia exports: v4 (JSON, a flat list of resources) and v5 (YAML, a tree).

use serde_json::Value as Json;
use thunderapi_collection::{
    Auth, Body, CollectionInfo, Defaults, Environment, FieldKind, FileBody, Folder, KeyValue,
    MultipartField, Param, ParamKind, Request, RequestKind, Variable,
};

use crate::{ImportError, Imported, Item, Report, normalize_vars, text};

fn arr(v: Option<&Json>) -> &[Json] {
    match v {
        Some(Json::Array(a)) => a,
        _ => &[],
    }
}

fn s(v: &Json, k: &str) -> String {
    text(v.get(k))
}

fn n(v: &Json, k: &str) -> String {
    normalize_vars(&s(v, k))
}

fn disabled(v: &Json) -> bool {
    v.get("disabled").and_then(Json::as_bool).unwrap_or(false)
}

pub fn import(doc: &Json) -> Result<Imported, ImportError> {
    if doc.get("_type").and_then(Json::as_str) == Some("export") {
        v4(doc)
    } else {
        v5(doc)
    }
}

fn v4(doc: &Json) -> Result<Imported, ImportError> {
    let resources = arr(doc.get("resources"));
    let mut report = Report::default();
    let workspace = resources
        .iter()
        .find(|r| s(r, "_type") == "workspace")
        .cloned()
        .unwrap_or(Json::Null);
    let root_id = s(&workspace, "_id");
    let name = {
        let n = s(&workspace, "name");
        if n.is_empty() {
            "Insomnia".to_owned()
        } else {
            n
        }
    };
    fn children(resources: &[Json], parent: &str, report: &mut Report) -> Vec<Item> {
        let mut list: Vec<&Json> = resources
            .iter()
            .filter(|r| s(r, "parentId") == parent)
            .collect();
        list.sort_by(|a, b| {
            let ka = a.get("metaSortKey").and_then(Json::as_f64).unwrap_or(0.0);
            let kb = b.get("metaSortKey").and_then(Json::as_f64).unwrap_or(0.0);
            ka.partial_cmp(&kb).unwrap_or(std::cmp::Ordering::Equal)
        });
        list.into_iter()
            .filter_map(|r| match s(r, "_type").as_str() {
                "request_group" => Some(Item::Folder {
                    folder: Folder {
                        name: s(r, "name"),
                        docs: s(r, "description"),
                        defaults: Defaults {
                            headers: headers(r),
                            auth: r
                                .get("authentication")
                                .map(|a| auth(a, report))
                                .unwrap_or(Auth::Inherit),
                            ..Defaults::default()
                        },
                        ..Folder::default()
                    },
                    children: children(resources, &s(r, "_id"), report),
                }),
                "request" => Some(Item::Request(Box::new(request(r, report)))),
                "grpc_request" | "websocket_request" => {
                    report.warnings.push(format!(
                        "{}: gRPC and WebSocket requests are not imported",
                        s(r, "name")
                    ));
                    None
                }
                _ => None,
            })
            .collect()
    }
    let items = children(resources, &root_id, &mut report);
    // The base environment's variables go to the collection; the others are environments.
    let base = resources
        .iter()
        .find(|r| s(r, "_type") == "environment" && s(r, "parentId") == root_id);
    let base_id = base.map(|b| s(b, "_id")).unwrap_or_default();
    let mut defaults = Defaults::default();
    if let Some(b) = base {
        defaults.vars = data_vars(b.get("data"), "", &mut report);
    }
    let environments = resources
        .iter()
        .filter(|r| {
            s(r, "_type") == "environment" && !base_id.is_empty() && s(r, "parentId") == base_id
        })
        .map(|e| Environment {
            name: s(e, "name"),
            variables: data_vars(e.get("data"), "", &mut report),
            ..Environment::default()
        })
        .collect();
    Ok(Imported {
        info: CollectionInfo {
            name,
            defaults,
            docs: s(&workspace, "description"),
            ..CollectionInfo::default()
        },
        items,
        environments,
        report,
    })
}

fn v5(doc: &Json) -> Result<Imported, ImportError> {
    let mut report = Report::default();
    let name = doc
        .get("name")
        .map(|v| text(Some(v)))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "Insomnia".into());
    fn tree(list: &[Json], report: &mut Report) -> Vec<Item> {
        list.iter()
            .filter_map(|r| {
                if r.get("children").is_some() {
                    Some(Item::Folder {
                        folder: Folder {
                            name: s(r, "name"),
                            docs: s(r, "description"),
                            defaults: Defaults {
                                headers: headers(r),
                                auth: r
                                    .get("authentication")
                                    .map(|a| auth(a, report))
                                    .unwrap_or(Auth::Inherit),
                                ..Defaults::default()
                            },
                            ..Folder::default()
                        },
                        children: tree(arr(r.get("children")), report),
                    })
                } else if r.get("url").is_some() && r.get("method").is_some() {
                    Some(Item::Request(Box::new(request(r, report))))
                } else {
                    report
                        .warnings
                        .push(format!("{}: this item was not imported", s(r, "name")));
                    None
                }
            })
            .collect()
    }
    let items = tree(arr(doc.get("collection")), &mut report);
    let mut defaults = Defaults::default();
    let mut environments = Vec::new();
    if let Some(env) = doc.get("environments") {
        defaults.vars = data_vars(env.get("data"), "", &mut report);
        for sub in arr(env.get("subEnvironments")) {
            environments.push(Environment {
                name: s(sub, "name"),
                variables: data_vars(sub.get("data"), "", &mut report),
                ..Environment::default()
            });
        }
    }
    Ok(Imported {
        info: CollectionInfo {
            name,
            defaults,
            ..CollectionInfo::default()
        },
        items,
        environments,
        report,
    })
}

/// Insomnia's environments are JSON objects; nested objects become `a.b` names.
fn data_vars(data: Option<&Json>, prefix: &str, report: &mut Report) -> Vec<Variable> {
    let Some(Json::Object(map)) = data else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (k, v) in map {
        let name = if prefix.is_empty() {
            k.clone()
        } else {
            format!("{prefix}.{k}")
        };
        match v {
            Json::Object(_) => out.extend(data_vars(Some(v), &name, report)),
            Json::Array(_) => out.push(Variable::new(name, v.to_string())),
            other => out.push(Variable::new(name, normalize_vars(&text(Some(other))))),
        }
    }
    out
}

fn headers(r: &Json) -> Vec<KeyValue> {
    arr(r.get("headers"))
        .iter()
        .map(|h| KeyValue {
            enabled: !disabled(h),
            description: s(h, "description"),
            ..KeyValue::new(n(h, "name"), n(h, "value"))
        })
        .collect()
}

fn request(r: &Json, report: &mut Report) -> Request {
    let name = s(r, "name");
    let method = {
        let m = s(r, "method");
        if m.is_empty() {
            "GET".to_owned()
        } else {
            m.to_uppercase()
        }
    };
    let mut req = Request::new(name.clone(), &method, n(r, "url"));
    req.description = s(r, "description");
    req.docs = req.description.clone();
    req.headers = headers(r);
    let mut params: Vec<Param> = arr(r.get("parameters"))
        .iter()
        .map(|p| Param {
            name: n(p, "name"),
            value: n(p, "value"),
            kind: ParamKind::Query,
            enabled: !disabled(p),
            description: s(p, "description"),
        })
        .collect();
    params.extend(arr(r.get("pathParameters")).iter().map(|p| Param {
        name: s(p, "name"),
        value: n(p, "value"),
        kind: ParamKind::Path,
        enabled: true,
        description: String::new(),
    }));
    // Insomnia keeps query parameters out of the URL; Bruno keeps them in both.
    let enabled: Vec<String> = params
        .iter()
        .filter(|p| p.kind == ParamKind::Query && p.enabled)
        .map(|p| format!("{}={}", p.name, p.value))
        .collect();
    if !enabled.is_empty() {
        let sep = if req.url.contains('?') { '&' } else { '?' };
        req.url = format!("{}{sep}{}", req.url, enabled.join("&"));
    }
    req.params = params;
    req.auth = r
        .get("authentication")
        .map(|a| auth(a, report))
        .unwrap_or(Auth::Inherit);
    if let Some(body) = r.get("body") {
        let mime = s(body, "mimeType").to_lowercase();
        req.body = if mime.contains("graphql") {
            req.kind = RequestKind::Graphql;
            let t = s(body, "text");
            let parsed: Json = serde_json::from_str(&t).unwrap_or(Json::Null);
            Body::Graphql {
                query: text(parsed.get("query")),
                variables: parsed
                    .get("variables")
                    .and_then(|v| serde_json::to_string_pretty(v).ok())
                    .unwrap_or_default(),
            }
        } else if mime.contains("json") {
            Body::Json(n(body, "text"))
        } else if mime.contains("xml") {
            Body::Xml(n(body, "text"))
        } else if mime.contains("x-www-form-urlencoded") {
            Body::FormUrlEncoded(
                arr(body.get("params"))
                    .iter()
                    .map(|p| KeyValue {
                        enabled: !disabled(p),
                        ..KeyValue::new(n(p, "name"), n(p, "value"))
                    })
                    .collect(),
            )
        } else if mime.contains("multipart") {
            Body::Multipart(
                arr(body.get("params"))
                    .iter()
                    .map(|p| {
                        let file = s(p, "type") == "file";
                        MultipartField {
                            name: n(p, "name"),
                            kind: if file {
                                FieldKind::File
                            } else {
                                FieldKind::Text
                            },
                            value: if file { String::new() } else { n(p, "value") },
                            files: if file {
                                vec![s(p, "fileName")]
                            } else {
                                Vec::new()
                            },
                            content_type: String::new(),
                            enabled: !disabled(p),
                            description: String::new(),
                        }
                    })
                    .collect(),
            )
        } else if mime == "application/octet-stream" && !s(body, "fileName").is_empty() {
            Body::File(vec![FileBody {
                path: s(body, "fileName"),
                content_type: mime.clone(),
                selected: true,
                description: String::new(),
            }])
        } else if !s(body, "text").is_empty() {
            Body::Text(n(body, "text"))
        } else {
            Body::None
        };
    }
    if r.get("preRequestScript").is_some() || r.get("afterResponseScript").is_some() {
        report.warnings.push(format!(
            "{name}: Insomnia's scripts use another API (insomnia.*); they were left out"
        ));
    }
    req
}

fn auth(a: &Json, report: &mut Report) -> Auth {
    if a.get("disabled").and_then(Json::as_bool) == Some(true) {
        return Auth::None;
    }
    let kind = s(a, "type");
    let f = |k: &str| n(a, k);
    match kind.as_str() {
        "" | "none" => Auth::None,
        "basic" => {
            let mut x = Auth::new("basic");
            x.set_field("username", &f("username"));
            x.set_field("password", &f("password"));
            x
        }
        "bearer" => {
            let mut x = Auth::new("bearer");
            x.set_field("token", &f("token"));
            x
        }
        "apikey" => {
            let mut x = Auth::new("apikey");
            x.set_field("key", &f("key"));
            x.set_field("value", &f("value"));
            x.set_field(
                "placement",
                if s(a, "addTo") == "queryParams" {
                    "query"
                } else {
                    "header"
                },
            );
            x
        }
        "digest" => {
            let mut x = Auth::new("digest");
            x.set_field("username", &f("username"));
            x.set_field("password", &f("password"));
            x
        }
        "iam" => {
            let mut x = Auth::new("awsv4");
            x.set_field("accessKeyId", &f("accessKeyId"));
            x.set_field("secretAccessKey", &f("secretAccessKey"));
            x.set_field("sessionToken", &f("sessionToken"));
            x.set_field("service", &f("service"));
            x.set_field("region", &f("region"));
            x
        }
        "oauth2" => {
            let mut x = Auth::new("oauth2");
            let flow = match s(a, "grantType").as_str() {
                "authorization_code" => "authorization_code",
                "password" => "resource_owner_password_credentials",
                "implicit" => "implicit",
                _ => "client_credentials",
            };
            x.set_field("flow", flow);
            x.set_field("accessTokenUrl", &f("accessTokenUrl"));
            x.set_field("authorizationUrl", &f("authorizationUrl"));
            x.set_field("callbackUrl", &f("redirectUrl"));
            x.set_field("credentials.clientId", &f("clientId"));
            x.set_field("credentials.clientSecret", &f("clientSecret"));
            x.set_field("resourceOwner.username", &f("username"));
            x.set_field("resourceOwner.password", &f("password"));
            x.set_field("scope", &f("scope"));
            x.set_field("state", &f("state"));
            if a.get("usePkce").and_then(Json::as_bool) == Some(true) {
                x.set_field("pkce.method", "S256");
            }
            x
        }
        other => {
            report.warnings.push(format!(
                "the authentication \"{other}\" is not supported; it was left as none"
            ));
            Auth::None
        }
    }
}
