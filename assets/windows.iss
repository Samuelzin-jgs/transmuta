; The Windows installer, made by pacote.sh. For one user, so it asks for no administrator.
[Setup]
AppId={{6E1F3C1B-6C0B-4E55-9C0E-7A9D5B0D7A10}
AppName=Transmuta
AppVersion={#Version}
AppPublisher=Transmuta
DefaultDirName={autopf}\Transmuta
DefaultGroupName=Transmuta
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
#if Arch == "arm64"
ArchitecturesAllowed=arm64
ArchitecturesInstallIn64BitMode=arm64
; The plugins are for x86_64; Windows 11 runs those on ARM.
MinVersion=10.0.22000
#else
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
#endif
SetupIconFile=transmuta.ico
UninstallDisplayIcon={app}\transmuta.ico
SourceDir=.
OutputDir=..\target\release-files
OutputBaseFilename={#Name}-setup
Compression=lzma2/fast
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes

[InstallDelete]
; Plugins of an older version must not stay.
Type: filesandordirs; Name: "{app}\runtime"

[Files]
Source: "..\target\stage\transmuta.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release-runtime\*"; DestDir: "{app}\runtime"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\README.md"; DestDir: "{app}"
Source: "..\CREDITS.md"; DestDir: "{app}"
Source: "transmuta.ico"; DestDir: "{app}"

[Tasks]
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"

[Icons]
Name: "{group}\Transmuta"; Filename: "{app}\transmuta.exe"; IconFilename: "{app}\transmuta.ico"
Name: "{autodesktop}\Transmuta"; Filename: "{app}\transmuta.exe"; IconFilename: "{app}\transmuta.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\transmuta.exe"; Description: "{cm:LaunchProgram,Transmuta}"; Flags: nowait postinstall skipifsilent
; After an update.
Filename: "{app}\transmuta.exe"; Flags: nowait skipifnotsilent; Check: Updating

[Code]
function Updating: Boolean;
begin
  Result := ExpandConstant('{param:update|0}') = '1';
end;
