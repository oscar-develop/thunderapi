<p align="center">
  <img alt="ThunderAPI logo" src="docs/readme/icon.png" width="112">
</p>

<h1 align="center">ThunderAPI</h1>

<p align="center">
  <b>A fast native API client.</b><br>
  Everything you do in Bruno, on the same collection files, plus a comparator for responses across environments.<br>
  Written from scratch in Rust. No browser inside, no account, no cloud, no telemetry.
</p>

<p align="center">
  <a href="https://github.com/oscar-develop/thunderapi/releases/latest"><img alt="Latest version" src="https://img.shields.io/github/v/release/oscar-develop/thunderapi?label=download&labelColor=232326&color=FFC107"></a>
  <img alt="Windows 10 and 11, x64 and ARM64" src="https://img.shields.io/badge/Windows-x64_%7C_ARM64-3d3d44?labelColor=232326">
  <a href="#license"><img alt="MIT or Apache-2.0 license" src="https://img.shields.io/badge/license-MIT_or_Apache--2.0-3d3d44?labelColor=232326"></a>
</p>

<p align="center">
  <a href="https://github.com/oscar-develop/thunderapi/releases/latest/download/ThunderAPI-Setup-x64.exe"><img alt="Download for Windows" src="https://img.shields.io/badge/Download_for_Windows-FFC107?style=for-the-badge&logo=windows11&logoColor=black"></a>
  <a href="#download"><img alt="MSI, portable and ARM64" src="https://img.shields.io/badge/MSI_%C2%B7_Portable_%C2%B7_ARM64-232326?style=for-the-badge"></a>
  <br>
  <a href="https://thundercode.es/thunderapi"><img alt="Website" src="https://img.shields.io/badge/thundercode.es%2Fthunderapi-232326?style=flat-square&logo=googlechrome&logoColor=white"></a>
</p>

> [!IMPORTANT]
> **Get ThunderAPI only from this repository's [Releases](https://github.com/oscar-develop/thunderapi/releases) or from
> [thundercode.es/thunderapi](https://thundercode.es/thunderapi) (which links here).** Nobody from ThunderAPI will ever ask
> you to paste a command into PowerShell or the Run box to install or fix it.

<table>
  <tr>
    <td width="33%" valign="top">
      <b>Your collections stay files</b><br>
      ThunderAPI reads and writes Bruno's YAML format (OpenCollection) the way Bruno does: one file per request,
      folders as folders, comments and unknown keys kept. Put them in Git, review them in pull requests, open them in
      Bruno too.
    </td>
    <td width="33%" valign="top">
      <b>Never waits on the network</b><br>
      Requests, the runner, the comparator and token requests all run off the window's thread, with a Cancel button.
      A slow server or a huge response can't freeze the window.
    </td>
    <td width="33%" valign="top">
      <b>Secrets out of the files</b><br>
      Secret values go to the Windows keyring, never to YAML. Authorization, cookies and similar headers are hidden in the
      history and in saved captures. TLS checks are on, and the status bar says so whenever you turn them off.
    </td>
  </tr>
</table>

<img alt="ThunderAPI with a request open: the collection tree on the left, the request with its query parameters in the middle and the JSON response on the right" src="docs/readme/thunderapi-request.png" width="100%">

<sub>The interface is in English, Spanish and Catalan. It starts in your system language; you can change it in Settings.</sub>

## What it does

**Collections.** Create a collection, open a Bruno collection folder (YAML) or drop it on the window. The tree has
folders and requests in their order, a filter, and a menu for each item: new request or folder, new from cURL, run,
compare, clone, rename, move up and down, move to another folder, copy as cURL, show in Explorer, open in your editor,
delete. Changes made outside ThunderAPI (a `git pull`, your editor) show up on their own. Open collections are tabs and
come back, with their open requests, when you start ThunderAPI again. The list of collections has a filter and folders
that collapse and that you arrange by dragging, and you can choose several at once to open them, move them to a folder or take them out of the list.

**Requests.** HTTP and GraphQL with every part Bruno has: query and path parameters kept in step with the URL, headers,
bodies (JSON, XML, text, SPARQL, form URL-encoded, multipart with files, a file as the body, GraphQL query and
variables), request variables, scripts before the request and after the response, assertions, tests, docs and
per-request settings (timeout, redirects, URL encoding). `{{variables}}` are coloured green when they have a value and
red when they don't. Headers, auth and scripts of the collection and its folders are inherited, as in Bruno. Ctrl+Enter
sends, Ctrl+S saves, Ctrl+K finds any request of the collection. Typing `{{` suggests the variables, and a list of
parameters or headers can be edited as text. `{{?Question}}` asks for the value when sending.

**WebSocket and live streams.** Connect, send messages (your own or the ones saved in the request) and see both sides of
the conversation with their times. Server-sent events show up as they arrive.

**Responses.** Status, time and size; the body pretty-printed with syntax highlighting, or raw; images previewed;
headers, cookies, a timeline of what was sent, and the test and assertion results. Search the body, or filter JSON with
a path (`$.items[*].id`). Copy the body, save it to a file, or keep the response as a capture to compare later.

**Auth.** Basic, Bearer, Digest, WSSE, API key, AWS Signature v4, OAuth 1.0 and OAuth 2.0 (authorization code with
PKCE, client credentials, password, implicit), with the token fetched and refreshed automatically if you want. Tokens
are kept in memory only. NTLM settings are kept as they are, but not sent yet.

<img alt="The runner: the requests of a folder run in order, each with its status, time and test results" src="docs/readme/thunderapi-runner.png" width="100%">

**Runner.** Run a folder or the whole collection: iterations, a delay between requests, include or exclude by tag, stop
at the first failure, and CSV or JSON data, pasted or from a file, whose rows become variables. Each result opens with
its request and response, and the run can be saved as a JUnit or JSON report. Scripts can choose the next request or skip one.

**Comparator.** The thing Bruno doesn't have: send the same request to two environments (or two different requests, or
a request and a saved capture) and see what differs: status, headers and the JSON body field by field, with text diffs
for the rest. Rules decide what doesn't count: JSON paths (`$.meta.requestId`, `$..updatedAt`), volatile headers,
list order, case, whitespace, a tolerance for numbers and a threshold for times. The report can be copied as JSON;
sensitive headers are hidden in it.

