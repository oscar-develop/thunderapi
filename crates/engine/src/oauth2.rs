//! OAuth 2.0: getting, keeping and refreshing tokens.
//!
//! Flows: client credentials, password, authorization code (with PKCE) and implicit. The last two
//! open the system browser and wait for the redirect on a loopback address (`http://127.0.0.1:…`
//! or `http://localhost:…`); a callback elsewhere can't be caught by a desktop app and is
//! reported. Tokens are kept in memory per collection and credentials, never in the collection.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD as B64, URL_SAFE_NO_PAD};
use bytes::Bytes;
use serde_json::Value as Json;
use sha2::{Digest, Sha256};
use thunderapi_collection::Auth;
use thunderapi_collection::yaml::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::auth::add_query;
use crate::http::{self, Limits, OutBody, Outgoing};

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("OAuth 2.0: {0}")]
pub struct OAuthError(pub String);

fn err(text: impl Into<String>) -> OAuthError {
    OAuthError(text.into())
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Token {
    pub access_token: String,
    pub id_token: String,
    pub refresh_token: String,
    pub token_type: String,
    pub scope: String,
    pub expires_at: Option<jiff::Timestamp>,
    pub obtained_at: Option<jiff::Timestamp>,
    /// The whole answer of the server.
    pub raw: Json,
}

impl Token {
    pub fn expired(&self) -> bool {
        // A margin of 10 seconds, so the token doesn't expire on the way.
        self.expires_at
            .is_some_and(|t| t <= jiff::Timestamp::now() + jiff::SignedDuration::from_secs(10))
    }

    fn from_json(raw: Json) -> Result<Self, OAuthError> {
        if let Some(error) = raw.get("error") {
            let text = json_str(error);
            let more = raw
                .get("error_description")
                .map(json_str)
                .unwrap_or_default();
            return Err(err(if more.is_empty() {
                text
            } else {
                format!("{text}: {more}")
            }));
        }
        let field = |k: &str| raw.get(k).map(json_str).unwrap_or_default();
        let access_token = field("access_token");
        let id_token = field("id_token");
        if access_token.is_empty() && id_token.is_empty() {
            return Err(err("the answer has no access_token"));
        }
        let now = jiff::Timestamp::now();
        let expires_at = raw
            .get("expires_in")
            .and_then(|v| v.as_f64().or_else(|| json_str(v).parse().ok()))
            .filter(|s| *s > 0.0)
            .map(|s| now + jiff::SignedDuration::from_secs(s as i64));
        Ok(Self {
            access_token,
            id_token,
            refresh_token: field("refresh_token"),
            token_type: field("token_type"),
            scope: field("scope"),
            expires_at,
            obtained_at: Some(now),
            raw,
        })
    }

    /// For `{{$oauth2.<id>.access_token}}` and the like.
    pub fn variables(&self, id: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        if let Json::Object(map) = &self.raw {
            for (k, v) in map {
                out.push((format!("{id}.{k}"), json_str(v)));
            }
        }
        out.push((format!("{id}.access_token"), self.access_token.clone()));
        out
    }
}

fn json_str(v: &Json) -> String {
    match v {
        Json::String(s) => s.clone(),
        Json::Null => String::new(),
        other => other.to_string(),
    }
}

/// Tokens obtained so far, by collection and credentials.
pub type Tokens = Arc<Mutex<HashMap<String, Token>>>;

pub fn new_tokens() -> Tokens {
    Arc::new(Mutex::new(HashMap::new()))
}

/// Opens a URL in the system browser.
pub type Browser = Arc<dyn Fn(&str) + Send + Sync>;

/// The settings of an `oauth2` authentication, with its variables already replaced.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Config {
    pub flow: String,
    pub authorization_url: String,
    pub access_token_url: String,
    pub refresh_token_url: String,
    pub callback_url: String,
    pub client_id: String,
    pub client_secret: String,
    /// `basic_auth_header` or `body`.
    pub credentials_placement: String,
    pub username: String,
    pub password: String,
    pub scope: String,
    pub state: String,
    pub pkce: bool,
    pub pkce_method: String,
    pub extra_authorization: Vec<Extra>,
    pub extra_token: Vec<Extra>,
    pub extra_refresh: Vec<Extra>,
    pub credentials_id: String,
    /// `Some(prefix)` in the `Authorization` header; `None` with `query_key` set.
    pub header_prefix: Option<String>,
    pub query_key: Option<String>,
    /// `access_token` or `id_token`.
    pub source: String,
    pub auto_fetch: bool,
    pub auto_refresh: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Extra {
    pub name: String,
    pub value: String,
    /// `header`, `query` or `body`.
    pub placement: String,
}

fn extras(auth: &Auth, which: &str) -> Vec<Extra> {
    let Auth::Mode(map) = auth else {
        return Vec::new();
    };
    let list = map
        .get("additionalParameters")
        .and_then(|v| v.get(which))
        .and_then(|v| match v {
            Value::Seq(list) => Some(list.clone()),
            _ => None,
        })
        .unwrap_or_default();
    list.iter()
        .filter(|x| !x.flag("disabled"))
        .map(|x| Extra {
            name: x.text("name"),
            value: x.text("value"),
            placement: x.text("placement"),
        })
        .filter(|x| !x.name.is_empty())
        .collect()
}

impl Config {
    pub fn read(auth: &Auth) -> Self {
        let f = |p: &str| auth.field(p);
        let header = f("tokenConfig.placement.header");
        let query = f("tokenConfig.placement.query");
        let has_query = auth_has(auth, "tokenConfig.placement.query");
        let (header_prefix, query_key) = if has_query && !query.is_empty() {
            (None, Some(query))
        } else if auth_has(auth, "tokenConfig.placement.header") {
            (Some(header), None)
        } else {
            (Some("Bearer".to_owned()), None)
        };
        let credentials_id = {
            let id = f("tokenConfig.id");
            if id.is_empty() {
                "credentials".to_owned()
            } else {
                id
            }
        };
        Self {
            flow: f("flow"),
            authorization_url: f("authorizationUrl"),
            access_token_url: f("accessTokenUrl"),
            refresh_token_url: f("refreshTokenUrl"),
            callback_url: f("callbackUrl"),
            client_id: f("credentials.clientId"),
            client_secret: f("credentials.clientSecret"),
            credentials_placement: f("credentials.placement"),
            username: f("resourceOwner.username"),
            password: f("resourceOwner.password"),
            scope: f("scope"),
            state: f("state"),
            pkce: auth_has(auth, "pkce") && auth.flag("pkce.disabled") != Some(true),
            pkce_method: {
                let m = f("pkce.method");
                if m.is_empty() { "S256".to_owned() } else { m }
            },
            extra_authorization: extras(auth, "authorizationRequest"),
            extra_token: extras(auth, "accessTokenRequest"),
            extra_refresh: extras(auth, "refreshTokenRequest"),
            credentials_id,
            header_prefix,
            query_key,
            source: {
                let s = f("tokenConfig.source");
                if s.is_empty() {
                    "access_token".to_owned()
                } else {
                    s
                }
            },
            auto_fetch: auth.flag("settings.autoFetchToken") != Some(false),
            auto_refresh: auth.flag("settings.autoRefreshToken") != Some(false),
        }
    }

    /// Where the token is kept: per collection, credentials and server.
    pub fn key(&self, collection: &str) -> String {
        format!(
            "{collection}|{}|{}|{}|{}|{}",
            self.credentials_id,
            self.flow,
            self.access_token_url,
            self.authorization_url,
            self.client_id
        )
    }
}

fn auth_has(auth: &Auth, path: &str) -> bool {
    let Auth::Mode(map) = auth else { return false };
    let mut current: Option<&Value> = None;
    for (i, part) in path.split('.').enumerate() {
        current = if i == 0 {
            map.get(part)
        } else {
            current.and_then(|v| v.get(part))
        };
    }
    current.is_some()
}

/// Everything needed to talk to the servers.
#[derive(Clone)]
pub struct Context {
    pub client: reqwest::Client,
    pub tokens: Tokens,
    pub browser: Browser,
    pub cancel: CancellationToken,
    /// The collection's path, to keep tokens apart.
    pub collection: String,
}

/// The token to use for a request: the kept one, refreshed or a new one as the settings say.
pub async fn ensure(config: &Config, ctx: &Context) -> Result<Option<Token>, OAuthError> {
    let key = config.key(&ctx.collection);
    let kept = ctx.tokens.lock().ok().and_then(|t| t.get(&key).cloned());
    if let Some(token) = kept {
        if !token.expired() {
            return Ok(Some(token));
        }
        if config.auto_refresh && !token.refresh_token.is_empty() {
            match refresh(config, ctx, &token.refresh_token).await {
                Ok(t) => return Ok(Some(t)),
                Err(e) => log::warn!("{e}; getting a new token"),
            }
        }
        if !config.auto_fetch {
            return Ok(Some(token));
        }
    } else if !config.auto_fetch {
        return Ok(None);
    }
    fetch(config, ctx).await.map(Some)
}

/// Gets a new token (the "Get token" button) and keeps it.
pub async fn fetch(config: &Config, ctx: &Context) -> Result<Token, OAuthError> {
    let token = match config.flow.as_str() {
        "client_credentials" => {
            let mut params = vec![("grant_type".to_owned(), "client_credentials".to_owned())];
            add_scope(&mut params, config);
            token_request(
                config,
                ctx,
                &config.access_token_url,
                params,
                &config.extra_token,
            )
            .await?
        }
        "resource_owner_password_credentials" | "password" => {
            let mut params = vec![
                ("grant_type".to_owned(), "password".to_owned()),
                ("username".to_owned(), config.username.clone()),
                ("password".to_owned(), config.password.clone()),
            ];
            add_scope(&mut params, config);
            token_request(
                config,
                ctx,
                &config.access_token_url,
                params,
                &config.extra_token,
            )
            .await?
        }
        "authorization_code" => authorization_code(config, ctx).await?,
        "implicit" => implicit(config, ctx).await?,
        other => return Err(err(format!("the flow \"{other}\" is not known"))),
    };
    keep(config, ctx, &token);
    Ok(token)
}

pub async fn refresh(
    config: &Config,
    ctx: &Context,
    refresh_token: &str,
) -> Result<Token, OAuthError> {
    let url = if config.refresh_token_url.is_empty() {
        &config.access_token_url
    } else {
        &config.refresh_token_url
    };
    let params = vec![
        ("grant_type".to_owned(), "refresh_token".to_owned()),
        ("refresh_token".to_owned(), refresh_token.to_owned()),
    ];
    let mut token = token_request(config, ctx, url, params, &config.extra_refresh).await?;
    if token.refresh_token.is_empty() {
        token.refresh_token = refresh_token.to_owned();
    }
    keep(config, ctx, &token);
    Ok(token)
}

fn keep(config: &Config, ctx: &Context, token: &Token) {
    if let Ok(mut tokens) = ctx.tokens.lock() {
        tokens.insert(config.key(&ctx.collection), token.clone());
    }
}

pub fn forget(config: &Config, ctx: &Context) {
    if let Ok(mut tokens) = ctx.tokens.lock() {
        tokens.remove(&config.key(&ctx.collection));
    }
}

pub fn kept(config: &Config, ctx: &Context) -> Option<Token> {
    ctx.tokens
        .lock()
        .ok()
        .and_then(|t| t.get(&config.key(&ctx.collection)).cloned())
}

fn add_scope(params: &mut Vec<(String, String)>, config: &Config) {
    if !config.scope.is_empty() {
        params.push(("scope".into(), config.scope.clone()));
    }
}

/// Puts the token in the request, as the settings say.
pub fn apply(config: &Config, token: &Token, out: &mut Outgoing) {
    let value = if config.source == "id_token" && !token.id_token.is_empty() {
        &token.id_token
    } else {
        &token.access_token
    };
    if let Some(key) = &config.query_key {
        out.url = add_query(&out.url, key, value);
    } else {
        let prefix = config.header_prefix.as_deref().unwrap_or("Bearer");
        let header = if prefix.is_empty() {
            value.clone()
        } else {
            format!("{prefix} {value}")
        };
        out.set_header("Authorization", header);
    }
}

async fn token_request(
    config: &Config,
    ctx: &Context,
    url: &str,
    mut params: Vec<(String, String)>,
    extra: &[Extra],
) -> Result<Token, OAuthError> {
    if url.is_empty() {
        return Err(err("the access token URL is empty"));
    }
    let mut out = Outgoing {
        method: "POST".into(),
        url: url.to_owned(),
        headers: vec![
            ("Accept".into(), "application/json".into()),
            (
                "Content-Type".into(),
                "application/x-www-form-urlencoded".into(),
            ),
        ],
        timeout: Some(Duration::from_secs(60)),
        follow_redirects: true,
        max_redirects: 5,
        ..Outgoing::default()
    };
    if config.credentials_placement == "body" {
        params.push(("client_id".into(), config.client_id.clone()));
        if !config.client_secret.is_empty() {
            params.push(("client_secret".into(), config.client_secret.clone()));
        }
    } else {
        let pair = format!(
            "{}:{}",
            crate::auth::encode(&config.client_id),
            crate::auth::encode(&config.client_secret)
        );
        out.set_header("Authorization", format!("Basic {}", B64.encode(pair)));
        params.push(("client_id".into(), config.client_id.clone()));
    }
    for x in extra {
        match x.placement.as_str() {
            "header" => out.set_header(&x.name, x.value.clone()),
            "query" => out.url = add_query(&out.url, &x.name, &x.value),
            _ => params.push((x.name.clone(), x.value.clone())),
        }
    }
    // The serializer is not Send: it must be gone before the `.await`.
    let form = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(&params)
        .finish();
    out.body = OutBody::Bytes(Bytes::from(form));
    let response = http::send(&ctx.client, &out, None, Limits::default(), &ctx.cancel)
        .await
        .map_err(|e| err(format!("{url}: {e}")))?;
    let raw = match response.json() {
        Some(json) => json,
        // Some servers (GitHub) answer as a form unless asked otherwise.
        None => {
            let text = response.text();
            let pairs: serde_json::Map<String, Json> = url::form_urlencoded::parse(text.as_bytes())
                .map(|(k, v)| (k.into_owned(), Json::String(v.into_owned())))
                .collect();
            if pairs.contains_key("access_token") || pairs.contains_key("error") {
                Json::Object(pairs)
            } else {
                return Err(err(format!(
                    "{url} answered {} {} without a token",
                    response.status, response.status_text
                )));
            }
        }
    };
    if !(200..300).contains(&response.status) && raw.get("error").is_none() {
        return Err(err(format!(
            "{url} answered {} {}",
            response.status, response.status_text
        )));
    }
    Token::from_json(raw)
}

/// A random text for PKCE and `state`.
fn random_text(len: usize) -> String {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~";
    (0..len)
        .map(|_| CHARS[rand::random_range(0..CHARS.len())] as char)
        .collect()
}

pub fn pkce_challenge(verifier: &str, method: &str) -> String {
    if method.eq_ignore_ascii_case("plain") {
        verifier.to_owned()
    } else {
        URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
    }
}

/// A listener on the callback's loopback address (a free port if the callback has none).
async fn listen(callback: &str) -> Result<(tokio::net::TcpListener, String), OAuthError> {
    let callback = if callback.trim().is_empty() {
        "http://127.0.0.1:0/callback".to_owned()
    } else {
        callback.trim().to_owned()
    };
    let url = Url::parse(&callback).map_err(|e| err(format!("callback {callback}: {e}")))?;
    let host = url.host_str().unwrap_or_default().to_owned();
    if url.scheme() != "http" || !matches!(host.as_str(), "127.0.0.1" | "localhost" | "[::1]") {
        return Err(err(format!(
            "the callback {callback} is not on this computer; use one like http://127.0.0.1:8765/callback"
        )));
    }
    let port = url.port().unwrap_or(80);
    let bind = if host == "[::1]" {
        "[::1]"
    } else {
        "127.0.0.1"
    };
    let listener = tokio::net::TcpListener::bind(format!("{bind}:{port}"))
        .await
        .map_err(|e| err(format!("could not listen on port {port}: {e}")))?;
    let real_port = listener
        .local_addr()
        .map(|a| a.port())
        .map_err(|e| err(e.to_string()))?;
    let mut final_url = url.clone();
    if port == 0 {
        let _ = final_url.set_port(Some(real_port));
    }
    Ok((listener, final_url.to_string()))
}

const DONE_PAGE: &str = "<!doctype html><meta charset=utf-8><title>ThunderAPI</title><body style=\"font-family:sans-serif;background:#111;color:#eee;text-align:center;padding-top:20vh\"><h2>&#9889; ThunderAPI</h2><p>Authorization received. You can close this window.</p>";

/// The page for the implicit flow: the token comes in the fragment, which only the browser
/// sees; it sends it back as a query.
const FRAGMENT_PAGE: &str = "<!doctype html><meta charset=utf-8><title>ThunderAPI</title><script>location.replace(location.pathname + '?' + location.hash.slice(1) + '&__fragment=1')</script>";

/// Waits for the browser's redirect and gives its query parameters.
async fn wait_callback(
    listener: tokio::net::TcpListener,
    cancel: &CancellationToken,
    fragment: bool,
) -> Result<Vec<(String, String)>, OAuthError> {
    let wait = async {
        loop {
            let (mut stream, _) = listener.accept().await.map_err(|e| err(e.to_string()))?;
            let mut buffer = vec![0u8; 16 * 1024];
            let n = stream
                .read(&mut buffer)
                .await
                .map_err(|e| err(e.to_string()))?;
            let head = String::from_utf8_lossy(&buffer[..n]).into_owned();
            let target = head
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or("/")
                .to_owned();
            if target.starts_with("/favicon") {
                let _ = stream
                    .write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    )
                    .await;
                continue;
            }
            let query = target.split_once('?').map(|(_, q)| q).unwrap_or("");
            let params: Vec<(String, String)> = url::form_urlencoded::parse(query.as_bytes())
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect();
            let has = |k: &str| params.iter().any(|(n, _)| n == k);
            let page = if fragment && !has("__fragment") && !has("error") {
                FRAGMENT_PAGE
            } else {
                DONE_PAGE
            };
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
                page.len()
            );
            let _ = stream.write_all(reply.as_bytes()).await;
            let _ = stream.shutdown().await;
            if page == DONE_PAGE {
                return Ok(params);
            }
        }
    };
    tokio::select! {
        r = tokio::time::timeout(Duration::from_secs(300), wait) => {
            r.unwrap_or_else(|_| Err(err("no answer from the browser within 5 minutes")))
        }
        () = cancel.cancelled() => Err(err("cancelled")),
    }
}

