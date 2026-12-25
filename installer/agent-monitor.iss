; Agent Monitor Windows Installer (Inno Setup 6)
; Built via app\scripts\package.ps1 (passes /DAppVersion=... /DStageDir=... /DOutputDir=...)
;
; Update / reinstall (v0.2.1): Setup reads the installed DisplayVersion and folder of this AppId
; (HKCU, then HKLM) and picks one of: fresh install, update (X -> Y), reinstall (same version) or
; downgrade (asks first). It never touches user data (%APPDATA%\AgentMonitor, .agentmonitor
; folders, Credential Manager, Whisper models): none of these is in [Files]
; or [UninstallDelete].
;
; Test identity: compile with /DTestMode=1 to get a separate AppId, AppName ("Agent Monitor
; Installer Test"), exe name (am-installer-test.exe) and default folder, so tests never touch a
; real installation. A release build (no TestMode) keeps the real identity.
; Silent downgrade is refused unless /ALLOWDOWNGRADE is passed.

#ifndef AppVersion
  #define AppVersion "0.2.3"
#endif

#ifndef StageDir
  #define StageDir "..\dist\AgentMonitor-" + AppVersion + "-win-x64"
#endif

#ifndef OutputDir
  #define OutputDir "..\dist"
#endif

; Numeric part of the version for VersionInfoVersion ("0.2.1-test" -> "0.2.1").
#if Pos("-", AppVersion) > 0
  #define AppVersionNum Copy(AppVersion, 1, Pos("-", AppVersion) - 1)
#else
  #define AppVersionNum AppVersion
#endif

#ifdef TestMode
  #define AppName "Agent Monitor Installer Test"
  #define AppExeName "am-installer-test.exe"
  #define AppGuidInner "5C7A1D3E-9B42-4F68-8E10-3A6D2B94C7F5"
#else
  #define AppName "Agent Monitor"
  #define AppExeName "agent-monitor.exe"
  #define AppGuidInner "8E3F6B4A-2C91-4E5D-A7C2-9F1B4D8E3A6C"
#endif
#define AppIdBraced "{" + AppGuidInner + "}"
#define AppPublisher "Agent Monitor"
#define OutputBase "AgentMonitor-" + AppVersion + "-win-x64-setup"

[Setup]
AppId={{{#AppGuidInner}}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppPublisher}
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
DisableDirPage=auto
DisableWelcomePage=no
UsePreviousAppDir=yes
UsePreviousTasks=yes
UsePreviousPrivileges=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
OutputDir={#OutputDir}
OutputBaseFilename={#OutputBase}
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\{#AppExeName}
UninstallDisplayName={#AppName}
LicenseFile={#StageDir}\LICENSE.txt
VersionInfoVersion={#AppVersionNum}.0
VersionInfoProductVersion={#AppVersionNum}.0
VersionInfoProductName={#AppName}
VersionInfoDescription={#AppName} Setup
AppCopyright=Copyright (c) 2026 luthfi-nabil. MIT License.
WizardStyle=modern
WizardImageFile=..\assets\installer-wizard.bmp
WizardSmallImageFile=..\assets\installer-small.bmp
Compression=lzma2/ultra64
SolidCompression=yes
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "{#StageDir}\{#AppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\am-helper.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\README.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\VERSION.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\THIRD-PARTY.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\docs\*"; DestDir: "{app}\docs"; Flags: ignoreversion recursesubdirs createallsubdirs skipifsourcedoesntexist

Source: "{#StageDir}\docs-manifest.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\docs-manifest.txt"; Flags: dontcopy

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExeName}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(AppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent

[Code]
const
  UninstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{#AppIdBraced}_is1';
  ModeFresh = 0;
  ModeUpdate = 1;
  ModeReinstall = 2;
  ModeDowngrade = 3;

var
  InstalledVersion: String;
  InstalledDir: String;
  InstallMode: Integer;
  InstalledUninstaller: String;
  OldDocs, NewDocs: TArrayOfString;

function PathAttributes(Path: String): Cardinal;
  external 'GetFileAttributesW@kernel32.dll stdcall';

function SafePath(Path: String): Boolean;
var
  Parent: String;
  Attr: Cardinal;
begin
  Parent := ExtractFileDir(Path);
  if (Parent <> '') and (Parent <> Path) then
    if not SafePath(Parent) then
    begin Result := False; Exit; end;
  Attr := PathAttributes(Path);
  Result := (Attr = $FFFFFFFF) or ((Attr and $400) = 0);
end;

function SafeDocsTree(Path: String): Boolean;
var
  Entry: TFindRec;
begin
  Result := SafePath(Path);
  if not Result then Exit;
  if FindFirst(AddBackslash(Path) + '*', Entry) then
  try
    repeat
      if (Entry.Name <> '.') and (Entry.Name <> '..') then
      begin
        if (Entry.Attributes and $400) <> 0 then
        begin Result := False; Exit; end;
        if (Entry.Attributes and $10) <> 0 then
          if not SafeDocsTree(AddBackslash(Path) + Entry.Name) then
          begin Result := False; Exit; end;
      end;
    until not FindNext(Entry);
  finally
    FindClose(Entry);
  end;
end;

function SamePath(A, B: String): Boolean;
begin
  Result := (A <> '') and (B <> '') and
    (CompareText(RemoveBackslashUnlessRoot(ExpandFileName(A)),
      RemoveBackslashUnlessRoot(ExpandFileName(B))) = 0);
end;

function OwnedInstall(Dir: String): Boolean;
var
  Uninstaller: String;
begin
  Uninstaller := RemoveQuotes(InstalledUninstaller);
  Result := (Dir <> '') and SafePath(Dir) and DirExists(Dir) and
    SamePath(ExtractFileDir(Uninstaller), Dir) and
    (CompareText(Copy(ExtractFileName(Uninstaller), 1, 5), 'unins') = 0) and
    (CompareText(ExtractFileExt(Uninstaller), '.exe') = 0) and
    SafePath(Uninstaller) and FileExists(Uninstaller) and
    SafePath(ChangeFileExt(Uninstaller, '.dat')) and FileExists(ChangeFileExt(Uninstaller, '.dat')) and
    SafePath(AddBackslash(Dir) + '{#AppExeName}') and FileExists(AddBackslash(Dir) + '{#AppExeName}');
end;

{ Manifest lines contain the SHA-256 and a relative docs path. }
function ManifestPath(Line: String): String;
begin
  Result := Copy(Line, 66, Length(Line));
  if (Length(Line) < 66) or (Line[65] <> ' ') or
    (Result = '') or (Result[1] = '\') or (Pos(':', Result) > 0) or
    (Pos('/', Result) > 0) or (Pos('..', Result) > 0) or
    (Pos('.\', Result) > 0) or (Pos(' \', Result) > 0) or
    (Result[Length(Result)] = '.') or (Result[Length(Result)] = ' ') then
    Result := '';
end;

function StillShipped(RelativePath: String): Boolean;
var
  I: Integer;
begin
  Result := True;
  for I := 0 to GetArrayLength(NewDocs) - 1 do
    if CompareText(ManifestPath(NewDocs[I]), RelativePath) = 0 then Exit;
  Result := False;
end;

procedure RemoveObsoleteDocs();
var
  I: Integer;
  RelativePath, Path: String;
begin
  for I := 0 to GetArrayLength(OldDocs) - 1 do
  begin
    RelativePath := ManifestPath(OldDocs[I]);
    if (RelativePath <> '') and not StillShipped(RelativePath) then
    begin
      Path := ExpandConstant('{app}\docs\') + RelativePath;
      if SafePath(Path) and FileExists(Path) then
      try
        if CompareText(GetSHA256OfFile(Path), Copy(OldDocs[I], 1, 64)) = 0 then
          if DeleteFile(Path) then Log('Removed obsolete shipped doc: ' + Path);
      except
        Log('Preserving unreadable obsolete doc: ' + Path);
      end;
    end;
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Dir, Manifest: String;
begin
  Dir := ExpandConstant('{app}');
  Result := 'Setup refused an unsafe installation path.';
  if not SafePath(Dir) or not SafeDocsTree(AddBackslash(Dir) + 'docs') then Exit;
  if not SafePath(AddBackslash(Dir) + '{#AppExeName}') or
    not SafePath(AddBackslash(Dir) + 'am-helper.exe') or
    not SafePath(AddBackslash(Dir) + 'LICENSE.txt') or
    not SafePath(AddBackslash(Dir) + 'README.txt') or
    not SafePath(AddBackslash(Dir) + 'VERSION.txt') or
    not SafePath(AddBackslash(Dir) + 'THIRD-PARTY.txt') then Exit;
  Manifest := AddBackslash(Dir) + 'docs-manifest.txt';
  if not SafePath(Manifest) then Exit;
  if InstallMode <> ModeFresh then
  begin
    Result := 'Setup refused a missing, mismatched or unowned registered installation.';
    if not SamePath(Dir, InstalledDir) or not OwnedInstall(InstalledDir) then Exit;
    { Legacy installations have no manifest, so retain their obsolete files. }
    if FileExists(Manifest) then
      if not LoadStringsFromFile(Manifest, OldDocs) then Exit;
  end;
  ExtractTemporaryFile('docs-manifest.txt');
  Result := 'Setup could not read the shipped documentation manifest.';
  if not LoadStringsFromFile(ExpandConstant('{tmp}\docs-manifest.txt'), NewDocs) then Exit;
  Result := '';
end;

function NextNum(var S: String): Integer;
var
  P, N: Integer;
begin
  P := 1;
  N := 0;
  while (P <= Length(S)) and (S[P] >= '0') and (S[P] <= '9') do
  begin
    if N < 100000 then
      N := N * 10 + (Ord(S[P]) - Ord('0'));
    P := P + 1;
  end;
  if (P > 1) and (P <= Length(S)) and (S[P] = '.') then
    P := P + 1;
  Delete(S, 1, P - 1);
  Result := N;
end;

function TakeIdentifier(var S: String): String;
var
  P: Integer;
begin
  P := Pos('.', S);
  if P = 0 then P := Length(S) + 1;
  Result := Copy(S, 1, P - 1);
  Delete(S, 1, P);
end;

function IsNumeric(S: String): Boolean;
var
  I: Integer;
begin
  Result := False;
  if S = '' then Exit;
  for I := 1 to Length(S) do
    if (S[I] < '0') or (S[I] > '9') then Exit;
  Result := True;
end;

function ComparePrerelease(A, B: String): Integer;
var
  X, Y: String;
begin
  Result := 0;
  while (A <> '') and (B <> '') do
  begin
    X := TakeIdentifier(A);
    Y := TakeIdentifier(B);
    if IsNumeric(X) and IsNumeric(Y) then
    begin
      while (Length(X) > 1) and (X[1] = '0') do Delete(X, 1, 1);
      while (Length(Y) > 1) and (Y[1] = '0') do Delete(Y, 1, 1);
      Result := Length(X) - Length(Y);
      if Result = 0 then Result := CompareStr(X, Y);
    end
    else if IsNumeric(X) then Result := -1
    else if IsNumeric(Y) then Result := 1
    else Result := CompareStr(X, Y);
    if Result <> 0 then Exit;
  end;
  if A <> '' then Result := 1
  else if B <> '' then Result := -1;
end;

{ -1 when A < B, 0 when equal, 1 when A > B. "1.2.3-beta" is older than "1.2.3". }
function CompareVersions(A, B: String): Integer;
var
  SufA, SufB: String;
  I, P, NA, NB, C: Integer;
begin
  SufA := '';
  SufB := '';
  P := Pos('-', A);
  if P > 0 then
  begin
    SufA := Copy(A, P + 1, Length(A));
    A := Copy(A, 1, P - 1);
  end;
  P := Pos('-', B);
  if P > 0 then
  begin
    SufB := Copy(B, P + 1, Length(B));
    B := Copy(B, 1, P - 1);
  end;
  for I := 1 to 4 do
  begin
    NA := NextNum(A);
    NB := NextNum(B);
    if NA < NB then begin Result := -1; Exit; end;
    if NA > NB then begin Result := 1; Exit; end;
  end;
  if SufA = SufB then
    Result := 0
  else if SufA = '' then
    Result := 1
  else if SufB = '' then
    Result := -1
  else
  begin
    C := ComparePrerelease(SufA, SufB);
    if C < 0 then Result := -1
    else if C > 0 then Result := 1
    else Result := 0;
  end;
end;

function ReadInstalled(Root: Integer; RootName: String): Boolean;
begin
  Result := RegKeyExists(Root, UninstallKey);
  if Result then
  begin
    InstalledVersion := '';
    InstalledDir := '';
    RegQueryStringValue(Root, UninstallKey, 'DisplayVersion', InstalledVersion);
    RegQueryStringValue(Root, UninstallKey, 'Inno Setup: App Path', InstalledDir);
    RegQueryStringValue(Root, UninstallKey, 'UninstallString', InstalledUninstaller);
    Log('Update check: found ' + RootName + ' install, version "' + InstalledVersion + '", folder "' + InstalledDir + '"');
  end;
end;

function ParamGiven(Name: String): Boolean;
var
  I: Integer;
begin
  Result := False;
  for I := 1 to ParamCount do
    if CompareText(ParamStr(I), Name) = 0 then
      Result := True;
end;

function InitializeSetup(): Boolean;
var
  Cmp: Integer;
  Shown: String;
begin
  Result := True;
  InstallMode := ModeFresh;
  if not ReadInstalled(HKCU, 'per-user (HKCU)') then
    if not ReadInstalled(HKLM, 'all-users (HKLM)') then
    begin
      Log('Update check: not installed, normal install of {#AppVersion}');
      Exit;
    end;

  if not OwnedInstall(InstalledDir) then
  begin
    Log('Update check: missing or unowned registered installation: exit');
    if not WizardSilent then
      SuppressibleMsgBox('{#AppName} setup cannot update the installation registered at ' +
        InstalledDir + ': the folder is missing or was not installed by this setup. ' +
        'Uninstall it from Settings -> Apps, or delete the registry entry, then run setup again.',
        mbError, MB_OK, IDOK);
    Result := False;
    Exit;
  end;
  if (ExpandConstant('{param:DIR|}') <> '') and
    not SamePath(ExpandConstant('{param:DIR|}'), InstalledDir) then
  begin
    Log('Update check: mismatched /DIR: exit');
    if not WizardSilent then
      SuppressibleMsgBox('{#AppName} is already installed in ' + InstalledDir +
        '. Run setup without /DIR, or uninstall first to change the folder.',
        mbError, MB_OK, IDOK);
    Result := False;
    Exit;
  end;

  Shown := InstalledVersion;
  if Shown = '' then
    Shown := 'unknown version';

  if InstalledVersion = '' then
    Cmp := -1
  else
    Cmp := CompareVersions(InstalledVersion, '{#AppVersion}');

  if Cmp < 0 then
  begin
    InstallMode := ModeUpdate;
    Log('Update check: UPDATE ' + InstalledVersion + ' -> {#AppVersion} (no prompt)');
  end
  else if Cmp = 0 then
  begin
    InstallMode := ModeReinstall;
    if WizardSilent then
      Log('Update check: REINSTALL {#AppVersion} (silent, no prompt)')
    else if SuppressibleTaskDialogMsgBox('{#AppName} {#AppVersion} is already installed',
      'Reinstall (repair) replaces the program files with a fresh copy. Your settings, agents and data are not touched.',
      mbConfirmation, MB_YESNO, ['Reinstall (repair)', 'Cancel'], 0, IDYES) = IDYES then
      Log('Update check: REINSTALL {#AppVersion}, user chose Reinstall')
    else
    begin
      Log('Update check: REINSTALL {#AppVersion}, user chose Cancel: exit');
      Result := False;
    end;
  end
  else
  begin
    InstallMode := ModeDowngrade;
    if WizardSilent then
    begin
      if ParamGiven('/ALLOWDOWNGRADE') then
        Log('Update check: DOWNGRADE ' + InstalledVersion + ' -> {#AppVersion} (silent, /ALLOWDOWNGRADE given)')
      else
      begin
        Log('Update check: DOWNGRADE ' + InstalledVersion + ' -> {#AppVersion} refused in silent mode (pass /ALLOWDOWNGRADE to allow): exit');
        Result := False;
      end;
    end
    else if SuppressibleTaskDialogMsgBox('A newer version is already installed',
      '{#AppName} ' + Shown + ' is installed, and this Setup would install the older ' + '{#AppVersion}. Your settings and data are kept, but the older program may not read data written by the newer one. Continue anyway?',
      mbConfirmation, MB_YESNO, ['Continue (downgrade)', 'Cancel'], 0, IDNO) = IDYES then
      Log('Update check: DOWNGRADE ' + InstalledVersion + ' -> {#AppVersion}, user chose Continue')
    else
    begin
      Log('Update check: DOWNGRADE ' + InstalledVersion + ' -> {#AppVersion}, user chose Cancel: exit');
      Result := False;
    end;
  end;
end;

procedure InitializeWizard();
var
  Head: String;
begin
  if InstallMode = ModeFresh then
    Exit;
  case InstallMode of
    ModeUpdate:
      Head := 'Update {#AppName} ' + InstalledVersion + ' ' + #$2192 + ' {#AppVersion}';
    ModeReinstall:
      Head := 'Reinstall (repair) {#AppName} {#AppVersion}';
  else
    Head := 'Downgrade {#AppName} ' + InstalledVersion + ' ' + #$2192 + ' {#AppVersion}';
  end;
  WizardForm.WelcomeLabel1.Caption := Head;
  WizardForm.WelcomeLabel2.Caption := 'Setup will replace the program files in "' + InstalledDir + '" and keep your settings, agents, saved secrets and speech models. A running {#AppName} is closed first.' + #13#10#13#10 + 'Click Next to continue.';
  if (InstalledDir <> '') and (ExpandConstant('{param:DIR|}') = '') then
    WizardForm.DirEdit.Text := InstalledDir;
  Log('Wizard: "' + Head + '"; folder page skipped; folder "' + WizardForm.DirEdit.Text + '"');
end;

function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := False;
  if PageID = wpWelcome then
    Result := InstallMode = ModeFresh
  else if (PageID = wpSelectDir) or (PageID = wpSelectTasks) then
    Result := InstallMode <> ModeFresh;
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if CurPageID = wpReady then
  begin
    if InstallMode = ModeUpdate then
      WizardForm.NextButton.Caption := 'Update'
    else if InstallMode = ModeReinstall then
      WizardForm.NextButton.Caption := 'Reinstall'
    else if InstallMode = ModeDowngrade then
      WizardForm.NextButton.Caption := 'Downgrade';
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssInstall then
    Log('Install step: mode ' + IntToStr(InstallMode) + ' (0 fresh, 1 update, 2 reinstall, 3 downgrade), folder "' + ExpandConstant('{app}') + '"')
  else if CurStep = ssPostInstall then
    RemoveObsoleteDocs()
  else if CurStep = ssDone then
    Log('Install step: done');
end;
