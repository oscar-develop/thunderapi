//! What a request needs to go out: the context built from the settings and the variables of
//! the collection, the environment and the session.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value as Json;
use thunderapi_collection::Environment;
use thunderapi_collection::tree::Collection;
use thunderapi_compare::Side;
use thunderapi_core::settings::Settings;
use thunderapi_engine::exec::{Context, Outcome};
use thunderapi_engine::http::{self, Clients, Jar, OutBody, Outgoing};
use thunderapi_engine::oauth2::{Browser, Tokens};
use thunderapi_engine::script::{self, VarChange};
use thunderapi_engine::vars::Vars;
use tokio_util::sync::CancellationToken;

/// What every request of an open collection shares while it is open.
pub struct Session {
    pub jar: Jar,
    pub tokens: Tokens,
    /// Variables set by scripts and response variables; they last until the collection closes.
    pub runtime: Vec<(String, Json)>,
    /// `bru.setGlobalEnvVar`: kept in memory for the session.
    pub globals: Vec<(String, String)>,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            jar: http::new_jar(),
            tokens: thunderapi_engine::oauth2::new_tokens(),
            runtime: Vec::new(),
            globals: Vec::new(),
        }
    }
}

/// The app's shared pieces: the HTTP clients (one per way of connecting) and how to open
/// the browser for OAuth 2.0.
#[derive(Clone)]
pub struct Shared {
    pub clients: Arc<Clients>,
    pub browser: Browser,
    pub handle: tokio::runtime::Handle,
    /// For looking at kept OAuth 2.0 tokens, which needs no connection.
    pub plain: reqwest::Client,
}

pub fn context(
    settings: &Settings,
    shared: &Shared,
    session: &Session,
    collection: &Collection,
    cancel: CancellationToken,
) -> Context {
    let client_config = http::ClientConfig {
        verify_tls: settings.verify_tls,
        proxy: settings.proxy.trim().to_owned(),
        system_proxy: settings.system_proxy,
        ca_files: settings.ca_files.iter().map(PathBuf::from).collect(),
        keep_default_ca: settings.keep_default_ca,
        ..http::ClientConfig::default()
    };
    Context {
        clients: Arc::clone(&shared.clients),
        client_config,
        jar: settings.store_cookies.then(|| Arc::clone(&session.jar)),
        tokens: Arc::clone(&session.tokens),
        browser: Arc::clone(&shared.browser),
        limits: http::Limits {
            max_body: settings.max_body_mb as usize * 1024 * 1024,
        },
        script_limits: script::Limits {
            time: Duration::from_millis(settings.script_timeout_ms),
            ..script::Limits::default()
        },
        script_network: settings.script_network,
        default_timeout: if settings.timeout_ms == 0 {
            Duration::ZERO
        } else {
            Duration::from_millis(settings.timeout_ms)
        },
        cancel,
        handle: shared.handle.clone(),
        run_request: None,
        mode: "standalone".into(),
        collection_name: collection.name().to_owned(),
        root: collection.root.clone(),
    }
}

/// The variables of a run: the session's, the environment's (with the secrets from the
/// keyring) and the collection's `.env`.
pub fn vars(
    collection: &Collection,
    environment: Option<&Environment>,
    secrets: &HashMap<String, String>,
    session: &Session,
) -> Vars {
    let mut env = Vec::new();
    let mut name = String::new();
    if let Some(e) = environment {
        name.clone_from(&e.name);
        // An environment that extends another one takes its variables first.
        if !e.extends.is_empty()
            && let Some(base) = collection.environment(&e.extends)
        {
            env.extend(env_values(base, secrets));
        }
        env.extend(env_values(e, secrets));
    }
    Vars {
        runtime: session.runtime.clone(),
        environment: env,
        global: session.globals.clone(),
        dotenv: collection.dotenv.clone(),
        environment_name: name,
        ..Vars::default()
    }
}

/// Key of a secret value of an environment in the keyring.
pub fn secret_key(root: &std::path::Path, env: &str, var: &str) -> String {
    format!("env:{}:{env}:{var}", root.display())
}

/// Key of a secret inside the collection tab's map.
pub fn local_key(env: &str, var: &str) -> String {
    format!("{env}\u{1f}{var}")
}

fn env_values(e: &Environment, secrets: &HashMap<String, String>) -> Vec<(String, String)> {
    e.variables
        .iter()
        .filter(|v| v.enabled && !v.name.is_empty())
        .map(|v| {
            let value = if v.secret {
                secrets
                    .get(&local_key(&e.name, &v.name))
                    .cloned()
                    .unwrap_or_default()
            } else {
                v.value.clone()
            };
            (v.name.clone(), value)
        })
        .collect()
}

