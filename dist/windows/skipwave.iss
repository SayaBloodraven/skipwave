; The Windows setup program: one skipwave-VERSION-setup.exe that installs what the zip's
; install.ps1 does, for the current user, with no administrator prompt:
; - skipwave.exe, skipwave-monitor.exe, skipwave-keygen.exe and the app, skipwave-app.exe,
;   into C:\Skipwave, added to the PATH (a checkbox)
; - a Start menu entry "Skipwave" for the app, and a desktop one if asked for
; - %APPDATA%\skipwave\skipwave.conf from the example if there is none; an existing one is
;   kept, and uninstalling keeps it too
; It shows in Settings > Apps with an uninstaller, and refuses to go on while the installed
; copy runs. Skipwave was xara: an installed xara (by this setup or by the zip's
; install.ps1) is replaced, its folder, Start menu entry and PATH entry removed. Its
; settings stay, and Skipwave copies them over the first time it runs.
;
; Built by scripts\package_windows.ps1, which passes the version and the folders:
;   ISCC /DVersion=1.4.11 /DStage=... /DIcon=...\skipwave.ico /DOutDir=... dist\windows\skipwave.iss

#ifndef Version
  #error pass /DVersion=...
#endif
; Where xara was installed, and its shortcuts; a test build points these at a scratch folder.
#ifndef OldDir
  #define OldDir "{localappdata}\Programs\xara"
#endif
#ifndef OldMenu
  #define OldMenu "{userprograms}\xara.lnk"
#endif
#ifndef OldDesktop
  #define OldDesktop "{userdesktop}\xara.lnk"
#endif

