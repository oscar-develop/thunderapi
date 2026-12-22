//! From a request of the collection to what goes out.
//!
//! [`plan`] gathers the layers that apply to a request (the collection, then each folder from
//! the root down). [`draft`] merges them as Bruno does: headers from the collection, then the
//! folders, then the request (the last one wins by name); the nearest authentication that is not
//! `inherit`; variables by level. Scripts change the draft, still with its `{{variables}}`;
//! [`finish`] replaces them, adds the path parameters, the authentication and the body, and gives
//! the [`Outgoing`] request.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bytes::Bytes;
use serde::{Deserialize, Serialize};
use thunderapi_collection::yaml::Value;
use thunderapi_collection::{
    Auth, Body, Collection, Defaults, FieldKind, NodeKind, ParamKind, Request, RequestKind,
};

use crate::auth::{self, AuthError, Followup};
use crate::http::{OutBody, Outgoing, Part};
use crate::vars::Vars;

/// One level whose defaults apply to a request.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    /// `""` for the collection, the folder's id otherwise.
    pub id: String,
    pub name: String,
    pub defaults: Defaults,
    /// The folder has a `folder.yml` (without one, its authentication doesn't count).
    pub has_root: bool,
}

/// A request with the levels above it.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub id: String,
    pub request: Request,
    /// The collection first, then the folders from the root down.
    pub layers: Vec<Layer>,
    /// To read the files of multipart and file bodies.
    pub root: PathBuf,
}

/// The plan of a request of `collection`, with `request` as it is now (it may have changes not
/// saved yet).
pub fn plan(collection: &Collection, id: &str, request: Request) -> Plan {
    let mut layers = vec![Layer {
        id: String::new(),
        name: collection.name().to_owned(),
        defaults: collection.info.defaults.clone(),
        has_root: true,
    }];
    for node in collection.ancestors(id) {
        if let NodeKind::Folder { folder, doc, .. } = &node.kind {
            layers.push(Layer {
                id: node.id.clone(),
                name: node.name.clone(),
                defaults: folder.defaults.clone(),
                has_root: doc.is_some(),
            });
        }
    }
    Plan {
        id: id.to_owned(),
        request,
        layers,
        root: collection.root.clone(),
    }
}

/// Where the authentication used comes from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuthSource {
    Request,
    Folder(String),
    Collection,
}

impl Plan {
    /// The authentication that applies, with where it comes from (Bruno's `mergeAuth`).
    pub fn auth(&self) -> (Auth, AuthSource) {
        if !matches!(self.request.auth, Auth::Inherit) {
            return (self.request.auth.clone(), AuthSource::Request);
        }
        let mut found = (Auth::None, AuthSource::Collection);
        for layer in &self.layers {
            if layer.id.is_empty() {
                found = match &layer.defaults.auth {
                    Auth::Inherit => (Auth::None, AuthSource::Collection),
                    other => (other.clone(), AuthSource::Collection),
                };
            } else if layer.has_root && !matches!(layer.defaults.auth, Auth::Inherit) {
                found = (
                    layer.defaults.auth.clone(),
                    AuthSource::Folder(layer.id.clone()),
                );
            }
        }
        found
    }

    /// Enabled headers of every level, without variables replaced; a later level replaces an
    /// earlier header of the same name.
    pub fn headers(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        let levels = self
            .layers
            .iter()
            .map(|l| &l.defaults.headers)
            .chain(std::iter::once(&self.request.headers));
        for list in levels {
            let mut this_level: Vec<(String, String)> = Vec::new();
            for h in list
                .iter()
                .filter(|h| h.enabled && !h.name.trim().is_empty())
            {
                this_level.push((h.name.clone(), h.value.clone()));
            }
            for (name, _) in &this_level {
                out.retain(|(k, _)| !k.eq_ignore_ascii_case(name));
            }
            out.extend(this_level);
        }
        out
    }

