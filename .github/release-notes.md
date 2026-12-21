<!--
  Template for each release's notes. The workflow replaces {{VERSION}} and appends
  the SHA-256 table with the VirusTotal links. Fill in "What's new" in the draft
  before publishing it.
-->
## What's new

- …

## Download

| Windows | x64 (most PCs) | ARM64 (Snapdragon, Surface Pro X…) |
|---|---|---|
| **Installer** (recommended, no admin rights) | [ThunderAPI-Setup-x64.exe](https://github.com/oscar-develop/thunderapi/releases/download/v{{VERSION}}/ThunderAPI-Setup-x64.exe) | [ThunderAPI-Setup-arm64.exe](https://github.com/oscar-develop/thunderapi/releases/download/v{{VERSION}}/ThunderAPI-Setup-arm64.exe) |
| **MSI** (all users, GPO / Intune) | [ThunderAPI-x64.msi](https://github.com/oscar-develop/thunderapi/releases/download/v{{VERSION}}/ThunderAPI-x64.msi) | [ThunderAPI-arm64.msi](https://github.com/oscar-develop/thunderapi/releases/download/v{{VERSION}}/ThunderAPI-arm64.msi) |
| **Portable ZIP** | [ThunderAPI-portable-x64.zip](https://github.com/oscar-develop/thunderapi/releases/download/v{{VERSION}}/ThunderAPI-portable-x64.zip) | [ThunderAPI-portable-arm64.zip](https://github.com/oscar-develop/thunderapi/releases/download/v{{VERSION}}/ThunderAPI-portable-arm64.zip) |

> [!NOTE]
> ThunderAPI is not code-signed yet, so SmartScreen may warn on the first run: choose **More info → Run anyway**.
> Some antivirus engines may flag new unsigned builds; it is a false positive. Compare the SHA-256 below with your download and check the VirusTotal scan.
> Only download ThunderAPI from this repository's Releases or from [thundercode.es/thunderapi](https://thundercode.es/thunderapi).