<img alt="The comparator: the same request sent to two environments, with the headers and body fields that differ" src="docs/readme/thunderapi-compare.png" width="100%">

**Environments.** Create, clone, rename and delete environments; one can extend another. Tick a variable as secret and
its value moves to the Windows keyring; the YAML only says it exists. `.env` files and `{{process.env.NAME}}` work as in
Bruno, and so do the dynamic variables (`{{$randomUUID}}`, `{{$timestamp}}`, `{{$isoTimestamp}}`, and the rest).
Global variables, in Settings, are there for every collection, and a list shows every variable in use, its value and
where it comes from.

<img alt="The environments editor: two environments, and the variables of one with the box that makes a value secret" src="docs/readme/thunderapi-environments.png" width="100%">

**Scripts.** JavaScript with Bruno's API (`req`, `res`, `bru`, `test`, `expect`), running in an embedded engine with no
access to your files or programs, a time limit and an optional ban on sending requests. The editor colours the code,
suggests the API, your variables and the fields of the last answer while you write, points out what is not valid
JavaScript, and has a searchable list of everything a script can use, with examples. What is supported is listed in
[docs/SCRIPTING.md](docs/SCRIPTING.md).

**Import and code.** Import Postman (collections v2.0 and v2.1, and environments), Insomnia (v4 and v5), OpenAPI 3 and
Swagger 2 (JSON or YAML), HAR and `.http` files, and cURL commands, with a preview of what comes over and what can't. Nothing imported
is run. Any request can be copied as cURL or as code (PowerShell, JavaScript fetch, Python,
Go, C#, Java, PHP, Rust and HTTPie).

**And also.** A history of the requests you sent, kept between sessions (with sensitive headers hidden and without the
query); cookies kept between requests like a browser, with a window to see and delete them; your own certificate
authorities, client certificates (mTLS) and a proxy; dark and light themes; keyboard shortcuts (F1 lists them); and a
Help section that explains every feature, with a search.

### Bruno's older format

Collections in Bruno's original `.bru` format are not read or written. ThunderAPI detects them and explains how to
convert them: open the collection in Bruno and save it as YAML (OpenCollection), then open it here.

## Download

| | x64 | ARM64 |
|---|---|---|
| Installer, per user, no administrator rights | [ThunderAPI-Setup-x64.exe](https://github.com/oscar-develop/thunderapi/releases/latest/download/ThunderAPI-Setup-x64.exe) | [ThunderAPI-Setup-arm64.exe](https://github.com/oscar-develop/thunderapi/releases/latest/download/ThunderAPI-Setup-arm64.exe) |
| MSI, for the whole machine (GPO, Intune) | [ThunderAPI-x64.msi](https://github.com/oscar-develop/thunderapi/releases/latest/download/ThunderAPI-x64.msi) | [ThunderAPI-arm64.msi](https://github.com/oscar-develop/thunderapi/releases/latest/download/ThunderAPI-arm64.msi) |
| Portable ZIP, settings next to the executable | [ThunderAPI-portable-x64.zip](https://github.com/oscar-develop/thunderapi/releases/latest/download/ThunderAPI-portable-x64.zip) | [ThunderAPI-portable-arm64.zip](https://github.com/oscar-develop/thunderapi/releases/latest/download/ThunderAPI-portable-arm64.zip) |

When a new version is out, ThunderAPI tells you, and the installer version updates itself. If Windows or your antivirus
warns about the download, see [docs/ANTIVIRUS.md](docs/ANTIVIRUS.md).

## Secrets and privacy

ThunderAPI has no account and sends nothing anywhere except the requests you send. Secret environment values are kept
in the Windows Credential Manager, never in the collection files. OAuth 2.0 tokens live in memory while ThunderAPI is
open. Captures are saved only on your computer, with sensitive headers replaced by `[redacted]`. Details in
[SECURITY.md](SECURITY.md).

## Try it

`dev/demo` is a collection that uses public test APIs (httpbin.org, postman-echo.com and jsonplaceholder.typicode.com).
Open its folder, pick the `httpbin` environment and send a request, run the `Echo services` folder, or compare
`Get with query` between `httpbin` and `echo`.

## Build from source

```powershell
git clone https://github.com/oscar-develop/thunderapi
cd thunderapi
cargo run --release
```

Rust 1.96 or later. More in [CONTRIBUTING.md](CONTRIBUTING.md); the reasons behind the design in
[docs/DECISIONS.md](docs/DECISIONS.md).

## License

ThunderAPI is dual-licensed under the [MIT](LICENSE-MIT) and [Apache 2.0](LICENSE-APACHE) licenses, at your choice.
