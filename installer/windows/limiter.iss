; The Windows installer wizard. Build it with build.ps1 rather than calling iscc directly:
; build.ps1 passes the bundle name from bundler.toml and the version from Cargo.toml, so the
; installer always matches what `cargo xtask bundle limiter --release` wrote.

#ifndef AppVersion
  #error Pass the version with /DAppVersion=x.y.z. build.ps1 reads it from Cargo.toml.
#endif
#ifndef BundleName
  #error Pass the bundle name with /DBundleName=... build.ps1 reads it from bundler.toml.
#endif
#ifndef BundleDir
  #define BundleDir "..\..\target\bundled"
#endif

[Setup]
; Never change the AppId. Windows uses it to find the installed copy to upgrade or uninstall.
AppId={{E3AA8F5D-B56E-4928-917F-B1F88C9EBEBD}
AppName=Open Limiter
AppVersion={#AppVersion}
AppPublisher=hamelatoire
AppPublisherURL=https://github.com/hamelatoire-plugins/open-limiter
AppSupportURL=https://github.com/hamelatoire-plugins/open-limiter/issues
VersionInfoVersion={#AppVersion}
; The plugins go to the shared VST3 and CLAP folders. This folder only holds the uninstaller
; and the licence.
DefaultDirName={autopf}\Open Limiter
DisableDirPage=yes
DisableProgramGroupPage=yes
; Common Files is only writable by administrators.
PrivilegesRequired=admin
; The plugin is built for x86_64. Windows on Arm runs it under emulation in an x64 host.
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
UninstallDisplayName=Open Limiter
; A host with the plugin loaded locks the file. Restart Manager only looks at .exe, .dll and .chm
; by default, so include the bundles: the wizard then offers to close the host first.
CloseApplicationsFilter=*.vst3,*.clap,*.exe,*.dll
OutputBaseFilename=open-limiter-{#AppVersion}-windows-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Types]
; A single custom type, so the components page is just one checkbox per plugin format.
Name: "custom"; Description: "Custom"; Flags: iscustom

[Components]
Name: "vst3"; Description: "VST3 plugin (Common Files\VST3)"; Types: custom
Name: "clap"; Description: "CLAP plugin (Common Files\CLAP)"; Types: custom

[InstallDelete]
; Remove an older copy of the VST3 bundle first, so no stale files are left inside it.
Type: filesandordirs; Name: "{commoncf64}\VST3\{#BundleName}.vst3"; Components: vst3

[Files]
Source: "{#BundleDir}\{#BundleName}.vst3\*"; DestDir: "{commoncf64}\VST3\{#BundleName}.vst3"; Components: vst3; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#BundleDir}\{#BundleName}.clap"; DestDir: "{commoncf64}\CLAP"; Components: clap; Flags: ignoreversion
Source: "..\..\COPYING"; DestDir: "{app}"; Flags: ignoreversion

[Code]
function NextButtonClick(CurPageID: Integer): Boolean;
begin
  Result := True;
  if (CurPageID = wpSelectComponents) and (WizardSelectedComponents(False) = '') then
  begin
    MsgBox('Choose at least one plugin format to install.', mbError, MB_OK);
    Result := False;
  end;
end;
