; The installer for Windows (Inno Setup, pins/inno.txt). build.sh compiles it:
;
;   ISCC /DVersion=<x.y.z> /DNumbers=<x.y.z.0> /DBundle=<the folder to install> /O<where to> asya-for-git.iss
;
; For one user, without administrator rights: into %LOCALAPPDATA%\Programs\asya-for-git, and all it writes to the registry is that user's. Settings are
; in another folder, %LOCALAPPDATA%\asya-for-git, which an update never touches, and repositories are wherever the user has them: nothing here
; knows or touches them. Of the program's folder only what an Asya for Git wrote is deleted: asya-for-git.files lists it. Who removes the
; program is asked whether settings and sign-ins go too; without an answer (/VERYSILENT) they stay, unless /REMOVEDATA says otherwise.

#define Name "Asya for Git"
#define Program "asya-for-git"
#define Id "io.github.dogusp.asya-for-git"
#define Site "https://github.com/dogusp/asya-git"

[Setup]
AppId={#Id}
AppName={#Name}
AppVersion={#Version}
AppVerName={#Name} {#Version}
AppPublisher=dogusp
AppPublisherURL={#Site}
AppSupportURL={#Site}/issues
AppUpdatesURL={#Site}/releases
VersionInfoVersion={#Numbers}
PrivilegesRequired=lowest
SetupArchitecture=x64
ArchitecturesAllowed=x64compatible
; Qt 6.12: Windows 10, version 1809.
MinVersion=10.0.17763
DefaultDirName={userpf}\{#Program}
; Another folder can still be given (/DIR=); PrepareToInstall looks at it.
DisableDirPage=yes
DisableProgramGroupPage=yes
UninstallDisplayName={#Name}
UninstallDisplayIcon={app}\{#Program}.exe
SetupIconFile=asya-for-git.ico
OutputBaseFilename=asya-for-git-{#Version}-x86_64-setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern dynamic
ChangesAssociations=yes
; One that runs is asked to close, as when the user signs out.
CloseApplications=yes
RestartApplications=no
TimeStampsInUTC=yes

[Files]
; The program first. One that still runs can't be replaced, as in the session of somebody else or in the middle of its work: then Setup ends here, and a half of
; the new version never lies beside a half of the old one.
Source: "{#Bundle}\{#Program}.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Bundle}\*"; Excludes: "\{#Program}.exe"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
; With the id by which Windows knows the notifications and the button on the taskbar.
Name: "{userprograms}\{#Name}"; Filename: "{app}\{#Program}.exe"; AppUserModelID: "{#Id}"; Comment: "Work with Git repositories"

[Registry]
; The name and the picture of our notifications (crates/system/src/notify/windows.rs).
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\{#Id}"; ValueType: string; ValueName: "DisplayName"; ValueData: "{#Name}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\{#Id}"; ValueType: string; ValueName: "IconUri"; ValueData: "{app}\{#Program}.png"
; Our own addresses, by which the browser comes back after a sign-in (crates/system/src/single.rs).
Root: HKCU; Subkey: "Software\Classes\{#Program}"; ValueType: string; ValueData: "URL:{#Name}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\{#Program}"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\{#Program}\DefaultIcon"; ValueType: string; ValueData: "{app}\{#Program}.exe,0"
Root: HKCU; Subkey: "Software\Classes\{#Program}\shell\open\command"; ValueType: string; ValueData: """{app}\{#Program}.exe"" ""%1"""

[Run]
Filename: "{app}\{#Program}.exe"; Description: "Start {#Name}"; Flags: nowait postinstall skipifsilent

[Code]
const
  { Written by build.sh: the id, then every file of the bundle by its path in it. }
  ListName = '{#Program}.files';
  { What the names of our sign-ins in the Credential Manager begin with (crates/system/src/secrets). }
  Secrets = '{#Id}/';
  IsALink = $400; { FILE_ATTRIBUTE_REPARSE_POINT }

var
  DataGoes: Boolean;
  { What the version that is installed over wrote. }
  Before: TStringList;

{ Windows lets nobody write to a program that runs. }
function IsRunning: Boolean;
var
  Running: TFileStream;
begin
  Result := False;
  if not FileExists(ExpandConstant('{app}\{#Program}.exe')) then
    Exit;
  try
    Running := TFileStream.Create(ExpandConstant('{app}\{#Program}.exe'), fmOpenReadWrite);
    Running.Free;
  except
    Result := True;
  end;
end;

{ Whether Windows knows us to be installed in this folder, and the program is there. }
function IsOurs(Folder: String): Boolean;
var
  Place: String;
begin
  Result := RegQueryStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{#Id}_is1', 'Inno Setup: App Path', Place)
    and (CompareText(RemoveBackslashUnlessRoot(Place), RemoveBackslashUnlessRoot(Folder)) = 0)
    and FileExists(AddBackslash(Folder) + '{#Program}.exe');
end;

{ The files of the version in this folder. Nothing when its list is gone: then nobody knows what is its own, and nothing is deleted. }
function FilesOfOurs(Folder: String): TStringList;
begin
  Result := TStringList.Create;
  if not IsOurs(Folder) or not FileExists(AddBackslash(Folder) + ListName) then
    Exit;
  Result.LoadFromFile(AddBackslash(Folder) + ListName);
  if (Result.Count = 0) or (Result[0] <> '{#Id}') then
    Result.Clear;
end;

function IsEmpty(Folder: String): Boolean;
var
  Found: TFindRec;
begin
  Result := not FileExists(Folder);
  if FindFirst(AddBackslash(Folder) + '*', Found) then
  try
    repeat
      if (Found.Name <> '.') and (Found.Name <> '..') then
        Result := False;
    until not FindNext(Found);
  finally
    FindClose(Found);
  end;
end;

{ Also without a window: then the words are in the log, and Setup ends with an error. }
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Folder, Data: String;
begin
  Result := '';
  Folder := RemoveBackslashUnlessRoot(ExpandConstant('{app}'));
  Data := ExpandConstant('{localappdata}\{#Program}');
  Before := FilesOfOurs(Folder);
  if Pos(Lowercase(AddBackslash(Data)), Lowercase(AddBackslash(Folder))) = 1 then
    Result := '{#Name} keeps its settings in ' + Data + ', so it can''t be installed there.'
  else if not IsEmpty(Folder) and not IsOurs(Folder) then
    Result := 'There are other files in ' + Folder + '. {#Name} doesn''t mix with them: move them away, then start this again.';
end;

{ Removes one file of the version before, and the folders it leaves empty. }
procedure RemoveOld(Folder, Name: String);
var
  Found: TFindRec;
  Part, Parent: String;
  Number: Integer;
begin
  { build.sh wrote the list. What does not look like it is left alone. }
  if (Name = '') or (Name[1] = '\') or (Pos(':', Name) > 0) or (Pos('/', Name) > 0) or (Pos('..', Name) > 0) then
    Exit;
  { Nor is anything deleted through a link to another folder. }
  for Number := 2 to Length(Name) do
    if Name[Number] = '\' then
    begin
      Part := Copy(Name, 1, Number - 1);
      if not FindFirst(AddBackslash(Folder) + Part, Found) then
        Exit;
      try
        if (Found.Attributes and IsALink) <> 0 then
          Exit;
      finally
        FindClose(Found);
      end;
    end;
  if not DeleteFile(AddBackslash(Folder) + Name) then
    Log('Left behind: ' + Name);
  Parent := ExtractFileDir(Name);
  while (Parent <> '') and RemoveDir(AddBackslash(Folder) + Parent) do
    Parent := ExtractFileDir(Parent);
end;

{ What the version before had and this one hasn't goes when the new one is there: a part of an old Git or Qt could be taken for a new one. }
procedure CurStepChanged(Step: TSetupStep);
var
  Now: TStringList;
  Number: Integer;
begin
  if (Step <> ssPostInstall) or (Before.Count = 0) then
    Exit;
  Now := TStringList.Create;
  Now.LoadFromFile(ExpandConstant('{app}\') + ListName);
  Now.Sorted := True;
  for Number := 1 to Before.Count - 1 do
    if Now.IndexOf(Before[Number]) < 0 then
      RemoveOld(ExpandConstant('{app}'), Before[Number]);
end;

function IsAsked(Option: String): Boolean;
var
  Number: Integer;
begin
  Result := False;
  for Number := 1 to ParamCount do
    if CompareText(ParamStr(Number), Option) = 0 then
      Result := True;
end;

function InitializeUninstall: Boolean;
begin
  Result := True;
  while Result and IsRunning do
    Result := SuppressibleMsgBox('{#Name} is running. Close it, then go on.', mbError, MB_RETRYCANCEL, IDCANCEL) = IDRETRY;
  if not Result then
    Exit;
  DataGoes := IsAsked('/REMOVEDATA');
  if not DataGoes then
    DataGoes := SuppressibleMsgBox('Remove your settings and sign-ins too?' + #13#10 + #13#10 +
      'Your repositories stay where they are, with everything in them.' + #13#10 + #13#10 +
      'With "No" your settings and sign-ins are there again when you install {#Name} again.',
      mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES;
end;

{ The saved sign-ins. False when one is left. Windows' own program lists them; its words are in the user's language, the names are not. }
function ForgetSignIns: Boolean;
var
  Output: TExecOutput;
  Code, Turn, Number, At: Integer;
  Line: String;
begin
  Result := False;
  try
    for Turn := 1 to 2 do
    begin
      if not ExecAndCaptureOutput(ExpandConstant('{sys}\cmdkey.exe'), '/list', '', SW_HIDE, ewWaitUntilTerminated, Code, Output) then
        Exit;
      Result := True;
      for Number := 0 to GetArrayLength(Output.StdOut) - 1 do
      begin
        Line := Output.StdOut[Number];
        At := Pos(Secrets, Line);
        if At = 0 then
          Continue;
        Result := False;
        { The quotes are around the name only. With one before the slash cmdkey deletes nothing, and says 0. }
        if Turn = 1 then
          Exec(ExpandConstant('{sys}\cmdkey.exe'), '/delete:"' + Trim(Copy(Line, At, Length(Line))) + '"', '', SW_HIDE,
            ewWaitUntilTerminated, Code);
      end;
    end;
  except
    Log(GetExceptionMessage);
    Result := False;
  end;
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Folder: String;
begin
  if (Step <> usUninstall) or not DataGoes then
    Exit;
  if not ForgetSignIns then
    SuppressibleMsgBox('The saved sign-ins could not be removed. You find them in Windows'' Credential Manager.', mbError, MB_OK, IDOK);
  Folder := ExpandConstant('{localappdata}\{#Program}');
  { It never follows a link to another folder. }
  if DirExists(Folder) and not DelTree(Folder, True, True, True) then
    SuppressibleMsgBox('Not everything could be removed. The rest is in ' + Folder + '.', mbError, MB_OK, IDOK);
end;
