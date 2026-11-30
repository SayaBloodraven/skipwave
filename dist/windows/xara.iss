; The Windows setup program: one xara-VERSION-setup.exe that installs what the zip's
; install.ps1 does, for the current user, with no administrator prompt:
; - xara.exe, xara-monitor.exe, xara-keygen.exe and the app, xara-app.exe, into
;   %LOCALAPPDATA%\Programs\xara, added to the PATH (a checkbox)
; - a Start menu entry "xara" for the app, and a desktop one if asked for
; - %APPDATA%\xara\xara.conf from the example if there is none; an existing one is kept,
;   and uninstalling keeps it too
; It shows in Settings > Apps with an uninstaller, and refuses to go on while the installed
; copy of xara runs. Installing over the zip's install.ps1 works: same folder, same entry.
;
; Built by scripts\package_windows.ps1, which passes the version and the folders:
;   ISCC /DVersion=1.3.1 /DStage=... /DIcon=...\xara.ico /DOutDir=... dist\windows\xara.iss

#ifndef Version
  #error pass /DVersion=...
#endif

[Setup]
; Never change the AppId: Windows knows the installed copy by it.
AppId={{6F3D2A1C-8E4B-4C7A-9B2E-5A1D0C3F7E91}
AppName=xara
AppVersion={#Version}
AppVerName=xara {#Version}
AppPublisher=XaraNext
AppComments=xara, the VARA-compatible modem
VersionInfoVersion={#Version}
VersionInfoDescription=xara {#Version} setup
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\xara
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
UsePreviousTasks=yes
LicenseFile={#Stage}\LICENSE.txt
SetupIconFile={#Icon}
UninstallDisplayIcon={app}\xara-app.exe
UninstallDisplayName=xara {#Version}
OutputDir={#OutDir}
OutputBaseFilename=xara-{#Version}-setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
ChangesEnvironment=yes
; Our own check below names xara; the Restart Manager's would only list files in use.
CloseApplications=no

[Tasks]
Name: path; Description: "Add xara to my PATH, to run it from a Command Prompt"
Name: desktop; Description: "Put the app on the desktop"; Flags: unchecked

[Files]
Source: "{#Stage}\xara-app.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\xara.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\xara-monitor.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\xara-keygen.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\README.txt"; DestDir: "{app}"; Flags: ignoreversion isreadme
Source: "{#Stage}\Setup-Guide.pdf"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\THIRD-PARTY-NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\xara.conf.example"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\xara.conf.example"; DestDir: "{userappdata}\xara"; DestName: "xara.conf"; Flags: onlyifdoesntexist uninsneveruninstall

[Icons]
Name: "{userprograms}\xara"; Filename: "{app}\xara-app.exe"; WorkingDir: "{app}"; Comment: "xara, the VARA-compatible modem"
Name: "{userdesktop}\xara"; Filename: "{app}\xara-app.exe"; WorkingDir: "{app}"; Comment: "xara, the VARA-compatible modem"; Tasks: desktop

[Run]
Filename: "{app}\xara-app.exe"; Description: "Open the app now"; Flags: nowait postinstall skipifsilent

[Code]
const
  EnvKey = 'Environment';

// The installed copy of xara running (the app, the console modem or the monitor).
// Windows cannot replace or remove a running program.
function XaraRunning(Dir: String): Boolean;
var
  Locator, Wmi, Procs, P: Variant;
  I: Integer;
  Exe: String;
begin
  Result := False;
  try
    Locator := CreateOleObject('WbemScripting.SWbemLocator');
    Wmi := Locator.ConnectServer('.', 'root\CIMV2');
    Procs := Wmi.ExecQuery('SELECT ExecutablePath FROM Win32_Process WHERE Name = ''xara.exe'' OR Name = ''xara-app.exe'' OR Name = ''xara-monitor.exe''');
    for I := 0 to Procs.Count - 1 do
    begin
      P := Procs.ItemIndex(I);
      Exe := '';
      if not VarIsNull(P.ExecutablePath) then
        Exe := P.ExecutablePath;
      if CompareText(Copy(Exe, 1, Length(Dir) + 1), Dir + '\') = 0 then
      begin
        Result := True;
        Exit;
      end;
    end;
  except
    // No WMI: carry on; a file in use still stops the copy with Windows' own message.
  end;
end;

// Asks until xara is closed; False if the user gives up.
function WaitForXaraClosed(Dir, Doing: String): Boolean;
begin
  Result := True;
  while XaraRunning(Dir) do
    if SuppressibleMsgBox('xara is running. Close it first (the app''s window, VarAC if it started it, or Ctrl-C in the console), then click Retry to ' + Doing + '.',
        mbError, MB_RETRYCANCEL, IDCANCEL) <> IDRETRY then
    begin
      Result := False;
      Exit;
    end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if not WaitForXaraClosed(ExpandConstant('{app}'), 'install') then
    Result := 'xara is running: close it, then run the setup again.';
end;

function InitializeUninstall(): Boolean;
begin
  Result := WaitForXaraClosed(ExpandConstant('{app}'), 'uninstall');
end;

function OnPath(Path, Dir: String): Boolean;
begin
  Result := Pos(';' + Uppercase(Dir) + ';', ';' + Uppercase(Path) + ';') > 0;
end;

procedure AddToPath(Dir: String);
var
  Path: String;
begin
  if not RegQueryStringValue(HKCU, EnvKey, 'Path', Path) then
    Path := '';
  if OnPath(Path, Dir) then
    Exit;
  if (Path <> '') and (Path[Length(Path)] <> ';') then
    Path := Path + ';';
  RegWriteExpandStringValue(HKCU, EnvKey, 'Path', Path + Dir);
end;

procedure RemoveFromPath(Dir: String);
var
  Path, Rest, Part, Kept: String;
  P: Integer;
begin
  if not RegQueryStringValue(HKCU, EnvKey, 'Path', Path) then
    Exit;
  if not OnPath(Path, Dir) then
    Exit;
  Rest := Path + ';';
  Kept := '';
  while Rest <> '' do
  begin
    P := Pos(';', Rest);
    Part := Copy(Rest, 1, P - 1);
    Rest := Copy(Rest, P + 1, Length(Rest));
    if (Part <> '') and (CompareText(Part, Dir) <> 0) then
    begin
      if Kept <> '' then
        Kept := Kept + ';';
      Kept := Kept + Part;
    end;
  end;
  RegWriteExpandStringValue(HKCU, EnvKey, 'Path', Kept);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and WizardIsTaskSelected('path') then
    AddToPath(ExpandConstant('{app}'));
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    RemoveFromPath(ExpandConstant('{app}'));
end;
