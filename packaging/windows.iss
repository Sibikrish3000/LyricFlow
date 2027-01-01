; The Windows installer (Inno Setup 6). No administrator rights needed.
; iscc /DVersion=0.1.0 /DStage=..\stage packaging\windows.iss

[Setup]
AppId={{8F3C0B9E-4A6D-4E1B-9C7A-2B5D1E7F4A10}
AppName=LyricFlow
AppVersion={#Version}
AppPublisher=LyricFlow
AppPublisherURL=https://github.com/Sibikrish3000/LyricFlow
DefaultDirName={autopf}\LyricFlow
PrivilegesRequired=lowest
DisableProgramGroupPage=yes
LicenseFile=..\LICENSE
OutputDir=..\dist
OutputBaseFilename=lyricflow-{#Version}-windows-x86_64-setup
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
ChangesEnvironment=yes
SetupIconFile=icons\lyricflow.ico
UninstallDisplayIcon={app}\lyricflow.ico

[Tasks]
Name: path; Description: "Add the lyricflow command to PATH"
Name: startup; Description: "Start the pop-over when I sign in"; Flags: unchecked

[Files]
Source: "{#Stage}\*"; DestDir: "{app}"; Flags: recursesubdirs ignoreversion

[Icons]
Name: "{autoprograms}\LyricFlow"; Filename: "{app}\lyricflow-gui.exe"; IconFilename: "{app}\lyricflow.ico"
Name: "{autostartup}\LyricFlow"; Filename: "{app}\lyricflow-gui.exe"; IconFilename: "{app}\lyricflow.ico"; Tasks: startup

[Registry]
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{olddata};{app}"; Tasks: path; Check: NotOnPath

[Run]
Filename: "{app}\lyricflow-gui.exe"; Description: "Start LyricFlow"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{app}\lyricflow-gui.exe"; Parameters: "--quit"; RunOnceId: "quit"; Flags: runhidden

[Code]
function NotOnPath: Boolean;
var Path: string;
begin
  Result := not RegQueryStringValue(HKCU, 'Environment', 'Path', Path)
    or (Pos(';' + Uppercase(ExpandConstant('{app}')) + ';', ';' + Uppercase(Path) + ';') = 0);
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
var Path, Entry: string; At: Integer;
begin
  if (Step <> usPostUninstall) or not RegQueryStringValue(HKCU, 'Environment', 'Path', Path) then exit;
  Entry := ';' + ExpandConstant('{app}');
  At := Pos(Uppercase(Entry), Uppercase(Path));
  if At > 0 then
  begin
    Delete(Path, At, Length(Entry));
    RegWriteExpandStringValue(HKCU, 'Environment', 'Path', Path);
  end;
end;
