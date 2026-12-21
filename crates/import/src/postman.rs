//! Postman collections (v2.0 and v2.1) and environments.
//!
//! Scripts are translated from `pm.*` to Bruno's API where there is an equivalent; what has none
//! stays as it was and is listed in the report.

use serde_json::Value as Json;
use thunderapi_collection::{
    Auth, Body, CollectionInfo, Defaults, Environment, FieldKind, FileBody, Folder, KeyValue,
    MultipartField, Param, ParamKind, Request, Scripts, Variable,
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

fn disabled(v: &Json) -> bool {
    v.get("disabled").and_then(Json::as_bool).unwrap_or(false)
}

fn description(v: &Json) -> String {
    match v.get("description") {
        Some(Json::Object(m)) => text(m.get("content")),
        other => text(other),
    }
}

pub fn collection(doc: &Json) -> Result<Imported, ImportError> {
    let info = doc.get("info").ok_or(ImportError::Unknown)?;
    let mut report = Report::default();
    let name = s(info, "name");
    let mut defaults = Defaults {
        auth: doc
            .get("auth")
            .map(|a| auth(a, &mut report))
            .unwrap_or(Auth::None),
        vars: arr(doc.get("variable"))
            .iter()
            .map(|v| Variable {
                enabled: !disabled(v),
                description: description(v),
                ..Variable::new(s(v, "key"), normalize_vars(&s(v, "value")))
            })
            .collect(),
        ..Defaults::default()
    };
    defaults.scripts = scripts(
        arr(doc.get("event")),
        &format!("collection {name}"),
        &mut report,
    );
    let items = items(arr(doc.get("item")), &mut report);
    Ok(Imported {
        info: CollectionInfo {
            name,
            defaults,
            docs: description(info),
            ..CollectionInfo::default()
        },
        items,
        environments: Vec::new(),
        report,
    })
}

fn items(list: &[Json], report: &mut Report) -> Vec<Item> {
    list.iter()
        .map(|it| {
            if it.get("item").is_some() {
                let name = s(it, "name");
                let mut defaults = Defaults {
                    auth: it
                        .get("auth")
                        .map(|a| auth(a, report))
                        .unwrap_or(Auth::Inherit),
                    ..Defaults::default()
                };
                defaults.scripts = scripts(arr(it.get("event")), &format!("folder {name}"), report);
                Item::Folder {
                    folder: Folder {
                        name,
                        docs: description(it),
                        defaults,
                        ..Folder::default()
                    },
                    children: items(arr(it.get("item")), report),
                }
            } else {
                Item::Request(Box::new(request(it, report)))
            }
        })
        .collect()
}

fn request(it: &Json, report: &mut Report) -> Request {
    let name = s(it, "name");
    let empty = Json::Null;
    let req = it.get("request").unwrap_or(&empty);
    // A request may be only its URL.
    let (method, url_value) = match req {
        Json::String(u) => ("GET".to_owned(), Json::String(u.clone())),
        _ => (
            {
                let m = s(req, "method");
                if m.is_empty() {
                    "GET".to_owned()
                } else {
                    m.to_uppercase()
                }
            },
            req.get("url").cloned().unwrap_or(Json::Null),
        ),
    };
    let (url, params) = url(&url_value);
    let mut r = Request::new(name.clone(), &method, url);
    r.params = params;
    r.description = description(req);
    r.docs = r.description.clone();
    r.headers = arr(req.get("header"))
        .iter()
        .map(|h| KeyValue {
            enabled: !disabled(h),
            description: description(h),
            ..KeyValue::new(s(h, "key"), normalize_vars(&s(h, "value")))
        })
        .collect();
    r.auth = req
        .get("auth")
        .map(|a| auth(a, report))
        .unwrap_or(Auth::Inherit);
    if let Some(body) = req.get("body") {
        r.body = self::body(body, &mut r.headers, report, &name);
        if matches!(r.body, Body::Graphql { .. }) {
            r.kind = thunderapi_collection::RequestKind::Graphql;
        }
    }
    r.scripts = scripts(arr(it.get("event")), &name, report);
    r
}

fn url(v: &Json) -> (String, Vec<Param>) {
    match v {
        Json::String(u) => {
            let u = normalize_vars(u);
            let params = thunderapi_engine::curl::query_params(&u);
            (u, params)
        }
        Json::Object(_) => {
            let raw = normalize_vars(&s(v, "raw"));
            let mut params: Vec<Param> = arr(v.get("query"))
                .iter()
                .map(|q| Param {
                    name: normalize_vars(&s(q, "key")),
                    value: normalize_vars(&s(q, "value")),
                    kind: ParamKind::Query,
                    enabled: !disabled(q),
                    description: description(q),
                })
                .collect();
            params.extend(arr(v.get("variable")).iter().map(|p| Param {
                name: s(p, "key"),
                value: normalize_vars(&s(p, "value")),
                kind: ParamKind::Path,
                enabled: true,
                description: description(p),
            }));
            // A disabled query parameter is not in `raw`; the table keeps it.
            (raw, params)
        }
        _ => (String::new(), Vec::new()),
    }
}

fn body(b: &Json, headers: &mut Vec<KeyValue>, report: &mut Report, name: &str) -> Body {
    let mode = s(b, "mode");
    if b.get("disabled").and_then(Json::as_bool) == Some(true) {
        return Body::None;
    }
    match mode.as_str() {
        "raw" => {
            let raw = normalize_vars(&s(b, "raw"));
            let language = b
                .pointer("/options/raw/language")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_owned();
            let content_type = headers
                .iter()
                .find(|h| h.name.eq_ignore_ascii_case("content-type"))
                .map(|h| h.value.to_lowercase())
                .unwrap_or_default();
            if language == "json" || content_type.contains("json") {
                Body::Json(raw)
            } else if language == "xml" || content_type.contains("xml") {
                Body::Xml(raw)
            } else {
                Body::Text(raw)
            }
        }
        "urlencoded" => Body::FormUrlEncoded(
            arr(b.get("urlencoded"))
                .iter()
                .map(|f| KeyValue {
                    enabled: !disabled(f),
                    description: description(f),
                    ..KeyValue::new(s(f, "key"), normalize_vars(&s(f, "value")))
                })
                .collect(),
        ),
        "formdata" => Body::Multipart(
            arr(b.get("formdata"))
                .iter()
                .map(|f| {
                    let file = s(f, "type") == "file";
                    let files = match f.get("src") {
                        Some(Json::Array(list)) => list.iter().map(|x| text(Some(x))).collect(),
                        Some(Json::String(p)) if !p.is_empty() => vec![p.clone()],
                        _ => Vec::new(),
                    };
                    MultipartField {
                        name: s(f, "key"),
                        kind: if file {
                            FieldKind::File
                        } else {
                            FieldKind::Text
                        },
                        value: if file {
                            String::new()
                        } else {
                            normalize_vars(&s(f, "value"))
                        },
                        files: if file { files } else { Vec::new() },
                        content_type: s(f, "contentType"),
                        enabled: !disabled(f),
                        description: description(f),
                    }
                })
                .collect(),
        ),
        "file" => {
            let path = b
                .pointer("/file/src")
                .map(|v| text(Some(v)))
                .unwrap_or_default();
            if path.is_empty() {
                Body::None
            } else {
                Body::File(vec![FileBody {
                    path,
                    content_type: String::new(),
                    selected: true,
                    description: String::new(),
                }])
            }
        }
        "graphql" => Body::Graphql {
            query: b
                .pointer("/graphql/query")
                .map(|v| text(Some(v)))
                .unwrap_or_default(),
            variables: b
                .pointer("/graphql/variables")
                .map(|v| text(Some(v)))
                .unwrap_or_default(),
        },
        "" => Body::None,
        other => {
            report
                .warnings
                .push(format!("{name}: the body mode \"{other}\" was left out"));
            Body::None
        }
    }
}

/// Postman keeps the fields of each mode as a list of `{key, value}`.
fn fields(a: &Json, kind: &str) -> Vec<(String, Json)> {
    arr(a.get(kind))
        .iter()
        .map(|f| (s(f, "key"), f.get("value").cloned().unwrap_or(Json::Null)))
        .collect()
}

fn auth(a: &Json, report: &mut Report) -> Auth {
    let kind = s(a, "type");
    let f = fields(a, &kind);
    let get = |k: &str| {
        f.iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| normalize_vars(&text(Some(v))))
            .unwrap_or_default()
    };
    let out = match kind.as_str() {
        "noauth" | "" => return Auth::None,
        "inherit" => return Auth::Inherit,
        "basic" => {
            let mut x = Auth::new("basic");
            x.set_field("username", &get("username"));
            x.set_field("password", &get("password"));
            x
        }
        "bearer" => {
            let mut x = Auth::new("bearer");
            x.set_field("token", &get("token"));
            x
        }
        "apikey" => {
            let mut x = Auth::new("apikey");
            x.set_field("key", &get("key"));
            x.set_field("value", &get("value"));
            x.set_field(
                "placement",
                if get("in") == "query" {
                    "query"
                } else {
                    "header"
                },
            );
            x
        }
        "digest" => {
            let mut x = Auth::new("digest");
            x.set_field("username", &get("username"));
            x.set_field("password", &get("password"));
            x
        }
        "awsv4" => {
            let mut x = Auth::new("awsv4");
            x.set_field("accessKeyId", &get("accessKey"));
            x.set_field("secretAccessKey", &get("secretKey"));
            x.set_field("sessionToken", &get("sessionToken"));
            x.set_field("service", &get("service"));
            x.set_field("region", &get("region"));
            x
        }
        "oauth1" => {
            let mut x = Auth::new("oauth1");
            for (from, to) in [
                ("consumerKey", "consumerKey"),
                ("consumerSecret", "consumerSecret"),
                ("token", "accessToken"),
                ("tokenSecret", "accessTokenSecret"),
                ("signatureMethod", "signatureMethod"),
                ("realm", "realm"),
            ] {
                x.set_field(to, &get(from));
            }
            if get("addParamsToHeader") == "false" {
                x.set_field("placement", "query");
            }
            x
        }
        "oauth2" => {
            let mut x = Auth::new("oauth2");
            let grant = get("grant_type");
            let flow = match grant.as_str() {
                "authorization_code" | "authorization_code_with_pkce" => "authorization_code",
                "password_credentials" => "resource_owner_password_credentials",
                "implicit" => "implicit",
                _ => "client_credentials",
            };
            x.set_field("flow", flow);
            x.set_field("accessTokenUrl", &get("accessTokenUrl"));
            x.set_field("authorizationUrl", &get("authUrl"));
            x.set_field("callbackUrl", &get("redirect_uri"));
            x.set_field("credentials.clientId", &get("clientId"));
            x.set_field("credentials.clientSecret", &get("clientSecret"));
            if get("client_authentication") == "body" {
                x.set_field("credentials.placement", "body");
            }
            x.set_field("resourceOwner.username", &get("username"));
            x.set_field("resourceOwner.password", &get("password"));
            x.set_field("scope", &get("scope"));
            x.set_field("state", &get("state"));
            if grant == "authorization_code_with_pkce" {
                let method = if get("challengeAlgorithm") == "plain" {
                    "plain"
                } else {
                    "S256"
                };
                x.set_field("pkce.method", method);
            }
            x
        }
        other => {
            report.warnings.push(format!(
                "the authentication \"{other}\" is not supported; it was left as none"
            ));
            return Auth::None;
        }
    };
    out
}

