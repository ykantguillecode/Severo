; Windows installer. Usage: ISCC /DVersion=x.y.z packaging\severo.iss
[Setup]
AppId={{B7C0E0A4-5D0B-4C53-9E55-3E6B2F1A9D27}
AppName=Severo
AppVersion={#Version}
AppPublisher=ykantguillecode
AppPublisherURL=https://github.com/ykantguillecode/Severo
DefaultDirName={autopf}\Severo
DisableProgramGroupPage=yes
; No admin rights unless the user picks an install for everyone.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
LicenseFile=..\LICENSE
SetupIconFile=..\dist\severo.ico
UninstallDisplayIcon={app}\severo.ico
OutputDir=..\dist
OutputBaseFilename=Severo-{#Version}-setup-x64
SolidCompression=yes
WizardStyle=modern

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "..\target\release\severo.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\severo.ico"; DestDir: "{app}"
Source: "..\LICENSE"; DestDir: "{app}"
Source: "..\assets\fonts\LICENSE.txt"; DestDir: "{app}"; DestName: "LICENSE-Inter.txt"

[Icons]
Name: "{autoprograms}\Severo"; Filename: "{app}\severo.exe"; IconFilename: "{app}\severo.ico"; AppUserModelID: "ykantguillecode.Severo"
Name: "{autodesktop}\Severo"; Filename: "{app}\severo.exe"; IconFilename: "{app}\severo.ico"; AppUserModelID: "ykantguillecode.Severo"; Tasks: desktopicon

[Run]
Filename: "{app}\severo.exe"; Description: "{cm:LaunchProgram,Severo}"; Flags: nowait postinstall skipifsilent
