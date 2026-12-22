//! A request from the collection to the server and back, against a local server.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use thunderapi_collection::{Assertion, Auth, Body, Collection, KeyValue, Request, ResponseVar};
use thunderapi_engine::exec::{self, Context};
use thunderapi_engine::http::{self, Clients};
use thunderapi_engine::oauth2;
use thunderapi_engine::prepare;
use thunderapi_engine::runner::{self, Event, Options};
use thunderapi_engine::vars::Vars;
use tokio_util::sync::CancellationToken;

fn context(root: &std::path::Path) -> Context {
    Context {
        clients: Arc::new(Clients::default()),
        client_config: http::ClientConfig {
            verify_tls: true,
            ..http::ClientConfig::default()
        },
        certificates: Vec::new(),
        live: None,
        jar: Some(http::new_jar()),
        tokens: oauth2::new_tokens(),
        browser: Arc::new(|_| {}),
        limits: http::Limits::default(),
        script_limits: thunderapi_engine::script::Limits::default(),
        script_network: true,
        default_timeout: Duration::from_secs(10),
        cancel: CancellationToken::new(),
        handle: tokio::runtime::Handle::current(),
        run_request: None,
        mode: "standalone".into(),
        collection_name: "Test".into(),
        root: root.to_path_buf(),
    }
}

fn collection(dir: &std::path::Path, base: &str) -> Collection {
    let mut c = thunderapi_collection::tree::create(dir, "Test").unwrap();
    let mut info = c.info.clone();
    info.defaults.headers = vec![KeyValue::new("X-Collection", "1")];
    info.defaults.vars = vec![thunderapi_collection::Variable::new("base", base)];
    info.defaults.scripts.before = "req.setHeader('X-Before', 'collection');".into();
    c.save_info(info).unwrap();
    c
}

fn vars_for(c: &Collection) -> Vars {
    Vars {
        dotenv: c.dotenv.clone(),
        ..Vars::default()
    }
}

