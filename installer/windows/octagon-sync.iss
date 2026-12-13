#ifndef ReleaseVersion
  #error Pass ReleaseVersion from Cargo.toml
#endif
[Setup]
AppId={{6B8664B4-1FCD-4AF4-BE25-D11E989226D8}
AppName=143 Octagon Sync
AppVersion={#ReleaseVersion}
AppPublisher=143 Aim Club
AppPublisherURL=https://143aim.club/
AppSupportURL=https://github.com/143kmh/143-octagon-sync/issues
AppUpdatesURL=https://github.com/143kmh/143-octagon-sync/releases
DefaultDirName={localappdata}\Programs\143 Octagon Sync
DefaultGroupName=143 Octagon Sync
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
SourceDir=..\..
OutputDir=dist\release
OutputBaseFilename=octagon-sync-windows-x64-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
UninstallDisplayIcon={app}\octagon-sync.exe

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"

[Files]
Source: "target\release\octagon-sync.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\143 Octagon Sync"; Filename: "{app}\octagon-sync.exe"; WorkingDir: "{app}"

[Run]
Filename: "{app}\octagon-sync.exe"; Description: "{cm:LaunchProgram,143 Octagon Sync}"; Flags: nowait postinstall skipifsilent

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueName: "143 Octagon Sync"; Flags: dontcreatekey uninstalldeletevalue
