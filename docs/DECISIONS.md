# Design decisions

Choices that were not obvious, with the reason for each. When one changes, update its entry instead of adding a new
one that contradicts it.

## Collections

**Bruno's YAML format (OpenCollection), not a format of our own.** A collection is a folder of plain files that people
already keep in Git and open in Bruno. Reading and writing the same files means nobody has to migrate, a team can mix
Bruno and ThunderAPI, and a pull request shows a request's change as a small YAML diff. ThunderAPI has no database and no
cloud copy of a collection.

**Written the way Bruno writes it.** Saving changes the YAML document that was read, in place: keys in Bruno's order,
Bruno's rules for what is left out when empty, and every key ThunderAPI doesn't know (another tool's `x-…` keys, fields
of a newer Bruno) kept. A file that wasn't changed is not rewritten, so its comments and formatting stay. The tests
check that each fixture written by Bruno comes back byte for byte.

**No `.bru` support.** Bruno's original format is a language of its own that Bruno itself is moving away from. Writing
a second parser and writer for it would double the risk of damaging someone's collection. ThunderAPI detects a `.bru`
collection and explains how to convert it in Bruno.

**One worker thread per collection owns its files.** The window never reads or writes a file. Each open collection has
a thread that holds the `Collection` and the file watcher, takes commands (save a request, rename, move, reorder,
delete…) and answers with a new snapshot (`Arc<Collection>`) that the window just swaps in. A save only happens if the
file on disk is still the one that was read; if something else changed it (a `git pull`, an editor), the save is refused
with a message instead of overwriting that change, and the new version is loaded.

**Changes from outside are picked up file by file.** The watcher's events are gathered for a moment and only the files
that changed are read again, so a `git checkout` of a big collection doesn't read everything twice, and an open request
with no unsaved edits shows the new version.

## Requests and the engine

**reqwest with rustls, one client per configuration.** The HTTP clients are cached by their settings (TLS checks, extra
authorities, proxy, redirects, timeout), so requests reuse connections and a change of settings gets a new client.
Certificates are checked by default with the system's authorities (and any added in Settings). Turning checks off is a
setting, never a silent fallback, and the status bar says so while it is off.

**Variables resolve in Bruno's order.** Runtime variables (set by scripts) > request > folder > environment >
collection > global; `{{process.env.NAME}}` reads the collection's `.env` file, `{{$…}}` are the dynamic variables, and
`{{$oauth2.<id>.<field>}}` reads a fetched token. Headers, auth and scripts are inherited from the collection and the
folders the same way Bruno does it, so a request sends the same thing in both.

**Scripts run in Boa, not in Node or V8.** Boa is an embeddable JavaScript engine written in Rust: no native runtime to
ship, nothing that can reach the file system or start programs unless we give it a function to do so. Each run gets a
fresh context in its own thread, with limits on loops and recursion and a time limit. The state goes in and comes back
as JSON. Bruno's API (`req`, `res`, `bru`, `test`, `expect`) is written in a small JavaScript prelude on top. The cost is
that npm modules (`require`) are not available; [SCRIPTING.md](SCRIPTING.md) lists what is.

**The suggestions of the script editor come from a table, not from the engine.** `script_api.rs` has every name with how
it is called and its explanation in the three languages; the suggestions, the tooltips and the list under the editor read
it, and a test compares it with the real API, in both directions. The syntax check is Boa's own parser, on a thread of
its own and once the text has rested for a moment.

**OAuth 2.0 tokens live in memory.** They are fetched when asked (or automatically before a request, if the request
says so), refreshed with their refresh token, and forgotten when ThunderAPI closes. The authorization-code and implicit
flows open the system browser and wait on a loopback address (`http://127.0.0.1:…`); a desktop app can't catch a
callback anywhere else, so the dialog says so instead of waiting forever.

**WebSocket uses the same HTTP client.** The connection starts as a request with the same TLS checks, authorities, proxy,
cookies and auth as any other, only without HTTP/2. The comparator and the runner leave WebSocket requests out: a
conversation has no single response to compare or check.

**gRPC requests are kept, not sent.** Bruno collections can have them; ThunderAPI opens and saves them without losing
anything, and says that they can't be sent from ThunderAPI yet. The same for NTLM authentication.

**Bodies have a limit in memory.** The history stops keeping bodies at 64 MB in total and a run of the runner at 128 MB,
so a long run over large responses doesn't fill the memory. Status, headers and tests are always kept.

**A variable without a value in the host stops the request and is named.** Sent as it is, the braces would end up as an
error about the URL that says nothing of the environment that was not chosen.

## Comparator

**Two live requests are sent at the same time.** Comparing environments is about the same moment of two servers; sending
them one after the other would add differences of its own. Each side is a request and an environment, or a saved
capture.

