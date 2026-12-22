; Build from the repository root with .\installer\package.ps1.
#ifndef AppVersion
  #error AppVersion must match Cargo.toml
#endif
#define AppTarget "x86_64-pc-windows-msvc"

[Setup]
AppId={{AD080EA2-79D4-48C8-9634-E88D897621F1}
AppName=rbar
AppVersion={#AppVersion}
VersionInfoVersion={#AppVersion}
AppPublisher=Serein-sz
AppPublisherURL=https://github.com/Serein-sz/rbar
AppSupportURL=https://github.com/Serein-sz/rbar/issues
AppUpdatesURL=https://github.com/Serein-sz/rbar/releases
PrivilegesRequired=lowest
DefaultDirName={autopf}\rbar
DefaultGroupName=rbar
DisableProgramGroupPage=yes
MinVersion=10.0
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist
OutputBaseFilename=rbar-v{#AppVersion}-{#AppTarget}-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
UninstallDisplayIcon={app}\rbar.exe
UninstallDisplayName=rbar

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "..\target\{#AppTarget}\release\rbar.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\rbar"; Filename: "{app}\rbar.exe"
Name: "{autodesktop}\rbar"; Filename: "{app}\rbar.exe"; Tasks: desktopicon

[Registry]
Root: HKA; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\rbar.exe"; ValueType: string; ValueName: ""; ValueData: "{app}\rbar.exe"; Flags: uninsdeletekey

[Run]
Filename: "{app}\rbar.exe"; Description: "{cm:LaunchProgram,rbar}"; Flags: nowait postinstall skipifsilent