fn scripts(events: &[Json], owner: &str, report: &mut Report) -> Scripts {
    let mut out = Scripts::default();
    for e in events {
        let code = match e.pointer("/script/exec") {
            Some(Json::Array(lines)) => lines
                .iter()
                .map(|l| text(Some(l)))
                .collect::<Vec<_>>()
                .join("\n"),
            Some(other) => text(Some(other)),
            None => String::new(),
        };
        if code.trim().is_empty() {
            continue;
        }
        let (translated, untranslated) = translate(&code);
        if untranslated > 0 {
            report.warnings.push(format!(
                "{owner}: {untranslated} line(s) of the script use parts of Postman's API without an equivalent; check them"
            ));
        }
        match s(e, "listen").as_str() {
            "prerequest" => out.before = translated,
            // Postman's "test" scripts run after the response: assertions with pm.test go to tests.
            "test" => out.tests = translated,
            _ => {}
        }
    }
    out
}

/// `pm.*` to Bruno's API. Returns the script and how many lines still use `pm.` / `postman.`.
pub fn translate(code: &str) -> (String, usize) {
    const TABLE: &[(&str, &str)] = &[
        ("pm.environment.get(", "bru.getEnvVar("),
        ("pm.environment.set(", "bru.setEnvVar("),
        ("pm.environment.unset(", "bru.deleteEnvVar("),
        ("pm.environment.has(", "bru.hasEnvVar("),
        ("pm.environment.name", "bru.getEnvName()"),
        ("pm.variables.get(", "bru.getVar("),
        ("pm.variables.set(", "bru.setVar("),
        ("pm.variables.has(", "bru.hasVar("),
        ("pm.variables.unset(", "bru.deleteVar("),
        ("pm.variables.replaceIn(", "bru.interpolate("),
        ("pm.collectionVariables.get(", "bru.getVar("),
        ("pm.collectionVariables.set(", "bru.setVar("),
        ("pm.collectionVariables.unset(", "bru.deleteVar("),
        ("pm.collectionVariables.has(", "bru.hasVar("),
        ("pm.globals.get(", "bru.getGlobalEnvVar("),
        ("pm.globals.set(", "bru.setGlobalEnvVar("),
        ("pm.response.json()", "res.getBody()"),
        (
            "pm.response.text()",
            "(typeof res.getBody() === 'string' ? res.getBody() : JSON.stringify(res.getBody()))",
        ),
        ("pm.response.code", "res.getStatus()"),
        ("pm.response.status", "res.getStatusText()"),
        ("pm.response.responseTime", "res.getResponseTime()"),
        ("pm.response.headers.get(", "res.getHeader("),
        ("pm.request.url.toString()", "req.getUrl()"),
        ("pm.request.url", "req.getUrl()"),
        ("pm.request.method", "req.getMethod()"),
        ("pm.request.headers.add(", "__pmAddHeader("),
        ("pm.request.headers.upsert(", "__pmAddHeader("),
        ("pm.request.headers.remove(", "req.deleteHeader("),
        ("pm.info.requestName", "req.getName()"),
        ("pm.execution.setNextRequest(", "bru.runner.setNextRequest("),
        ("pm.execution.skipRequest()", "bru.runner.skipRequest()"),
        ("pm.setNextRequest(", "bru.runner.setNextRequest("),
        ("postman.setNextRequest(", "bru.runner.setNextRequest("),
        ("postman.setEnvironmentVariable(", "bru.setEnvVar("),
        ("postman.getEnvironmentVariable(", "bru.getEnvVar("),
        ("postman.setGlobalVariable(", "bru.setGlobalEnvVar("),
        ("postman.getGlobalVariable(", "bru.getGlobalEnvVar("),
        ("pm.test(", "test("),
        ("pm.expect(", "expect("),
        ("pm.sendRequest(", "bru.sendRequest("),
    ];
    let mut out = code.to_owned();
    // `pm.response.to.have.status(200)` → an expectation on the status.
    while let Some(start) = out.find("pm.response.to.have.status(") {
        let after = start + "pm.response.to.have.status(".len();
        let Some(close) = out[after..].find(')') else {
            break;
        };
        let arg = out[after..after + close].to_owned();
        out.replace_range(
            start..after + close + 1,
            &format!("expect(res.getStatus()).to.equal({arg})"),
        );
    }
    out = out.replace(
        "pm.response.to.be.ok",
        "expect(res.getStatus()).to.be.within(200, 299)",
    );
    for (from, to) in TABLE {
        out = out.replace(from, to);
    }
    if out.contains("__pmAddHeader(") {
        out = format!("const __pmAddHeader = (h) => req.setHeader(h.key, h.value);\n{out}");
    }
    let untranslated = out
        .lines()
        .filter(|l| {
            let t = l.trim_start();
            !t.starts_with("//") && (t.contains("pm.") || t.contains("postman."))
        })
        .count();
    (out, untranslated)
}

pub fn environment(doc: &Json) -> Environment {
    Environment {
        name: s(doc, "name"),
        variables: arr(doc.get("values"))
            .iter()
            .map(|v| Variable {
                enabled: v.get("enabled").and_then(Json::as_bool).unwrap_or(true),
                secret: s(v, "type") == "secret",
                ..Variable::new(s(v, "key"), normalize_vars(&s(v, "value")))
            })
            .collect(),
        ..Environment::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_are_translated() {
        let (code, left) = translate(
            "pm.test('ok', () => { pm.response.to.have.status(200); pm.expect(pm.response.json().id).to.eql(1); });\npm.environment.set('t', pm.response.json().token);\npm.cookies.get('x');",
        );
        assert_eq!(left, 1);
        assert!(code.contains("test('ok', () => { expect(res.getStatus()).to.equal(200); expect(res.getBody().id).to.eql(1); });"), "{code}");
        assert!(code.contains("bru.setEnvVar('t', res.getBody().token);"));
    }
}
