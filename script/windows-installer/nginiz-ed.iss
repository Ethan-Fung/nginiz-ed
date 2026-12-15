; nginiz-ed per-user Windows installer.
;
; Fresh installs write the application directly to {app}. Silent updates run
; with /VERYSILENT /update=true: new binaries are staged under {app}\install
; and a marker is written to {app}\updates\versions.txt so that
; auto_update_helper.exe can swap them after the running editor exits.

[Setup]
AppId={{9D7B3C2A-5E61-4F0B-A8D2-6E67696E697A}
AppName=nginiz-ed
AppVerName=nginiz-ed {#AppVersion}
AppPublisher=nginiz-ed
AppVersion={#AppVersion}
VersionInfoVersion={#VersionInfoVersion}
VersionInfoProductVersion={#VersionInfoVersion}
VersionInfoProductName=nginiz-ed
VersionInfoDescription=nginiz-ed installer
DefaultDirName={localappdata}\Programs\nginiz-ed
DefaultGroupName=nginiz-ed
DisableProgramGroupPage=yes
DisableReadyPage=yes
AllowNoIcons=yes
OutputDir={#OutputDir}
OutputBaseFilename={#OutputBaseFilename}
SetupIconFile={#ResourcesDir}\app-icon-dev.ico
UninstallDisplayIcon={app}\Zed.exe
Compression=lzma
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=lowest
MinVersion=10.0.16299
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[UninstallDelete]
Type: filesandordirs; Name: "{app}\tools"
Type: filesandordirs; Name: "{app}\updates"
Type: filesandordirs; Name: "{app}\install"
Type: filesandordirs; Name: "{app}\old"
Type: filesandordirs; Name: "{app}\x64"
Type: filesandordirs; Name: "{app}\arm64"

[Files]
Source: "{#ResourcesDir}\Zed.exe"; DestDir: "{code:GetInstallDir}"; Flags: ignoreversion
Source: "{#ResourcesDir}\bin\*"; DestDir: "{code:GetInstallDir}\bin"; Flags: ignoreversion
Source: "{#ResourcesDir}\conpty.dll"; DestDir: "{code:GetInstallDir}"; Flags: ignoreversion
Source: "{#ResourcesDir}\x64\OpenConsole.exe"; DestDir: "{code:GetInstallDir}\x64"; Flags: ignoreversion
Source: "{#ResourcesDir}\arm64\OpenConsole.exe"; DestDir: "{code:GetInstallDir}\arm64"; Flags: ignoreversion
Source: "{#ResourcesDir}\tools\auto_update_helper.exe"; DestDir: "{app}\tools"; Flags: ignoreversion

[Icons]
Name: "{group}\nginiz-ed"; Filename: "{app}\Zed.exe"
Name: "{autodesktop}\nginiz-ed"; Filename: "{app}\Zed.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\Zed.exe"; Description: "{cm:LaunchProgram,nginiz-ed}"; Flags: nowait postinstall skipifsilent

[Code]
function SwitchHasValue(const Name, Value: String): Boolean;
var
  Param: String;
begin
  Param := ExpandConstant('{param:' + Name + '|0}');
  Result := CompareText(Param, Value) = 0;
end;

function IsUpdating(): Boolean;
begin
  Result := SwitchHasValue('update', 'true') and WizardSilent();
end;

function GetInstallDir(Param: String): String;
begin
  if IsUpdating() then
    Result := ExpandConstant('{app}\install')
  else
    Result := ExpandConstant('{app}');
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
  begin
    if IsUpdating() then
      SaveStringToFile(ExpandConstant('{app}\updates\versions.txt'), '{#AppVersion}' + #13#10, True);
  end;
end;
