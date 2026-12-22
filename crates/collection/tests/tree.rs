//! A whole collection on disk: opening, saving without changes, and editing it.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};

use thunderapi_collection::tree::{self, Collection, Error};
use thunderapi_collection::{Auth, Body, Environment, Request, RequestKind, Variable, WsMessage};

/// A copy of the sample collection in a temporary folder.
fn sample() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample");
    copy(&src, dir.path());
    let root = dir.path().to_owned();
    (dir, root)
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            // Git may check the files out with CRLF: the tests work with LF, as Bruno writes.
            let text = std::fs::read_to_string(entry.path())
                .unwrap()
                .replace("\r\n", "\n");
            std::fs::write(target, text).unwrap();
        }
    }
}

fn snapshot(root: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, String)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(base, &path, out);
            } else {
                let rel = path
                    .strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push((rel, std::fs::read_to_string(&path).unwrap()));
            }
        }
    }
    walk(root, root, &mut out);
    out.sort();
    out
}

#[test]
fn opens_in_bruno_s_order() {
    let (_dir, root) = sample();
    let c = Collection::open(&root).unwrap();
    assert_eq!(c.name(), "Sample");
    let top: Vec<&str> = c.items.iter().map(|n| n.name.as_str()).collect();
    // Folders first (Users has seq 1, orders none), then the requests by seq.
    assert_eq!(top, ["Users", "orders", "Health", "Chat"]);
    let users: Vec<&str> = c.items[0]
        .children()
        .iter()
        .map(|n| n.name.as_str())
        .collect();
    assert_eq!(users, ["List users", "Create user"]);
    assert!(matches!(c.items[3].request(), Some(r) if r.kind == RequestKind::Websocket));
    assert_eq!(c.environments.len(), 2);
    assert!(c.environments[0].env.variables[1].secret);
    assert_eq!(c.dotenv, [("API_KEY".to_owned(), "abc123".to_owned())]);
    assert!(matches!(c.info.defaults.auth, Auth::Mode(_)));
    assert!(c.problems.is_empty(), "{:?}", c.problems);
    let path: Vec<&str> = c
        .ancestors("users/Create user.yml")
        .iter()
        .map(|n| n.id.as_str())
        .collect();
    assert_eq!(path, ["users"]);
}

#[test]
fn saving_unchanged_items_writes_nothing() {
    let (_dir, root) = sample();
    let before = snapshot(&root);
    let mut c = Collection::open(&root).unwrap();
    for node in c.requests().into_iter().cloned().collect::<Vec<_>>() {
        let request = node.request().unwrap().clone();
        // Files written by Bruno come out identical, so nothing is written.
        if node.id != "Health.yml" && node.id != "orders/Get order.yml" {
            assert!(!c.save_request(&node.id, request).unwrap(), "{}", node.id);
        }
    }
    let info = c.info.clone();
    assert!(!c.save_info(info).unwrap());
    for env in c.environments.clone() {
        let name = env.env.name.clone();
        assert!(!c.save_environment(&name, env.env).unwrap());
    }
    assert_eq!(snapshot(&root), before);
}

#[test]
fn an_edit_keeps_unknown_keys_and_touches_one_file() {
    let (_dir, root) = sample();
    let before = snapshot(&root);
    let mut c = Collection::open(&root).unwrap();
    let id = "users/Create user.yml";
    let mut request = c.find(id).unwrap().request().unwrap().clone();
    request.body = Body::Json("{\n  \"name\": \"Eva\"\n}".into());
    assert!(c.save_request(id, request).unwrap());
    let after = snapshot(&root);
    let changed: Vec<&String> = after
        .iter()
        .zip(&before)
        .filter(|(a, b)| a != b)
        .map(|(a, _)| &a.0)
        .collect();
    assert_eq!(changed, [id]);
    let text = std::fs::read_to_string(root.join(id)).unwrap();
    assert!(text.contains("x-other-tool:\n  keep: this"));
    assert!(text.contains("\"name\": \"Eva\""));
    // Reopened, it reads the same.
    let again = Collection::open(&root).unwrap();
    assert_eq!(
        again.find(id).unwrap().request(),
        c.find(id).unwrap().request()
    );
}

#[test]
fn a_file_changed_by_another_program_is_not_overwritten() {
    let (_dir, root) = sample();
    let mut c = Collection::open(&root).unwrap();
    let id = "users/List users.yml";
    std::fs::write(
        root.join(id),
        "info:\n  name: Changed elsewhere\n  type: http\n",
    )
    .unwrap();
    let mut request = c.find(id).unwrap().request().unwrap().clone();
    request.url = "{{baseUrl}}/people".into();
    assert!(matches!(
        c.save_request(id, request),
        Err(Error::Conflict(_))
    ));
    assert!(c.reload_file(id).unwrap());
    assert_eq!(c.find(id).unwrap().name, "Changed elsewhere");
}

