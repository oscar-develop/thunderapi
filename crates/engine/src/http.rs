//! Sending a request and reading its response.
//!
//! One `reqwest` client per configuration (TLS, proxy, certificates) is kept and reused, so
//! connections are pooled. Redirects are followed here, hop by hop, to show each one, to honour
//! the limit of the request and to drop `Authorization` when the host changes. Cookies are kept
//! per collection in a jar of our own, which the interface can show and clear.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use futures_util::StreamExt;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use tokio_util::sync::CancellationToken;
use url::Url;

/// The body of a request ready to send.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum OutBody {
    #[default]
    Empty,
    Bytes(Bytes),
    Multipart(Vec<Part>),
}

impl OutBody {
    pub fn len(&self) -> usize {
        match self {
            OutBody::Empty => 0,
            OutBody::Bytes(b) => b.len(),
            OutBody::Multipart(parts) => parts.iter().map(|p| p.data.len()).sum(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub name: String,
    pub data: Bytes,
    pub file_name: Option<String>,
    pub content_type: Option<String>,
}

/// A request after variables, scripts and authentication: exactly what goes out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outgoing {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: OutBody,
    pub timeout: Option<Duration>,
    pub follow_redirects: bool,
    pub max_redirects: u32,
    /// Keep `Authorization` when a redirect goes to another host.
    pub forward_auth: bool,
    /// Headers the authentication added (an API key, a signature): they stay with the server
    /// they are for when `forward_auth` is off.
    pub credentials: Vec<String>,
}

impl Outgoing {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .rev()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn set_header(&mut self, name: &str, value: impl Into<String>) {
        self.headers.retain(|(k, _)| !k.eq_ignore_ascii_case(name));
        self.headers.push((name.to_owned(), value.into()));
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Redirect {
    pub status: u16,
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Response {
    pub status: u16,
    pub status_text: String,
    pub version: String,
    pub headers: Vec<(String, String)>,
    pub body: Bytes,
    /// The body was longer than the limit and was cut.
    pub truncated: bool,
    /// Time from sending to the end of the body.
    pub time: Duration,
    /// Time until the headers arrived.
    pub ttfb: Duration,
    pub url: String,
    pub redirects: Vec<Redirect>,
    pub remote: Option<String>,
    /// A stream (server-sent events) the user stopped: what had arrived is here.
    pub stopped: bool,
}

/// The parts of a request seen while it is still being answered.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    /// `0` until the headers arrive.
    pub status: u16,
    pub status_text: String,
    pub content_type: String,
    pub received: usize,
    /// From `Content-Length`, if the server says it.
    pub total: Option<u64>,
    /// The body so far, only for streams.
    pub stream: Vec<u8>,
}

/// Shared with the window, which looks at it while the request runs.
pub type Live = Arc<Mutex<Progress>>;

/// Server-sent events and other bodies that have no end of their own.
pub fn is_stream(content_type: &str) -> bool {
    let ct = content_type.to_ascii_lowercase();
    ["text/event-stream", "ndjson", "jsonl", "stream+json"]
        .iter()
        .any(|s| ct.contains(s))
}

/// One server-sent event.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SseEvent {
    pub event: String,
    pub id: String,
    pub data: String,
}

/// The events of a `text/event-stream` body, in order. One not finished yet is left out unless
/// `ended`.
pub fn sse_events(text: &str, ended: bool) -> Vec<SseEvent> {
    let mut out = Vec::new();
    let mut current = SseEvent::default();
    let mut any = false;
    let mut data: Vec<&str> = Vec::new();
    let text = text.trim_start_matches('\u{feff}');
    for line in text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)) {
        if line.is_empty() {
            if any {
                current.data = std::mem::take(&mut data).join("\n");
                out.push(std::mem::take(&mut current));
                any = false;
            }
            continue;
        }
        if line.starts_with(':') {
            continue;
        }
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "event" => value.clone_into(&mut current.event),
            "id" => value.clone_into(&mut current.id),
            "data" => data.push(value),
            _ => continue,
        }
        any = true;
    }
    if any && ended {
        current.data = data.join("\n");
        out.push(current);
    }
    out
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn content_type(&self) -> String {
        self.header("content-type")
            .unwrap_or_default()
            .to_lowercase()
    }

