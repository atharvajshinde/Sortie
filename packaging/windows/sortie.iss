; The Windows installer. packaging/windows/package.ps1 fills the stage folder
; and passes Version, Stage and Dist.
; It installs for the current user only, so it asks for no administrator rights.

[Setup]
AppId={{7B0C5E0B-3A0E-4C55-9C57-6A1D0F16C050}
AppName=Sortie
AppVersion={#Version}
AppVerName=Sortie {#Version}
AppPublisher=The Sortie contributors
AppPublisherURL=https://github.com/atharvajshinde/Sortie
VersionInfoVersion={#Version}
DefaultDirName={autopf}\Sortie
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
DisableProgramGroupPage=yes
DisableDirPage=auto
WizardStyle=modern
SetupIconFile=sortie.ico
UninstallDisplayIcon={app}\sortie.exe
UninstallDisplayName=Sortie
Compression=lzma2/max
SolidCompression=yes
OutputDir={#Dist}
OutputBaseFilename=sortie-{#Version}-windows-x86_64-setup

[Tasks]
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"

[InstallDelete]
; An update must not leave files of the older version among the new data.
Type: filesandordirs; Name: "{app}\data"

[Files]
Source: "{#Stage}\*"; DestDir: "{app}"; Flags: recursesubdirs ignoreversion

[Icons]
Name: "{autoprograms}\Sortie"; Filename: "{app}\sortie.exe"
Name: "{autodesktop}\Sortie"; Filename: "{app}\sortie.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\sortie.exe"; Description: "{cm:LaunchProgram,Sortie}"; Flags: nowait postinstall skipifsilent
