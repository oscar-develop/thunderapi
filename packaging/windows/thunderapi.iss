; ThunderAPI installer, for Inno Setup 6.3 or later.
;
; Installs per user, without administrator rights (in %LOCALAPPDATA%\Programs).
; If the user chooses so in the first dialog, it can also be installed for everyone.
;
; Built by package.ps1, which passes:
;   /DAppVersion=1.0.0  /DArch=x64|arm64  /DSourceExe=<path to the exe>  /DOutputDir=<folder>

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef Arch
  #define Arch "x64"
#endif
#ifndef SourceExe
  #define SourceExe "..\..\target\release\thunderapi.exe"
#endif
#ifndef OutputDir
  #define OutputDir "..\..\dist"
#endif

[Setup]
; Never change: it identifies the installation for upgrades and uninstalls.
AppId={{5348F1FF-B79A-4707-9EDE-597CD56559AC}
AppName=ThunderAPI
AppVersion={#AppVersion}
AppVerName=ThunderAPI {#AppVersion}
AppPublisher=Thundercode
AppPublisherURL=https://thundercode.es/thunderapi
AppSupportURL=https://github.com/oscar-develop/thunderapi/issues
AppUpdatesURL=https://thundercode.es/thunderapi
DefaultDirName={autopf}\ThunderAPI
DefaultGroupName=ThunderAPI
DisableProgramGroupPage=yes
DisableWelcomePage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
#if Arch == "arm64"
ArchitecturesAllowed=arm64
ArchitecturesInstallIn64BitMode=arm64
#else
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#endif
MinVersion=10.0
OutputDir={#OutputDir}
OutputBaseFilename=ThunderAPI-Setup-{#Arch}
SetupIconFile=..\..\assets\brand\icon.ico
UninstallDisplayIcon={app}\thunderapi.exe
UninstallDisplayName=ThunderAPI
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
; If ThunderAPI is open during an upgrade, it offers to close it.
CloseApplications=yes
RestartApplications=no
VersionInfoVersion={#AppVersion}
VersionInfoCompany=Thundercode
VersionInfoDescription=ThunderAPI Setup
VersionInfoProductName=ThunderAPI
VersionInfoCopyright=Copyright (c) 2026 Thundercode

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "catalan"; MessagesFile: "compiler:Languages\Catalan.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "thunderapi.exe"; Flags: ignoreversion
Source: "..\..\LICENSE-MIT"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE-APACHE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\ThunderAPI"; Filename: "{app}\thunderapi.exe"
Name: "{autodesktop}\ThunderAPI"; Filename: "{app}\thunderapi.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\thunderapi.exe"; Description: "{cm:LaunchProgram,ThunderAPI}"; Flags: nowait postinstall skipifsilent
; After an update started from ThunderAPI itself (silent, with /RELAUNCH=1), it opens again.
Filename: "{app}\thunderapi.exe"; Flags: nowait; Check: ShouldRelaunch

[Code]
function ShouldRelaunch: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:RELAUNCH|0}') = '1');
end;
