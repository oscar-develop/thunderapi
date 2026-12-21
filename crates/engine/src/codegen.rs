//! The request as code to copy: cURL, PowerShell, JavaScript `fetch`, Python `requests`, Go and
//! C#. Made from the request as it would go out, with its variables replaced.

use crate::http::{OutBody, Outgoing};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Curl,
    PowerShell,
    Fetch,
    Python,
    Go,
    CSharp,
}

impl Language {
    pub const ALL: [Language; 6] = [
        Language::Curl,
        Language::PowerShell,
        Language::Fetch,
        Language::Python,
        Language::Go,
        Language::CSharp,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Language::Curl => "cURL",
            Language::PowerShell => "PowerShell",
            Language::Fetch => "JavaScript (fetch)",
            Language::Python => "Python (requests)",
            Language::Go => "Go (net/http)",
            Language::CSharp => "C# (HttpClient)",
        }
    }

    /// For syntax highlighting.
    pub fn extension(self) -> &'static str {
        match self {
            Language::Curl => "sh",
            Language::PowerShell => "ps1",
            Language::Fetch => "js",
            Language::Python => "py",
            Language::Go => "go",
            Language::CSharp => "cs",
        }
    }
}

pub fn generate(out: &Outgoing, language: Language) -> String {
    match language {
        Language::Curl => curl(out),
        Language::PowerShell => powershell(out),
        Language::Fetch => fetch(out),
        Language::Python => python(out),
        Language::Go => go(out),
        Language::CSharp => csharp(out),
    }
}

fn body_text(out: &Outgoing) -> Option<String> {
    match &out.body {
        OutBody::Bytes(b) if !b.is_empty() => Some(String::from_utf8_lossy(b).into_owned()),
        _ => None,
    }
}

