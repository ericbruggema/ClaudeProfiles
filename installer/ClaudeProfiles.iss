; Inno Setup script for Claude Profiles.
; Build with build.ps1 (publishes the exe first, then runs ISCC).

#ifndef AppVersion
  #define AppVersion "2.0.0"
#endif
#define AppName "Claude Profiles"
#define AppExe "ClaudeProfiles.exe"

[Setup]
AppId={{6F1C2B7E-3D4A-4C8B-9E2F-5A7D1B0C9E41}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=Eric Bruggema
AppPublisherURL=https://github.com/ericbruggema/ClaudeProfiles
AppSupportURL=https://github.com/ericbruggema/ClaudeProfiles/issues
DefaultDirName={localappdata}\Programs\ClaudeProfiles
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
; Per-user install: no admin rights needed, autostart goes in HKCU.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
OutputDir=..\dist
OutputBaseFilename=ClaudeProfiles-Setup-{#AppVersion}
SetupIconFile=..\app.ico
UninstallDisplayIcon={app}\{#AppExe}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; The app holds this mutex while its window runs; setup asks to close it.
#ifndef NoMutex
AppMutex=ClaudeProfiles.Gui
#endif
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "dutch"; MessagesFile: "compiler:Languages\Dutch.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
dutch.AutostartTask=Starten met Windows (verborgen in het systeemvak)
english.AutostartTask=Start with Windows (hidden in the notification area)
dutch.LaunchNow=Claude Profiles nu starten
english.LaunchNow=Launch Claude Profiles now

[Tasks]
Name: "autostart"; Description: "{cm:AutostartTask}"
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "..\publish\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion isreadme

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Registry]
; Same value name the app itself uses, so the "Starten met Windows" checkbox stays in sync.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "ClaudeProfiles"; \
  ValueData: """{app}\{#AppExe}"" --tray"; Tasks: autostart; Flags: uninsdeletevalue
; Always clean up on uninstall, also when autostart was switched on later from inside the app.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueName: "ClaudeProfiles"; \
  ValueType: none; Flags: uninsdeletevalue dontcreatekey

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchNow}"; Flags: nowait postinstall skipifsilent
; Update from inside the app (silent, /RELAUNCH=1): start it again when done.
Filename: "{app}\{#AppExe}"; Flags: nowait; Check: Relaunch

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM {#AppExe}"; Flags: runhidden; RunOnceId: "KillApp"

[Code]
function Relaunch: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:RELAUNCH|0}') = '1');
end;

// Unticking the autostart task on an upgrade should also remove an existing autostart entry.
procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and not WizardIsTaskSelected('autostart') then
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'ClaudeProfiles');
end;
