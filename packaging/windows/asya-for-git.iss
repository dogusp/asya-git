; The installer for Windows (Inno Setup, pins/inno.txt). build.sh compiles it:
;
;   ISCC /DVersion=<x.y.z> /DNumbers=<x.y.z.0> /DBundle=<the folder to install> /O<where to> asya-for-git.iss
;
; For one user, without administrator rights: into %LOCALAPPDATA%\Programs\asya-for-git, and all it writes to the registry is that user's. Settings are
; in another folder, %LOCALAPPDATA%\asya-for-git, which an update never touches, and repositories are wherever the user has them: nothing here
; knows or touches them. Of the program's folder only what an Asya for Git wrote is deleted: asya-for-git.files lists it. Who removes the
; program is asked whether settings and sign-ins go too; without an answer (/VERYSILENT) they stay, unless /REMOVEDATA says otherwise.
;
; The command asya-for-git for a terminal is a small program in {app}\bin, and that folder is put into the PATH of this user. "App Paths" would be the
; other way, but only the Start menu, Win+R and ShellExecute look there, and no terminal does.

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
; The PATH: programs that are started from now on get the new one, also after the removal.
ChangesEnvironment=yes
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
  { Where it is written down which folder was added to the PATH. }
  OurKey = 'Software\{#Program}';
  InPath = 'FolderInPath';
  { Windows' own dialog for the variables takes no longer one, and older parts of Windows leave a longer PATH out as a whole
    (https://support.microsoft.com/kb/2685893). }
  LongestPath = 2047;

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

{ The PATH of this user as it is written down, with the names of variables in it. False when it is no text or when nobody can say what it is: then it
  stays as it is. That it is not there is said only by a list of all values; whoever asks for it alone gets the same answer when it could not be read. }
function ReadPath(var Path: String; var IsThere: Boolean): Boolean;
var
  Names: TArrayOfString;
  Number: Integer;
begin
  Path := '';
  IsThere := False;
  Result := RegGetValueNames(HKCU, 'Environment', Names);
  if Result then
    for Number := 0 to GetArrayLength(Names) - 1 do
      if CompareText(Names[Number], 'Path') = 0 then
        IsThere := True;
  if IsThere then
    Result := RegQueryStringValue(HKCU, 'Environment', 'Path', Path);
  if not Result then
    Log('The PATH of this user is no text or can''t be read. It stays as it is.');
end;

{ Where Folder stands in Path as an entry of its own. }
function FindInPath(Path, Folder: String; var Start, Size: Integer): Boolean;
var
  Stop: Integer;
  Entry: String;
begin
  Result := False;
  Start := 1;
  while not Result and (Start <= Length(Path)) do
  begin
    Stop := Start;
    while (Stop <= Length(Path)) and (Path[Stop] <> ';') do
      Stop := Stop + 1;
    Size := Stop - Start;
    Entry := RemoveBackslashUnlessRoot(RemoveQuotes(Trim(Copy(Path, Start, Size))));
    Result := CompareText(Entry, RemoveBackslashUnlessRoot(Folder)) = 0;
    if not Result then
      Start := Stop + 1;
  end;
end;

{ Whether Folder is in the PATH afterwards. Every other entry stays letter by letter, and so does the type of the value: with REG_SZ in the place of
  REG_EXPAND_SZ no variable in it would count any more. }
function AddToPath(Folder: String): Boolean;
var
  Path, Longer: String;
  Start, Size: Integer;
  IsThere: Boolean;
begin
  Result := False;
  { In the PATH a semicolon ends an entry and a percent sign begins a variable. }
  if (Pos(';', Folder) > 0) or (Pos('%', Folder) > 0) then
  begin
    Log('This folder can''t stand in the PATH: ' + Folder);
    Exit;
  end;
  if not ReadPath(Path, IsThere) then
    Exit;
  Result := FindInPath(Path, Folder, Start, Size);
  if Result then
    Exit;
  if Path = '' then
    Longer := Folder
  else if Path[Length(Path)] = ';' then
    Longer := Path + Folder + ';'
  else
    Longer := Path + ';' + Folder;
  if Length(Longer) > LongestPath then
  begin
    Log('The PATH of this user is too long for one more folder. It stays as it is. To have the command, add by hand: ' + Folder);
    Exit;
  end;
  if IsThere then
    { This one keeps the type that is there. }
    Result := RegWriteStringValue(HKCU, 'Environment', 'Path', Longer)
  else
    Result := RegWriteExpandStringValue(HKCU, 'Environment', 'Path', Longer);
  if not Result then
    Log('The PATH of this user could not be written.');
end;

{ The opposite: what was there before is there again, letter by letter. }
procedure TakeFromPath(Folder: String);
var
  Path: String;
  Start, Size: Integer;
  IsThere, IsWritten: Boolean;
begin
  if not ReadPath(Path, IsThere) or not FindInPath(Path, Folder, Start, Size) then
    Exit;
  { With the semicolon after it or, at the end, the one before it. }
  if Start + Size <= Length(Path) then
    Size := Size + 1
  else if Start > 1 then
  begin
    Start := Start - 1;
    Size := Size + 1;
  end;
  Delete(Path, Start, Size);
  if Path = '' then
    IsWritten := RegDeleteValue(HKCU, 'Environment', 'Path')
  else
    IsWritten := RegWriteStringValue(HKCU, 'Environment', 'Path', Path);
  if not IsWritten then
    Log('The PATH of this user could not be written.');
end;

{ What the version before had and this one hasn't goes when the new one is there: a part of an old Git or Qt could be taken for a new one. }
procedure RemoveWhatIsOld;
var
  Now: TStringList;
  Number: Integer;
begin
  if Before.Count = 0 then
    Exit;
  Now := TStringList.Create;
  Now.LoadFromFile(ExpandConstant('{app}\') + ListName);
  Now.Sorted := True;
  for Number := 1 to Before.Count - 1 do
    if Now.IndexOf(Before[Number]) < 0 then
      RemoveOld(ExpandConstant('{app}'), Before[Number]);
end;

{ Once. Who took the folder out of the PATH afterwards does not find it there again after an update. An installation that was interrupted, or that could not
  write, left nothing in our key, and the next one tries again. }
procedure PutIntoPath(Folder: String);
var
  Added: String;
begin
  if not RegQueryStringValue(HKCU, OurKey, InPath, Added) then
    Added := '';
  if CompareText(Added, Folder) = 0 then
    Exit;
  if not AddToPath(Folder) then
    Exit;
  RegWriteStringValue(HKCU, OurKey, InPath, Folder);
  { It is in another place now. The entry of the old one would be found first. }
  if Added <> '' then
    TakeFromPath(Added);
end;

procedure CurStepChanged(Step: TSetupStep);
begin
  if Step <> ssPostInstall then
    Exit;
  PutIntoPath(ExpandConstant('{app}\bin'));
  RemoveWhatIsOld;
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
  if Step <> usUninstall then
    Exit;
  TakeFromPath(ExpandConstant('{app}\bin'));
  RegDeleteValue(HKCU, OurKey, InPath);
  RegDeleteKeyIfEmpty(HKCU, OurKey);
  if not DataGoes then
    Exit;
  if not ForgetSignIns then
    SuppressibleMsgBox('The saved sign-ins could not be removed. You find them in Windows'' Credential Manager.', mbError, MB_OK, IDOK);
  Folder := ExpandConstant('{localappdata}\{#Program}');
  { It never follows a link to another folder. }
  if DirExists(Folder) and not DelTree(Folder, True, True, True) then
    SuppressibleMsgBox('Not everything could be removed. The rest is in ' + Folder + '.', mbError, MB_OK, IDOK);
end;