fn authorize_url(
    config: &Config,
    response_type: &str,
    redirect: &str,
    state: &str,
    challenge: Option<&str>,
) -> Result<String, OAuthError> {
    if config.authorization_url.is_empty() {
        return Err(err("the authorization URL is empty"));
    }
    let mut url = Url::parse(&config.authorization_url)
        .map_err(|e| err(format!("{}: {e}", config.authorization_url)))?;
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("response_type", response_type);
        q.append_pair("client_id", &config.client_id);
        q.append_pair("redirect_uri", redirect);
        if !config.scope.is_empty() {
            q.append_pair("scope", &config.scope);
        }
        q.append_pair("state", state);
        if let Some(c) = challenge {
            q.append_pair("code_challenge", c);
            q.append_pair(
                "code_challenge_method",
                if config.pkce_method.eq_ignore_ascii_case("plain") {
                    "plain"
                } else {
                    "S256"
                },
            );
        }
        for x in &config.extra_authorization {
            q.append_pair(&x.name, &x.value);
        }
    }
    Ok(url.to_string())
}

fn check_answer(params: &[(String, String)], state: &str) -> Result<(), OAuthError> {
    let get = |k: &str| params.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    if let Some(e) = get("error") {
        let more = get("error_description").unwrap_or_default();
        return Err(err(if more.is_empty() {
            e
        } else {
            format!("{e}: {more}")
        }));
    }
    if get("state").as_deref() != Some(state) {
        return Err(err("the answer's state doesn't match; it was ignored"));
    }
    Ok(())
}

