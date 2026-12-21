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
