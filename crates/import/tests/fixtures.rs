#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! The importers against example files of each tool, written for these tests.

use thunderapi_collection::{Body, Request};
use thunderapi_import::{Format, Imported, Item, detect, import, write};

fn fixture(name: &str) -> String {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// Every request of the tree with the names of its folders, in order.
fn requests(imported: &Imported) -> Vec<(String, Request)> {
    fn walk(items: &[Item], prefix: &str, out: &mut Vec<(String, Request)>) {
        for item in items {
            match item {
                Item::Folder { folder, children } => {
                    walk(children, &format!("{prefix}{}/", folder.name), out)
                }
                Item::Request(r) => out.push((format!("{prefix}{}", r.name), (**r).clone())),
            }
        }
    }
    let mut out = Vec::new();
    walk(&imported.items, "", &mut out);
    out
}

fn find<'a>(all: &'a [(String, Request)], path: &str) -> &'a Request {
    all.iter()
        .find(|(p, _)| p == path)
        .map(|(_, r)| r)
        .unwrap_or_else(|| {
            let names: Vec<_> = all.iter().map(|(p, _)| p.as_str()).collect();
            panic!("no request {path} in {names:?}")
        })
}

#[test]
fn postman_collection() {
    let text = fixture("postman.json");
    assert_eq!(detect(&text).unwrap().0, Format::Postman);
    let imported = import(&text).unwrap();
    assert_eq!(imported.info.name, "Store API");
    assert_eq!(imported.info.defaults.auth.kind(), "bearer");
    assert_eq!(imported.info.defaults.auth.field("token"), "{{token}}");
    assert!(
        imported
            .info
            .defaults
            .vars
            .iter()
            .any(|v| v.name == "baseUrl" && v.value == "https://api.example.test")
    );
    assert_eq!(imported.report.requests, 3);
    assert_eq!(imported.report.folders, 1);

    let all = requests(&imported);
    let list = find(&all, "Products/List products");
    assert_eq!(list.method, "GET");
    assert_eq!(list.url, "{{baseUrl}}/products?limit=10");
    assert!(
        list.params
            .iter()
            .any(|p| p.name == "limit" && p.value == "10")
    );
    assert!(list.headers.iter().any(|h| h.name == "Accept"));
    assert!(
        list.scripts.tests.contains("bru.setEnvVar"),
        "{}",
        list.scripts.tests
    );
    assert!(
        !list.scripts.tests.contains("pm."),
        "{}",
        list.scripts.tests
    );

    let create = find(&all, "Products/Create product");
    assert_eq!(create.auth.kind(), "basic");
    assert_eq!(create.auth.field("username"), "admin");
    assert_eq!(create.body, Body::Json("{\"name\": \"Lamp\"}".into()));

    let login = find(&all, "Login");
    match &login.body {
        Body::FormUrlEncoded(fields) => {
            assert_eq!(fields.len(), 2);
            assert_eq!(fields[1].value, "{{password}}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn postman_environment_keeps_secrets_out_of_the_files() {
    let text = fixture("postman_environment.json");
    assert_eq!(detect(&text).unwrap().0, Format::PostmanEnvironment);
    let imported = import(&text).unwrap();
    assert_eq!(imported.environments.len(), 1);
    let env = &imported.environments[0];
    assert_eq!(env.name, "Staging");
    let password = env.variables.iter().find(|v| v.name == "password").unwrap();
    assert!(password.secret);

    // Written to disk, the secret's value is not in the YAML.
    let dir = tempfile::tempdir().unwrap();
    let mut with_env = import(&fixture("postman.json")).unwrap();
    with_env.environments = imported.environments.clone();
    let collection = write(&dir.path().join("store"), &with_env).unwrap();
    let mut found = false;
    for entry in std::fs::read_dir(collection.root.join("environments")).unwrap() {
        let yaml = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        assert!(!yaml.contains("hunter2"), "{yaml}");
        found |= yaml.contains("staging.example.test");
    }
    assert!(found);
}

#[test]
fn insomnia_v4() {
    let text = fixture("insomnia_v4.json");
    assert_eq!(detect(&text).unwrap().0, Format::Insomnia);
    let imported = import(&text).unwrap();
    assert_eq!(imported.info.name, "Weather");
    let all = requests(&imported);
    let today = find(&all, "Forecast/Today");
    assert_eq!(today.url, "{{host}}/today?city=Girona");
    assert!(today.headers.iter().any(|h| h.value == "{{keys.api}}"));
    assert!(today.params.iter().any(|p| p.name == "city"));
    let report = find(&all, "Report");
    assert_eq!(report.method, "POST");
    assert_eq!(report.body, Body::Json("{\"ok\": true}".into()));

    let vars = &imported.info.defaults.vars;
    assert!(vars.iter().any(|v| v.name == "host"));
    assert!(
        vars.iter()
            .any(|v| v.name == "keys.api" && v.value == "abc")
    );
}

#[test]
fn openapi() {
    let text = fixture("openapi.yaml");
    assert_eq!(detect(&text).unwrap().0, Format::OpenApi);
    let imported = import(&text).unwrap();
    assert_eq!(imported.info.name, "Pets");
    assert!(
        imported
            .info
            .defaults
            .vars
            .iter()
            .any(|v| v.name == "baseUrl" && v.value == "https://pets.example.test/v1")
    );
    let all = requests(&imported);
    let list = find(&all, "pets/List pets");
    assert_eq!(list.url, "{{baseUrl}}/pets");
    assert!(list.params.iter().any(|p| p.name == "limit"));
    let get = find(&all, "pets/Get a pet");
    assert_eq!(get.url, "{{baseUrl}}/pets/:petId");
    let add = find(&all, "pets/Add a pet");
    match &add.body {
        Body::Json(json) => assert!(json.contains("Rex"), "{json}"),
        other => panic!("{other:?}"),
    }
    find(&all, "Health");

    // The security scheme is the collection's auth.
    let auth = &imported.info.defaults.auth;
    assert_eq!(auth.kind(), "apikey");
    assert_eq!(auth.field("key"), "X-Api-Key");
}

#[test]
fn har_drops_credentials() {
    let text = fixture("sample.har");
    assert_eq!(detect(&text).unwrap().0, Format::Har);
    let imported = import(&text).unwrap();
    let all = requests(&imported);
    assert_eq!(all.len(), 2);
    let get = &all[0].1;
    assert_eq!(get.method, "GET");
    assert!(get.headers.iter().any(|h| h.name == "Accept"));
    assert!(
        !get.headers
            .iter()
            .any(|h| h.name.eq_ignore_ascii_case("cookie")
                || h.name.eq_ignore_ascii_case("authorization"))
    );
    assert_eq!(all[1].1.body, Body::Json("{\"sku\": \"A1\"}".into()));
}

#[test]
fn every_fixture_writes_a_collection_that_reads_back() {
    for name in [
        "postman.json",
        "insomnia_v4.json",
        "openapi.yaml",
        "sample.har",
    ] {
        let imported = import(&fixture(name)).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let written = write(&dir.path().join("c"), &imported).unwrap();
        let read = thunderapi_collection::Collection::open(&written.root).unwrap();
        let count = read.requests_under("").len();
        assert_eq!(count, requests(&imported).len(), "{name}");
    }
}