    /// The body as text, in the charset of `Content-Type` (UTF-8 by default).
    pub fn text(&self) -> String {
        decode(&self.body, &self.content_type())
    }

    /// The body as JSON, if it is.
    pub fn json(&self) -> Option<serde_json::Value> {
        serde_json::from_slice(&self.body)
            .or_else(|_| serde_json::from_str(self.text().trim_start_matches('\u{feff}')))
            .ok()
    }

    /// Whether the body is something other than text (a picture, a PDF, a ZIP…).
    pub fn is_binary(&self) -> bool {
        let ct = self.content_type();
        if ct.starts_with("text/") || ct.contains("charset") {
            return false;
        }
        let head = &self.body[..self.body.len().min(4096)];
        if head.starts_with(&[0xff, 0xfe]) || head.starts_with(&[0xfe, 0xff]) {
            return false;
        }
        head.contains(&0)
            || (std::str::from_utf8(head).is_err_and(|e| e.error_len().is_some())
                && !["json", "xml", "javascript", "urlencoded"]
                    .iter()
                    .any(|t| ct.contains(t)))
    }
}

/// Bytes as text: a byte order mark says the charset, then `Content-Type`, then UTF-8.
fn decode(body: &[u8], content_type: &str) -> String {
    let charset = content_type
        .split(';')
        .filter_map(|p| p.trim().strip_prefix("charset="))
        .map(|c| c.trim_matches(['"', '\'', ' ']))
        .next()
        .and_then(|c| encoding_rs::Encoding::for_label(c.as_bytes()));
    let encoding = charset.unwrap_or(encoding_rs::UTF_8);
    encoding.decode(body).0.into_owned()
}