    /// Fills the request, folder and collection layers of `vars`.
    pub fn fill_vars(&self, vars: &mut Vars) {
        vars.collection.clear();
        vars.folder.clear();
        for layer in &self.layers {
            let list = layer
                .defaults
                .vars
                .iter()
                .filter(|v| v.enabled && !v.name.is_empty())
                .map(|v| (v.name.clone(), v.value.clone()));
            if layer.id.is_empty() {
                vars.collection.extend(list);
            } else {
                vars.folder.extend(list);
            }
        }
        vars.request = self
            .request
            .vars
            .iter()
            .filter(|v| v.enabled && !v.name.is_empty())
            .map(|v| (v.name.clone(), v.value.clone()))
            .collect();
    }
}

/// The body of a draft, as scripts see it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum DraftBody {
    #[default]
    None,
    /// JSON, text, XML or SPARQL; `kind` says which.
    Raw {
        kind: String,
        text: String,
    },
    Form {
        fields: Vec<(String, String)>,
    },
    Multipart {
        fields: Vec<DraftField>,
    },
    File {
        path: String,
        content_type: String,
    },
    Graphql {
        query: String,
        variables: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DraftField {
    pub name: String,
    /// The text, or the path of the file.
    pub value: String,
    pub file: bool,
    pub content_type: String,
}

/// A request while scripts may still change it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub name: String,
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: DraftBody,
    /// Path parameters (`:id`), by name.
    pub path_params: Vec<(String, String)>,
    /// `0`, the application's.
    pub timeout_ms: u64,
    pub follow_redirects: bool,
    pub max_redirects: u32,
    pub forward_auth: bool,
    pub encode_url: bool,
    pub omit_headers: Vec<String>,
    #[serde(skip)]
    pub auth: Auth,
    #[serde(skip)]
    pub auth_source: Option<AuthSource>,
    pub auth_mode: String,
    pub tags: Vec<String>,
}

pub fn draft(plan: &Plan) -> Draft {
    let r = &plan.request;
    let (auth, source) = plan.auth();
    let body = match &r.body {
        Body::None => DraftBody::None,
        Body::Json(t) => raw("json", t),
        Body::Text(t) => raw("text", t),
        Body::Xml(t) => raw("xml", t),
        Body::Sparql(t) => raw("sparql", t),
        Body::FormUrlEncoded(list) => DraftBody::Form {
            fields: list
                .iter()
                .filter(|f| f.enabled)
                .map(|f| (f.name.clone(), f.value.clone()))
                .collect(),
        },
        Body::Multipart(list) => DraftBody::Multipart {
            fields: list
                .iter()
                .filter(|f| f.enabled)
                .flat_map(|f| match f.kind {
                    FieldKind::Text => vec![DraftField {
                        name: f.name.clone(),
                        value: f.value.clone(),
                        file: false,
                        content_type: f.content_type.clone(),
                    }],
                    FieldKind::File => f
                        .files
                        .iter()
                        .map(|path| DraftField {
                            name: f.name.clone(),
                            value: path.clone(),
                            file: true,
                            content_type: f.content_type.clone(),
                        })
                        .collect(),
                })
                .collect(),
        },
        Body::File(list) => match list.iter().find(|f| f.selected).or(list.first()) {
            Some(f) => DraftBody::File {
                path: f.path.clone(),
                content_type: f.content_type.clone(),
            },
            None => DraftBody::None,
        },
        Body::Graphql { query, variables } => DraftBody::Graphql {
            query: query.clone(),
            variables: variables.clone(),
        },
    };
    let body = if r.kind == RequestKind::Graphql && body == DraftBody::None {
        DraftBody::Graphql {
            query: String::new(),
            variables: String::new(),
        }
    } else {
        body
    };
    Draft {
        name: r.name.clone(),
        method: if r.method.is_empty() {
            "GET".into()
        } else {
            r.method.to_uppercase()
        },
        url: r.url.trim().to_owned(),
        headers: plan.headers(),
        body,
        path_params: r
            .params
            .iter()
            .filter(|p| p.kind == ParamKind::Path && p.enabled)
            .map(|p| (p.name.clone(), p.value.clone()))
            .collect(),
        timeout_ms: r.settings.timeout.or(0),
        follow_redirects: r.settings.follow_redirects,
        max_redirects: r.settings.max_redirects,
        forward_auth: r.settings.forward_auth,
        encode_url: r.settings.encode_url,
        omit_headers: r.settings.omit_headers.clone(),
        auth_mode: auth.kind(),
        auth,
        auth_source: Some(source),
        tags: r.tags.clone(),
    }
}

