//! One request from start to end: scripts before, OAuth 2.0, sending (with Digest's second
//! round), response variables, scripts after, assertions and tests.
//!
//! Scripts run as Bruno's "sandwich": before the request, the collection's, then each folder's
//! from the root down, then the request's; after the response, the other way round.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value as Json;
use thunderapi_collection::{Auth, Scripts};
use tokio_util::sync::CancellationToken;

use crate::auth::{Followup, digest_answer};
use crate::http::{self, ClientConfig, Clients, Jar, OutBody, Outgoing, Response};
use crate::oauth2::{self, Browser, Tokens};
use crate::prepare::{self, Draft, FinishOptions, Plan};
use crate::script::{
    self, AssertionResult, AssertionSpec, Host, LogLine, Program, ResponseVarSpec, ScriptError,
    ScriptResponse, State, StateVars, TestResult, VarChange,
};
use crate::vars::Vars;

/// Runs another request of the collection, for `bru.runRequest(path)`; gives its response as
/// scripts see it.
pub type RunRequest = Arc<dyn Fn(&str) -> Result<Json, String> + Send + Sync>;

/// What every request of a collection shares.
#[derive(Clone)]
pub struct Context {
    pub clients: Arc<Clients>,
    pub client_config: ClientConfig,
    pub jar: Option<Jar>,
    pub tokens: Tokens,
    pub browser: Browser,
    pub limits: http::Limits,
    pub script_limits: script::Limits,
    /// Scripts may send requests of their own (`bru.sendRequest`).
    pub script_network: bool,
    pub default_timeout: Duration,
    pub cancel: CancellationToken,
    pub handle: tokio::runtime::Handle,
    pub run_request: Option<RunRequest>,
    /// `standalone` or `runner`.
    pub mode: String,
    pub collection_name: String,
    pub root: PathBuf,
}

/// What happened.
#[derive(Clone, Debug, Default)]
pub struct Outcome {
    /// The request as it went out (the last one, after Digest).
    pub sent: Option<Outgoing>,
    pub response: Option<Response>,
    /// The body after `res.setBody`, if a script changed it.
    pub body_override: Option<Json>,
    /// Why there is no response: preparing, the network, a script before.
    pub error: Option<String>,
    pub tests: Vec<TestResult>,
    pub assertions: Vec<AssertionResult>,
    pub logs: Vec<LogLine>,
    pub script_errors: Vec<ScriptError>,
    pub env_changes: BTreeMap<String, VarChange>,
    pub global_changes: BTreeMap<String, VarChange>,
    /// `Some(None)` stops the runner; `Some(Some(name))` jumps to that request.
    pub next_request: Option<Option<String>>,
    pub skipped: bool,
    pub stop: bool,
    /// Names of variables that were not found.
    pub missing: Vec<String>,
}

impl Outcome {
    pub fn passed(&self) -> bool {
        self.error.is_none()
            && self.script_errors.is_empty()
            && self.tests.iter().all(|t| t.passed)
            && self.assertions.iter().all(|a| a.passed)
    }
}

fn label(layer: &prepare::Layer) -> String {
    if layer.id.is_empty() {
        "collection".into()
    } else {
        format!("folder {}", layer.name)
    }
}

fn levels(plan: &Plan) -> Vec<(String, &Scripts)> {
    let mut out: Vec<(String, &Scripts)> = plan
        .layers
        .iter()
        .map(|l| (label(l), &l.defaults.scripts))
        .collect();
    out.push(("request".into(), &plan.request.scripts));
    out
}

fn before_program(plan: &Plan) -> Program {
    Program {
        scripts: levels(plan)
            .into_iter()
            .filter(|(_, s)| !s.before.trim().is_empty())
            .map(|(l, s)| (l, s.before.clone()))
            .collect(),
        stop_on_error: true,
        ..Program::default()
    }
}

fn after_program(plan: &Plan) -> Program {
    let mut levels = levels(plan);
    levels.reverse();
    let mut response_vars: Vec<ResponseVarSpec> = Vec::new();
    for list in plan
        .layers
        .iter()
        .map(|l| &l.defaults.response_vars)
        .chain(std::iter::once(&plan.request.response_vars))
    {
        response_vars.extend(
            list.iter()
                .filter(|v| v.enabled && !v.name.is_empty() && !v.expression.trim().is_empty())
                .map(ResponseVarSpec::from),
        );
    }
    Program {
        scripts: levels
            .iter()
            .filter(|(_, s)| !s.after.trim().is_empty())
            .map(|(l, s)| (l.clone(), s.after.clone()))
            .collect(),
        tests: levels
            .iter()
            .filter(|(_, s)| !s.tests.trim().is_empty())
            .map(|(l, s)| (l.clone(), s.tests.clone()))
            .collect(),
        response_vars,
        assertions: plan
            .request
            .assertions
            .iter()
            .filter(|a| a.enabled && !a.expression.trim().is_empty())
            .map(AssertionSpec::from)
            .collect(),
        stop_on_error: false,
    }
}

