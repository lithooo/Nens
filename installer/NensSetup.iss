; Inno Setup 6 script for Nens (Windows Dynamic Island & Phone Continuity)
; Build locally or in CI:
;   iscc /DMyAppVersion=1.7.0 installer\NensSetup.iss

#ifndef MyAppVersion
  #define MyAppVersion "1.7.0"
#endif

#ifndef MyOutputDir
  #define MyOutputDir "..\dist"
#endif

#ifndef MyExeSource
  #define MyExeSource "..\target\release\Nens.exe"
#endif

#define MyAppName "Nens"
#define MyAppPublisher "lithooo"
#define MyAppURL "https://github.com/lithooo/Nens"
#define MyAppExeName "Nens.exe"

[Setup]
AppId={{9C8A6D4E-4D1F-4B9E-A876-5A7F2E3C9D11}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}/issues
AppUpdatesURL={#MyAppURL}/releases
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
OutputDir={#MyOutputDir}
OutputBaseFilename=Nens-v{#MyAppVersion}-Setup
SetupIconFile=..\assets\nens.ico
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
AppMutex=Local\MyNotch.SingleInstance
CloseApplications=force
CloseApplicationsFilter=Nens.exe,my_notch.exe
UninstallDisplayIcon={app}\{#MyAppExeName}
UninstallDisplayName={#MyAppName}
VersionInfoVersion={#MyAppVersion}
VersionInfoCompany={#MyAppPublisher}
VersionInfoDescription={#MyAppName} Installer

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "autostart"; Description: "Launch Nens automatically when signing in to Windows"; GroupDescription: "Startup:"
Name: "firewall"; Description: "Allow Nens Phone Drop in Windows Firewall (Port 47821 TCP/UDP)"; GroupDescription: "Networking:"

[Files]
Source: "{#MyExeSource}"; DestDir: "{app}"; DestName: "{#MyAppExeName}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Nens"; ValueData: """{app}\{#MyAppExeName}"""; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall add rule name=""Nens Phone Drop"" dir=in action=allow profile=domain,private,public protocol=TCP localport=47821"; Flags: runhidden; Tasks: firewall
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall add rule name=""Nens Phone Drop UDP"" dir=in action=allow profile=domain,private,public protocol=UDP localport=47821"; Flags: runhidden; Tasks: firewall
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM {#MyAppExeName}"; Flags: runhidden; RunOnceId: "KillNensBeforeUninstall"