async fn authorization_code(config: &Config, ctx: &Context) -> Result<Token, OAuthError> {
    let (listener, redirect) = listen(&config.callback_url).await?;
    let state = if config.state.is_empty() {
        random_text(24)
    } else {
        config.state.clone()
    };
    let verifier = random_text(64);
    let challenge = config
        .pkce
        .then(|| pkce_challenge(&verifier, &config.pkce_method));
    let url = authorize_url(config, "code", &redirect, &state, challenge.as_deref())?;
    (ctx.browser)(&url);
    let params = wait_callback(listener, &ctx.cancel, false).await?;
    check_answer(&params, &state)?;
    let code = params
        .iter()
        .find(|(k, _)| k == "code")
        .map(|(_, v)| v.clone())
        .ok_or_else(|| err("the answer has no code"))?;
    let mut form = vec![
        ("grant_type".to_owned(), "authorization_code".to_owned()),
        ("code".to_owned(), code),
        ("redirect_uri".to_owned(), redirect),
    ];
    if config.pkce {
        form.push(("code_verifier".into(), verifier));
    }
    add_scope(&mut form, config);
    token_request(
        config,
        ctx,
        &config.access_token_url,
        form,
        &config.extra_token,
    )
    .await
}

async fn implicit(config: &Config, ctx: &Context) -> Result<Token, OAuthError> {
    let (listener, redirect) = listen(&config.callback_url).await?;
    let state = if config.state.is_empty() {
        random_text(24)
    } else {
        config.state.clone()
    };
    let url = authorize_url(config, "token", &redirect, &state, None)?;
    (ctx.browser)(&url);
    let params = wait_callback(listener, &ctx.cancel, true).await?;
    check_answer(&params, &state)?;
    let map: serde_json::Map<String, Json> = params
        .into_iter()
        .filter(|(k, _)| k != "__fragment" && k != "state")
        .map(|(k, v)| (k, Json::String(v)))
        .collect();
    Token::from_json(Json::Object(map))
}

