//! WebSocket connections. The handshake is an ordinary request of ours, so it goes with the
//! same variables, authentication, cookies, proxy and certificates as the rest; once the server
//! says `101`, the frames are read and written over that connection.

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use futures_util::{SinkExt, StreamExt};
use sha1::Digest as _;
use tokio::sync::mpsc;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, Role, WebSocketConfig};
use tokio_tungstenite::tungstenite::{self, Message};

use crate::exec::{self, Context};
use crate::http::{self, Outgoing};
use crate::prepare::{self, Plan};
use crate::vars::Vars;

/// Largest message accepted.
const MAX_MESSAGE: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Send(String),
    Close,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The handshake as it went out and the headers of the answer.
    Connected {
        sent: Box<Outgoing>,
        headers: Vec<(String, String)>,
    },
    Sent(String),
    Received(String),
    /// Binary messages: how long and the first bytes, in hexadecimal.
    ReceivedBinary {
        size: usize,
        start: String,
    },
    /// The end, always the last one. With `error`, it wasn't a clean one.
    Closed {
        reason: String,
        error: bool,
    },
}

const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

fn accept_key(key: &str) -> String {
    B64.encode(sha1::Sha1::digest(format!("{key}{GUID}")))
}

/// `ws://` is `http://` until the server agrees to change.
fn http_url(url: &str) -> String {
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("wss://") {
        format!("https{}", &url[3..])
    } else if lower.starts_with("ws://") {
        format!("http{}", &url[2..])
    } else {
        url.to_owned()
    }
}

/// Connects and stays until one of the sides closes, `commands` ends or the context is
/// cancelled. `keep_alive`, how often a ping is sent (zero, never).
pub async fn run(
    plan: &Plan,
    vars: &mut Vars,
    ctx: &Context,
    keep_alive: Duration,
    mut commands: mpsc::UnboundedReceiver<Command>,
    on_event: &mut (dyn FnMut(Event) + Send),
) {
    let (reason, error) = match session(plan, vars, ctx, keep_alive, &mut commands, on_event).await
    {
        Ok(reason) => (reason, false),
        Err(e) => (e, true),
    };
    on_event(Event::Closed { reason, error });
}

async fn session(
    plan: &Plan,
    vars: &mut Vars,
    ctx: &Context,
    keep_alive: Duration,
    commands: &mut mpsc::UnboundedReceiver<Command>,
    on_event: &mut (dyn FnMut(Event) + Send),
) -> Result<String, String> {
    plan.fill_vars(vars);
    let draft = prepare::draft(plan);
    let mut ctx = ctx.clone();
    ctx.client_config.http1_only = true;
    let ready = exec::ready(&draft, vars, &ctx).await?;
    let mut out = ready.out;
    out.url = http_url(&out.url);
    out.method = "GET".into();
    let key = B64.encode(uuid::Uuid::new_v4().as_bytes());
    for (name, value) in [
        ("Connection", "Upgrade"),
        ("Upgrade", "websocket"),
        ("Sec-WebSocket-Version", "13"),
        ("Sec-WebSocket-Key", key.as_str()),
    ] {
        out.set_header(name, value);
    }
    let limit = out.timeout.unwrap_or(Duration::from_secs(30));
    let response = tokio::select! {
        r = http::upgrade(&ready.client, &out, ctx.jar.as_ref()) => r.map_err(|e| e.to_string())?,
        () = tokio::time::sleep(limit) => {
            return Err(http::HttpError::Timeout(limit.as_millis()).to_string());
        }
        () = ctx.cancel.cancelled() => return Err(http::HttpError::Cancelled.to_string()),
    };
    let status = response.status().as_u16();
    if status != 101 {
        let body: String = tokio::time::timeout(Duration::from_secs(5), response.text())
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default()
            .chars()
            .take(300)
            .collect();
        return Err(format!(
            "the server did not accept the WebSocket: it answered {status} {}\n{body}",
            http::reason(status)
        )
        .trim_end()
        .to_owned());
    }
    let headers = http::header_list(response.headers());
    let accepted = headers
        .iter()
        .find(|(k, _)| k == "sec-websocket-accept")
        .is_some_and(|(_, v)| v.trim() == accept_key(&key));
    if !accepted {
        return Err("the server's Sec-WebSocket-Accept is not the expected one".into());
    }
    let io = response.upgrade().await.map_err(|e| e.to_string())?;
    let config = WebSocketConfig::default().max_message_size(Some(MAX_MESSAGE));
    let mut socket = WebSocketStream::from_raw_socket(io, Role::Client, Some(config)).await;
    on_event(Event::Connected {
        sent: Box::new(out),
        headers,
    });
    let mut ping = tokio::time::interval(if keep_alive.is_zero() {
        Duration::from_secs(3600)
    } else {
        keep_alive.max(Duration::from_millis(100))
    });
    ping.tick().await;
    loop {
        tokio::select! {
            message = socket.next() => match message {
                Some(Ok(Message::Text(text))) => on_event(Event::Received(text.as_str().to_owned())),
                Some(Ok(Message::Binary(data))) => on_event(Event::ReceivedBinary {
                    size: data.len(),
                    start: data.iter().take(64).map(|b| format!("{b:02x} ")).collect(),
                }),
                Some(Ok(Message::Close(frame))) => return Ok(close_text(frame)),
                Some(Ok(_)) => {}
                Some(Err(tungstenite::Error::ConnectionClosed)) | None => return Ok(String::new()),
                Some(Err(e)) => return Err(e.to_string()),
            },
            command = commands.recv() => match command {
                Some(Command::Send(text)) => {
                    socket
                        .send(Message::text(text.clone()))
                        .await
                        .map_err(|e| e.to_string())?;
                    on_event(Event::Sent(text));
                }
                Some(Command::Close) | None => {
                    let _ = tokio::time::timeout(Duration::from_secs(2), socket.close(None)).await;
                    return Ok(String::new());
                }
            },
            _ = ping.tick(), if !keep_alive.is_zero() => {
                socket
                    .send(Message::Ping(Default::default()))
                    .await
                    .map_err(|e| e.to_string())?;
            }
            () = ctx.cancel.cancelled() => {
                let _ = tokio::time::timeout(Duration::from_secs(1), socket.close(None)).await;
                return Ok(String::new());
            }
        }
    }
}

fn close_text(frame: Option<CloseFrame>) -> String {
    match frame {
        Some(f) if f.reason.is_empty() => f.code.to_string(),
        Some(f) => format!("{} {}", f.code, f.reason),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_handshake_of_the_rfc() {
        assert_eq!(
            accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
        assert_eq!(http_url("wss://a.test/x"), "https://a.test/x");
        assert_eq!(http_url("WS://a.test"), "http://a.test");
    }
}
