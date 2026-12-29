; Pipit Windows installer script (Inno Setup 6.7.4).
;
; Local build (from the repository root, after staging dist\Pipit-<tag>-windows-x64):
;   pwsh -File tools\build-installer.ps1 -Tag v0.12.0
; or directly:
;   "C:\Program Files (x86)\Inno Setup 6\ISCC.exe" /DTag=v0.12.0 installer\pipit.iss
;
; The staged package directory dist\Pipit-<tag>-windows-x64 must contain
; pipit.exe, pipit-plugin-host.exe, plugin-packages\*.pipitpkg (6 packages),
; README.md, THIRD_PARTY_NOTICES.md, LICENSES\, plugin-sdk-guide.md and
; plugin-package-spec.md. The release workflow stages it from the release build
; before compiling (and also zips the same directory as the portable/update bundle).
;
; Per-user install without admin: %LOCALAPPDATA%\Programs\Pipit, matching the
; install directory the in-app updater derives from the running pipit.exe and
; the HKCU Run autostart value written by
; crates/platform-windows/src/autostart.rs ("Pipit" = "<exe>" --hidden).
; User data in %LOCALAPPDATA%\Pipit is never touched by Setup or Uninstall.

#ifndef Tag
  #define Tag "v0.0.0"
#endif
#define Version Copy(Tag, 2, Len(Tag) - 1)
#define RepoRoot AddBackslash(SourcePath) + ".."
#define DistDir RepoRoot + "\dist"
#define PackageDir DistDir + "\Pipit-" + Tag + "-windows-x64"

[Setup]
AppId={{7E3B9C2A-5D64-4F18-9B0A-2C1D6F4E8A31}
AppName=Pipit
AppVersion={#Version}
AppVerName=Pipit {#Version}
AppPublisher=Pipit
AppPublisherURL=https://github.com/Floating-Dreaming/pipit
AppSupportURL=https://github.com/Floating-Dreaming/pipit
DefaultDirName={localappdata}\Programs\Pipit
DefaultGroupName=Pipit
DisableProgramGroupPage=yes
DisableDirPage=auto
UsePreviousAppDir=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.22000
OutputDir={#DistDir}
OutputBaseFilename=Pipit-{#Tag}-windows-x64-Setup
SetupIconFile={#RepoRoot}\assets\pipit.ico
UninstallDisplayIcon={app}\pipit.exe
UninstallDisplayName=Pipit
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=no
RestartApplications=no
VersionInfoVersion={#Version}.0
VersionInfoProductName=Pipit
VersionInfoProductVersion={#Version}
VersionInfoCompany=Pipit
VersionInfoDescription=Pipit Setup
VersionInfoOriginalFileName=Pipit-{#Tag}-windows-x64-Setup.exe

[Languages]
Name: "chinesesimplified"; MessagesFile: "ChineseSimplified.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "autostart"; Description: "开机时自动启动 Pipit（在后台隐藏待命）"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "{#PackageDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[InstallDelete]
; Legacy autostart mechanism used by tools/install.ps1: a Startup-folder
; shortcut. Remove it so only the HKCU Run value below controls autostart.
Type: files; Name: "{userstartup}\Pipit.lnk"
; Leftovers from the in-app updater (it renames replaced files to .old/.new).
Type: files; Name: "{app}\pipit.exe.old"
Type: files; Name: "{app}\pipit.exe.new"
Type: files; Name: "{app}\pipit-plugin-host.exe.old"
Type: files; Name: "{app}\pipit-plugin-host.exe.new"
Type: files; Name: "{app}\plugin-packages\*.old"
Type: files; Name: "{app}\plugin-packages\*.new"

[Icons]
; Inno Setup appends .lnk itself; omit the extension in Name.
Name: "{userprograms}\Pipit"; Filename: "{app}\pipit.exe"; WorkingDir: "{app}"; IconFilename: "{app}\pipit.exe"; IconIndex: 0; Comment: "Pipit keyboard launcher"
Name: "{userdesktop}\Pipit"; Filename: "{app}\pipit.exe"; WorkingDir: "{app}"; IconFilename: "{app}\pipit.exe"; IconIndex: 0; Comment: "Pipit keyboard launcher"; Tasks: desktopicon

[Registry]
; Same value as the in-app "start with Windows" toggle
; (crates/platform-windows/src/autostart.rs): HKCU Run value "Pipit" set to
; "<app>\pipit.exe" --hidden. The unconditional deletevalue first clears any
; value from an earlier install when the task is deselected; the second entry
; rewrites it when the task is selected and records it for uninstall.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "Pipit"; Flags: deletevalue
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Pipit"; ValueData: """{app}\pipit.exe"" --hidden"; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "{app}\pipit.exe"; Description: "启动 Pipit"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/F /T /IM pipit.exe"; Flags: runhidden; RunOnceId: "KillPipit"
Filename: "{sys}\taskkill.exe"; Parameters: "/F /T /IM pipit-plugin-host.exe"; Flags: runhidden; RunOnceId: "KillPipitPluginHost"

[UninstallDelete]
Type: files; Name: "{userstartup}\Pipit.lnk"
Type: files; Name: "{app}\pipit.exe.old"
Type: files; Name: "{app}\pipit.exe.new"
Type: files; Name: "{app}\pipit-plugin-host.exe.old"
Type: files; Name: "{app}\pipit-plugin-host.exe.new"
Type: files; Name: "{app}\plugin-packages\*.old"
Type: files; Name: "{app}\plugin-packages\*.new"
Type: filesandordirs; Name: "{app}\plugin-packages"
Type: dirifempty; Name: "{app}"

[Code]
const
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';
  RunValue = 'Pipit';

procedure KillPipitProcesses();
var
  ResultCode: Integer;
begin
  { Pipit is a resident tray app. Stop it (and any out-of-process plugin-host
    workers) before Setup replaces files or Uninstall removes them. A missing
    process makes taskkill exit with 128; that is ignored. }
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /T /IM pipit.exe', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /T /IM pipit-plugin-host.exe', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Sleep(300);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  KillPipitProcesses();
  Result := '';
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
  begin
    { The in-app autostart toggle writes the same Run value after Setup has
      finished, so it may not be in the uninstaller's registry log. Always
      remove it on uninstall. }
    RegDeleteValue(HKCU, RunKey, RunValue);
  end;
end;
