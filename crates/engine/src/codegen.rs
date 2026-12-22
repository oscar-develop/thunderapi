//! The request as code to copy: cURL, HTTPie, PowerShell, JavaScript `fetch`, Python `requests`,
//! Go, C#, Java, PHP and Rust. Made from the request as it would go out, with its variables replaced.

use crate::http::{OutBody, Outgoing};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Curl,
    Httpie,
    PowerShell,
    Fetch,
    Python,
    Go,
    CSharp,
    Java,
    Php,
    Rust,
}

impl Language {
    pub const ALL: [Language; 10] = [
        Language::Curl,
        Language::Httpie,
        Language::PowerShell,
        Language::Fetch,
        Language::Python,
        Language::Go,
        Language::CSharp,
        Language::Java,
        Language::Php,
        Language::Rust,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Language::Curl => "cURL",
            Language::PowerShell => "PowerShell",
            Language::Fetch => "JavaScript (fetch)",
            Language::Python => "Python (requests)",
            Language::Go => "Go (net/http)",
            Language::CSharp => "C# (HttpClient)",
            Language::Httpie => "HTTPie",
            Language::Java => "Java (HttpClient)",
            Language::Php => "PHP (cURL)",
            Language::Rust => "Rust (reqwest)",
        }
    }

    /// For syntax highlighting.
    pub fn extension(self) -> &'static str {
        match self {
            Language::Curl | Language::Httpie => "sh",
            Language::PowerShell => "ps1",
            Language::Fetch => "js",
            Language::Python => "py",
            Language::Go => "go",
            Language::CSharp => "cs",
            Language::Java => "java",
            Language::Php => "php",
            Language::Rust => "rs",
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
        Language::Httpie => httpie(out),
        Language::Java => java(out),
        Language::Php => php(out),
        Language::Rust => rust(out),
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

fn httpie(out: &Outgoing) -> String {
    let mut lines = vec![format!("http {} {}", out.method, sh(&out.url))];
    for (k, v) in &out.headers {
        // An empty value is written with a semicolon.
        lines.push(if v.is_empty() {
            format!("  {}", sh(&format!("{k};")))
        } else {
            format!("  {}", sh(&format!("{k}:{v}")))
        });
    }
    if let OutBody::Multipart(parts) = &out.body {
        lines[0] = lines[0].replacen("http ", "http --multipart ", 1);
        for p in parts {
            lines.push(match &p.file_name {
                Some(name) => format!("  {}", sh(&format!("{}@{name}", p.name))),
                None => format!(
                    "  {}",
                    sh(&format!("{}={}", p.name, String::from_utf8_lossy(&p.data)))
                ),
            });
        }
    } else if let Some(body) = body_text(out) {
        lines.push(format!("  --raw {}", sh(&body)));
    }
    if out.follow_redirects {
        lines.push("  --follow".into());
    }
    lines.join(" \\\n")
}

fn java(out: &Outgoing) -> String {
    let mut s = String::from(
        "import java.net.URI;\nimport java.net.http.HttpClient;\nimport java.net.http.HttpRequest;\nimport java.net.http.HttpResponse;\n\n",
    );
    let policy = if out.follow_redirects {
        "NORMAL"
    } else {
        "NEVER"
    };
    s.push_str(&format!(
        "HttpClient client = HttpClient.newBuilder().followRedirects(HttpClient.Redirect.{policy}).build();\n"
    ));
    let body = match (&out.body, body_text(out)) {
        (OutBody::Multipart(_), _) => {
            s.push_str("// Multipart bodies: HttpClient has no builder for them; add a library.\n");
            "HttpRequest.BodyPublishers.noBody()".to_owned()
        }
        (_, Some(body)) => format!("HttpRequest.BodyPublishers.ofString({})", dq(&body)),
        _ => "HttpRequest.BodyPublishers.noBody()".to_owned(),
    };
    s.push_str(&format!(
        "HttpRequest request = HttpRequest.newBuilder(URI.create({}))\n    .method({}, {body})\n",
        dq(&out.url),
        dq(&out.method)
    ));
    for (k, v) in &out.headers {
        s.push_str(&format!("    .header({}, {})\n", dq(k), dq(v)));
    }
    s.push_str("    .build();\nHttpResponse<String> response = client.send(request, HttpResponse.BodyHandlers.ofString());\nSystem.out.println(response.statusCode() + \" \" + response.body());");
    s
}

fn php(out: &Outgoing) -> String {
    // Single quotes: nothing inside is a variable.
    let q = |s: &str| format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"));
    let mut s = format!("<?php\n\n$curl = curl_init({});\n", q(&out.url));
    s.push_str("curl_setopt_array($curl, [\n    CURLOPT_RETURNTRANSFER => true,\n");
    s.push_str(&format!(
        "    CURLOPT_CUSTOMREQUEST => {},\n",
        q(&out.method)
    ));
    if out.follow_redirects {
        s.push_str("    CURLOPT_FOLLOWLOCATION => true,\n");
    }
    if !out.headers.is_empty() {
        s.push_str("    CURLOPT_HTTPHEADER => [\n");
        for (k, v) in &out.headers {
            s.push_str(&format!("        {},\n", q(&format!("{k}: {v}"))));
        }
        s.push_str("    ],\n");
    }
    if let OutBody::Multipart(parts) = &out.body {
        s.push_str("    CURLOPT_POSTFIELDS => [\n");
        for p in parts {
            let value = match &p.file_name {
                Some(name) => format!("new CURLFile({})", q(name)),
                None => q(&String::from_utf8_lossy(&p.data)),
            };
            s.push_str(&format!("        {} => {value},\n", q(&p.name)));
        }
        s.push_str("    ],\n");
    } else if let Some(body) = body_text(out) {
        s.push_str(&format!("    CURLOPT_POSTFIELDS => {},\n", q(&body)));
    }
    s.push_str("]);\n\n$body = curl_exec($curl);\necho curl_getinfo($curl, CURLINFO_HTTP_CODE), ' ', $body;\ncurl_close($curl);");
    s
}

fn rust(out: &Outgoing) -> String {
    let method = match out.method.as_str() {
        "GET" | "POST" | "PUT" | "DELETE" | "PATCH" | "HEAD" | "OPTIONS" => {
            format!("reqwest::Method::{}", out.method)
        }
        other => format!("{other:?}.parse()?"),
    };
    let mut s = String::from(
        "#[tokio::main]\nasync fn main() -> Result<(), Box<dyn std::error::Error>> {\n",
    );
    if out.follow_redirects {
        s.push_str("    let client = reqwest::Client::new();\n");
    } else {
        s.push_str("    let client = reqwest::Client::builder()\n        .redirect(reqwest::redirect::Policy::none())\n        .build()?;\n");
    }
    if let OutBody::Multipart(parts) = &out.body {
        s.push_str("    let form = reqwest::multipart::Form::new()");
        for p in parts {
            s.push_str(&match &p.file_name {
                Some(name) => format!("\n        .file({:?}, {name:?})\n        .await?", p.name),
                None => format!(
                    "\n        .text({:?}, {:?})",
                    p.name,
                    String::from_utf8_lossy(&p.data)
                ),
            });
        }
        s.push_str(";\n");
    }
    s.push_str(&format!(
        "    let response = client\n        .request({method}, {:?})\n",
        out.url
    ));
    for (k, v) in &out.headers {
        s.push_str(&format!("        .header({k:?}, {v:?})\n"));
    }
    if matches!(out.body, OutBody::Multipart(_)) {
        s.push_str("        .multipart(form)\n");
    } else if let Some(body) = body_text(out) {
        s.push_str(&format!("        .body({body:?})\n"));
    }
    s.push_str("        .send()\n        .await?;\n    println!(\"{} {}\", response.status(), response.text().await?);\n    Ok(())\n}");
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