fn raw(kind: &str, text: &str) -> DraftBody {
    DraftBody::Raw {
        kind: kind.into(),
        text: text.into(),
    }
}

#[derive(Debug, PartialEq, thiserror::Error)]
pub enum PrepareError {
    #[error("the URL is empty")]
    EmptyUrl,
    #[error("{path}: {message}")]
    File { path: String, message: String },
    #[error("GraphQL variables are not valid JSON: {0}")]
    GraphqlVariables(String),
    #[error(transparent)]
    Auth(#[from] AuthError),
}

/// What [`finish`] needs besides the draft.
#[derive(Clone, Debug)]
pub struct FinishOptions {
    /// The application's timeout, for requests with `0`.
    pub default_timeout: Duration,
    pub root: PathBuf,
}

/// Replaces the variables and builds the request that goes out. The OAuth 2.0 token, if any, is
/// already in the draft's headers.
pub fn finish(
    draft: &Draft,
    vars: &Vars,
    options: &FinishOptions,
) -> Result<(Outgoing, Followup), PrepareError> {
    let i = |s: &str| vars.interpolate(s);
    let mut url = i(&draft.url);
    if url.is_empty() {
        return Err(PrepareError::EmptyUrl);
    }
    if !has_scheme(&url) {
        url = format!("http://{url}");
    }
    let path_params: Vec<(String, String)> = draft
        .path_params
        .iter()
        .map(|(k, v)| (k.clone(), i(v)))
        .collect();
    url = fill_path(&url, &path_params, draft.encode_url);
    let mut headers: Vec<(String, String)> = draft
        .headers
        .iter()
        .map(|(k, v)| (i(k).trim().to_owned(), i(v)))
        .filter(|(k, _)| !k.is_empty())
        .collect();
    let has = |headers: &[(String, String)], name: &str| {
        headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(name))
    };
    let (body, content_type) = body(&draft.body, vars, &options.root)?;
    if let Some(ct) = content_type
        && !has(&headers, "content-type")
    {
        headers.push(("Content-Type".into(), ct));
    }
    let timeout = if draft.timeout_ms > 0 {
        Duration::from_millis(draft.timeout_ms)
    } else {
        options.default_timeout
    };
    let mut out = Outgoing {
        method: i(&draft.method).trim().to_uppercase(),
        url,
        headers,
        body,
        timeout: (!timeout.is_zero()).then_some(timeout),
        follow_redirects: draft.follow_redirects,
        max_redirects: draft.max_redirects,
        forward_auth: draft.forward_auth,
        credentials: Vec::new(),
    };
    let before = out.headers.clone();
    let auth = interpolate_auth(&draft.auth, vars);
    let followup = auth::apply(&auth, &mut out)?;
    out.credentials = out
        .headers
        .iter()
        .filter(|h| !before.contains(h))
        .map(|(k, _)| k.clone())
        .collect();
    for name in &draft.omit_headers {
        out.headers.retain(|(k, _)| !k.eq_ignore_ascii_case(name));
    }
    Ok((out, followup))
}

/// The variables of a request that have no value, wherever they are: the URL, the headers, the
/// path parameters, the body and the authentication. Questions (`{{?Name}}`) included.
pub fn missing(draft: &Draft, vars: &Vars) -> BTreeSet<String> {
    let mut missing = BTreeSet::new();
    let mut look = |text: &str| {
        if text.contains("{{") {
            let _ = vars.interpolate_with(text, &mut missing);
        }
    };
    look(&draft.url);
    for (k, v) in draft.headers.iter().chain(&draft.path_params) {
        look(k);
        look(v);
    }
    match &draft.body {
        DraftBody::None => {}
        DraftBody::Raw { text, .. } => look(text),
        DraftBody::Form { fields } => fields.iter().for_each(|(k, v)| {
            look(k);
            look(v);
        }),
        DraftBody::Multipart { fields } => fields.iter().for_each(|f| {
            look(&f.name);
            look(&f.value);
        }),
        DraftBody::File { path, .. } => look(path),
        DraftBody::Graphql { query, variables } => {
            look(query);
            look(variables);
        }
    }
    if let Auth::Mode(map) = &draft.auth {
        map.values().for_each(|v| look_value(v, &mut look));
    }
    // A body may have braces that are not a variable's.
    missing.retain(|n| {
        n.starts_with('?')
            || n.chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '$' | ' '))
    });
    missing
}