/// Parses the address of a request. A variable without a value in the host is named: the parser
/// takes the braces and the failure would come later, saying nothing about the variable.
fn parse_url(text: &str) -> Result<Url, HttpError> {
    let host = text.split_once("://").map_or(text, |(_, rest)| rest);
    let host = host.split(['/', '?', '#']).next().unwrap_or_default();
    if let Some(name) = host
        .split_once("{{")
        .and_then(|(_, rest)| rest.split_once("}}"))
        .map(|(name, _)| name.trim())
    {
        return Err(HttpError::Url(format!(
            "the variable {name} has no value (is the right environment chosen?)"
        )));
    }
    Url::parse(text).map_err(|e| HttpError::Url(format!("{text}: {e}")))
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum HttpError {
    #[error("invalid URL: {0}")]
    Url(String),
    #[error("{0}")]
    Header(String),
    #[error("could not resolve the host: {0}")]
    Dns(String),
    #[error("could not connect: {0}")]
    Connect(String),
    #[error("TLS: {0}")]
    Tls(String),
    #[error("no answer within {0} ms")]
    Timeout(u128),
    #[error("cancelled")]
    Cancelled,
    #[error("more than {0} redirects")]
    TooManyRedirects(u32),
    #[error("{0}")]
    Other(String),
}

/// How to connect: everything that needs a client of its own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ClientConfig {
    pub verify_tls: bool,
    /// `http://host:port`, `socks5://…`; empty, none.
    pub proxy: String,
    pub proxy_user: String,
    pub proxy_password: String,
    /// Hosts that skip the proxy, separated by commas.
    pub no_proxy: String,
    /// Use the `HTTP_PROXY` variables of the system when there is no proxy of our own.
    pub system_proxy: bool,
    pub ca_files: Vec<PathBuf>,
    pub keep_default_ca: bool,
    /// A client certificate: PEM files of the certificate and the key, or a PKCS#12 file.
    pub client_cert: Option<ClientCert>,
    /// Never HTTP/2: a WebSocket starts on an HTTP/1.1 connection.
    pub http1_only: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ClientCert {
    Pem { cert: PathBuf, key: PathBuf },
    Pkcs12 { file: PathBuf, passphrase: String },
}

/// The clients made so far, one per configuration.
#[derive(Default)]
pub struct Clients {
    cache: Mutex<HashMap<ClientConfig, reqwest::Client>>,
}

impl Clients {
    pub fn get(&self, config: &ClientConfig) -> Result<reqwest::Client, HttpError> {
        if let Ok(cache) = self.cache.lock()
            && let Some(client) = cache.get(config)
        {
            return Ok(client.clone());
        }
        let client = build(config)?;
        if let Ok(mut cache) = self.cache.lock() {
            cache.insert(config.clone(), client.clone());
        }
        Ok(client)
    }
}

fn build(config: &ClientConfig) -> Result<reqwest::Client, HttpError> {
    let mut builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(30))
        .pool_idle_timeout(Duration::from_secs(90))
        .tls_danger_accept_invalid_certs(!config.verify_tls)
        .user_agent(concat!("ThunderAPI/", env!("CARGO_PKG_VERSION")));
    if config.http1_only {
        builder = builder.http1_only();
    }
    if !config.proxy.trim().is_empty() {
        let mut proxy = reqwest::Proxy::all(config.proxy.trim())
            .map_err(|e| HttpError::Other(format!("proxy: {e}")))?;
        if !config.proxy_user.is_empty() {
            proxy = proxy.basic_auth(&config.proxy_user, &config.proxy_password);
        }
        if !config.no_proxy.trim().is_empty() {
            proxy = proxy.no_proxy(reqwest::NoProxy::from_string(&config.no_proxy));
        }
        builder = builder.proxy(proxy);
    } else if !config.system_proxy {
        builder = builder.no_proxy();
    }
    let mut extra = Vec::new();
    for file in &config.ca_files {
        let pem =
            std::fs::read(file).map_err(|e| HttpError::Tls(format!("{}: {e}", file.display())))?;
        let certs = reqwest::Certificate::from_pem_bundle(&pem)
            .map_err(|e| HttpError::Tls(format!("{}: {e}", file.display())))?;
        extra.extend(certs);
    }
    if !extra.is_empty() {
        builder = if config.keep_default_ca {
            builder.tls_certs_merge(extra)
        } else {
            builder.tls_certs_only(extra)
        };
    }
    match &config.client_cert {
        Some(ClientCert::Pem { cert, key }) => {
            let mut pem = std::fs::read(cert)
                .map_err(|e| HttpError::Tls(format!("{}: {e}", cert.display())))?;
            pem.push(b'\n');
            pem.extend(
                std::fs::read(key)
                    .map_err(|e| HttpError::Tls(format!("{}: {e}", key.display())))?,
            );
            let identity = reqwest::Identity::from_pem(&pem)
                .map_err(|e| HttpError::Tls(format!("client certificate: {e}")))?;
            builder = builder.identity(identity);
        }
        Some(ClientCert::Pkcs12 { file, .. }) => {
            return Err(HttpError::Tls(format!(
                "{}: PKCS#12 certificates are not supported yet; convert it to PEM",
                file.display()
            )));
        }
        None => {}
    }
    builder
        .build()
        .map_err(|e| HttpError::Other(format!("the HTTP client could not start: {e}")))
}

/// Cookies of a collection.
pub type Jar = Arc<Mutex<cookie_store::CookieStore>>;

pub fn new_jar() -> Jar {
    Arc::new(Mutex::new(cookie_store::CookieStore::default()))
}

/// What a response may be at most.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_body: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_body: 64 * 1024 * 1024,
        }
    }
}

