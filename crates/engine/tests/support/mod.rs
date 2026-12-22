//! A small HTTP server on 127.0.0.1 for the tests: no network outside this computer.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use md5::Digest;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

pub struct Server {
    pub base: String,
}

struct Req {
    method: String,
    path: String,
    query: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Req {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

async fn read_request(stream: &mut tokio::net::TcpStream) -> Option<Req> {
    let mut data = Vec::new();
    let mut buf = [0u8; 8192];
    let head_end = loop {
        let n = stream.read(&mut buf).await.ok()?;
        if n == 0 {
            return None;
        }
        data.extend_from_slice(&buf[..n]);
        if let Some(p) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break p;
        }
    };
    let head = String::from_utf8_lossy(&data[..head_end]).into_owned();
    let mut lines = head.lines();
    let first = lines.next()?;
    let mut parts = first.split_whitespace();
    let method = parts.next()?.to_owned();
    let target = parts.next()?.to_owned();
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
        .collect();
    let len: usize = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0);
    let mut body = data[head_end + 4..].to_vec();
    while body.len() < len {
        let n = stream.read(&mut buf).await.ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&buf[..n]);
    }
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_owned(), q.to_owned()),
        None => (target, String::new()),
    };
    Some(Req {
        method,
        path,
        query,
        headers,
        body,
    })
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn reply(status: u16, headers: &[(&str, String)], body: &str) -> String {
    let mut out = format!(
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    out.push_str("\r\n");
    out.push_str(body);
    out
}

fn route(r: &Req) -> String {
    let json = [("Content-Type", "application/json".to_owned())];
    match r.path.as_str() {
        "/echo" => {
            let headers: serde_json::Map<String, serde_json::Value> = r
                .headers
                .iter()
                .map(|(k, v)| (k.to_lowercase(), serde_json::Value::String(v.clone())))
                .collect();
            let body = serde_json::json!({
                "method": r.method,
                "query": r.query,
                "headers": headers,
                "body": String::from_utf8_lossy(&r.body),
            });
            reply(200, &json, &body.to_string())
        }
        "/redirect" => reply(302, &[("Location", "/echo?from=redirect".into())], ""),
        "/set-303" => reply(303, &[("Location", "/echo".into())], ""),
        p if p.starts_with("/to/") => {
            // Another port of this computer is another origin.
            reply(
                302,
                &[("Location", format!("http://127.0.0.1:{}/echo", &p[4..]))],
                "",
            )
        }
        "/cookie" => reply(200, &[("Set-Cookie", "sid=abc123; Path=/".into())], "{}"),
        "/token" => {
            let body = String::from_utf8_lossy(&r.body).into_owned();
            if body.contains("grant_type=client_credentials")
                && r.header("authorization") == Some("Basic aWQ6c2VjcmV0")
            {
                reply(
                    200,
                    &json,
                    r#"{"access_token":"tok123","token_type":"Bearer","expires_in":3600}"#,
                )
            } else {
                reply(401, &json, r#"{"error":"invalid_client"}"#)
            }
        }
        "/digest" => {
            let challenge = "Digest realm=\"test\", nonce=\"abc\", qop=\"auth\"";
            let Some(auth) = r
                .header("authorization")
                .filter(|a| a.starts_with("Digest"))
            else {
                return reply(401, &[("WWW-Authenticate", challenge.into())], "");
            };
            let get = |k: &str| {
                auth.split(&[',', ' '][..])
                    .find_map(|p| p.trim().strip_prefix(&format!("{k}=")))
                    .map(|v| v.trim_matches('"').to_owned())
                    .unwrap_or_default()
            };
            let ha1 = hex(&md5::Md5::digest(b"user:test:pass"));
            let ha2 = hex(&md5::Md5::digest(
                format!("{}:{}", r.method, get("uri")).as_bytes(),
            ));
            let expected = hex(&md5::Md5::digest(
                format!("{ha1}:abc:{}:{}:auth:{ha2}", get("nc"), get("cnonce")).as_bytes(),
            ));
            if get("response") == expected {
                reply(200, &json, r#"{"ok":true}"#)
            } else {
                reply(401, &[("WWW-Authenticate", challenge.into())], "")
            }
        }
        p if p.starts_with("/status/") => {
            let code: u16 = p[8..].parse().unwrap_or(500);
            reply(code, &json, &format!("{{\"status\":{code}}}"))
        }
        _ => reply(404, &[], "not found"),
    }
}

/// Server-sent events that never end on their own.
async fn events(stream: &mut tokio::net::TcpStream) {
    let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
    let _ = stream.write_all(head.as_bytes()).await;
    for i in 0..200 {
        let text = format!("event: tick\nid: {i}\ndata: {{\"n\":{i}}}\n\n");
        if stream.write_all(text.as_bytes()).await.is_err() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Says back what it is told; "bye" closes.
async fn websocket(mut stream: tokio::net::TcpStream, r: &Req) {
    use base64::Engine;
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    use tokio_tungstenite::tungstenite::protocol::Role;
    let key = r.header("sec-websocket-key").unwrap_or_default();
    let mut sha = sha1::Sha1::new();
    sha.update(format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11"));
    let accept = base64::engine::general_purpose::STANDARD.encode(sha.finalize());
    let head = format!(
        "HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
    );
    stream.write_all(head.as_bytes()).await.unwrap();
    let auth = r.header("authorization").unwrap_or_default().to_owned();
    let mut ws =
        tokio_tungstenite::WebSocketStream::from_raw_socket(stream, Role::Server, None).await;
    let _ = ws.send(Message::text(format!("hello {auth}"))).await;
    while let Some(Ok(m)) = ws.next().await {
        match m {
            Message::Text(t) if t.as_str() == "bye" => {
                let _ = ws.close(None).await;
            }
            Message::Text(t) => {
                let _ = ws.send(Message::text(format!("echo {t}"))).await;
            }
            _ => {}
        }
    }
}

pub async fn start() -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                if let Some(r) = read_request(&mut stream).await {
                    if r.path == "/events" {
                        events(&mut stream).await;
                        return;
                    }
                    if r.path == "/ws" {
                        websocket(stream, &r).await;
                        return;
                    }
                    if r.path == "/slow" {
                        tokio::time::sleep(Duration::from_secs(3)).await;
                    }
                    let text = route(&r);
                    let _ = stream.write_all(text.as_bytes()).await;
                    let _ = stream.shutdown().await;
                }
            });
        }
    });
    Server {
        base: format!("http://127.0.0.1:{port}"),
    }
}