#[cfg(test)]
mod tests {
    use super::*;
    use thunderapi_collection::yaml::parse;

    fn auth(yaml: &str) -> Auth {
        thunderapi_collection::convert::read_auth(Some(&parse(yaml).unwrap()))
    }

    #[test]
    fn config_from_yaml() {
        let c = Config::read(&auth(
            "type: oauth2\nflow: authorization_code\nauthorizationUrl: https://a/auth\naccessTokenUrl: https://a/token\ncredentials:\n  clientId: id\n  clientSecret: s\n  placement: body\npkce:\n  method: S256\ntokenConfig:\n  placement:\n    query: access_token\nsettings:\n  autoRefreshToken: false\nadditionalParameters:\n  authorizationRequest:\n    - name: audience\n      value: api\n      placement: query\n",
        ));
        assert_eq!(c.flow, "authorization_code");
        assert!(c.pkce);
        assert_eq!(c.query_key.as_deref(), Some("access_token"));
        assert_eq!(c.header_prefix, None);
        assert!(c.auto_fetch && !c.auto_refresh);
        assert_eq!(c.credentials_id, "credentials");
        assert_eq!(c.extra_authorization[0].name, "audience");
        let url = authorize_url(&c, "code", "http://127.0.0.1:1/cb", "st", Some("ch")).unwrap();
        assert_eq!(
            url,
            "https://a/auth?response_type=code&client_id=id&redirect_uri=http%3A%2F%2F127.0.0.1%3A1%2Fcb&state=st&code_challenge=ch&code_challenge_method=S256&audience=api"
        );
    }

