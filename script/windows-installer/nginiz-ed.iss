; Nginized per-user Windows installer.
;
; Fresh installs write the application directly to {app}. Silent updates run
; with /VERYSILENT /update=true: new binaries are staged under {app}\install
; and a marker is written to {app}\updates\versions.txt so that
; auto_update_helper.exe can swap them after the running editor exits.
; Keep the AppId, install directory, and executable names stable so existing
; installations can update in place.

[Setup]
AppId={{9D7B3C2A-5E61-4F0B-A8D2-6E67696E697A}
AppName=Nginized
AppVerName=Nginized {#AppVersion}
AppPublisher=Nginized
AppVersion={#AppVersion}
VersionInfoVersion={#VersionInfoVersion}
VersionInfoProductVersion={#VersionInfoVersion}
VersionInfoProductName=Nginized
VersionInfoDescription=Nginized installer
DefaultDirName={localappdata}\Programs\nginiz-ed
DefaultGroupName=Nginized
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

[InstallDelete]
; Remove only the shortcuts created by releases that used the lowercase name.
Type: files; Name: "{userprograms}\nginiz-ed\nginiz-ed.lnk"
Type: files; Name: "{userdesktop}\nginiz-ed.lnk"

[Files]
Source: "{#ResourcesDir}\Zed.exe"; DestDir: "{code:GetInstallDir}"; Flags: ignoreversion
Source: "{#ResourcesDir}\bin\*"; DestDir: "{code:GetInstallDir}\bin"; Flags: ignoreversion
Source: "{#ResourcesDir}\conpty.dll"; DestDir: "{code:GetInstallDir}"; Flags: ignoreversion
Source: "{#ResourcesDir}\x64\OpenConsole.exe"; DestDir: "{code:GetInstallDir}\x64"; Flags: ignoreversion
Source: "{#ResourcesDir}\arm64\OpenConsole.exe"; DestDir: "{code:GetInstallDir}\arm64"; Flags: ignoreversion
Source: "{#ResourcesDir}\tools\auto_update_helper.exe"; DestDir: "{app}\tools"; Flags: ignoreversion

[Icons]
; Must match ReleaseChannel::app_id() on Windows so pinned shortcuts and running windows share one taskbar button.
Name: "{group}\Nginized"; Filename: "{app}\Zed.exe"; AppUserModelID: "ZedIndustries.Zed.Dev"
Name: "{autodesktop}\Nginized"; Filename: "{app}\Zed.exe"; Tasks: desktopicon; AppUserModelID: "ZedIndustries.Zed.Dev"

[Run]
Filename: "{app}\Zed.exe"; Description: "{cm:LaunchProgram,Nginized}"; Flags: nowait postinstall skipifsilent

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
    { Only removes the old Start Menu group when it is already empty. }
    RemoveDir(ExpandConstant('{userprograms}\nginiz-ed'));
  end;
end;
