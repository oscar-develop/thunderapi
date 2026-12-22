//! `.http` and `.rest` files (VS Code REST Client, JetBrains, Visual Studio): requests in plain
//! text separated by `###`. Scripts and response handlers are left out, with a warning.

use thunderapi_collection::{
    Auth, Body, CollectionInfo, FileBody, KeyValue, Request, RequestKind, Variable,
};

use crate::{Imported, Item, Report, normalize_vars};

const METHODS: &[&str] = &[
    "GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS", "TRACE", "CONNECT", "GRAPHQL",
];

fn request_line(line: &str) -> Option<(&str, &str)> {
    let line = line.trim();
    let (first, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    if METHODS.contains(&first) && !rest.trim().is_empty() {
        return Some((first, rest.trim()));
    }
    (first.starts_with("http://") || first.starts_with("https://") || first.starts_with("{{"))
        .then_some(("GET", line))
}

/// Whether a text looks like one of these files: its first line that isn't a comment, a
/// variable or a separator is a request.
pub fn looks_like(text: &str) -> bool {
    text.lines()
        .map(str::trim)
        .find(|l| {
            !(l.is_empty() || l.starts_with('#') || l.starts_with("//") || l.starts_with('@'))
        })
        .is_some_and(|l| {
            let word = l.split_whitespace().next().unwrap_or_default();
            METHODS.contains(&word) && l.split_whitespace().count() > 1 || l.starts_with("http")
        })
}

pub fn import(text: &str) -> Imported {
    let mut report = Report::default();
    let mut info = CollectionInfo {
        name: "HTTP file".into(),
        ..CollectionInfo::default()
    };
    let mut items = Vec::new();
    let mut block: Vec<&str> = Vec::new();
    let mut title = "";
    let mut left_out = false;
    for line in text.lines().chain(std::iter::once("###")) {
        if let Some(rest) = line.strip_prefix("###") {
            if let Some(r) = one(title, &block, &mut info.defaults.vars, &mut left_out) {
                items.push(Item::Request(Box::new(r)));
            }
            block.clear();
            title = rest.trim_matches(['#', ' ', '\t']);
        } else {
            block.push(line);
        }
    }
    if left_out {
        report
            .warnings
            .push("scripts and response handlers were left out".into());
    }
    Imported {
        info,
        items,
        environments: Vec::new(),
        report,
    }
}

/// The request of a block between separators, if it has one.
fn one(
    title: &str,
    lines: &[&str],
    vars: &mut Vec<Variable>,
    left_out: &mut bool,
) -> Option<Request> {
    let mut name = title.to_owned();
    let mut follow = true;
    let mut i = 0;
    let (method, mut url) = loop {
        let line = lines.get(i)?.trim();
        i += 1;
        let comment = line
            .strip_prefix('#')
            .or_else(|| line.strip_prefix("//"))
            .map(str::trim);
        if let Some(comment) = comment {
            if let Some(n) = comment.strip_prefix("@name") {
                n.trim_start_matches(['=', ' ', '\t'])
                    .trim()
                    .clone_into(&mut name);
            }
            follow &= !comment.starts_with("@no-redirect");
        } else if let Some((k, v)) = line.strip_prefix('@').and_then(|l| l.split_once('=')) {
            vars.push(Variable::new(k.trim(), normalize_vars(v.trim())));
        } else if line.starts_with("< {%") {
            *left_out = true;
            while i < lines.len() && !lines[i - 1].contains("%}") {
                i += 1;
            }
        } else if let Some((m, url)) = request_line(line) {
            break (m, url.to_owned());
        }
    };
    // The query may go on in the next lines.
    while let Some(more) = lines
        .get(i)
        .filter(|l| l.starts_with(char::is_whitespace))
        .map(|l| l.trim())
        .filter(|l| l.starts_with(['?', '&', '/']))
    {
        url.push_str(more);
        i += 1;
    }
    if let Some((before, version)) = url.rsplit_once(char::is_whitespace)
        && version.starts_with("HTTP/")
    {
        url = before.trim().to_owned();
    }
    let url = normalize_vars(&url);
    let graphql = method == "GRAPHQL";
    let method = if graphql { "POST" } else { method };
    let mut request = Request::new("", method, url.clone());
    request.settings.follow_redirects = follow;
    request.params = thunderapi_engine::curl::query_params(&url);
    while let Some(line) = lines.get(i) {
        i += 1;
        let line = line.trim();
        if line.is_empty() {
            break;
        }
        if line.starts_with('#') || line.starts_with("//") {
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            header(&mut request, k.trim(), &normalize_vars(v.trim()));
        }
    }
    // The body, up to a response handler.
    let mut body: Vec<&str> = Vec::new();
    for line in &lines[i.min(lines.len())..] {
        let start = line.trim_start();
        if start.starts_with("> ") || start.starts_with(">> ") || start.starts_with("<> ") {
            *left_out = true;
            break;
        }
        body.push(line);
    }
    set_body(&mut request, body.join("\n").trim(), graphql);
    request.name = if name.is_empty() {
        let path = url.split(['?', '#']).next().unwrap_or_default();
        let last = path.trim_end_matches('/').rsplit('/').next();
        format!("{method} {}", last.unwrap_or_default())
    } else {
        name
    };
    Some(request)
}

/// `Authorization: Basic user password` and `Bearer x` become the request's authentication.
fn header(r: &mut Request, name: &str, value: &str) {
    if name.eq_ignore_ascii_case("authorization") {
        let words: Vec<&str> = value.split_whitespace().collect();
        let basic = match words[..] {
            [kind, user, password] if kind.eq_ignore_ascii_case("basic") => Some((user, password)),
            [kind, pair] if kind.eq_ignore_ascii_case("basic") => pair.split_once(':'),
            _ => None,
        };
        if let Some((user, password)) = basic {
            r.auth = Auth::new("basic");
            r.auth.set_field("username", user);
            r.auth.set_field("password", password);
            return;
        }
        if let [kind, token] = words[..]
            && kind.eq_ignore_ascii_case("bearer")
        {
            r.auth = Auth::new("bearer");
            r.auth.set_field("token", token);
            return;
        }
    }
    r.headers.push(KeyValue::new(name, value));
}

fn set_body(r: &mut Request, text: &str, graphql: bool) {
    if text.is_empty() {
        return;
    }
    let text = normalize_vars(text);
    let content_type = r
        .headers
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case("content-type"))
        .map(|h| h.value.to_lowercase())
        .unwrap_or_default();
    if graphql
        || r.headers
            .iter()
            .any(|h| h.name.eq_ignore_ascii_case("x-request-type") && h.value == "GraphQL")
    {
        // The variables, if any, are a JSON object after an empty line.
        let (query, variables) = match text.rsplit_once("\n\n") {
            Some((q, v)) if v.trim_start().starts_with('{') => (q.to_owned(), v.to_owned()),
            _ => (text, String::new()),
        };
        r.kind = RequestKind::Graphql;
        r.headers
            .retain(|h| !h.name.eq_ignore_ascii_case("x-request-type"));
        r.body = Body::Graphql { query, variables };
        return;
    }
    if let Some(path) = text
        .strip_prefix("< ")
        .or_else(|| text.strip_prefix("<@ "))
        .filter(|p| !p.contains('\n'))
    {
        r.body = Body::File(vec![FileBody {
            path: path.trim().to_owned(),
            content_type,
            selected: true,
            description: String::new(),
        }]);
        return;
    }
    r.body = if content_type.contains("json")
        || (content_type.is_empty() && text.starts_with(['{', '[']))
    {
        Body::Json(text)
    } else if content_type.contains("x-www-form-urlencoded") {
        let joined = text.replace(['\n', '\r'], "");
        Body::FormUrlEncoded(
            url::form_urlencoded::parse(joined.as_bytes())
                .map(|(k, v)| KeyValue::new(k, v))
                .collect(),
        )
    } else if content_type.contains("xml") {
        Body::Xml(text)
    } else {
        // Multipart written by hand keeps its boundary in the header.
        Body::Text(text)
    };
    if matches!(r.body, Body::FormUrlEncoded(_))
        || (matches!(r.body, Body::Json(_)) && content_type.trim() == "application/json")
    {
        r.headers
            .retain(|h| !h.name.eq_ignore_ascii_case("content-type"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "@host = https://api.test\n@v={{host}}/v1\n\n### List\n# @no-redirect\nGET {{v}}/users\n    ?page=2\n    &size=10 HTTP/1.1\nAccept: application/json\nAuthorization: Basic ana s3cret\n\n###\n# @name create\nPOST {{ v }}/users\nContent-Type: application/json\nX-A: 1\n\n{\n  \"a\": \"b\"\n}\n\n> {% client.test('x'); %}\n\n### Form\nPOST https://api.test/form\nContent-Type: application/x-www-form-urlencoded\n\na=1\n&b=x%20y\n\n### File\nPUT https://api.test/f\n\n< ./data.bin\n\n###\nhttps://api.test/plain\n";

    #[test]
    fn a_file_of_requests() {
        assert!(looks_like(FILE));
        assert!(!looks_like("{\"a\": 1}") && !looks_like("openapi: 3.0.0\n"));
        let imported = import(FILE);
        assert_eq!(imported.info.defaults.vars[1].value, "{{host}}/v1");
        assert_eq!(imported.report.warnings.len(), 1);
        let all: Vec<&Request> = imported
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Request(r) => Some(&**r),
                Item::Folder { .. } => None,
            })
            .collect();
        let names: Vec<&str> = all.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["List", "create", "Form", "File", "GET plain"]);
        assert_eq!(all[0].url, "{{v}}/users?page=2&size=10");
        assert_eq!(all[0].auth.field("password"), "s3cret");
        assert!(!all[0].settings.follow_redirects);
        assert_eq!(all[1].url, "{{v}}/users");
        assert_eq!(all[1].body, Body::Json("{\n  \"a\": \"b\"\n}".into()));
        assert_eq!(all[1].headers.len(), 1);
        assert_eq!(
            all[2].body,
            Body::FormUrlEncoded(vec![KeyValue::new("a", "1"), KeyValue::new("b", "x y")])
        );
        assert!(matches!(&all[3].body, Body::File(f) if f[0].path == "./data.bin"));
    }
}
