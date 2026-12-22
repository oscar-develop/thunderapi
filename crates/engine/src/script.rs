//! Scripts in JavaScript, with Bruno's API (`req`, `res`, `bru`, `test`, `expect`).
//!
//! Each run gets a new `boa` context in a thread of its own. The state (the request, the
//! response, the variables) goes in as JSON and comes back as JSON with what the scripts changed.
//! What JavaScript can't do by itself (network, waiting, cookies, the system's environment) is
//! asked to the caller through a [`Host`]. Loops and recursion have limits, and the whole run has
//! a time limit: past it, the run is reported as failed and its thread is left to end by itself.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::mpsc;
use std::time::Duration;

use boa_engine::property::Attribute;
use boa_engine::{
    Context, JsArgs, JsNativeError, JsResult, JsString, JsValue, NativeFunction, Script, Source,
    js_string,
};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use thunderapi_collection::{Assertion, ResponseVar};

use crate::prepare::Draft;

const PRELUDE: &str = include_str!("prelude.js");

/// What scripts ask the caller: `sleep`, `send`, `run`, `env`, `dynamic` and `cookie.*`.
pub type Host = Box<dyn FnMut(&str, Json) -> Result<Json, String> + Send>;

thread_local! {
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub time: Duration,
    pub loop_iterations: u64,
    pub recursion: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            time: Duration::from_secs(10),
            loop_iterations: 10_000_000,
            recursion: 400,
        }
    }
}

/// The response as scripts see it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ScriptResponse {
    pub status: u16,
    pub status_text: String,
    /// Names in lowercase; repeated headers joined with `, ` (`set-cookie`, a list).
    pub headers: serde_json::Map<String, Json>,
    /// JSON if it is JSON, the text otherwise.
    pub body: Json,
    /// Milliseconds.
    pub response_time: u64,
    pub url: String,
    pub size: u64,
    /// `res.setBody` was called.
    pub body_changed: bool,
}

impl ScriptResponse {
    pub fn from_response(r: &crate::http::Response) -> Self {
        let mut headers = serde_json::Map::new();
        for (k, v) in &r.headers {
            let key = k.to_lowercase();
            match headers.get_mut(&key) {
                Some(Json::Array(list)) => list.push(Json::String(v.clone())),
                Some(Json::String(prev)) => {
                    if key == "set-cookie" {
                        let first = Json::String(std::mem::take(prev));
                        headers.insert(key, Json::Array(vec![first, Json::String(v.clone())]));
                    } else {
                        prev.push_str(", ");
                        prev.push_str(v);
                    }
                }
                _ => {
                    headers.insert(key, Json::String(v.clone()));
                }
            }
        }
        Self {
            status: r.status,
            status_text: r.status_text.clone(),
            headers,
            body: r.json().unwrap_or_else(|| Json::String(r.text())),
            response_time: r.time.as_millis() as u64,
            url: r.url.clone(),
            size: r.body.len() as u64,
            body_changed: false,
        }
    }
}

/// Variables by level, as scripts see them (the nearest folder's win in `folder`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StateVars {
    pub runtime: serde_json::Map<String, Json>,
    pub request: serde_json::Map<String, Json>,
    pub folder: serde_json::Map<String, Json>,
    pub environment: serde_json::Map<String, Json>,
    pub collection: serde_json::Map<String, Json>,
    pub global: serde_json::Map<String, Json>,
    pub dotenv: serde_json::Map<String, Json>,
    pub oauth2: serde_json::Map<String, Json>,
    pub env_name: String,
    pub collection_name: String,
    pub cwd: String,
}

impl StateVars {
    pub fn from_vars(vars: &crate::vars::Vars, collection_name: &str, cwd: &str) -> Self {
        let map = |list: &[(String, String)]| {
            let mut m = serde_json::Map::new();
            for (k, v) in list {
                m.insert(k.clone(), Json::String(v.clone()));
            }
            m
        };
        let mut runtime = serde_json::Map::new();
        for (k, v) in &vars.runtime {
            runtime.insert(k.clone(), v.clone());
        }
        Self {
            runtime,
            request: map(&vars.request),
            folder: map(&vars.folder),
            environment: map(&vars.environment),
            collection: map(&vars.collection),
            global: map(&vars.global),
            dotenv: map(&vars.dotenv),
            oauth2: serde_json::Map::new(),
            env_name: vars.environment_name.clone(),
            collection_name: collection_name.to_owned(),
            cwd: cwd.to_owned(),
        }
    }
}

