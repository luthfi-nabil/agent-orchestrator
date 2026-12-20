; Agent Monitor Windows Installer (Inno Setup 6)
; Built via app\scripts\package.ps1 (passes /DAppVersion=... /DStageDir=... /DOutputDir=...)

#ifndef AppVersion
  #define AppVersion "0.2.0"
#endif

#ifndef StageDir
  #define StageDir "..\dist\AgentMonitor-" + AppVersion + "-win-x64"
#endif

#ifndef OutputDir
  #define OutputDir "..\dist"
#endif

#define AppName "Agent Monitor"
#define AppExeName "agent-monitor.exe"
#define AppPublisher "Agent Monitor"
#define OutputBase "AgentMonitor-" + AppVersion + "-win-x64-setup"

[Setup]
AppId={{8E3F6B4A-2C91-4E5D-A7C2-9F1B4D8E3A6C}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppPublisher}
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
OutputDir={#OutputDir}
OutputBaseFilename={#OutputBase}
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\{#AppExeName}
UninstallDisplayName={#AppName}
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
Source: "{#StageDir}\agent-monitor.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\am-helper.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\README.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\VERSION.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\THIRD-PARTY.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\docs\*"; DestDir: "{app}\docs"; Flags: ignoreversion recursesubdirs createallsubdirs skipifsourcedoesntexist

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExeName}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(AppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent
