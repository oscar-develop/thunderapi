# Security policy

## Supported versions

Only the latest release gets security fixes. ThunderAPI tells you when a new one is out.

## Reporting a vulnerability

Please **don't open a public issue**. Report it privately through GitHub:
[Security › Report a vulnerability](https://github.com/oscar-develop/thunderapi/security/advisories/new).

Say what is affected, how to reproduce it and what an attacker could do. You will get an answer within a week. Once a fix
is released, the advisory is published with credit to you, unless you prefer otherwise.

Things that are in scope, for example: a collection, an imported file or a response that makes ThunderAPI run a program
or read or write a file you didn't ask for; a script that gets out of its sandbox; a secret written to a collection
file, a log, the history or a capture; a way to read the secrets ThunderAPI saved in the system keyring; TLS checks
skipped without you turning them off.

## How secrets are handled

- **Environment secrets.** A variable ticked as secret keeps its value in the Windows Credential Manager, under a key
  made of the collection's folder, the environment and the variable. The YAML file only names the variable. Clearing the
  box moves the value back into the file; deleting the environment deletes its secrets.
- **OAuth 2.0 tokens** are kept in memory while ThunderAPI is open and never written anywhere.
- **History and captures.** `Authorization`, `Proxy-Authorization`, `Cookie`, `Set-Cookie`, `X-Api-Key` and similar
  headers are replaced by `[redacted]` in the history and in saved captures; Settings adds your own header names to the
  list. The comparator's report hides them too. Captures are saved only on your computer and never sent anywhere.
- **Imports** are read, never run: a cURL command is parsed, not executed, and nothing in a Postman, Insomnia, OpenAPI
  or HAR file can start a program. Secret values found in an imported environment go to the keyring, not to the files.

## Scripts

Pre-request, post-response and test scripts run in an embedded JavaScript engine (Boa) with no access to the file
system, to other programs or to the operating system. Each run has a time limit. Scripts can send requests through
`bru.sendRequest` and `bru.runRequest`, which you can turn off in Settings. `require` is not available.

## TLS

Certificates are always checked, with the system's authorities and any you add in Settings. You can turn checking off
in Settings › Network; while it is off, the status bar says so on every screen.

## Fake downloads

ThunderAPI is only distributed from this repository's [Releases](https://github.com/oscar-develop/thunderapi/releases) and
[thundercode.es/thunderapi](https://thundercode.es/thunderapi). If you find it offered anywhere else, or someone asks you
to run a command to install or fix it, please report it the same way.