/// Applies `bru.setEnvVar` changes to an environment. Returns whether something is to be
/// written to its file (`persist`), and the secrets that changed.
pub fn apply_env_changes(
    env: &mut Environment,
    changes: &BTreeMap<String, VarChange>,
    secrets: &mut HashMap<String, String>,
) -> (bool, Vec<(String, Option<String>)>) {
    let mut persist = false;
    let mut changed_secrets = Vec::new();
    for (name, change) in changes {
        let at = env.variables.iter().position(|v| &v.name == name);
        if change.deleted {
            if let Some(i) = at {
                env.variables.remove(i);
                persist |= change.persist;
            }
            continue;
        }
        let value = change.value.clone().unwrap_or_default();
        match at {
            Some(i) if env.variables[i].secret => {
                secrets.insert(local_key(&env.name, name), value.clone());
                changed_secrets.push((name.clone(), Some(value)));
            }
            Some(i) => {
                env.variables[i].value = value;
                persist |= change.persist;
            }
            None => {
                env.variables
                    .push(thunderapi_collection::Variable::new(name.clone(), value));
                persist |= change.persist;
            }
        }
    }
    (persist, changed_secrets)
}

pub fn apply_globals(globals: &mut Vec<(String, String)>, changes: &BTreeMap<String, VarChange>) {
    for (name, change) in changes {
        globals.retain(|(k, _)| k != name);
        if !change.deleted {
            globals.push((name.clone(), change.value.clone().unwrap_or_default()));
        }
    }
}

/// Body of an outgoing request as text, for the timeline and captures.
pub fn body_text(out: &Outgoing) -> String {
    match &out.body {
        OutBody::Empty => String::new(),
        OutBody::Bytes(b) => String::from_utf8_lossy(b).into_owned(),
        OutBody::Multipart(parts) => parts
            .iter()
            .map(|p| match &p.file_name {
                Some(f) => format!("{}: <{f}, {} bytes>", p.name, p.data.len()),
                None => format!("{}: {}", p.name, String::from_utf8_lossy(&p.data)),
            })
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

/// One side of a comparison from a request that was sent.
pub fn side(label: &str, outcome: &Outcome) -> Side {
    let mut side = Side {
        label: label.to_owned(),
        error: outcome.error.clone(),
        ..Side::default()
    };
    if let Some(sent) = &outcome.sent {
        side.method.clone_from(&sent.method);
        side.url.clone_from(&sent.url);
        side.request_headers.clone_from(&sent.headers);
        side.request_body = body_text(sent);
    }
    if let Some(r) = &outcome.response {
        side.status = r.status;
        side.status_text.clone_from(&r.status_text);
        side.headers.clone_from(&r.headers);
        side.body = match &outcome.body_override {
            Some(Json::String(s)) => s.clone(),
            Some(other) => other.to_string(),
            None => r.text(),
        };
        side.truncated = r.truncated;
        side.time_ms = r.time.as_millis() as u64;
        side.size = r.body.len() as u64;
    }
    side
}

#[cfg(test)]
mod tests {
    use super::*;
    use thunderapi_collection::Variable;

    #[test]
    fn env_changes_keep_secrets_out_of_the_file() {
        let mut env = Environment {
            name: "Dev".into(),
            variables: vec![
                Variable::new("host", "a"),
                Variable {
                    secret: true,
                    ..Variable::new("token", "")
                },
            ],
            ..Environment::default()
        };
        let mut changes = BTreeMap::new();
        let set = |v: &str, persist| VarChange {
            value: Some(v.into()),
            deleted: false,
            persist,
        };
        changes.insert("host".to_owned(), set("b", true));
        changes.insert("token".to_owned(), set("s3cret", true));
        changes.insert("new".to_owned(), set("x", false));
        let mut secrets = HashMap::new();
        let (persist, changed) = apply_env_changes(&mut env, &changes, &mut secrets);
        assert!(persist);
        assert_eq!(changed, [("token".to_owned(), Some("s3cret".to_owned()))]);
        assert_eq!(env.variables[0].value, "b");
        assert_eq!(env.variables[1].value, "");
        assert_eq!(env.variables[2].name, "new");
        assert_eq!(secrets[&local_key("Dev", "token")], "s3cret");
    }
}