pub(crate) fn reason(status: u16) -> String {
    reqwest::StatusCode::from_u16(status)
        .ok()
        .and_then(|s| s.canonical_reason())
        .unwrap_or_default()
        .to_owned()
}

fn classify(e: &reqwest::Error, timeout: Option<Duration>) -> HttpError {
    let mut text = e.to_string();
    let mut source: Option<&dyn std::error::Error> = std::error::Error::source(e);
    while let Some(s) = source {
        text = format!("{text}: {s}");
        source = s.source();
    }
    let lower = text.to_lowercase();
    if e.is_timeout() {
        HttpError::Timeout(timeout.map_or(0, |t| t.as_millis()))
    } else if lower.contains("dns") || lower.contains("resolve") || lower.contains("no such host") {
        HttpError::Dns(text)
    } else if lower.contains("certificate") || lower.contains("tls") || lower.contains("handshake")
    {
        HttpError::Tls(text)
    } else if e.is_connect() {
        HttpError::Connect(text)
    } else if e.is_builder() {
        HttpError::Url(text)
    } else {
        HttpError::Other(text)
    }
}

fn header_map(headers: &[(String, String)]) -> Result<HeaderMap, HttpError> {
    let mut map = HeaderMap::new();
    for (k, v) in headers {
        if k.trim().is_empty() {
            continue;
        }
        let name = HeaderName::from_bytes(k.trim().as_bytes())
            .map_err(|_| HttpError::Header(format!("invalid header name: {k}")))?;
        let value = HeaderValue::from_str(v)
            .map_err(|_| HttpError::Header(format!("invalid value for header {k}")))?;
        map.append(name, value);
    }
    Ok(map)
}

fn form(parts: &[Part]) -> Result<reqwest::multipart::Form, HttpError> {
    let mut form = reqwest::multipart::Form::new();
    for p in parts {
        let mut part = reqwest::multipart::Part::bytes(p.data.to_vec());
        if let Some(name) = &p.file_name {
            part = part.file_name(name.clone());
        }
        if let Some(ct) = &p.content_type {
            part = part
                .mime_str(ct)
                .map_err(|_| HttpError::Header(format!("invalid content type: {ct}")))?;
        }
        form = form.part(p.name.clone(), part);
    }
    Ok(form)
}

/// The cookies kept for `url`, unless the request has its own.
fn add_cookies(map: &mut HeaderMap, jar: Option<&Jar>, url: &Url) {
    if let Some(jar) = jar
        && !map.contains_key(reqwest::header::COOKIE)
        && let Ok(store) = jar.lock()
    {
        let cookies: Vec<String> = store
            .get_request_values(url)
            .map(|(n, v)| format!("{n}={v}"))
            .collect();
        if !cookies.is_empty()
            && let Ok(value) = HeaderValue::from_str(&cookies.join("; "))
        {
            map.insert(reqwest::header::COOKIE, value);
        }
    }
}

/// Headers as text; bytes that are not UTF-8 are replaced.
pub(crate) fn header_list(map: &HeaderMap) -> Vec<(String, String)> {
    map.iter()
        .map(|(k, v)| {
            (
                k.as_str().to_owned(),
                String::from_utf8_lossy(v.as_bytes()).into_owned(),
            )
        })
        .collect()
}

/// Sends a request that asks to change the protocol and gives the answer untouched.
pub(crate) async fn upgrade(
    client: &reqwest::Client,
    out: &Outgoing,
    jar: Option<&Jar>,
) -> Result<reqwest::Response, HttpError> {
    let url = parse_url(&out.url)?;
    let mut map = header_map(&out.headers)?;
    add_cookies(&mut map, jar, &url);
    client
        .get(url)
        .headers(map)
        .send()
        .await
        .map_err(|e| classify(&e, out.timeout))
}