fn look_value(v: &Value, look: &mut dyn FnMut(&str)) {
    match v {
        Value::Str(s) => look(s),
        Value::Seq(list) => list.iter().for_each(|x| look_value(x, look)),
        Value::Map(map) => map.values().for_each(|x| look_value(x, look)),
        _ => {}
    }
}

/// What has to be asked before sending: the texts of the `{{?Question}}` variables without an
/// answer.
pub fn questions(plan: &Plan, vars: &Vars) -> Vec<String> {
    let mut vars = vars.clone();
    plan.fill_vars(&mut vars);
    missing(&draft(plan), &vars)
        .into_iter()
        .filter_map(|n| n.strip_prefix('?').map(|q| q.trim().to_owned()))
        .collect()
}

/// `http://…`, and not a `://` further on, inside the query.
pub fn has_scheme(url: &str) -> bool {
    url.split_once("://").is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    })
}

/// The authentication with its variables replaced, field by field.
pub fn interpolate_auth(auth: &Auth, vars: &Vars) -> Auth {
    match auth {
        Auth::Mode(map) => {
            let mut map = map.clone();
            for (key, value) in map.iter_mut() {
                if key != "type" {
                    interpolate_value(value, vars);
                }
            }
            Auth::Mode(map)
        }
        other => other.clone(),
    }
}

fn interpolate_value(v: &mut Value, vars: &Vars) {
    match v {
        Value::Str(s) => *s = vars.interpolate(s),
        Value::Seq(list) => list.iter_mut().for_each(|x| interpolate_value(x, vars)),
        Value::Map(map) => map.values_mut().for_each(|x| interpolate_value(x, vars)),
        _ => {}
    }
}

/// Puts the values of the path parameters in place of `:name` in the path (and in OData's
/// `(:name)`).
pub fn fill_path(url: &str, params: &[(String, String)], encode: bool) -> String {
    if params.is_empty() {
        return url.to_owned();
    }
    let (head, rest) = match url.find("://").filter(|_| has_scheme(url)) {
        Some(p) => {
            let after = &url[p + 3..];
            match after.find('/') {
                Some(slash) => url.split_at(p + 3 + slash),
                None => return url.to_owned(),
            }
        }
        None => ("", url),
    };
    let (path, tail) = match rest.find(['?', '#']) {
        Some(q) => rest.split_at(q),
        None => (rest, ""),
    };
    let value_of = |name: &str| {
        params.iter().find(|(k, _)| k == name).map(
            |(_, v)| {
                if encode { auth::encode(v) } else { v.clone() }
            },
        )
    };
    let segments: Vec<String> = path
        .split('/')
        .map(|segment| {
            if let Some(name) = segment.strip_prefix(':') {
                return value_of(name).unwrap_or_else(|| segment.to_owned());
            }
            // OData: `Users(:id)` or `Users(key=:id)`.
            let mut out = String::new();
            let mut rest = segment;
            while let Some(pos) = rest.find(':') {
                let before = &rest[..pos];
                let after = &rest[pos + 1..];
                let end = after
                    .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-'))
                    .unwrap_or(after.len());
                let name = &after[..end];
                let odata = before.ends_with('(') || before.ends_with('=') || before.ends_with(',');
                match value_of(name) {
                    Some(value) if odata && !name.is_empty() => {
                        out.push_str(before);
                        out.push_str(&value);
                    }
                    _ => {
                        out.push_str(before);
                        out.push(':');
                        out.push_str(name);
                    }
                }
                rest = &after[end..];
            }
            out.push_str(rest);
            out
        })
        .collect();
    format!("{head}{}{tail}", segments.join("/"))
}

