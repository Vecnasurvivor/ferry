; The Windows installer, Ferry-Setup.exe (Inno Setup 6). CI builds it from the ferry-windows folder:
;   iscc /DVersion=0.2.0 desktop\ferry.iss
; Per user, no admin: installs to %LOCALAPPDATA%\Ferry, adds Start menu and Settings > Apps entries.
#ifndef Version
  #define Version "dev"
#endif

[Setup]
AppId={{6A0C3F7E-2B1D-4C59-9E55-F3A1B8D2C4E0}
AppName=Ferry
AppVersion={#Version}
AppPublisher=Minh
AppPublisherURL=https://github.com/Vecnasurvivor/ferry
DefaultDirName={localappdata}\Ferry
PrivilegesRequired=lowest
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
OutputDir=..
OutputBaseFilename=Ferry-Setup
SetupIconFile=..\design\brand\ferry.ico
UninstallDisplayIcon={app}\ferry.ico
UninstallDisplayName=Ferry
WizardStyle=modern
Compression=lzma2
SolidCompression=yes

[Tasks]
Name: desktopicon; Description: "Put Ferry on the desktop"

[Files]
Source: "..\ferry-windows\*"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\Ferry"; Filename: "{app}\ferry-desktop.exe"; IconFilename: "{app}\ferry.ico"
Name: "{userdesktop}\Ferry"; Filename: "{app}\ferry-desktop.exe"; IconFilename: "{app}\ferry.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\ferry-desktop.exe"; Description: "Open Ferry"; Flags: nowait postinstall skipifsilent

[Code]
// A running Ferry (or its adb) keeps its files locked, so stop them before copying or removing.
procedure StopFerry();
var Code: Integer;
begin
  Exec('taskkill', '/F /IM ferry-desktop.exe', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Exec('taskkill', '/F /IM ferry.exe', '', SW_HIDE, ewWaitUntilTerminated, Code);
  if FileExists(ExpandConstant('{app}\adb.exe')) then
    Exec(ExpandConstant('{app}\adb.exe'), 'kill-server', '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  StopFerry();
  Result := '';
end;

function InitializeUninstall(): Boolean;
begin
  StopFerry();
  Result := True;
end;