[Setup]
; Never change the AppId: Windows knows the installed copy by it (xara 1.3.1's setup used
; it too, so Skipwave replaces that entry in Settings > Apps).
AppId={{6F3D2A1C-8E4B-4C7A-9B2E-5A1D0C3F7E91}
AppName=Skipwave
AppVersion={#Version}
AppVerName=Skipwave {#Version}
AppPublisher=Skipwave
AppComments=Skipwave, the VARA-compatible modem. Based on xara by x0rro.
VersionInfoVersion={#Version}
VersionInfoDescription=Skipwave {#Version} setup
PrivilegesRequired=lowest
; Easy to find, as VARA's C:\VARA is: VarAC needs the app's path. Users may make folders
; in the system drive's root without an administrator.
DefaultDirName={sd}\Skipwave
; Not the folder an earlier xara was installed in.
UsePreviousAppDir=no
DisableDirPage=yes
DisableWelcomePage=no
DisableProgramGroupPage=yes
DisableReadyPage=yes
UsePreviousTasks=yes
LicenseFile={#Stage}\LICENSE.txt
SetupIconFile={#Icon}
UninstallDisplayIcon={app}\skipwave-app.exe
UninstallDisplayName=Skipwave {#Version}
OutputDir={#OutDir}
OutputBaseFilename=skipwave-{#Version}-setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
ChangesEnvironment=yes
; Our own check below names Skipwave; the Restart Manager's would only list files in use.
CloseApplications=no

[Messages]
WelcomeLabel2=This will install Skipwave {#Version}, the VARA-compatible modem, on your computer.%n%nSkipwave is by N1AMD, written with the help of Claude, an AI model made by Anthropic. It is based on XaraNext by CowboyPilot and xara by x0rro, with work from the NR5P fork. It is compatible with VARA by EA5HVK, and not made or endorsed by him.%n%nIf xara is installed, Skipwave replaces it and keeps your settings.

[Tasks]
Name: path; Description: "Add Skipwave to my PATH, to run it from a Command Prompt"
Name: desktop; Description: "Put the app on the desktop"; Flags: unchecked

[InstallDelete]
; xara, as installed before the rename: its programs and uninstaller, and its shortcuts.
Type: filesandordirs; Name: "{#OldDir}"
Type: files; Name: "{#OldMenu}"
Type: files; Name: "{#OldDesktop}"

[Files]
Source: "{#Stage}\skipwave-app.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\skipwave.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\skipwave-monitor.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\skipwave-keygen.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\README.txt"; DestDir: "{app}"; Flags: ignoreversion isreadme
Source: "{#Stage}\Setup-Guide.pdf"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\WHATS-NEW.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\THIRD-PARTY-NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion
; A build with ASIO is under GPLv3 (Steinberg's ASIO SDK).
Source: "{#Stage}\COPYING-GPL3.txt"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#Stage}\skipwave.conf.example"; DestDir: "{app}"; Flags: ignoreversion
; Only where there are no settings, neither Skipwave's nor xara's (which the programs copy
; over on their first run).
Source: "{#Stage}\skipwave.conf.example"; DestDir: "{userappdata}\skipwave"; DestName: "skipwave.conf"; Flags: onlyifdoesntexist uninsneveruninstall; Check: NoXaraSettings

[Icons]
Name: "{userprograms}\Skipwave"; Filename: "{app}\skipwave-app.exe"; WorkingDir: "{app}"; Comment: "Skipwave, the VARA-compatible modem"
Name: "{userdesktop}\Skipwave"; Filename: "{app}\skipwave-app.exe"; WorkingDir: "{app}"; Comment: "Skipwave, the VARA-compatible modem"; Tasks: desktop

[Run]
Filename: "{app}\skipwave-app.exe"; Description: "Open the app now"; Flags: nowait postinstall skipifsilent

[Code]
const
  EnvKey = 'Environment';

// A copy of Skipwave, or of xara before it, running from Dir. Windows cannot replace or
// remove a running program.
function RunningFrom(Dir: String): Boolean;
var
  Locator, Wmi, Procs, P: Variant;
  I: Integer;
  Exe: String;
begin
  Result := False;
  try
    Locator := CreateOleObject('WbemScripting.SWbemLocator');
    Wmi := Locator.ConnectServer('.', 'root\CIMV2');
    Procs := Wmi.ExecQuery('SELECT ExecutablePath FROM Win32_Process WHERE Name LIKE ''skipwave%.exe'' OR Name LIKE ''xara%.exe''');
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

function OldXaraDir(): String;
begin
  Result := ExpandConstant('{#OldDir}');
end;

// Asks until nothing runs from the folders; False if the user gives up.
function WaitForClosed(Dirs: array of String; Doing: String): Boolean;
var
  I: Integer;
  Busy: Boolean;
begin
  Result := True;
  repeat
    Busy := False;
    for I := 0 to GetArrayLength(Dirs) - 1 do
      if RunningFrom(Dirs[I]) then
        Busy := True;
    if Busy and (SuppressibleMsgBox('Skipwave (or xara) is running. Close it first (the app''s window, VarAC if it started it, or Ctrl-C in the console), then click Retry to ' + Doing + '.',
        mbError, MB_RETRYCANCEL, IDCANCEL) <> IDRETRY) then
    begin
      Result := False;
      Exit;
    end;
  until not Busy;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if not WaitForClosed([ExpandConstant('{app}'), OldXaraDir()], 'install') then
    Result := 'Skipwave or xara is running: close it, then run the setup again.';
end;

function InitializeUninstall(): Boolean;
begin
  Result := WaitForClosed([ExpandConstant('{app}')], 'uninstall');
end;

function NoXaraSettings(): Boolean;
begin
  Result := not FileExists(ExpandConstant('{userappdata}\xara\xara.conf'));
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
  if CurStep = ssPostInstall then
  begin
    // xara's folder is gone (InstallDelete): so is its PATH entry.
    RemoveFromPath(OldXaraDir());
    if WizardIsTaskSelected('path') then
      AddToPath(ExpandConstant('{app}'));
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    RemoveFromPath(ExpandConstant('{app}'));
end;
