#define Exe "..\target\release\remotenest.exe"

[Setup]
AppId={{7FFD6FDB-C8FE-47D6-A37B-9F6EEEA9F47A}
AppName=RemoteNest
AppVerName=RemoteNest
AppVersion={#GetStringFileInfo(Exe, "ProductVersion")}
AppPublisher=xp3z41x
VersionInfoVersion={#GetVersionNumbersString(Exe)}
UninstallDisplayName=RemoteNest
UninstallDisplayIcon={app}\RemoteNest.exe
DefaultDirName={autopf}\RemoteNest
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog commandline
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.19041
SetupIconFile=..\assets\icon.ico
WizardStyle=modern dynamic
ShowLanguageDialog=auto
SolidCompression=yes
OutputDir=..\target\installer
OutputBaseFilename=RemoteNest-Setup
UsedUserAreasWarning=no

[Languages]
Name: en; MessagesFile: "compiler:Default.isl"
Name: de; MessagesFile: "compiler:Languages\German.isl"
Name: es; MessagesFile: "compiler:Languages\Spanish.isl"
Name: fr; MessagesFile: "compiler:Languages\French.isl"
Name: it; MessagesFile: "compiler:Languages\Italian.isl"
Name: ptbr; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: ptpt; MessagesFile: "compiler:Languages\Portuguese.isl"

[Tasks]
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#Exe}"; DestDir: "{app}"; DestName: "RemoteNest.exe"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\RemoteNest"; Filename: "{app}\RemoteNest.exe"
Name: "{autodesktop}\RemoteNest"; Filename: "{app}\RemoteNest.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "RemoteNestApp"; Flags: dontcreatekey uninsdeletevalue

[Run]
Filename: "{app}\RemoteNest.exe"; Description: "{cm:LaunchProgram,RemoteNest}"; Flags: nowait postinstall skipifsilent