/// Same scheme, host and port: credentials may follow a redirect there.
fn same_origin(a: &Url, b: &Url) -> bool {
    a.scheme() == b.scheme()
        && a.host_str() == b.host_str()
        && a.port_or_known_default() == b.port_or_known_default()
}

/// Sends the request, following redirects if asked, and reads the body up to the limit.
pub async fn send(
    client: &reqwest::Client,
    out: &Outgoing,
    jar: Option<&Jar>,
    limits: Limits,
    cancel: &CancellationToken,
) -> Result<Response, HttpError> {
    send_live(client, out, jar, limits, cancel, None).await
}

/// [`send`], telling `live` how it goes. A stream that is cancelled gives what arrived, and the
/// time limit stops counting for it once it starts.
pub async fn send_live(
    client: &reqwest::Client,
    out: &Outgoing,
    jar: Option<&Jar>,
    limits: Limits,
    cancel: &CancellationToken,
    live: Option<&Live>,
) -> Result<Response, HttpError> {
    let started = Instant::now();
    let deadline = out
        .timeout
        .filter(|t| !t.is_zero())
        .map(|t| tokio::time::Instant::now() + t);
    let stop = Stop {
        cancel,
        deadline,
        limit: out.timeout.unwrap_or_default(),
    };
    send_inner(client, out, jar, limits, started, &stop, live).await
}

/// What ends a request before its time.
struct Stop<'a> {
    cancel: &'a CancellationToken,
    deadline: Option<tokio::time::Instant>,
    limit: Duration,
}

impl Stop<'_> {
    async fn reached(&self) -> HttpError {
        let time = async {
            match self.deadline {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = time => HttpError::Timeout(self.limit.as_millis()),
            () = self.cancel.cancelled() => HttpError::Cancelled,
        }
    }
}