async fn send(c: &Collection, id: &str, vars: &mut Vars, ctx: &Context) -> exec::Outcome {
    let request = c.find(id).unwrap().request().unwrap().clone();
    let plan = prepare::plan(c, id, request);
    exec::execute(&plan, vars, ctx).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_with_scripts_assertions_and_tests() {
    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mut c = collection(dir.path(), &server.base);
    let mut r = Request::new("Echo", "POST", "{{base}}/echo?q={{q}}");
    r.body = Body::Json("{\"name\": \"{{name}}\"}".into());
    r.vars = vec![thunderapi_collection::Variable::new("name", "Ana")];
    r.scripts.before = "bru.setVar('q', 'from-script');".into();
    r.response_vars = vec![ResponseVar {
        name: "method".into(),
        expression: "res.body.method".into(),
        enabled: true,
        description: String::new(),
        scope: "runtime".into(),
    }];
    r.assertions = vec![Assertion {
        expression: "res.status".into(),
        operator: "eq".into(),
        value: "200".into(),
        enabled: true,
        description: String::new(),
    }];
    r.scripts.tests = r#"
        test('echo', () => {
          expect(res.body.query).to.equal('q=from-script');
          expect(JSON.parse(res.body.body)).to.deep.equal({ name: 'Ana' });
          expect(res.body.headers['x-collection']).to.equal('1');
          expect(res.body.headers['x-before']).to.equal('collection');
          expect(res.getHeader('content-type')).to.contain('json');
        });
    "#
    .into();
    let id = c.create_request("", r).unwrap();
    let ctx = context(dir.path());
    let mut vars = vars_for(&c);
    let outcome = send(&c, &id, &mut vars, &ctx).await;
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    assert!(
        outcome.script_errors.is_empty(),
        "{:?}",
        outcome.script_errors
    );
    assert!(
        outcome.passed(),
        "{:?} {:?}",
        outcome.tests,
        outcome.assertions
    );
    assert_eq!(vars.get("method").as_deref(), Some("POST"));
    let sent = outcome.sent.unwrap();
    assert_eq!(sent.header("content-type"), Some("application/json"));
}

#[tokio::test(flavor = "multi_thread")]
async fn redirects_cookies_digest_and_oauth2() {
    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mut c = collection(dir.path(), &server.base);
    let ctx = context(dir.path());

    let redirect = c
        .create_request("", Request::new("Redirect", "GET", "{{base}}/redirect"))
        .unwrap();
    let mut vars = vars_for(&c);
    let o = send(&c, &redirect, &mut vars, &ctx).await;
    let response = o.response.unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(response.redirects.len(), 1);
    assert_eq!(response.json().unwrap()["query"], "from=redirect");

    let cookie = c
        .create_request("", Request::new("Cookie", "GET", "{{base}}/cookie"))
        .unwrap();
    send(&c, &cookie, &mut vars, &ctx).await;
    let echo = c
        .create_request("", Request::new("Echo", "GET", "{{base}}/echo"))
        .unwrap();
    let o = send(&c, &echo, &mut vars, &ctx).await;
    assert_eq!(
        o.response.unwrap().json().unwrap()["headers"]["cookie"],
        "sid=abc123"
    );
    assert_eq!(http::cookies(ctx.jar.as_ref().unwrap()).len(), 1);

    let mut digest = Request::new("Digest", "GET", "{{base}}/digest");
    let mut auth = Auth::new("digest");
    auth.set_field("username", "user");
    auth.set_field("password", "pass");
    digest.auth = auth;
    let id = c.create_request("", digest).unwrap();
    let o = send(&c, &id, &mut vars, &ctx).await;
    assert_eq!(o.response.unwrap().status, 200);

    let mut oauth = Request::new("OAuth", "GET", "{{base}}/echo");
    let mut auth = Auth::new("oauth2");
    auth.set_field("accessTokenUrl", "{{base}}/token");
    auth.set_field("credentials.clientId", "id");
    auth.set_field("credentials.clientSecret", "secret");
    oauth.auth = auth;
    oauth.scripts.tests = "test('token var', () => expect(bru.interpolate('{{$oauth2.credentials.access_token}}')).to.equal('tok123'));".into();
    let id = c.create_request("", oauth).unwrap();
    let o = send(&c, &id, &mut vars, &ctx).await;
    assert!(o.error.is_none(), "{:?}", o.error);
    assert_eq!(
        o.response.unwrap().json().unwrap()["headers"]["authorization"],
        "Bearer tok123"
    );
    assert_eq!(ctx.tokens.lock().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn timeouts_and_cancelling() {
    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mut c = collection(dir.path(), &server.base);
    let mut slow = Request::new("Slow", "GET", "{{base}}/slow");
    slow.settings.timeout = thunderapi_collection::Setting::Set(200);
    let id = c.create_request("", slow).unwrap();
    let ctx = context(dir.path());
    let mut vars = vars_for(&c);
    let o = send(&c, &id, &mut vars, &ctx).await;
    assert_eq!(o.error.as_deref(), Some("no answer within 200 ms"));

    let mut slow = Request::new("Slow 2", "GET", "{{base}}/slow");
    slow.settings.timeout = thunderapi_collection::Setting::Set(0);
    let id = c.create_request("", slow).unwrap();
    let ctx = context(dir.path());
    let cancel = ctx.cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        cancel.cancel();
    });
    let o = send(&c, &id, &mut vars, &ctx).await;
    assert_eq!(o.error.as_deref(), Some("cancelled"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_runner_follows_scripts() {
    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mut c = collection(dir.path(), &server.base);
    let mut first = Request::new("First", "GET", "{{base}}/status/200");
    first.scripts.after =
        "bru.setVar('count', (bru.getVar('count') || 0) + 1); bru.runner.setNextRequest('Third');"
            .into();
    c.create_request("", first).unwrap();
    let mut second = Request::new("Second", "GET", "{{base}}/status/500");
    second.tags = vec!["slow".into()];
    c.create_request("", second).unwrap();
    let mut third = Request::new("Third", "GET", "{{base}}/status/{{code}}");
    third.assertions = vec![Assertion {
        expression: "res.status".into(),
        operator: "eq".into(),
        value: "201".into(),
        enabled: true,
        description: String::new(),
    }];
    c.create_request("", third).unwrap();
    let mut fourth = Request::new("Fourth", "GET", "{{base}}/status/200");
    fourth.scripts.before = "bru.runner.skipRequest();".into();
    c.create_request("", fourth).unwrap();

    let ctx = context(dir.path());
    let options = Options {
        iterations: 2,
        data: runner::parse_data("code\n201\n404\n").unwrap(),
        ..Options::default()
    };
    let ids = runner::selection(&c, "", &options);
    assert_eq!(ids.len(), 4);
    let mut vars = vars_for(&c);
    let events = Arc::new(Mutex::new(Vec::new()));
    let log = events.clone();
    let mut on_event = move |e: Event| {
        if let Event::Finished {
            name,
            iteration,
            outcome,
            ..
        } = e
        {
            log.lock()
                .unwrap()
                .push((iteration, name, outcome.passed(), outcome.skipped));
        }
    };
    let summary = runner::run(
        Arc::new(c.clone()),
        ids,
        &mut vars,
        &ctx,
        &options,
        &mut on_event,
    )
    .await;
    let seen = events.lock().unwrap().clone();
    assert_eq!(
        seen,
        [
            (1, "First".to_owned(), true, false),
            (1, "Third".to_owned(), true, false),
            (1, "Fourth".to_owned(), true, true),
            (2, "First".to_owned(), true, false),
            (2, "Third".to_owned(), false, false),
            (2, "Fourth".to_owned(), true, true),
        ]
    );
    assert_eq!(summary.requests, 6);
    assert_eq!(summary.skipped, 2);
    assert_eq!(summary.failed, 1);
    assert_eq!(vars.get("count").as_deref(), Some("2"));

    let excluded = runner::selection(
        &c,
        "",
        &Options {
            tags_exclude: vec!["slow".into()],
            ..Options::default()
        },
    );
    assert_eq!(excluded.len(), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn redirects_to_another_server_leave_the_credentials() {
    let server = support::start().await;
    let other = support::start().await;
    let port = other.base.rsplit(':').next().unwrap().to_owned();
    let dir = tempfile::tempdir().unwrap();
    let mut c = collection(dir.path(), &server.base);
    let mut r = Request::new("Go", "GET", format!("{{{{base}}}}/to/{port}"));
    r.auth = Auth::new("apikey");
    r.auth.set_field("key", "X-Api-Key");
    r.auth.set_field("value", "k3y");
    r.headers = vec![
        KeyValue::new("Cookie", "own=1"),
        KeyValue::new("Authorization", "Bearer t"),
    ];
    r.settings.forward_auth = false;
    let id = c.create_request("", r.clone()).unwrap();
    let ctx = context(dir.path());
    let echo = |o: &exec::Outcome| o.response.as_ref().unwrap().json().unwrap()["headers"].clone();
    let headers = echo(&send(&c, &id, &mut vars_for(&c), &ctx).await);
    for gone in ["cookie", "authorization", "x-api-key"] {
        assert!(headers[gone].is_null(), "{gone}: {headers}");
    }
    // Back in the same server they stay.
    r.name = "Same".into();
    r.url = "{{base}}/redirect".into();
    let id = c.create_request("", r).unwrap();
    let headers = echo(&send(&c, &id, &mut vars_for(&c), &ctx).await);
    assert_eq!(headers["x-api-key"], "k3y");
    assert_eq!(headers["authorization"], "Bearer t");
    assert_eq!(headers["cookie"], "own=1");
    let head = Request::new("Head", "HEAD", "{{base}}/set-303");
    let id = c.create_request("", head).unwrap();
    let o = send(&c, &id, &mut vars_for(&c), &ctx).await;
    assert!(o.response.unwrap().body.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_url_in_the_query_and_no_scheme() {
    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mut c = collection(dir.path(), &server.base);
    let host = server.base.trim_start_matches("http://");
    let mut r = Request::new("Q", "GET", format!("{host}/:what?to=http://x.test/:what"));
    r.params = vec![thunderapi_collection::Param {
        name: "what".into(),
        value: "echo".into(),
        kind: thunderapi_collection::ParamKind::Path,
        enabled: true,
        description: String::new(),
    }];
    let id = c.create_request("", r).unwrap();
    let o = send(&c, &id, &mut vars_for(&c), &context(dir.path())).await;
    let body = o.response.expect("a response").json().unwrap();
    assert_eq!(body["query"], "to=http://x.test/:what");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stream_is_seen_while_it_comes_and_kept_when_stopped() {
    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mut c = collection(dir.path(), &server.base);
    let mut r = Request::new("Events", "GET", "{{base}}/events");
    // The limit is for the answer to start, not for the stream.
    r.settings.timeout = thunderapi_collection::Setting::Set(400);
    let id = c.create_request("", r).unwrap();
    let mut ctx = context(dir.path());
    let live = http::Live::default();
    ctx.live = Some(live.clone());
    let cancel = ctx.cancel.clone();
    let seen = live.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(900)).await;
        assert!(
            http::sse_events(
                &String::from_utf8_lossy(&seen.lock().unwrap().stream),
                false
            )
            .len()
                > 3
        );
        cancel.cancel();
    });
    let o = send(&c, &id, &mut vars_for(&c), &ctx).await;
    let response = o.response.expect("what arrived");
    assert!(response.stopped);
    let events = http::sse_events(&response.text(), false);
    assert!(events.len() > 8, "{}", events.len());
    assert_eq!(events[2].data, "{\"n\":2}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_websocket_talks_both_ways() {
    use thunderapi_engine::ws::{self, Command};
    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let c = collection(dir.path(), &server.base);
    let mut r = Request::new(
        "Chat",
        "GET",
        server.base.replace("http://", "ws://") + "/ws",
    );
    r.auth = Auth::new("bearer");
    r.auth.set_field("token", "{{t}}");
    let plan = prepare::plan(&c, "", r.clone());
    let mut vars = vars_for(&c);
    vars.set_runtime("t", "abc".into());
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    tx.send(Command::Send("one".into())).unwrap();
    tx.send(Command::Send("bye".into())).unwrap();
    let mut events = Vec::new();
    ws::run(
        &plan,
        &mut vars,
        &context(dir.path()),
        Duration::ZERO,
        rx,
        &mut |e| events.push(e),
    )
    .await;
    assert!(
        matches!(events[0], ws::Event::Connected { .. }),
        "{events:?}"
    );
    assert!(events.contains(&ws::Event::Received("hello Bearer abc".into())));
    assert!(events.contains(&ws::Event::Received("echo one".into())));
    assert!(
        matches!(events.last(), Some(ws::Event::Closed { error: false, .. })),
        "{events:?}"
    );
    // A server that doesn't speak it.
    r.url = "{{base}}/echo".into();
    let plan = prepare::plan(&c, "", r);
    let (_tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let mut events = Vec::new();
    ws::run(
        &plan,
        &mut vars,
        &context(dir.path()),
        Duration::ZERO,
        rx,
        &mut |e| events.push(e),
    )
    .await;
    assert!(
        matches!(&events[..], [ws::Event::Closed { error: true, reason }] if reason.contains("200")),
        "{events:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn questions_are_asked_and_missing_variables_found_everywhere() {
    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mut c = collection(dir.path(), &server.base);
    let mut r = Request::new("Ask", "POST", "{{base}}/echo?u={{?User name}}");
    r.body = Body::Json("{\"a\": \"{{inBody}}\", \"b\": {{?Age}}}".into());
    r.auth = Auth::new("bearer");
    r.auth.set_field("token", "{{inAuth}}");
    let id = c.create_request("", r.clone()).unwrap();
    let plan = prepare::plan(&c, &id, r);
    let mut vars = vars_for(&c);
    assert_eq!(prepare::questions(&plan, &vars), ["Age", "User name"]);
    let mut ctx = context(dir.path());
    let o = exec::execute(&plan, &mut vars, &ctx).await;
    assert!(o.error.unwrap().contains("{{?Age}}"));
    ctx.mode = "runner".into();
    assert!(exec::execute(&plan, &mut vars, &ctx).await.skipped);
    vars.answers = vec![
        ("Age".into(), "4".into()),
        ("User name".into(), "ana".into()),
    ];
    let o = exec::execute(&plan, &mut vars, &ctx).await;
    assert_eq!(o.missing, ["inAuth", "inBody"]);
    let echo = o.response.unwrap().json().unwrap();
    assert_eq!(echo["query"], "u=ana");
    assert!(echo["body"].as_str().unwrap().contains("\"b\": 4"));
}

#[test]
fn certificates_go_to_their_servers() {
    let rule = |host: &str| exec::CertRule {
        host: host.into(),
        cert: http::ClientCert::Pem {
            cert: "c.pem".into(),
            key: "k.pem".into(),
        },
    };
    assert!(rule("api.test").matches("https://api.test/x"));
    assert!(!rule("api.test").matches("https://evil-api.test/x"));
    assert!(rule("*.test").matches("https://api.test:8443/x"));
    assert!(!rule("*.test").matches("https://apitest/x"));
    assert!(rule("api.test:8443").matches("https://api.test:8443/"));
    assert!(!rule("api.test:8443").matches("https://api.test/"));
}
