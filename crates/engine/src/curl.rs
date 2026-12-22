//! cURL commands to requests. The command is only read, never run: nothing of it reaches a shell.
//!
//! Accepts commands copied from browsers and docs, with `\` (bash), `^` (cmd) or `` ` ``
//! (PowerShell) at the end of the lines. Options that change how the connection is made and
//! that ThunderAPI won't copy into the request (like `-k`) are reported as warnings.

use thunderapi_collection::{
    Auth, Body, FieldKind, KeyValue, MultipartField, Param, ParamKind, Request,
};

#[derive(Clone, Debug, PartialEq)]
pub struct Parsed {
    pub request: Request,
    pub warnings: Vec<String>,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum CurlError {
    #[error("this is not a curl command")]
    NotCurl,
    #[error("the command has no URL")]
    NoUrl,
    #[error("a quote is not closed")]
    Unclosed,
    #[error("{0} needs a value")]
    MissingValue(String),
}

/// "Copy as cURL (cmd)" of Chrome and Edge: everything special has a `^` in front, and a line
/// break inside a value is `^` and two of them.
fn from_cmd(command: &str) -> String {
    let text = command.replace("\r\n", "\n");
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '^' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('\n') => {
                if chars.next_if_eq(&'\n').is_some() {
                    out.push('\n');
                }
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// Splits a command line as a POSIX shell would (quotes and backslashes), without expanding
/// anything.
pub fn split(command: &str) -> Result<Vec<String>, CurlError> {
    let command = &if command.contains("^\"") {
        from_cmd(command)
    } else {
        command.to_owned()
    };
    // Line continuations of bash, cmd and PowerShell.
    let text = command
        .replace("\\\r\n", " ")
        .replace("\\\n", " ")
        .replace("^\r\n", " ")
        .replace("^\n", " ")
        .replace("`\r\n", " ")
        .replace("`\n", " ");
    let mut out = Vec::new();
    let mut current = String::new();
    let mut has = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                has = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(x) => current.push(x),
                        None => return Err(CurlError::Unclosed),
                    }
                }
            }
            '"' => {
                has = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.peek() {
                            Some(&n) if matches!(n, '"' | '\\' | '$' | '`') => {
                                current.push(n);
                                chars.next();
                            }
                            _ => current.push('\\'),
                        },
                        Some(x) => current.push(x),
                        None => return Err(CurlError::Unclosed),
                    }
                }
            }
            '$' if chars.peek() == Some(&'\'') => {
                // ANSI-C quoting: $'...' with \n, \t, \' and \\.
                chars.next();
                has = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some('\\') => match chars.next() {
                            Some('n') => current.push('\n'),
                            Some('t') => current.push('\t'),
                            Some('r') => current.push('\r'),
                            // Chrome writes `!` as `\u0021`.
                            Some(kind @ ('u' | 'x')) => {
                                let digits = if kind == 'u' { 4 } else { 2 };
                                let mut code = String::new();
                                while code.len() < digits
                                    && let Some(c) = chars.next_if(char::is_ascii_hexdigit)
                                {
                                    code.push(c);
                                }
                                let c = u32::from_str_radix(&code, 16).ok();
                                current.extend(c.and_then(char::from_u32));
                            }
                            Some(x) => current.push(x),
                            None => return Err(CurlError::Unclosed),
                        },
                        Some(x) => current.push(x),
                        None => return Err(CurlError::Unclosed),
                    }
                }
            }
            '\\' => {
                has = true;
                if let Some(n) = chars.next() {
                    current.push(n);
                }
            }
            c if c.is_whitespace() => {
                if has {
                    out.push(std::mem::take(&mut current));
                    has = false;
                }
            }
            other => {
                has = true;
                current.push(other);
            }
        }
    }
    if has {
        out.push(current);
    }
    Ok(out)
}

fn takes_value(flag: &str) -> bool {
    matches!(
        flag,
        "-X" | "--request"
            | "-H"
            | "--header"
            | "-d"
            | "--data"
            | "--data-raw"
            | "--data-binary"
            | "--data-ascii"
            | "--data-urlencode"
            | "--json"
            | "-F"
            | "--form"
            | "--form-string"
            | "-u"
            | "--user"
            | "-b"
            | "--cookie"
            | "-A"
            | "--user-agent"
            | "-e"
            | "--referer"
            | "--url"
            | "-o"
            | "--output"
            | "-m"
            | "--max-time"
            | "--connect-timeout"
            | "-x"
            | "--proxy"
            | "-E"
            | "--cert"
            | "--key"
            | "--cacert"
            | "--max-redirs"
            | "-w"
            | "--write-out"
            | "-T"
            | "--upload-file"
            | "--oauth2-bearer"
            | "--aws-sigv4"
            | "-c"
            | "--cookie-jar"
            | "-r"
            | "--range"
            | "--retry"
            | "--resolve"
    )
}