async fn send_inner(
    client: &reqwest::Client,
    out: &Outgoing,
    jar: Option<&Jar>,
    limits: Limits,
    started: Instant,
    stop: &Stop<'_>,
    live: Option<&Live>,
) -> Result<Response, HttpError> {
    let mut url = parse_url(&out.url)?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(HttpError::Url(format!(
            "only http and https, not {}",
            url.scheme()
        )));
    }
    let mut method = reqwest::Method::from_bytes(out.method.trim().to_uppercase().as_bytes())
        .map_err(|_| HttpError::Other(format!("invalid method: {}", out.method)))?;
    let mut headers = out.headers.clone();
    let mut body = out.body.clone();
    let mut redirects = Vec::new();
    let first = url.clone();
    loop {
        let mut map = header_map(&headers)?;
        add_cookies(&mut map, jar, &url);
        let mut request = client.request(method.clone(), url.clone()).headers(map);
        request = match &body {
            OutBody::Empty => request,
            OutBody::Bytes(b) => request.body(b.clone()),
            OutBody::Multipart(parts) => request.multipart(form(parts)?),
        };
        let response = tokio::select! {
            r = request.send() => r.map_err(|e| classify(&e, out.timeout))?,
            e = stop.reached() => return Err(e),
        };
        let ttfb = started.elapsed();
        let status = response.status().as_u16();
        if let Some(jar) = jar
            && let Ok(mut store) = jar.lock()
        {
            for value in response.headers().get_all(reqwest::header::SET_COOKIE) {
                if let Ok(text) = value.to_str() {
                    let _ = store.parse(text, &url);
                }
            }
        }
        let location = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        if out.follow_redirects
            && matches!(status, 301 | 302 | 303 | 307 | 308)
            && let Some(location) = location
        {
            if redirects.len() as u32 >= out.max_redirects {
                return Err(HttpError::TooManyRedirects(out.max_redirects));
            }
            let next = url
                .join(&location)
                .map_err(|e| HttpError::Url(format!("{location}: {e}")))?;
            redirects.push(Redirect {
                status,
                from: url.to_string(),
                to: next.to_string(),
            });
            // 303 always, and 301/302 after a POST, go on as GET without a body (as browsers).
            if (status == 303 && method != reqwest::Method::HEAD)
                || ((status == 301 || status == 302) && method == reqwest::Method::POST)
            {
                method = reqwest::Method::GET;
                body = OutBody::Empty;
                headers.retain(|(k, _)| {
                    !k.eq_ignore_ascii_case("content-type")
                        && !k.eq_ignore_ascii_case("content-length")
                });
            }
            if !same_origin(&first, &next) {
                if !out.forward_auth {
                    headers.retain(|(k, _)| {
                        !k.eq_ignore_ascii_case("authorization")
                            && !out.credentials.iter().any(|c| c.eq_ignore_ascii_case(k))
                    });
                }
                // Cookies written by hand belong to the server they were written for.
                headers.retain(|(k, _)| !k.eq_ignore_ascii_case("cookie"));
            }
            url = next;
            continue;
        }
        let version = format!("{:?}", response.version()).replace("HTTP/", "HTTP/");
        let remote = response.remote_addr().map(|a| a.to_string());
        let response_headers: Vec<(String, String)> = response
            .headers()
            .iter()
            .map(|(k, v)| {
                (
                    k.as_str().to_owned(),
                    String::from_utf8_lossy(v.as_bytes()).into_owned(),
                )
            })
            .collect();
        let final_url = response.url().to_string();
        let content_type = response_headers
            .iter()
            .find(|(k, _)| k == "content-type")
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        let streaming = is_stream(&content_type);
        if let Some(mut p) = live.and_then(|l| l.lock().ok()) {
            *p = Progress {
                status,
                status_text: reason(status),
                content_type,
                received: 0,
                total: response.content_length(),
                stream: Vec::new(),
            };
        }
        let mut stream = response.bytes_stream();
        let mut data: Vec<u8> = Vec::new();
        let mut truncated = false;
        let mut stopped = false;
        let only_cancel = Stop {
            cancel: stop.cancel,
            deadline: None,
            limit: stop.limit,
        };
        let stop = if streaming { &only_cancel } else { stop };
        loop {
            let chunk = tokio::select! {
                c = stream.next() => match c {
                    Some(c) => c.map_err(|e| classify(&e, out.timeout))?,
                    None => break,
                },
                e = stop.reached() => {
                    if streaming {
                        stopped = true;
                        break;
                    }
                    return Err(e);
                }
            };
            if let Some(mut p) = live.and_then(|l| l.lock().ok()) {
                p.received += chunk.len();
                if streaming && p.stream.len() < limits.max_body {
                    p.stream.extend_from_slice(&chunk);
                }
            }
            let room = limits.max_body.saturating_sub(data.len());
            if chunk.len() > room {
                data.extend_from_slice(&chunk[..room]);
                truncated = true;
                break;
            }
            data.extend_from_slice(&chunk);
        }
        return Ok(Response {
            status,
            status_text: reason(status),
            version,
            headers: response_headers,
            body: Bytes::from(data),
            truncated,
            time: started.elapsed(),
            ttfb,
            url: final_url,
            redirects,
            remote,
            stopped,
        });
    }
}

/// The cookies of a jar, to show them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CookieRow {
    pub domain: String,
    pub path: String,
    pub name: String,
    pub value: String,
    pub expires: String,
    pub secure: bool,
    pub http_only: bool,
}

pub fn cookies(jar: &Jar) -> Vec<CookieRow> {
    let Ok(store) = jar.lock() else {
        return Vec::new();
    };
    let mut rows: Vec<CookieRow> = store
        .iter_unexpired()
        .map(|c| CookieRow {
            domain: c.domain().unwrap_or_default().to_owned(),
            path: c.path().unwrap_or("/").to_owned(),
            name: c.name().to_owned(),
            value: c.value().to_owned(),
            expires: c
                .expires_datetime()
                .map(|t| t.to_string())
                .unwrap_or_else(|| "session".into()),
            secure: c.secure().unwrap_or(false),
            http_only: c.http_only().unwrap_or(false),
        })
        .collect();
    rows.sort_by(|a, b| (&a.domain, &a.name).cmp(&(&b.domain, &b.name)));
    rows
}