    /// RFC 7636, appendix B.
    #[test]
    fn pkce_of_the_rfc() {
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk", "S256"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn token_answers() {
        let t = Token::from_json(
            serde_json::json!({"access_token": "a", "expires_in": 3600, "token_type": "Bearer"}),
        )
        .unwrap();
        assert!(!t.expired());
        assert!(
            t.variables("credentials")
                .contains(&("credentials.access_token".into(), "a".into()))
        );
        let e = Token::from_json(
            serde_json::json!({"error": "invalid_client", "error_description": "bad"}),
        );
        assert_eq!(e, Err(OAuthError("invalid_client: bad".into())));
        let mut out = Outgoing::default();
        apply(
            &Config {
                header_prefix: Some("Bearer".into()),
                ..Config::default()
            },
            &t,
            &mut out,
        );
        assert_eq!(out.header("authorization"), Some("Bearer a"));
    }

    #[test]
    fn callbacks_must_be_local() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let r = rt.block_on(listen("https://oauth.example.com/cb"));
        assert!(r.is_err());
        let (_, url) = rt.block_on(listen("")).unwrap();
        assert!(
            url.starts_with("http://127.0.0.1:") && url.ends_with("/callback"),
            "{url}"
        );
    }

    #[test]
    fn the_browser_redirect_is_caught() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let (listener, url) = listen("").await.unwrap();
            let cancel = CancellationToken::new();
            let waiting =
                tokio::spawn(async move { wait_callback(listener, &cancel, false).await });
            let client = reqwest::Client::builder().no_proxy().build().unwrap();
            let page = client
                .get(format!("{url}?code=abc&state=xyz"))
                .send()
                .await
                .unwrap()
                .text()
                .await
                .unwrap();
            assert!(page.contains("Authorization received"));
            let params = waiting.await.unwrap().unwrap();
            check_answer(&params, "xyz").unwrap();
            assert!(params.contains(&("code".into(), "abc".into())));
        });
    }
}