#[test]
fn create_rename_move_clone_and_delete() {
    let (_dir, root) = sample();
    let mut c = Collection::open(&root).unwrap();
    let id = c
        .create_request(
            "users",
            Request::new("Delete user", "DELETE", "{{baseUrl}}/users/1"),
        )
        .unwrap();
    assert_eq!(id, "users/Delete user.yml");
    assert_eq!(c.find(&id).unwrap().request().unwrap().seq, Some(3.0));
    let renamed = c.rename(&id, "Remove user").unwrap();
    assert_eq!(renamed, "users/Remove user.yml");
    assert!(root.join(&renamed).is_file() && !root.join(&id).exists());
    let folder = c.create_folder("", "Admin").unwrap();
    assert!(root.join("Admin/folder.yml").is_file());
    let moved = c.move_to(&renamed, &folder).unwrap();
    assert_eq!(moved, "Admin/Remove user.yml");
    let copy = c.clone_request(&moved, "Remove user copy").unwrap();
    assert!(root.join(&copy).is_file());
    c.delete(&folder).unwrap();
    assert!(!root.join("Admin").exists());
    assert!(c.find(&copy).is_none());
    assert!(matches!(
        c.create_request("", Request::new("Health", "GET", "/")),
        Err(Error::Exists(_))
    ));
    // Bruno reads what ThunderAPI wrote: same shape as its own files.
    let reopened = Collection::open(&root).unwrap();
    assert_eq!(reopened.requests().len(), c.requests().len());
}

#[test]
fn environments_keep_secrets_out_of_the_files() {
    let (_dir, root) = sample();
    let mut c = Collection::open(&root).unwrap();
    let env = Environment {
        name: "Staging".into(),
        variables: vec![
            Variable::new("baseUrl", "https://staging.example.com"),
            Variable {
                secret: true,
                ..Variable::new("token", "do-not-write")
            },
        ],
        ..Environment::default()
    };
    c.save_environment("", env.clone()).unwrap();
    let text = std::fs::read_to_string(root.join("environments/Staging.yml")).unwrap();
    assert!(!text.contains("do-not-write"));
    let mut renamed = env;
    renamed.name = "Pre".into();
    c.save_environment("Staging", renamed).unwrap();
    assert!(root.join("environments/Pre.yml").is_file());
    assert!(!root.join("environments/Staging.yml").exists());
    c.delete_environment("Pre").unwrap();
    assert!(!root.join("environments/Pre.yml").exists());
}

#[test]
fn old_bru_collections_are_recognised() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("bruno.json"), "{}").unwrap();
    assert!(matches!(
        Collection::open(dir.path()),
        Err(Error::Legacy(_))
    ));
    let empty = tempfile::tempdir().unwrap();
    assert!(matches!(
        Collection::open(empty.path()),
        Err(Error::NotACollection(_))
    ));
}

#[test]
fn a_new_collection_is_valid_opencollection() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("New API");
    let c = tree::create(&root, "New API").unwrap();
    assert_eq!(c.name(), "New API");
    assert_eq!(
        std::fs::read_to_string(root.join("opencollection.yml")).unwrap(),
        "opencollection: 1.0.0\n\ninfo:\n  name: New API\nbundled: false\nextensions: {}\n"
    );
}

#[test]
fn websocket_messages_are_written_as_bruno_does() {
    let (_dir, root) = sample();
    let mut c = Collection::open(&root).unwrap();
    let chat = c.find("Chat.yml").unwrap().request().unwrap().clone();
    assert_eq!(chat.messages.len(), 2);
    assert_eq!(chat.messages[0].title, "hello");
    assert!(chat.messages[0].selected);
    assert_eq!(chat.messages[1].data, "bye");
    assert_eq!(chat.settings.keep_alive, 5000);
    // A single message without a name is written without the list.
    let mut one = Request::websocket("One", "wss://example.com");
    one.messages = vec![WsMessage {
        kind: "text".into(),
        data: "ping".into(),
        ..WsMessage::default()
    }];
    let id = c.create_request("", one.clone()).unwrap();
    let text = std::fs::read_to_string(root.join(&id)).unwrap();
    assert!(
        text.contains("  message:\n    type: text\n    data: ping\n"),
        "{text}"
    );
    assert!(!text.contains("http:"), "{text}");
    let again = Collection::open(&root).unwrap();
    let read = again.find(&id).unwrap().request().unwrap();
    assert_eq!(read.messages, one.messages);
}