fn sh(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// A double-quoted string for JavaScript, Python, Go and C# (JSON escaping fits all of them).
fn dq(s: &str) -> String {
    serde_json::Value::String(s.to_owned()).to_string()
}

fn ps(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

pub fn curl(out: &Outgoing) -> String {
    let mut lines = vec![format!("curl --request {} {}", out.method, sh(&out.url))];
    for (k, v) in &out.headers {
        lines.push(format!("  --header {}", sh(&format!("{k}: {v}"))));
    }
    match &out.body {
        OutBody::Multipart(parts) => {
            for p in parts {
                let value = match &p.file_name {
                    Some(name) => format!("{}=@{name}", p.name),
                    None => format!("{}={}", p.name, String::from_utf8_lossy(&p.data)),
                };
                lines.push(format!("  --form {}", sh(&value)));
            }
        }
        _ => {
            if let Some(body) = body_text(out) {
                lines.push(format!("  --data-raw {}", sh(&body)));
            }
        }
    }
    if out.follow_redirects {
        lines.push("  --location".into());
    }
    lines.join(" \\\n")
}

fn powershell(out: &Outgoing) -> String {
    let mut s = String::new();
    let headers: Vec<&(String, String)> = out
        .headers
        .iter()
        .filter(|(k, _)| !k.eq_ignore_ascii_case("content-type"))
        .collect();
    if !headers.is_empty() {
        s.push_str("$headers = @{\n");
        for (k, v) in headers {
            s.push_str(&format!("    {} = {}\n", ps(k), ps(v)));
        }
        s.push_str("}\n");
    }
    let content_type = out.header("content-type");
    if let Some(body) = body_text(out) {
        s.push_str(&format!("$body = @'\n{body}\n'@\n"));
    }
    s.push_str(&format!(
        "$response = Invoke-WebRequest -Uri {} -Method {}",
        ps(&out.url),
        out.method
    ));
    if !out.headers.is_empty()
        && out
            .headers
            .iter()
            .any(|(k, _)| !k.eq_ignore_ascii_case("content-type"))
    {
        s.push_str(" -Headers $headers");
    }
    if let Some(ct) = content_type {
        s.push_str(&format!(" -ContentType {}", ps(ct)));
    }
    if body_text(out).is_some() {
        s.push_str(" -Body $body");
    }
    if let OutBody::Multipart(parts) = &out.body {
        s.push_str(" -Form @{ ");
        let fields: Vec<String> = parts
            .iter()
            .map(|p| match &p.file_name {
                Some(name) => format!("{} = Get-Item {}", ps(&p.name), ps(name)),
                None => format!(
                    "{} = {}",
                    ps(&p.name),
                    ps(&String::from_utf8_lossy(&p.data))
                ),
            })
            .collect();
        s.push_str(&fields.join("; "));
        s.push_str(" }");
    }
    if !out.follow_redirects {
        s.push_str(" -MaximumRedirection 0");
    }
    s.push_str("\n$response.Content");
    s
}

fn fetch(out: &Outgoing) -> String {
    let mut s = String::new();
    let mut options = vec![format!("  method: {}", dq(&out.method))];
    if !out.headers.is_empty() {
        let mut h = String::from("  headers: {\n");
        for (k, v) in &out.headers {
            h.push_str(&format!("    {}: {},\n", dq(k), dq(v)));
        }
        h.push_str("  }");
        options.push(h);
    }
    if let OutBody::Multipart(parts) = &out.body {
        s.push_str("const form = new FormData();\n");
        for p in parts {
            match &p.file_name {
                Some(name) => s.push_str(&format!(
                    "form.append({}, fileInput.files[0], {}); // choose the file\n",
                    dq(&p.name),
                    dq(name)
                )),
                None => s.push_str(&format!(
                    "form.append({}, {});\n",
                    dq(&p.name),
                    dq(&String::from_utf8_lossy(&p.data))
                )),
            }
        }
        options.push("  body: form".into());
    } else if let Some(body) = body_text(out) {
        options.push(format!("  body: {}", dq(&body)));
    }
    if !out.follow_redirects {
        options.push("  redirect: \"manual\"".into());
    }
    s.push_str(&format!(
        "const response = await fetch({}, {{\n{}\n}});\nconsole.log(response.status, await response.text());",
        dq(&out.url),
        options.join(",\n")
    ));
    s
}

fn python(out: &Outgoing) -> String {
    let mut s = String::from("import requests\n\n");
    s.push_str(&format!("url = {}\n", dq(&out.url)));
    if !out.headers.is_empty() {
        s.push_str("headers = {\n");
        for (k, v) in &out.headers {
            if matches!(out.body, OutBody::Multipart(_)) && k.eq_ignore_ascii_case("content-type") {
                continue;
            }
            s.push_str(&format!("    {}: {},\n", dq(k), dq(v)));
        }
        s.push_str("}\n");
    }
    let mut args = vec![dq(&out.method), "url".to_owned()];
    if !out.headers.is_empty() {
        args.push("headers=headers".into());
    }
    match &out.body {
        OutBody::Multipart(parts) => {
            s.push_str("files = {\n");
            for p in parts {
                match &p.file_name {
                    Some(name) => s.push_str(&format!(
                        "    {}: open({}, \"rb\"),\n",
                        dq(&p.name),
                        dq(name)
                    )),
                    None => s.push_str(&format!(
                        "    {}: (None, {}),\n",
                        dq(&p.name),
                        dq(&String::from_utf8_lossy(&p.data))
                    )),
                }
            }
            s.push_str("}\n");
            args.push("files=files".into());
        }
        _ => {
            if let Some(body) = body_text(out) {
                s.push_str(&format!("data = {}\n", dq(&body)));
                args.push("data=data.encode(\"utf-8\")".into());
            }
        }
    }
    if !out.follow_redirects {
        args.push("allow_redirects=False".into());
    }
    s.push_str(&format!(
        "\nresponse = requests.request({})\nprint(response.status_code, response.text)",
        args.join(", ")
    ));
    s
}

fn go(out: &Outgoing) -> String {
    let mut s = String::from("package main\n\nimport (\n\t\"fmt\"\n\t\"io\"\n\t\"net/http\"\n");
    let body = body_text(out);
    if body.is_some() {
        s.push_str("\t\"strings\"\n");
    }
    s.push_str(")\n\nfunc main() {\n");
    match &body {
        Some(b) => s.push_str(&format!(
            "\tbody := strings.NewReader({})\n\treq, err := http.NewRequest({}, {}, body)\n",
            dq(b),
            dq(&out.method),
            dq(&out.url)
        )),
        None => s.push_str(&format!(
            "\treq, err := http.NewRequest({}, {}, nil)\n",
            dq(&out.method),
            dq(&out.url)
        )),
    }
    s.push_str("\tif err != nil {\n\t\tpanic(err)\n\t}\n");
    for (k, v) in &out.headers {
        s.push_str(&format!("\treq.Header.Set({}, {})\n", dq(k), dq(v)));
    }
    if matches!(out.body, OutBody::Multipart(_)) {
        s.push_str("\t// Multipart bodies: build them with mime/multipart.\n");
    }
    s.push_str("\tres, err := http.DefaultClient.Do(req)\n\tif err != nil {\n\t\tpanic(err)\n\t}\n\tdefer res.Body.Close()\n\tdata, _ := io.ReadAll(res.Body)\n\tfmt.Println(res.Status, string(data))\n}");
    s
}

fn csharp(out: &Outgoing) -> String {
    let mut s = String::from("using var client = new HttpClient();\n");
    let method = match out.method.as_str() {
        "GET" | "POST" | "PUT" | "DELETE" | "PATCH" | "HEAD" | "OPTIONS" => {
            let m = out.method.to_lowercase();
            let mut c = m.chars();
            let first = c.next().map(|x| x.to_ascii_uppercase()).unwrap_or('G');
            format!("HttpMethod.{first}{}", c.as_str())
        }
        other => format!("new HttpMethod({})", dq(other)),
    };
    s.push_str(&format!(
        "var request = new HttpRequestMessage({method}, {});\n",
        dq(&out.url)
    ));
    let content_type = out.header("content-type").unwrap_or("text/plain");
    for (k, v) in &out.headers {
        if k.eq_ignore_ascii_case("content-type") {
            continue;
        }
        s.push_str(&format!(
            "request.Headers.TryAddWithoutValidation({}, {});\n",
            dq(k),
            dq(v)
        ));
    }
    if let Some(body) = body_text(out) {
        let media = content_type
            .split(';')
            .next()
            .unwrap_or("text/plain")
            .trim();
        s.push_str(&format!(
            "request.Content = new StringContent({}, System.Text.Encoding.UTF8, {});\n",
            dq(&body),
            dq(media)
        ));
    }
    s.push_str("var response = await client.SendAsync(request);\nConsole.WriteLine($\"{(int)response.StatusCode} {await response.Content.ReadAsStringAsync()}\");");
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::Bytes;

    fn out() -> Outgoing {
        Outgoing {
            method: "POST".into(),
            url: "https://api.test/users?x=1".into(),
            headers: vec![
                ("Content-Type".into(), "application/json".into()),
                ("X-Note".into(), "it's".into()),
            ],
            body: OutBody::Bytes(Bytes::from("{\"a\":1}")),
            follow_redirects: true,
            ..Outgoing::default()
        }
    }

    #[test]
    fn curl_round_trips() {
        let text = curl(&out());
        assert!(text.contains("--header 'X-Note: it'\\''s'"), "{text}");
        let back = crate::curl::parse(&text).unwrap().request;
        assert_eq!(back.method, "POST");
        assert_eq!(back.url, "https://api.test/users?x=1");
        assert_eq!(back.headers[0].value, "it's");
    }

    #[test]
    fn every_language_has_the_essentials() {
        for language in Language::ALL {
            let code = generate(&out(), language);
            assert!(code.contains("https://api.test/users?x=1"), "{language:?}");
            assert!(
                code.contains("POST") || code.contains("Post"),
                "{language:?}"
            );
            assert!(code.contains("X-Note"), "{language:?}");
        }
    }
}
