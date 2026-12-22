# Contributing to ThunderAPI

Thanks for helping. Bug reports, ideas and pull requests are all welcome.

- **Bugs and ideas:** open an [issue](https://github.com/oscar-develop/thunderapi/issues/new/choose). For a bug, say your
  Windows version, what you did and what you expected. If a collection is involved, a small one that shows the problem
  helps a lot; remove any real tokens or passwords from it first.
- **Security problems:** please don't open a public issue. See [SECURITY.md](SECURITY.md).
- **Pull requests:** for anything bigger than a small fix, open an issue first so we can agree on the approach.
  Keep each pull request to one change.

The main requirements of ThunderAPI: the window never waits (every file read, request, script and comparison runs off
the window's thread), and a collection written by ThunderAPI is one Bruno reads the same way, with nothing it doesn't
understand lost. Why things are built the way they are: [docs/DECISIONS.md](docs/DECISIONS.md).

## Layout

| Folder | What it has |
|---|---|
| `app/` | The window: shell, collection list, collection tabs (tree, request editor, response, runner, comparator, environments), settings, widgets |
| `crates/core` | Settings, collection list, storage thread, keyring, interface texts type, the window ↔ worker link |
| `crates/collection` | Reads and writes OpenCollection YAML folders as Bruno does; the file watcher |
| `crates/engine` | Variables, auth, HTTP, OAuth 2.0, cURL parsing, code generation, the JavaScript sandbox and the runner |
| `crates/compare` | Captures and the comparison of two responses (JSON, text and headers) with its rules |
| `crates/import` | Postman, Insomnia, OpenAPI/Swagger, HAR and cURL to OpenCollection |
| `assets/brand` | Logo and icons (`node make-icons.cjs` regenerates them) |
| `packaging/windows` | Inno Setup installer, WiX MSI and `package.ps1` |
| `dev/demo` | A collection against public test APIs to try things on |

## Building

```powershell
cargo run --release
```

Rust 1.96 or later.

Command-line options for development:

| Option | What it does |
|---|---|
| `<collection>…` or `--open <collection>` | Open these collection folders in tabs |
| `--config-dir <folder>` | Use another settings folder |
| `--screenshot <png>` | Save a screenshot and exit. Accepts `--click x,y`, `--double-click x,y`, `--right-click x,y`, `--drag x,y,x,y`, `--type text`, `--enter`, `--key ctrl+enter` and `--wait` before it, and `--window 1400x860` to set the window size |

For example, to see the demo collection with a request sent, without touching your own settings:

```powershell
cargo run --release -- dev\demo --config-dir target\try --window 1400x860
```

## Checks

Every pull request must pass these:

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

`unwrap`, `expect` and `panic!` are clippy errors outside tests, and `unsafe` is forbidden. The engine tests run their
own local HTTP servers, so they don't need the internet. The collection tests read and write the folders in
`crates/collection/tests/fixtures` and check that what Bruno wrote comes back byte for byte when nothing changed. The
importer tests read an example file of each tool. The interface tests (egui_kittest) drive the real window: open a
collection, edit a request and save it, and an old `.bru` collection being explained instead of opened.

## Style

Code, comments, documentation and commit messages in English. New interface texts go in `app/src/i18n.rs` in Spanish,
Catalan and English. Errors are shown in the window, never as a panic. Secrets never go to a YAML file or a log.