fn read_file(root: &Path, path: &str) -> Result<Vec<u8>, PrepareError> {
    let full = if Path::new(path).is_absolute() {
        PathBuf::from(path)
    } else {
        root.join(path)
    };
    std::fs::read(&full).map_err(|e| PrepareError::File {
        path: path.to_owned(),
        message: e.to_string(),
    })
}

fn body(
    body: &DraftBody,
    vars: &Vars,
    root: &Path,
) -> Result<(OutBody, Option<String>), PrepareError> {
    let i = |s: &str| vars.interpolate(s);
    Ok(match body {
        DraftBody::None => (OutBody::Empty, None),
        DraftBody::Raw { kind, text } => {
            let ct = match kind.as_str() {
                "json" => "application/json",
                "xml" => "application/xml",
                "sparql" => "application/sparql-query",
                _ => "text/plain",
            };
            (OutBody::Bytes(Bytes::from(i(text))), Some(ct.into()))
        }
        DraftBody::Form { fields } => {
            let mut s = url::form_urlencoded::Serializer::new(String::new());
            for (k, v) in fields {
                s.append_pair(&i(k), &i(v));
            }
            (
                OutBody::Bytes(Bytes::from(s.finish())),
                Some("application/x-www-form-urlencoded".into()),
            )
        }
        DraftBody::Multipart { fields } => {
            let mut parts = Vec::new();
            for f in fields {
                let content_type = (!f.content_type.is_empty()).then(|| i(&f.content_type));
                if f.file {
                    let path = i(&f.value);
                    let data = read_file(root, &path)?;
                    let file_name = Path::new(&path)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned());
                    parts.push(Part {
                        name: i(&f.name),
                        data: Bytes::from(data),
                        file_name,
                        content_type,
                    });
                } else {
                    parts.push(Part {
                        name: i(&f.name),
                        data: Bytes::from(i(&f.value)),
                        file_name: None,
                        content_type,
                    });
                }
            }
            // reqwest writes the Content-Type with the boundary.
            (OutBody::Multipart(parts), None)
        }
        DraftBody::File { path, content_type } => {
            let path = i(path);
            let data = read_file(root, &path)?;
            let ct = if content_type.is_empty() {
                "application/octet-stream".to_owned()
            } else {
                i(content_type)
            };
            (OutBody::Bytes(Bytes::from(data)), Some(ct))
        }
        DraftBody::Graphql { query, variables } => {
            let vars_text = i(variables);
            let variables: serde_json::Value = if vars_text.trim().is_empty() {
                serde_json::Value::Object(serde_json::Map::new())
            } else {
                serde_json::from_str(&vars_text)
                    .map_err(|e| PrepareError::GraphqlVariables(e.to_string()))?
            };
            let payload = serde_json::json!({ "query": i(query), "variables": variables });
            (
                OutBody::Bytes(Bytes::from(payload.to_string())),
                Some("application/json".into()),
            )
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use thunderapi_collection::{KeyValue, Param};

    fn layer(id: &str, auth: Auth, headers: Vec<KeyValue>, has_root: bool) -> Layer {
        Layer {
            id: id.into(),
            name: id.into(),
            defaults: Defaults {
                auth,
                headers,
                ..Defaults::default()
            },
            has_root,
        }
    }

    fn bearer(token: &str) -> Auth {
        let mut a = Auth::new("bearer");
        a.set_field("token", token);
        a
    }

    fn plan_with(request: Request, layers: Vec<Layer>) -> Plan {
        Plan {
            id: "r".into(),
            request,
            layers,
            root: PathBuf::from("."),
        }
    }

    #[test]
    fn auth_comes_from_the_nearest_level() {
        let mut r = Request::new("r", "GET", "http://x");
        r.auth = Auth::Inherit;
        let layers = vec![
            layer("", bearer("c"), vec![], true),
            layer("a", Auth::Inherit, vec![], true),
            layer("a/b", bearer("b"), vec![], true),
            layer("a/b/c", Auth::None, vec![], false),
        ];
        let p = plan_with(r.clone(), layers.clone());
        assert_eq!(p.auth(), (bearer("b"), AuthSource::Folder("a/b".into())));
        // A folder with `folder.yml` and no authentication means none.
        let mut l2 = layers.clone();
        l2[3].has_root = true;
        assert_eq!(
            plan_with(r.clone(), l2).auth(),
            (Auth::None, AuthSource::Folder("a/b/c".into()))
        );
        let p = plan_with(r, layers[..2].to_vec());
        assert_eq!(p.auth(), (bearer("c"), AuthSource::Collection));
    }

    #[test]
    fn a_url_inside_the_query_is_not_the_scheme() {
        assert!(has_scheme("https://a.test"));
        assert!(!has_scheme("a.test/go?to=https://b.test"));
        assert!(!has_scheme("localhost:8080"));
    }

    #[test]
    fn headers_override_by_name() {
        let mut r = Request::new("r", "GET", "http://x");
        r.headers = vec![KeyValue::new("accept", "text/plain")];
        let p = plan_with(
            r,
            vec![layer(
                "",
                Auth::None,
                vec![KeyValue::new("Accept", "*/*"), KeyValue::new("X-App", "1")],
                true,
            )],
        );
        assert_eq!(
            p.headers(),
            [
                ("X-App".to_owned(), "1".to_owned()),
                ("accept".to_owned(), "text/plain".to_owned())
            ]
        );
    }

    #[test]
    fn finish_replaces_everything() {
        let mut r = Request::new("r", "post", "{{base}}/users/:id?x={{q}}");
        r.params = vec![Param {
            name: "id".into(),
            value: "{{uid}}".into(),
            kind: ParamKind::Path,
            enabled: true,
            description: String::new(),
        }];
        r.body = Body::Json("{\"n\": \"{{name}}\"}".into());
        r.auth = bearer("{{token}}");
        r.settings.omit_headers = vec!["user-agent".into()];
        let p = plan_with(r, vec![layer("", Auth::None, vec![], true)]);
        let mut vars = Vars {
            environment: vec![
                ("base".into(), "https://api.test".into()),
                ("q".into(), "1".into()),
                ("uid".into(), "a b".into()),
                ("name".into(), "Ana".into()),
                ("token".into(), "T".into()),
            ],
            ..Vars::default()
        };
        p.fill_vars(&mut vars);
        let d = draft(&p);
        let options = FinishOptions {
            default_timeout: Duration::from_secs(30),
            root: PathBuf::from("."),
        };
        let (out, followup) = finish(&d, &vars, &options).unwrap();
        assert_eq!(followup, Followup::None);
        assert_eq!(out.method, "POST");
        assert_eq!(out.url, "https://api.test/users/a%20b?x=1");
        assert_eq!(out.header("content-type"), Some("application/json"));
        assert_eq!(out.header("authorization"), Some("Bearer T"));
        assert_eq!(out.body, OutBody::Bytes(Bytes::from("{\"n\": \"Ana\"}")));
        assert_eq!(out.timeout, Some(Duration::from_secs(30)));
    }

    #[test]
    fn path_parameters() {
        let p = [("id".to_owned(), "7".to_owned())];
        assert_eq!(
            fill_path("http://h:8080/a/:id/b?c=:id", &p, true),
            "http://h:8080/a/7/b?c=:id"
        );
        assert_eq!(
            fill_path("http://h/Users(:id)", &p, true),
            "http://h/Users(7)"
        );
        assert_eq!(
            fill_path("http://h/a/:other", &p, true),
            "http://h/a/:other"
        );
    }

    #[test]
    fn graphql_body() {
        let d = DraftBody::Graphql {
            query: "{ me { id } }".into(),
            variables: "{\"a\": {{n}}}".into(),
        };
        let vars = Vars {
            global: vec![("n".into(), "3".into())],
            ..Vars::default()
        };
        let (body, ct) = body(&d, &vars, Path::new(".")).unwrap();
        assert_eq!(ct.as_deref(), Some("application/json"));
        assert_eq!(
            body,
            OutBody::Bytes(Bytes::from(
                "{\"query\":\"{ me { id } }\",\"variables\":{\"a\":3}}"
            ))
        );
    }
}
