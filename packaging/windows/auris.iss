; Installeur Inno Setup pour Auris (Windows x64).
; Built in CI by build-installer.ps1 (release.yml and nightly.yml):
;   iscc /DAppDir=<dir contenant auris.exe> packaging\windows\auris.iss
; La version est réécrite par packaging/windows/update-iss.py à chaque release.
#define MyAppName "Auris"
#define MyAppVersion "0.9.1"
#define MyAppPublisher "mjcc30"
#define MyAppURL "https://auris.audio"
#define MyAppExeName "auris.exe"
#define MyLauncherName "auris-launcher.exe"
#define RunKey "Software\Microsoft\Windows\CurrentVersion\Run"
#ifndef AppDir
  #define AppDir "."
#endif

[Setup]
AppId={{7F3E9A21-5C4B-4E8D-9A6F-2B1C0D8E5F47}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL=https://github.com/mjcc30/auris/issues
AppUpdatesURL=https://github.com/mjcc30/auris/releases
DefaultDirName={autopf}\Auris
DefaultGroupName=Auris
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64Compatible
ArchitecturesInstallIn64BitMode=x64Compatible
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=admin
OutputBaseFilename=auris-setup-x64
; Made from the tile of ui/public/icon-512.png: favicon.ico stops at 48 pixels (#1098).
SetupIconFile=auris.ico
UninstallDisplayIcon={app}\auris.ico
UninstallDisplayName={#MyAppName}

[Languages]
Name: "french"; MessagesFile: "compiler:Languages\French.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
french.StopAuris=Arrêter Auris
english.StopAuris=Stop Auris

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked
Name: "autostart"; Description: "{cm:AutoStartProgram,Auris}"; Flags: checkedonce

[Files]
Source: "{#AppDir}\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#AppDir}\{#MyLauncherName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "auris.ico"; DestDir: "{app}"; Flags: ignoreversion

; The names of "Stop Auris" before #1098, in both languages.
[InstallDelete]
Type: files; Name: "{group}\Quit Auris.lnk"
Type: files; Name: "{group}\Quitter Auris.lnk"

; auris.exe opens a console window; the launcher runs it without one (#1092). Alone, it
; starts Auris if needed and opens its page.
[Icons]
Name: "{group}\Auris"; Filename: "{app}\{#MyLauncherName}"; IconFilename: "{app}\auris.ico"
Name: "{group}\{cm:StopAuris}"; Filename: "{app}\{#MyLauncherName}"; IconFilename: "{app}\auris.ico"; Parameters: "stop"
Name: "{group}\{cm:UninstallProgram,Auris}"; Filename: "{uninstallexe}"; IconFilename: "{app}\auris.ico"
Name: "{commondesktop}\Auris"; Filename: "{app}\{#MyLauncherName}"; IconFilename: "{app}\auris.ico"; Tasks: desktopicon

; For all accounts (#1092): HKCU is the account whose password was typed, not always the one
; of the person who installs, and the uninstaller could not clean the others.
[Registry]
Root: HKLM; Subkey: "{#RunKey}"; ValueType: string; ValueName: "Auris"; \
  ValueData: """{app}\{#MyLauncherName}"" start"; Flags: uninsdeletevalue; Tasks: autostart
Root: HKLM; Subkey: "{#RunKey}"; ValueType: none; ValueName: "Auris"; Flags: deletevalue; \
  Tasks: not autostart
; The entry of the installers before #1092.
Root: HKCU; Subkey: "{#RunKey}"; ValueType: none; ValueName: "Auris"; Flags: deletevalue

; postinstall: as the person who installs, not as administrator.
[Run]
Filename: "{app}\{#MyLauncherName}"; \
  Description: "{cm:LaunchProgram,Auris}"; Flags: nowait postinstall skipifsilent

[Code]
// Ends an Auris that runs without a window, before its files are replaced or removed.
procedure StopAuris(Installing: Boolean);
var
  Exe, Folder: String;
  Code: Integer;
begin
  Exe := ExpandConstant('{app}\{#MyAppExeName}');
  if not FileExists(Exe) then
    Exit;
  // Clean stop. It reads the port and the access token in the settings of the account that
  // runs it: the one of the person who installs. The uninstaller only knows its own.
  if Installing then
    ExecAsOriginalUser(Exe, 'stop', '', SW_HIDE, ewWaitUntilTerminated, Code)
  else
    Exec(Exe, 'stop', '', SW_HIDE, ewWaitUntilTerminated, Code);
  // What it could not stop, from this folder only.
  Folder := ExpandConstant('{app}');
  StringChangeEx(Folder, '''', '''''', True);
  Exec(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'),
    '-NoProfile -NonInteractive -Command "Get-Process auris, auris-launcher -ErrorAction SilentlyContinue' +
    ' | Where-Object { $_.Path -and (Split-Path $_.Path) -eq ''' + Folder + ''' }' +
    ' | Stop-Process -Force -PassThru | Wait-Process -Timeout 10"',
    '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

// Called before Setup looks for files in use.
function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  StopAuris(True);
  Result := '';
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    StopAuris(False);
end;