/// A change to an environment or global variable made by a script.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VarChange {
    pub value: Option<String>,
    pub deleted: bool,
    /// Write it to the environment's file too (`{ persist: true }`).
    pub persist: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TestResult {
    pub name: String,
    pub passed: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AssertionResult {
    pub expression: String,
    pub operator: String,
    pub value: String,
    pub passed: bool,
    pub error: Option<String>,
    pub actual: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LogLine {
    pub level: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScriptError {
    /// Which script: `collection`, the folder's name, `request`…
    pub label: String,
    pub error: String,
}

/// Everything a run reads and writes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub req: Draft,
    #[serde(default)]
    pub res: Option<ScriptResponse>,
    #[serde(default)]
    pub vars: StateVars,
    /// `standalone` or `runner`.
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub env_changes: BTreeMap<String, VarChange>,
    #[serde(default)]
    pub global_changes: BTreeMap<String, VarChange>,
    #[serde(default)]
    pub tests: Vec<TestResult>,
    #[serde(default)]
    pub assertions: Vec<AssertionResult>,
    #[serde(default)]
    pub logs: Vec<LogLine>,
    #[serde(default)]
    pub errors: Vec<ScriptError>,
    #[serde(default)]
    pub next_request: Option<String>,
    #[serde(default)]
    pub next_request_set: bool,
    #[serde(default)]
    pub skip: bool,
    #[serde(default)]
    pub stop: bool,
    #[serde(default)]
    pub done: bool,
}

impl State {
    pub fn new(req: Draft, vars: StateVars) -> Self {
        Self {
            req,
            res: None,
            vars,
            mode: "standalone".into(),
            env_changes: BTreeMap::new(),
            global_changes: BTreeMap::new(),
            tests: Vec::new(),
            assertions: Vec::new(),
            logs: Vec::new(),
            errors: Vec::new(),
            next_request: None,
            next_request_set: false,
            skip: false,
            stop: false,
            done: false,
        }
    }
}

/// What to run, in order: response variables, scripts, assertions, tests.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Program {
    /// `(label, code)`; empty scripts are left out.
    pub scripts: Vec<(String, String)>,
    pub tests: Vec<(String, String)>,
    pub response_vars: Vec<ResponseVarSpec>,
    pub assertions: Vec<AssertionSpec>,
    /// Before the request, an error stops it (and the rest of the scripts).
    pub stop_on_error: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ResponseVarSpec {
    pub name: String,
    pub expression: String,
    pub scope: String,
}

impl From<&ResponseVar> for ResponseVarSpec {
    fn from(v: &ResponseVar) -> Self {
        Self {
            name: v.name.clone(),
            expression: v.expression.clone(),
            scope: v.scope.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AssertionSpec {
    pub expression: String,
    pub operator: String,
    pub value: String,
}

impl From<&Assertion> for AssertionSpec {
    fn from(a: &Assertion) -> Self {
        Self {
            expression: a.expression.clone(),
            operator: a.operator.clone(),
            value: a.value.clone(),
        }
    }
}

impl Program {
    pub fn is_empty(&self) -> bool {
        self.scripts.is_empty()
            && self.tests.is_empty()
            && self.response_vars.is_empty()
            && self.assertions.is_empty()
    }
}

fn host_fn(_this: &JsValue, args: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let op = args
        .get_or_undefined(0)
        .to_string(ctx)?
        .to_std_string_escaped();
    let arg = args
        .get_or_undefined(1)
        .to_string(ctx)?
        .to_std_string_escaped();
    let arg: Json = serde_json::from_str(&arg).unwrap_or(Json::Null);
    let result = HOST.with(|h| match h.borrow_mut().as_mut() {
        Some(host) => host(&op, arg),
        None => Err(format!("{op} is not available here")),
    });
    match result {
        Ok(Json::Null) => Ok(JsValue::undefined()),
        Ok(v) => Ok(JsValue::from(JsString::from(v.to_string()))),
        Err(e) => Err(JsNativeError::error().with_message(e).into()),
    }
}

fn eval_text(ctx: &mut Context, code: &str) -> Result<String, String> {
    let v = ctx
        .eval(Source::from_bytes(code))
        .map_err(|e| e.to_string())?;
    v.to_string(ctx)
        .map(|s| s.to_std_string_escaped())
        .map_err(|e| e.to_string())
}

fn run_here(program: &Program, state: &State, limits: Limits) -> Result<State, String> {
    let mut ctx = Context::default();
    ctx.runtime_limits_mut()
        .set_loop_iteration_limit(limits.loop_iterations);
    ctx.runtime_limits_mut()
        .set_recursion_limit(limits.recursion);
    ctx.register_global_builtin_callable(
        js_string!("__host"),
        2,
        NativeFunction::from_fn_ptr(host_fn),
    )
    .map_err(|e| e.to_string())?;
    let state_text = serde_json::to_string(state).map_err(|e| e.to_string())?;
    ctx.register_global_property(
        js_string!("__stateText"),
        JsString::from(state_text.as_str()),
        Attribute::all(),
    )
    .map_err(|e| e.to_string())?;
    ctx.eval(Source::from_bytes(PRELUDE))
        .map_err(|e| format!("prelude: {e}"))?;
    let program_text = serde_json::to_string(program).map_err(|e| e.to_string())?;
    // Errors JavaScript can't catch (the limits) end the run; what was done until then stays.
    let mut fatal: Option<String> = None;
    if let Err(e) = ctx.eval(Source::from_bytes(&format!("__main({program_text});"))) {
        fatal = Some(e.to_string());
    }
    // Run the promises; when only timers are left, fire the next one.
    let mut stuck = false;
    for _ in 0..100_000 {
        if fatal.is_some() {
            break;
        }
        if let Err(e) = ctx.run_jobs() {
            fatal = Some(e.to_string());
            break;
        }
        let done = eval_text(&mut ctx, "String(__s.done === true)")? == "true";
        match eval_text(&mut ctx, "String(__fireTimer())") {
            Ok(fired) if fired == "true" => {}
            Ok(_) => {
                stuck = !done;
                break;
            }
            Err(e) => {
                fatal = Some(e);
                break;
            }
        }
    }
    let text = eval_text(&mut ctx, "JSON.stringify(__s)")?;
    let mut out: State = serde_json::from_str(&text).map_err(|e| format!("script state: {e}"))?;
    if let Some(error) = fatal {
        let first = error.lines().next().unwrap_or_default().to_owned();
        out.errors.push(ScriptError {
            label: "script".into(),
            error: first,
        });
    } else if stuck {
        out.errors.push(ScriptError {
            label: "script".into(),
            error: "the script waits for a promise that never ends".into(),
        });
    }
    Ok(out)
}

/// Something in a script that is not JavaScript.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    /// From 1.
    pub line: usize,
    pub message: String,
}

/// Reads a script without running it. It may need a big stack, as [`run`] does: not for the
/// thread of a window.
pub fn check(code: &str) -> Option<Fault> {
    // As it runs: the body of an async function, in a line of its own.
    let whole = format!("(async function (req, res, bru, test, expect) {{\n{code}\n}})");
    let mut ctx = Context::default();
    let error = Script::parse(Source::from_bytes(&whole), None, &mut ctx).err()?;
    let text = error.to_string();
    let text = text.lines().next().unwrap_or_default();
    let text = text.strip_prefix("SyntaxError: ").unwrap_or(text);
    let (message, line) = match text.rsplit_once(" at line ") {
        Some((message, rest)) => {
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            (message, digits.parse::<usize>().unwrap_or(2))
        }
        None => (text, 2),
    };
    let last = code.split('\n').count();
    Some(Fault {
        line: line.saturating_sub(1).clamp(1, last),
        message: message.to_owned(),
    })
}

/// Runs `program` on `state`. Errors of the scripts are in the returned state (`errors`); this
/// only fails if the runtime couldn't run at all or the time ran out.
pub fn run(program: &Program, state: State, host: Host, limits: Limits) -> Result<State, String> {
    if program.is_empty() {
        let mut state = state;
        state.done = true;
        return Ok(state);
    }
    let (tx, rx) = mpsc::channel();
    let program = program.clone();
    let spawned = std::thread::Builder::new()
        .name("script".into())
        .stack_size(16 * 1024 * 1024)
        .spawn(move || {
            HOST.with(|h| *h.borrow_mut() = Some(host));
            let result = run_here(&program, &state, limits);
            HOST.with(|h| *h.borrow_mut() = None);
            let _ = tx.send(result);
        });
    if let Err(e) = spawned {
        return Err(format!("the script could not start: {e}"));
    }
    match rx.recv_timeout(limits.time) {
        Ok(result) => result,
        Err(mpsc::RecvTimeoutError::Timeout) => Err(format!(
            "the script took longer than {} ms",
            limits.time.as_millis()
        )),
        Err(mpsc::RecvTimeoutError::Disconnected) => Err("the script stopped unexpectedly".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prepare::{Draft, DraftBody};

    fn draft() -> Draft {
        Draft {
            name: "Get user".into(),
            method: "GET".into(),
            url: "{{base}}/users/1".into(),
            headers: vec![("Accept".into(), "application/json".into())],
            body: DraftBody::Raw {
                kind: "json".into(),
                text: "{\"a\":1}".into(),
            },
            path_params: vec![],
            timeout_ms: 0,
            follow_redirects: true,
            max_redirects: 5,
            forward_auth: true,
            encode_url: true,
            omit_headers: vec![],
            auth: thunderapi_collection::Auth::None,
            auth_source: None,
            auth_mode: "none".into(),
            tags: vec!["smoke".into()],
        }
    }

    fn state() -> State {
        let mut vars = StateVars::default();
        vars.environment
            .insert("base".into(), Json::String("https://api.test".into()));
        vars.collection
            .insert("base".into(), Json::String("http://wrong".into()));
        vars.env_name = "Local".into();
        State::new(draft(), vars)
    }

    #[test]
    fn a_script_is_read_without_running_it() {
        assert_eq!(check("const r = await bru.sleep(1);\nreturn;"), None);
        assert_eq!(check(""), None);
        let fault = check("const a = 1;\nconst b = ;\n").unwrap();
        assert_eq!(fault.line, 2, "{fault:?}");
        let fault = check("test(\"x\", () => {\n").unwrap();
        assert!(fault.line <= 2, "{fault:?}");
    }

    fn no_host() -> Host {
        Box::new(|op, _| Err(format!("{op}: no host in tests")))
    }

    fn before(code: &str) -> Program {
        Program {
            scripts: vec![("request".into(), code.into())],
            stop_on_error: true,
            ..Program::default()
        }
    }

    #[test]
    fn request_and_variables() {
        let out = run(
            &before(
                r#"
                req.setHeader('X-Trace', 42);
                req.deleteHeader('accept');
                req.setUrl(bru.interpolate(req.getUrl()) + '?x=1');
                const body = req.getBody();
                body.b = 2;
                req.setBody(body);
                bru.setVar('token', { id: 7 });
                bru.setEnvVar('seen', 'yes', { persist: true });
                console.log('env', bru.getEnvName(), req.getTags());
                "#,
            ),
            state(),
            no_host(),
            Limits::default(),
        )
        .unwrap();
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        assert_eq!(out.req.headers, [("X-Trace".to_owned(), "42".to_owned())]);
        assert_eq!(out.req.url, "https://api.test/users/1?x=1");
        assert_eq!(
            out.req.body,
            DraftBody::Raw {
                kind: "json".into(),
                text: "{\"a\":1,\"b\":2}".into()
            }
        );
        assert_eq!(
            out.vars.runtime.get("token"),
            Some(&serde_json::json!({"id": 7}))
        );
        assert_eq!(
            out.env_changes.get("seen"),
            Some(&VarChange {
                value: Some("yes".into()),
                deleted: false,
                persist: true
            })
        );
        assert_eq!(out.logs[0].text, "env Local [\n  \"smoke\"\n]");
    }

    #[test]
    fn tests_assertions_and_response_vars() {
        let mut s = state();
        s.res = Some(ScriptResponse {
            status: 200,
            status_text: "OK".into(),
            body: serde_json::json!({"data": {"items": [{"id": 1}, {"id": 2}]}, "token": "abc"}),
            response_time: 12,
            ..ScriptResponse::default()
        });
        let program = Program {
            response_vars: vec![ResponseVarSpec {
                name: "tok".into(),
                expression: "res.body.token".into(),
                scope: "runtime".into(),
            }],
            scripts: vec![(
                "request".into(),
                "bru.setVar('n', res('data.items[1].id'));".into(),
            )],
            assertions: vec![
                AssertionSpec {
                    expression: "res.status".into(),
                    operator: "eq".into(),
                    value: "200".into(),
                },
                AssertionSpec {
                    expression: "res.body.data.items".into(),
                    operator: "length".into(),
                    value: "3".into(),
                },
                AssertionSpec {
                    expression: "res('..id')".into(),
                    operator: "eq".into(),
                    value: "[1,2]".into(),
                },
            ],
            tests: vec![(
                "request".into(),
                r#"
                test('status', () => expect(res.getStatus()).to.equal(200));
                test('fails', () => expect(res.body.data.items).to.have.lengthOf(5));
                test('async', async () => { await bru.sleep(0); expect(1).to.be.a('number'); });
                test('chain', () => {
                  expect(res.body).to.have.property('data').that.has.property('items');
                  expect([1, 2]).to.deep.equal([1, 2]);
                  expect('hello').to.include('ell').and.not.include('x');
                  expect({ a: 1 }).to.have.keys('a');
                  expect(3).to.be.within(1, 5);
                  expect(res.body.data.items).to.have.length.above(1);
                });
                "#
                .into(),
            )],
            stop_on_error: false,
        };
        let host: Host = Box::new(|op, _| {
            if op == "sleep" {
                Ok(Json::Null)
            } else {
                Err(op.into())
            }
        });
        let out = run(&program, s, host, Limits::default()).unwrap();
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        assert_eq!(
            out.vars.runtime.get("tok"),
            Some(&Json::String("abc".into()))
        );
        assert_eq!(out.vars.runtime.get("n"), Some(&serde_json::json!(2)));
        let passed: Vec<bool> = out.assertions.iter().map(|a| a.passed).collect();
        assert_eq!(passed, [true, false, true], "{:?}", out.assertions);
        let tests: Vec<(&str, bool)> = out
            .tests
            .iter()
            .map(|t| (t.name.as_str(), t.passed))
            .collect();
        assert_eq!(
            tests,
            [
                ("status", true),
                ("fails", false),
                ("async", true),
                ("chain", true)
            ],
            "{:?}",
            out.tests
        );
        assert_eq!(
            out.tests[1].error.as_deref(),
            Some("expected [{\"id\":1},{\"id\":2}] to have a length of 5 but got 2")
        );
    }

    #[test]
    fn errors_stop_and_are_reported() {
        let program = Program {
            scripts: vec![
                ("collection".into(), "throw new Error('nope');".into()),
                ("request".into(), "bru.setVar('ran', true);".into()),
            ],
            stop_on_error: true,
            ..Program::default()
        };
        let out = run(&program, state(), no_host(), Limits::default()).unwrap();
        assert_eq!(
            out.errors,
            [ScriptError {
                label: "collection".into(),
                error: "nope".into()
            }]
        );
        assert!(out.vars.runtime.get("ran").is_none());
        let syntax = run(&before("const = ;"), state(), no_host(), Limits::default()).unwrap();
        assert_eq!(syntax.errors.len(), 1);
        assert!(
            syntax.errors[0].error.contains("SyntaxError"),
            "{:?}",
            syntax.errors
        );
    }

    #[test]
    fn runaway_scripts_end() {
        let out = run(
            &before("while (true) {}"),
            state(),
            no_host(),
            Limits::default(),
        )
        .unwrap();
        assert_eq!(out.errors.len(), 1, "{:?}", out.errors);
        let limits = Limits {
            time: Duration::from_millis(300),
            loop_iterations: u64::MAX,
            recursion: 400,
        };
        assert!(run(&before("while (true) {}"), state(), no_host(), limits).is_err());
    }

    #[test]
    fn host_calls_and_timers() {
        let host: Host = Box::new(|op, arg| match op {
            "send" => Ok(serde_json::json!({
                "status": 201, "statusText": "Created", "headers": {}, "body": {"echo": arg["url"]}
            })),
            "sleep" => Ok(Json::Null),
            "dynamic" => Ok(Json::String("fixed".into())),
            _ => Err(op.into()),
        });
        let out = run(
            &before(
                r#"
                const r = await bru.sendRequest({ url: 'https://x/y', method: 'post', data: { a: 1 } });
                bru.setVar('status', r.status);
                bru.setVar('echo', r.data.echo);
                await new Promise((resolve) => setTimeout(resolve, 50));
                bru.setVar('later', bru.interpolate('id-{{$guid}}'));
                "#,
            ),
            state(),
            host,
            Limits::default(),
        )
        .unwrap();
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        assert_eq!(
            out.vars.runtime.get("status"),
            Some(&serde_json::json!(201))
        );
        assert_eq!(
            out.vars.runtime.get("echo"),
            Some(&Json::String("https://x/y".into()))
        );
        assert_eq!(
            out.vars.runtime.get("later"),
            Some(&Json::String("id-fixed".into()))
        );
    }

    #[test]
    fn runner_controls() {
        let out = run(
            &before("bru.runner.setNextRequest('Login'); bru.runner.skipRequest();"),
            state(),
            no_host(),
            Limits::default(),
        )
        .unwrap();
        assert!(out.skip && out.next_request_set);
        assert_eq!(out.next_request.as_deref(), Some("Login"));
    }
}