/// Parses the `Set-Cookie` headers of a response, to show them under the response.
pub fn response_cookies(response: &Response) -> Vec<(String, String, String)> {
    response
        .headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie"))
        .map(|(_, v)| {
            let mut parts = v.split(';');
            let pair = parts.next().unwrap_or_default();
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            let attrs: Vec<&str> = parts.map(str::trim).collect();
            (
                name.trim().to_owned(),
                value.trim().to_owned(),
                attrs.join("; "),
            )
        })
        .collect()
}

pub fn remove_cookie(jar: &Jar, row: &CookieRow) {
    if let Ok(mut store) = jar.lock() {
        store.remove(&row.domain, &row.path, &row.name);
    }
}

pub fn clear_cookies(jar: &Jar, domain: Option<&str>) {
    if let Ok(mut store) = jar.lock() {
        match domain {
            None => store.clear(),
            Some(d) => {
                let keys: Vec<(String, String, String)> = store
                    .iter_any()
                    .filter(|c| c.domain() == Some(d))
                    .map(|c| {
                        (
                            c.domain().unwrap_or_default().to_owned(),
                            c.path().unwrap_or("/").to_owned(),
                            c.name().to_owned(),
                        )
                    })
                    .collect();
                for (domain, path, name) in keys {
                    store.remove(&domain, &path, &name);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_variable_without_value_in_the_host_is_named() {
        let error = parse_url("http://{{baseUrl}}/get?a={{b}}").map_err(|e| e.to_string());
        assert!(error.is_err_and(|e| e.contains("the variable baseUrl has no value")));
        assert!(parse_url("https://example.com/{{id}}?q={{q}}").is_ok());
    }

    #[test]
    fn set_cookie_headers_are_split() {
        let r = Response {
            headers: vec![("Set-Cookie".into(), "sid=abc; Path=/; HttpOnly".into())],
            ..Response::default()
        };
        assert_eq!(
            response_cookies(&r),
            [("sid".into(), "abc".into(), "Path=/; HttpOnly".into())]
        );
    }

    #[test]
    fn text_follows_the_charset() {
        let r = |ct: &str, body: &[u8]| Response {
            headers: vec![("content-type".into(), ct.into())],
            body: Bytes::copy_from_slice(body),
            ..Response::default()
        };
        let latin = r("text/plain; charset=ISO-8859-1", b"ma\xf1ana");
        assert_eq!(latin.text(), "mañana");
        assert!(!latin.is_binary());
        let bom = r("application/json", b"\xef\xbb\xbf{\"a\":1}");
        assert_eq!(bom.json().unwrap()["a"], 1);
        assert_eq!(r("text/plain", b"\xff\xfeh\0i\0").text(), "hi");
        assert!(r("application/pdf", b"%PDF-1.4\n\0\x01").is_binary());
        assert!(!r("application/octet-stream", b"plain text").is_binary());
    }

    #[test]
    fn server_sent_events_are_split() {
        let text =
            ": hi\nevent: tick\nid: 1\ndata: a\ndata: b\n\ndata: {\"n\":2}\r\n\r\ndata: half";
        let events = sse_events(text, false);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].event, "tick");
        assert_eq!(events[0].data, "a\nb");
        assert_eq!(events[1].data, "{\"n\":2}");
        assert_eq!(sse_events(text, true).len(), 3);
    }

    #[test]
    fn invalid_headers_are_reported() {
        assert!(header_map(&[("bad name".into(), "x".into())]).is_err());
        assert!(header_map(&[("X-Ok".into(), "y".into())]).is_ok());
    }
}