/// Applies the variables a run of scripts changed.
fn absorb(vars: &mut Vars, state: &State, outcome: &mut Outcome) {
    vars.runtime = state
        .vars
        .runtime
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    for (name, change) in &state.env_changes {
        vars.environment.retain(|(k, _)| k != name);
        if !change.deleted {
            vars.environment
                .push((name.clone(), change.value.clone().unwrap_or_default()));
        }
        outcome.env_changes.insert(name.clone(), change.clone());
    }
    for (name, change) in &state.global_changes {
        vars.global.retain(|(k, _)| k != name);
        if !change.deleted {
            vars.global
                .push((name.clone(), change.value.clone().unwrap_or_default()));
        }
        outcome.global_changes.insert(name.clone(), change.clone());
    }
    outcome.logs.extend(state.logs.iter().cloned());
    outcome.script_errors.extend(state.errors.iter().cloned());
    if state.next_request_set {
        outcome.next_request = Some(state.next_request.clone());
    }
    outcome.skipped |= state.skip;
    outcome.stop |= state.stop;
}

fn host(ctx: &Context) -> Host {
    let ctx = ctx.clone();
    Box::new(move |op, arg| host_op(&ctx, op, &arg))
}

fn host_op(ctx: &Context, op: &str, arg: &Json) -> Result<Json, String> {
    let text = |k: &str| {
        arg.get(k)
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    match op {
        "sleep" => {
            let ms = arg.get("ms").and_then(Json::as_f64).unwrap_or(0.0).max(0.0) as u64;
            let until = std::time::Instant::now() + Duration::from_millis(ms);
            while std::time::Instant::now() < until {
                if ctx.cancel.is_cancelled() {
                    return Err("cancelled".into());
                }
                std::thread::sleep(
                    Duration::from_millis(20).min(until - std::time::Instant::now()),
                );
            }
            Ok(Json::Null)
        }
        "env" => Ok(std::env::var(text("name"))
            .map(Json::String)
            .unwrap_or(Json::Null)),
        "dynamic" => Ok(crate::dynamic::value(&text("name"))
            .map(Json::String)
            .unwrap_or(Json::Null)),
        "send" => {
            if !ctx.script_network {
                return Err(
                    "scripts may not send requests: turn it on in Settings → Scripts".into(),
                );
            }
            let mut out = Outgoing {
                method: {
                    let m = text("method");
                    if m.is_empty() { "GET".into() } else { m }
                },
                url: text("url"),
                follow_redirects: true,
                max_redirects: 5,
                forward_auth: false,
                ..Outgoing::default()
            };
            if let Some(Json::Object(headers)) = arg.get("headers") {
                for (k, v) in headers {
                    out.headers.push((k.clone(), script_text(v)));
                }
            }
            if let Some(Json::String(data)) = arg.get("data") {
                out.body = OutBody::Bytes(bytes::Bytes::from(data.clone()));
                if arg.get("json").and_then(Json::as_bool) == Some(true)
                    && out.header("content-type").is_none()
                {
                    out.headers
                        .push(("Content-Type".into(), "application/json".into()));
                }
            }
            let ms = arg.get("timeout").and_then(Json::as_f64).unwrap_or(0.0) as u64;
            out.timeout = Some(if ms > 0 {
                Duration::from_millis(ms)
            } else {
                ctx.default_timeout.max(Duration::from_secs(1))
            });
            let client = ctx
                .clients
                .get(&ctx.client_config)
                .map_err(|e| e.to_string())?;
            let response = ctx
                .handle
                .block_on(http::send(
                    &client,
                    &out,
                    ctx.jar.as_ref(),
                    ctx.limits,
                    &ctx.cancel,
                ))
                .map_err(|e| e.to_string())?;
            serde_json::to_value(ScriptResponse::from_response(&response))
                .map_err(|e| e.to_string())
        }
        "run" => match &ctx.run_request {
            Some(run) => run(&text("path")),
            None => Err("bru.runRequest is not available here".into()),
        },
        op if op.starts_with("cookie.") => cookie_op(ctx, op, arg),
        other => Err(format!("{other} is not available")),
    }
}

fn script_text(v: &Json) -> String {
    match v {
        Json::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn cookie_op(ctx: &Context, op: &str, arg: &Json) -> Result<Json, String> {
    let Some(jar) = &ctx.jar else {
        return Err("cookies are turned off in Settings".into());
    };
    let url_text = arg.get("url").and_then(Json::as_str).unwrap_or_default();
    let url = url::Url::parse(url_text);
    let mut store = jar
        .lock()
        .map_err(|_| "the cookie jar is not available".to_owned())?;
    match op {
        "cookie.get" | "cookie.list" => {
            let url = url.map_err(|e| format!("{url_text}: {e}"))?;
            let mut map = serde_json::Map::new();
            for (name, value) in store.get_request_values(&url) {
                map.insert(name.to_owned(), Json::String(value.to_owned()));
            }
            if op == "cookie.get" {
                let name = arg.get("name").and_then(Json::as_str).unwrap_or_default();
                return Ok(map.get(name).cloned().unwrap_or(Json::Null));
            }
            Ok(Json::Object(map))
        }
        "cookie.set" => {
            let url = url.map_err(|e| format!("{url_text}: {e}"))?;
            let c = arg.get("cookie").cloned().unwrap_or(Json::Null);
            let get = |k: &str| c.get(k).map(script_text).unwrap_or_default();
            let mut text = format!("{}={}", get("key"), get("value"));
            for (key, attr) in [
                ("path", "Path"),
                ("domain", "Domain"),
                ("expires", "Expires"),
                ("maxAge", "Max-Age"),
            ] {
                let v = get(key);
                if !v.is_empty() {
                    text.push_str(&format!("; {attr}={v}"));
                }
            }
            if c.get("secure").and_then(Json::as_bool) == Some(true) {
                text.push_str("; Secure");
            }
            if c.get("httpOnly").and_then(Json::as_bool) == Some(true) {
                text.push_str("; HttpOnly");
            }
            store.parse(&text, &url).map_err(|e| e.to_string())?;
            Ok(Json::Null)
        }
        "cookie.delete" => {
            let url = url.map_err(|e| format!("{url_text}: {e}"))?;
            let name = arg.get("name").and_then(Json::as_str);
            let host = url.host_str().unwrap_or_default().to_owned();
            let keys: Vec<(String, String, String)> = store
                .iter_any()
                .filter(|c| {
                    c.domain()
                        .is_some_and(|d| host.ends_with(d.trim_start_matches('.')))
                        && name.is_none_or(|n| c.name() == n)
                })
                .map(|c| {
                    (
                        c.domain().unwrap_or_default().to_owned(),
                        c.path().unwrap_or("/").to_owned(),
                        c.name().to_owned(),
                    )
                })
                .collect();
            for (d, p, n) in keys {
                store.remove(&d, &p, &n);
            }
            Ok(Json::Null)
        }
        "cookie.clear" => {
            store.clear();
            Ok(Json::Null)
        }
        other => Err(format!("{other} is not available")),
    }
}

async fn run_scripts(ctx: &Context, program: Program, state: State) -> Result<State, String> {
    if program.is_empty() {
        return Ok(state);
    }
    let host = host(ctx);
    let limits = ctx.script_limits;
    tokio::task::spawn_blocking(move || script::run(&program, state, host, limits))
        .await
        .map_err(|e| format!("the script stopped: {e}"))?
}

/// Runs the request of `plan` with `vars` (the environment, collection and global layers already
/// filled; the request and folder layers are filled here). `vars` keeps the changes.
pub async fn execute(plan: &Plan, vars: &mut Vars, ctx: &Context) -> Outcome {
    let mut outcome = Outcome::default();
    plan.fill_vars(vars);
    let mut draft = prepare::draft(plan);

    // Before the request.
    let program = before_program(plan);
    if !program.is_empty() {
        let mut state = State::new(
            draft.clone(),
            StateVars::from_vars(vars, &ctx.collection_name, &ctx.root.to_string_lossy()),
        );
        state.mode = ctx.mode.clone();
        match run_scripts(ctx, program, state).await {
            Ok(state) => {
                let auth = draft.auth.clone();
                let source = draft.auth_source.clone();
                draft = state.req.clone();
                draft.auth = auth;
                draft.auth_source = source;
                absorb(vars, &state, &mut outcome);
                if !state.errors.is_empty() {
                    outcome.error = Some("a script before the request failed".into());
                    return outcome;
                }
            }
            Err(e) => {
                outcome.script_errors.push(ScriptError {
                    label: "script".into(),
                    error: e,
                });
                outcome.error = Some("a script before the request failed".into());
                return outcome;
            }
        }
        if outcome.skipped {
            return outcome;
        }
    }
    if ctx.cancel.is_cancelled() {
        outcome.error = Some("cancelled".into());
        return outcome;
    }

    // OAuth 2.0.
    let client = match ctx.clients.get(&ctx.client_config) {
        Ok(c) => c,
        Err(e) => {
            outcome.error = Some(e.to_string());
            return outcome;
        }
    };
    let mut token = None;
    let mut oauth_config = None;
    if draft.auth.kind() == "oauth2" {
        let config = oauth2::Config::read(&prepare::interpolate_auth(&draft.auth, vars));
        let octx = oauth2::Context {
            client: client.clone(),
            tokens: ctx.tokens.clone(),
            browser: ctx.browser.clone(),
            cancel: ctx.cancel.clone(),
            collection: ctx.root.to_string_lossy().into_owned(),
        };
        match oauth2::ensure(&config, &octx).await {
            Ok(Some(t)) => {
                vars.oauth2 = t.variables(&config.credentials_id);
                token = Some(t);
            }
            Ok(None) => {}
            Err(e) => {
                outcome.error = Some(e.to_string());
                return outcome;
            }
        }
        oauth_config = Some(config);
    }

    // Send.
    let mut missing = std::collections::BTreeSet::new();
    let _ = vars.interpolate_with(&draft.url, &mut missing);
    for (k, v) in &draft.headers {
        let _ = vars.interpolate_with(k, &mut missing);
        let _ = vars.interpolate_with(v, &mut missing);
    }
    outcome.missing = missing.into_iter().collect();
    let options = FinishOptions {
        default_timeout: ctx.default_timeout,
        root: ctx.root.clone(),
    };
    let (mut out, followup) = match prepare::finish(&draft, vars, &options) {
        Ok(x) => x,
        Err(e) => {
            outcome.error = Some(e.to_string());
            return outcome;
        }
    };
    if let (Some(config), Some(token)) = (&oauth_config, &token) {
        oauth2::apply(config, token, &mut out);
    }
    let mut result = http::send(&client, &out, ctx.jar.as_ref(), ctx.limits, &ctx.cancel).await;
    if let (Followup::Digest { username, password }, Ok(r)) = (&followup, &result)
        && r.status == 401
        && let Some(challenge) = r
            .headers
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case("www-authenticate"))
            .map(|(_, v)| v.clone())
            .find(|v| v.trim_start().to_lowercase().starts_with("digest"))
    {
        let cnonce = uuid::Uuid::new_v4().simple().to_string();
        if let Some(answer) = digest_answer(
            &challenge,
            &out.method,
            &out.url,
            username,
            password,
            &cnonce,
        ) {
            out.set_header("Authorization", answer);
            result = http::send(&client, &out, ctx.jar.as_ref(), ctx.limits, &ctx.cancel).await;
        }
    }
    outcome.sent = Some(out);
    let response = match result {
        Ok(r) => r,
        Err(e) => {
            outcome.error = Some(e.to_string());
            return outcome;
        }
    };

    // After the response.
    let program = after_program(plan);
    if !program.is_empty() {
        let mut state = State::new(
            draft.clone(),
            StateVars::from_vars(vars, &ctx.collection_name, &ctx.root.to_string_lossy()),
        );
        state.mode = ctx.mode.clone();
        state.res = Some(ScriptResponse::from_response(&response));
        match run_scripts(ctx, program, state).await {
            Ok(state) => {
                absorb(vars, &state, &mut outcome);
                outcome.tests = state.tests.clone();
                outcome.assertions = state.assertions.clone();
                if let Some(res) = &state.res
                    && res.body_changed
                {
                    outcome.body_override = Some(res.body.clone());
                }
            }
            Err(e) => outcome.script_errors.push(ScriptError {
                label: "script".into(),
                error: e,
            }),
        }
    }
    outcome.response = Some(response);
    outcome
}

/// The draft of a plan with its authentication, to show "what will be sent" before sending.
pub fn preview(
    plan: &Plan,
    vars: &mut Vars,
    root: PathBuf,
    default_timeout: Duration,
) -> Result<Outgoing, String> {
    plan.fill_vars(vars);
    let draft: Draft = prepare::draft(plan);
    let options = FinishOptions {
        default_timeout,
        root,
    };
    prepare::finish(&draft, vars, &options)
        .map(|(out, _)| out)
        .map_err(|e| e.to_string())
}

/// `true` if the authentication of the plan is OAuth 2.0 (to show its token panel).
pub fn uses_oauth2(plan: &Plan) -> bool {
    matches!(plan.auth().0, Auth::Mode(_)) && plan.auth().0.kind() == "oauth2"
}