/// Reads a curl command.
pub fn parse(command: &str) -> Result<Parsed, CurlError> {
    let words = split(command.trim())?;
    let mut iter = words.into_iter().peekable();
    match iter.next() {
        Some(first)
            if first == "curl"
                || first.ends_with("/curl")
                || first.eq_ignore_ascii_case("curl.exe") => {}
        _ => return Err(CurlError::NotCurl),
    }
    let mut method: Option<String> = None;
    let mut url: Option<String> = None;
    let mut headers: Vec<KeyValue> = Vec::new();
    let mut data: Vec<String> = Vec::new();
    let mut urlencoded: Vec<String> = Vec::new();
    let mut form: Vec<MultipartField> = Vec::new();
    let mut json = false;
    let mut get = false;
    let mut head = false;
    let mut auth = Auth::Inherit;
    let mut warnings = Vec::new();
    let mut follow = false;
    let mut max_redirects: Option<u32> = None;
    let mut timeout: Option<u64> = None;
    while let Some(word) = iter.next() {
        // `-XPOST`, `-HAccept: x` and `--data=x`.
        let (flag, inline) =
            if let Some((f, v)) = word.split_once('=').filter(|(f, _)| f.starts_with("--")) {
                (f.to_owned(), Some(v.to_owned()))
            } else if word.len() > 2
                && word.starts_with('-')
                && !word.starts_with("--")
                && takes_value(&word[..2])
            {
                (word[..2].to_owned(), Some(word[2..].to_owned()))
            } else {
                (word.clone(), None)
            };
        if !flag.starts_with('-') || flag == "-" {
            if url.is_none() {
                url = Some(flag);
            }
            continue;
        }
        let mut value = || -> Result<String, CurlError> {
            match &inline {
                Some(v) => Ok(v.clone()),
                None => iter
                    .next()
                    .ok_or_else(|| CurlError::MissingValue(flag.clone())),
            }
        };
        match flag.as_str() {
            "-X" | "--request" => method = Some(value()?.to_uppercase()),
            "-H" | "--header" => {
                let h = value()?;
                if let Some((k, v)) = h.split_once(':') {
                    headers.push(KeyValue::new(k.trim(), v.trim()));
                }
            }
            "-d" | "--data" | "--data-ascii" | "--data-raw" | "--data-binary" => {
                let v = value()?;
                if v.starts_with('@') && flag != "--data-raw" {
                    warnings.push(format!("the body is read from the file {}; add it by hand", &v[1..]));
                } else {
                    data.push(v);
                }
            }
            "--data-urlencode" => urlencoded.push(value()?),
            "--json" => {
                json = true;
                data.push(value()?);
            }
            "-F" | "--form" | "--form-string" => {
                let v = value()?;
                let (name, rest) = v.split_once('=').unwrap_or((v.as_str(), ""));
                let mut field = MultipartField {
                    name: name.to_owned(),
                    enabled: true,
                    ..MultipartField::default()
                };
                let mut parts = rest.split(';');
                let main = parts.next().unwrap_or_default();
                if let Some(path) = main.strip_prefix('@').filter(|_| flag != "--form-string") {
                    field.kind = FieldKind::File;
                    field.files = vec![path.to_owned()];
                } else {
                    field.kind = FieldKind::Text;
                    field.value = main.to_owned();
                }
                for p in parts {
                    if let Some(t) = p.trim().strip_prefix("type=") {
                        field.content_type = t.to_owned();
                    }
                }
                form.push(field);
            }
            "-u" | "--user" => {
                let v = value()?;
                let (user, pass) = v.split_once(':').unwrap_or((v.as_str(), ""));
                let mut a = Auth::new("basic");
                a.set_field("username", user);
                a.set_field("password", pass);
                auth = a;
            }
            "--oauth2-bearer" => {
                let mut a = Auth::new("bearer");
                a.set_field("token", &value()?);
                auth = a;
            }
            "-b" | "--cookie" => {
                let v = value()?;
                if v.contains('=') {
                    headers.push(KeyValue::new("Cookie", v));
                } else {
                    warnings.push(format!("cookies are read from the file {v}; they were left out"));
                }
            }
            "-A" | "--user-agent" => headers.push(KeyValue::new("User-Agent", value()?)),
            "-e" | "--referer" => headers.push(KeyValue::new("Referer", value()?)),
            "--url" => url = Some(value()?),
            "-G" | "--get" => get = true,
            "-I" | "--head" => head = true,
            "-L" | "--location" => follow = true,
            "--max-redirs" => max_redirects = value()?.parse().ok(),
            "-m" | "--max-time" => {
                timeout = value()?.parse::<f64>().ok().map(|s| (s * 1000.0) as u64);
            }
            "-k" | "--insecure" => warnings.push(
                "the command turns off certificate checks (-k); ThunderAPI keeps them on: turn them off in Settings if you must"
                    .into(),
            ),
            "-x" | "--proxy" => {
                let v = value()?;
                warnings.push(format!("the command uses the proxy {v}; set it in Settings → Network"));
            }
            "-E" | "--cert" | "--key" | "--cacert" => {
                let v = value()?;
                warnings.push(format!("{flag} {v}: add certificates in the collection's settings"));
            }
            "--aws-sigv4" => {
                let _ = value()?;
                warnings.push("AWS Signature: fill in the authentication by hand".into());
            }
            "-T" | "--upload-file" => {
                let v = value()?;
                warnings.push(format!("the body is the file {v}; add it by hand"));
            }
            f if takes_value(f) => {
                let _ = value()?;
            }
            // Flags without a value that don't change the request: -s, -v, --compressed, -i…
            _ => {}
        }
    }
    let url = url.ok_or(CurlError::NoUrl)?;
    let mut url = if crate::prepare::has_scheme(&url) || url.starts_with("{{") {
        url
    } else {
        format!("http://{url}")
    };
    let has_header =
        |headers: &[KeyValue], n: &str| headers.iter().any(|h| h.name.eq_ignore_ascii_case(n));
    let content_type = headers
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case("content-type"))
        .map(|h| h.value.to_lowercase())
        .unwrap_or_default();
    // With -G the data goes in the query.
    let mut body = Body::None;
    if get {
        let mut extra: Vec<String> = data.clone();
        extra.extend(urlencoded.iter().map(|v| encode_data(v)));
        if !extra.is_empty() {
            let sep = if url.contains('?') { '&' } else { '?' };
            url = format!("{url}{sep}{}", extra.join("&"));
        }
    } else if !form.is_empty() {
        body = Body::Multipart(form);
    } else if !data.is_empty() || !urlencoded.is_empty() {
        let mut all = data.clone();
        all.extend(urlencoded.iter().map(|v| encode_data(v)));
        let text = all.join("&");
        let looks_json = {
            let t = text.trim_start();
            t.starts_with('{') || t.starts_with('[')
        };
        if json
            || content_type.contains("json")
            || (content_type.is_empty() && looks_json && urlencoded.is_empty())
        {
            body = Body::Json(pretty(&text));
            if json && !has_header(&headers, "accept") {
                headers.push(KeyValue::new("Accept", "application/json"));
            }
            headers.retain(|h| {
                !(h.name.eq_ignore_ascii_case("content-type")
                    && h.value.to_lowercase().starts_with("application/json"))
            });
        } else if content_type.is_empty() || content_type.contains("x-www-form-urlencoded") {
            body = Body::FormUrlEncoded(
                url::form_urlencoded::parse(text.as_bytes())
                    .map(|(k, v)| KeyValue::new(k, v))
                    .collect(),
            );
            headers.retain(|h| !h.name.eq_ignore_ascii_case("content-type"));
        } else if content_type.contains("xml") {
            body = Body::Xml(text);
        } else {
            body = Body::Text(text);
        }
    }
    let method = method.unwrap_or_else(|| {
        if head {
            "HEAD".into()
        } else if !get && !matches!(body, Body::None) {
            "POST".into()
        } else {
            "GET".into()
        }
    });
    let mut request = Request::new(name_for(&method, &url), &method, url.clone());
    request.headers = headers;
    request.body = body;
    request.auth = auth;
    request.params = query_params(&url);
    request.settings.follow_redirects = follow;
    if let Some(m) = max_redirects {
        request.settings.max_redirects = m;
    }
    if let Some(t) = timeout {
        request.settings.timeout = thunderapi_collection::Setting::Set(t);
    }
    Ok(Parsed { request, warnings })
}