**Rules instead of a perfect diff.** Real responses always differ somewhere (ids, dates, trace headers). The rules
decide what doesn't count: JSON paths with `$`, `.name`, `[n]`, `[*]` and `..` for any depth; a list of volatile
headers that starts with the usual ones (date, etag, request ids, `cf-ray`…); list order, case, whitespace; a tolerance
for numbers and a threshold for the time. Applying new rules doesn't send the requests again.

**Captures are local files, already cleaned.** A capture is a JSON file in the settings folder with the request and the
response, written after hiding the sensitive headers and cutting the body to the size limit in Settings. They are never
uploaded anywhere; they exist so a response from yesterday or from production can be compared with one from now.

## Window

**egui, like ThunderGit and ThunderDB.** The same immediate-mode toolkit, theme, widgets and keyboard habits as the
other Thunder apps: a small native executable with no web view. Everything slow (network, files, scripts, comparisons,
the keyring) runs on tokio or on the collection's thread, and the window only reads the results from channels.

**The interface is in Spanish, Catalan and English.** It starts in the system language; texts live in
`app/src/i18n.rs` with the three translations side by side, and a test checks that every character used has a glyph
in the bundled fonts.

**The controls are our own.** `widgets/controls.rs` and `widgets/choice.rs` have the drop-downs, segmented choices,
switches and check boxes every view uses, painted with egui and the palette of the theme, the same as in ThunderDB and
ThunderGit. They report their role, name and state to screen readers as egui's do.

**On Windows the text uses Segoe UI**, read from the system's fonts folder and not shipped. If it can't be read, and on
other systems, egui's own font is used.

**Several collections are handled from the list.** Those hidden by the filter are never touched, and removing more than
one asks first. Removing never deletes files. Folders stay collapsed between sessions; while there is a filter they are
all shown open, so nothing it finds is hidden.

**Folders are a name in each collection, and their order a list apart.** An empty folder doesn't exist. Folders never
arranged go at the end, by name, and collections without a folder are always on top. Dragging is painted by the list, not
by egui's drag and drop: the row follows the mouse as a card and the others slide to their new place, so each row has an
id of its own.

**Searches ignore capitals and accents**, so `logistica` finds `Logística` (`search.rs` in the core).

**The Help is inside Settings, written in the app.** It explains each feature in the three languages with no page to
load and a search of its own; the status bar and the list of shortcuts open it.

**In a narrow window the response goes under the request**, whatever the setting says: side by side, neither would be
usable.

## Secrets and privacy

**Secrets go to the keyring, never to a file.** A secret environment variable keeps its value in the Windows Credential
Manager under `env:<collection folder>:<environment>:<variable>`, read when the collection opens. Renaming or cloning an
environment moves or copies its secrets; deleting it deletes them.

**History and captures hide sensitive headers.** `Authorization`, cookies, API keys and similar headers are replaced by
`[redacted]` before a request goes into the history or a capture, and in the comparator's report. Bodies in the history
are optional (Settings).

**The history on disk has no query and no bodies.** What is kept between sessions is the method, the address as written
(with its variables, not their values) without its query or user, the status and the time: tokens often travel in the
query, and hiding only the names we know would leave the others.

**Global variables are a setting, and a script changes them only for the session.** They are plain text in the settings
file, so a token that a script puts in one is not written to disk behind your back.

## Linux, macOS and updates

**Links, folders and terminals on Linux are opened by ThunderAPI itself** (`desktop.rs`). egui's way needs a browser inside
Linux and says nothing when there is none, which is the usual case in WSL. There, the programs of Windows are called; if
nothing can open an address, it is shown so it can be copied. The terminal goes through `rundll32`: started directly,
`conhost` gets our input and output, shows no window and ends. Only a real WSL shows this, not a simulated one.

**ThunderAPI creates the first keyring and tells the system the screen.** On WSL there is no desktop session that does either, so
no password could be saved. The keyring asks for a password of its own the first time, and again after WSL restarts.

**Each kind of installation updates itself in its own way.** The file is always checked against the release's SHA-256
first. The .deb goes through `apt`, so that the system keeps knowing what is installed: `pkexec` asks for the password
and, where there is none (WSL), a terminal does with `sudo`; ThunderAPI never sees it. The AppImage is written next to the
old one and renamed over it. On macOS the .dmg is mounted, the signature of the copy is checked and the old app is only
deleted once the new one is in its place. What can't be updated this way (.tar.gz, .msi, portable) opens the download page.

**A version is only offered once its file is there.** The .dmg can take hours to arrive after the release is published; until
`SHA256SUMS.txt` lists it, a Mac says nothing about the new version.

**There are no packages for Linux or macOS yet**, so there the download page is opened. The code is the same as in ThunderGit
and ThunderDB, and starts working the day a release brings them.
