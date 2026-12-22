//! What a request needs to go out: the context built from the settings and the variables of
//! the collection, the environment and the session.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value as Json;
use thunderapi_collection::Environment;
use thunderapi_collection::tree::Collection;
use thunderapi_collection::yaml::Value;
use thunderapi_compare::Side;
use thunderapi_core::settings::Settings;
use thunderapi_engine::exec::{CertRule, Context, Outcome};
use thunderapi_engine::http::{self, ClientCert, Clients, Jar, OutBody, Outgoing};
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
    /// `bru.setGlobalEnvVar`: kept in memory for the session, over the ones of the settings.
    pub globals: Vec<(String, String)>,
    /// `bru.setEnvVar` without `persist`, by environment: each keeps its own, so a token of one
    /// never goes to the servers of another. `None`, deleted.
    pub overrides: HashMap<String, BTreeMap<String, Option<String>>>,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            jar: http::new_jar(),
            tokens: thunderapi_engine::oauth2::new_tokens(),
            runtime: Vec::new(),
            globals: Vec::new(),
            overrides: HashMap::new(),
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
        certificates: certificates(settings, collection),
        live: None,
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

/// Client certificates: the settings' first, then the ones the collection brings.
fn certificates(settings: &Settings, collection: &Collection) -> Vec<CertRule> {
    let own = settings
        .client_certs
        .iter()
        .filter(|c| !c.host.trim().is_empty() && !c.cert.trim().is_empty())
        .map(|c| CertRule {
            host: c.host.clone(),
            cert: ClientCert::Pem {
                cert: c.cert.trim().into(),
                // Both may be in the same file.
                key: if c.key.trim().is_empty() {
                    c.cert.trim().into()
                } else {
                    c.key.trim().into()
                },
            },
        });
    let of_collection = collection
        .info
        .client_certificates
        .iter()
        .cloned()
        .map(Value::Map)
        .filter(|c| !c.flag("disabled") && !c.text("domain").is_empty())
        .filter_map(|c| {
            let path = |key: &str| collection.root.join(c.text(key));
            let cert = match c.text("type").as_str() {
                "pem" => ClientCert::Pem {
                    cert: path("certificateFilePath"),
                    key: path("privateKeyFilePath"),
                },
                "pkcs12" => ClientCert::Pkcs12 {
                    file: path("pkcs12FilePath"),
                    passphrase: c.text("passphrase"),
                },
                _ => return None,
            };
            Some(CertRule {
                host: c.text("domain"),
                cert,
            })
        });
    own.chain(of_collection).collect()
}

/// An environment and the ones it extends, the farthest first.
pub fn chain<'a>(collection: &'a Collection, environment: &'a Environment) -> Vec<&'a Environment> {
    let mut out = vec![environment];
    while let Some(base) = out
        .last()
        .filter(|e| !e.extends.is_empty())
        .and_then(|e| collection.environment(&e.extends))
    {
        // Two that extend each other end here.
        if out.iter().any(|e| e.name == base.name) {
            break;
        }
        out.push(base);
    }
    out.reverse();
    out
}

/// The global variables: the settings', with what scripts changed in this session.
fn globals(settings: &Settings, session: &Session) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = settings
        .globals
        .iter()
        .filter(|g| g.enabled && !g.name.trim().is_empty())
        .map(|g| (g.name.trim().to_owned(), g.value.clone()))
        .collect();
    out.extend(session.globals.iter().cloned());
    out
}

/// The variables of a run: the session's, the environment's (with the secrets from the
/// keyring) and the collection's `.env`.
pub fn vars(
    collection: &Collection,
    environment: Option<&Environment>,
    secrets: &HashMap<String, String>,
    session: &Session,
    settings: &Settings,
) -> Vars {
    let mut env = Vec::new();
    let mut name = String::new();
    if let Some(e) = environment {
        name.clone_from(&e.name);
        for e in chain(collection, e) {
            env.extend(env_values(e, secrets));
        }
    }
    for (var, value) in session.overrides.get(&name).into_iter().flatten() {
        env.retain(|(k, _)| k != var);
        if let Some(value) = value {
            env.push((var.clone(), value.clone()));
        }
    }
    Vars {
        runtime: session.runtime.clone(),
        environment: env,
        global: globals(settings, session),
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

/// Applies the `bru.setEnvVar` changes asked to persist to an environment; the rest go to
/// `overrides`, in memory. Returns whether its file changes, and the secrets that did.
pub fn apply_env_changes(
    env: &mut Environment,
    changes: &BTreeMap<String, VarChange>,
    secrets: &mut HashMap<String, String>,
    overrides: &mut BTreeMap<String, Option<String>>,
) -> (bool, Vec<(String, Option<String>)>) {
    let mut write = false;
    let mut changed_secrets = Vec::new();
    for (name, change) in changes {
        let value = (!change.deleted).then(|| change.value.clone().unwrap_or_default());
        if !change.persist {
            overrides.insert(name.clone(), value);
            continue;
        }
        overrides.remove(name);
        let at = env.variables.iter().position(|v| &v.name == name);
        match (at, value) {
            (Some(i), None) => {
                env.variables.remove(i);
                write = true;
            }
            (None, None) => {}
            (Some(i), Some(value)) if env.variables[i].secret => {
                secrets.insert(local_key(&env.name, name), value.clone());
                changed_secrets.push((name.clone(), Some(value)));
            }
            (Some(i), Some(value)) => {
                env.variables[i].value = value;
                write = true;
            }
            (None, Some(value)) => {
                env.variables
                    .push(thunderapi_collection::Variable::new(name.clone(), value));
                write = true;
            }
        }
    }
    (write, changed_secrets)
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
        let mut overrides = BTreeMap::new();
        let (write, changed) = apply_env_changes(&mut env, &changes, &mut secrets, &mut overrides);
        assert!(write);
        assert_eq!(changed, [("token".to_owned(), Some("s3cret".to_owned()))]);
        assert_eq!(env.variables[0].value, "b");
        assert_eq!(env.variables[1].value, "");
        // Not asked to persist: in memory, never in what is written.
        assert_eq!(env.variables.len(), 2);
        assert_eq!(overrides["new"].as_deref(), Some("x"));
        assert_eq!(secrets[&local_key("Dev", "token")], "s3cret");
    }

    #[test]
    fn what_a_script_sets_stays_in_its_environment() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = thunderapi_collection::tree::create(dir.path(), "X").unwrap();
        for (name, extends) in [("base", ""), ("dev", "base"), ("deep", "dev")] {
            let env = Environment {
                name: name.into(),
                extends: extends.into(),
                variables: vec![Variable::new(format!("in_{name}"), name)],
                ..Environment::default()
            };
            c.save_environment("", env).unwrap();
        }
        let mut session = Session::default();
        session
            .overrides
            .entry("dev".into())
            .or_default()
            .insert("token".into(), Some("of-dev".into()));
        let settings = Settings {
            globals: vec![thunderapi_core::settings::GlobalVar {
                name: "g".into(),
                value: "1".into(),
                enabled: true,
            }],
            ..Settings::default()
        };
        let get = |env: &str| vars(&c, c.environment(env), &HashMap::new(), &session, &settings);
        assert_eq!(get("dev").get("token").as_deref(), Some("of-dev"));
        assert_eq!(get("deep").get("token"), None);
        assert_eq!(get("deep").get("in_base").as_deref(), Some("base"));
        assert_eq!(get("base").get("g").as_deref(), Some("1"));
    }
}