fn encode_data(v: &str) -> String {
    // `name=value` encodes only the value; `=value` and `value` encode it all.
    match v.split_once('=') {
        Some((name, value)) if !name.is_empty() => format!("{name}={}", crate::auth::encode(value)),
        Some((_, value)) => crate::auth::encode(value),
        None => crate::auth::encode(v),
    }
}

fn pretty(text: &str) -> String {
    crate::pretty::json(text).unwrap_or_else(|| text.to_owned())
}

/// The query parameters of a URL, as the request's table shows them.
pub fn query_params(url: &str) -> Vec<Param> {
    let Some((_, query)) = url.split_once('?') else {
        return Vec::new();
    };
    let query = query.split('#').next().unwrap_or_default();
    query
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            let decode = |s: &str| {
                url::form_urlencoded::parse(format!("x={s}").as_bytes())
                    .next()
                    .map(|(_, v)| v.into_owned())
                    .unwrap_or_else(|| s.to_owned())
            };
            Param {
                name: decode(k),
                value: decode(v),
                kind: ParamKind::Query,
                enabled: true,
                description: String::new(),
            }
        })
        .collect()
}

fn name_for(method: &str, url: &str) -> String {
    let path = url::Url::parse(url)
        .map(|u| u.path().trim_end_matches('/').to_owned())
        .unwrap_or_default();
    let last = path
        .rsplit('/')
        .find(|s| !s.is_empty())
        .unwrap_or("request");
    format!("{method} {last}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_from_a_browser() {
        let cmd = r#"curl 'https://api.example.com/v1/users?page=2&q=a%20b' \
  -H 'accept: application/json' \
  -H 'authorization: Bearer abc' \
  --data-raw '{"name":"Ana"}' \
  --compressed -k"#;
        let p = parse(cmd).unwrap();
        let r = &p.request;
        assert_eq!(r.method, "POST");
        assert_eq!(r.url, "https://api.example.com/v1/users?page=2&q=a%20b");
        assert_eq!(r.params.len(), 2);
        assert_eq!(r.params[1].value, "a b");
        assert_eq!(r.body, Body::Json("{\n  \"name\": \"Ana\"\n}".into()));
        assert_eq!(r.headers.len(), 2);
        assert_eq!(p.warnings.len(), 1);
        assert_eq!(r.name, "POST users");
    }

    #[test]
    fn forms_users_and_windows_lines() {
        let p = parse("curl -X PUT -u ana:secret ^\n -F \"file=@photo.png;type=image/png\" -F note=hi https://x.test/up").unwrap();
        let r = &p.request;
        assert_eq!(r.method, "PUT");
        assert_eq!(r.auth.field("username"), "ana");
        let Body::Multipart(fields) = &r.body else {
            panic!("{:?}", r.body)
        };
        assert_eq!(fields[0].kind, FieldKind::File);
        assert_eq!(fields[0].files, ["photo.png"]);
        assert_eq!(fields[0].content_type, "image/png");
        assert_eq!(fields[1].value, "hi");

        let p = parse("curl -d a=1 -d b=2 http://x.test").unwrap();
        assert_eq!(
            p.request.body,
            Body::FormUrlEncoded(vec![KeyValue::new("a", "1"), KeyValue::new("b", "2")])
        );
        let p = parse("curl -G --data-urlencode 'q=a b' http://x.test/s").unwrap();
        assert_eq!(p.request.method, "GET");
        assert_eq!(p.request.url, "http://x.test/s?q=a%20b");
    }

    #[test]
    fn copied_from_chrome() {
        // "Copy as cURL (cmd)".
        let cmd = "curl ^\"https://x.test/a?b=1^&c=2^\" ^\r\n  -H ^\"accept: */*^\" ^\r\n  --data-raw ^\"^{^\\^\"name^\\^\":^\\^\"Ana^\\^\"^}^\"";
        let r = parse(cmd).unwrap().request;
        assert_eq!(r.url, "https://x.test/a?b=1&c=2");
        assert_eq!(r.headers[0].value, "*/*");
        assert_eq!(r.body, Body::Json("{\n  \"name\": \"Ana\"\n}".into()));
        // "Copy as cURL (bash)" with characters bash would change.
        let r = parse("curl http://x.test --data-raw $'hi\\u0021 \\'x\\''")
            .unwrap()
            .request;
        assert!(
            matches!(&r.body, Body::FormUrlEncoded(f) if f[0].name == "hi! 'x'"),
            "{:?}",
            r.body
        );
        // Variables are kept: the address may come from one.
        assert_eq!(parse("curl {{base}}/a").unwrap().request.url, "{{base}}/a");
    }

    #[test]
    fn nothing_is_run() {
        // Shell syntax stays text.
        let p = parse("curl 'http://x.test/$(rm -rf /)' -H \"X: `whoami`\"").unwrap();
        assert_eq!(p.request.url, "http://x.test/$(rm -rf /)");
        assert_eq!(p.request.headers[0].value, "`whoami`");
        assert_eq!(parse("wget http://x"), Err(CurlError::NotCurl));
        assert_eq!(parse("curl -H"), Err(CurlError::MissingValue("-H".into())));
        assert_eq!(parse("curl 'http://x"), Err(CurlError::Unclosed));
    }
}
