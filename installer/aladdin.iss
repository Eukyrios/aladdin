; Aladdin's Windows installer (Inno Setup 6.3 or newer).
;
; Built by build.ps1, which compiles the tools, stages the engine source and
; passes these defines:
;   AppVersion   the version shown everywhere ("0.20.0")
;   RustVersion  the Rust every game builds with ("1.100.1")
;   Staging      the folder build.ps1 filled (engine\, bin\)
;   OutputDir    where Aladdin-Setup-<version>.exe is written
;
; It installs the engine source and the `aladdin` tool, Rust and the C++
; build tools when they are missing, then compiles the engine once so every
; new project reuses it.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef RustVersion
  #error RustVersion must be defined (build.ps1 passes it)
#endif
#ifndef Staging
  #error Staging must be defined (build.ps1 passes it)
#endif
#ifndef OutputDir
  #define OutputDir "out"
#endif

; The tools live inside the engine source, which is how they find it.
#define BinDir "{app}\engine\bin"

[Setup]
AppId={{8D0A6B52-3C4E-4F7A-9B1E-A1ADD1A0E001}
AppName=Aladdin
AppVersion={#AppVersion}
AppVerName=Aladdin {#AppVersion}
AppPublisher=Aladdin
DefaultDirName={localappdata}\Programs\Aladdin
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#OutputDir}
OutputBaseFilename=Aladdin-Setup-{#AppVersion}
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
; Aladdin's lamp icon: on Setup.exe, in the top-right corner of each page, on the
; welcome/finish panel, and in Windows' list of installed apps.
SetupIconFile=aladdin.ico
WizardSmallImageFile=wizard-small.png
WizardImageFile=wizard-large.png
UninstallDisplayIcon={app}\aladdin.ico
InfoBeforeFile={#Staging}\NOTICE.txt
UninstallDisplayName=Aladdin {#AppVersion}
ChangesEnvironment=yes
SetupLogging=yes

[Tasks]
Name: "path"; Description: "Add the aladdin command to PATH (recommended)"
Name: "defender"; Description: "Build faster: have Microsoft Defender skip scanning Aladdin's build folder (asks for administrator permission)"; Flags: unchecked

[Files]
Source: "{#Staging}\engine\*"; DestDir: "{app}\engine"; Flags: recursesubdirs createallsubdirs ignoreversion
Source: "{#Staging}\bin\*"; DestDir: "{#BinDir}"; Flags: ignoreversion
Source: "{#Staging}\NOTICE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "aladdin.ico"; DestDir: "{app}"; Flags: ignoreversion
; A copy of this installer, to repair or prepare the engine again later.
Source: "{srcexe}"; DestDir: "{app}"; DestName: "Aladdin-Setup.exe"; Flags: external ignoreversion

[Icons]
Name: "{autoprograms}\Aladdin Terminal"; Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoExit -Command ""$env:Path = '{#BinDir};' + $env:Path; aladdin --help"""; WorkingDir: "{userdocs}"; IconFilename: "{app}\aladdin.ico"
Name: "{autoprograms}\Aladdin Setup (repair)"; Filename: "{app}\Aladdin-Setup.exe"

[Registry]
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{olddata};{#BinDir}"; Tasks: path; Check: PathLacks(ExpandConstant('{#BinDir}'))

[UninstallDelete]
Type: filesandordirs; Name: "{app}\engine"
Type: filesandordirs; Name: "{app}\logs"

[Code]
const
  RustupUrl = 'https://static.rust-lang.org/rustup/dist/x86_64-pc-windows-msvc/rustup-init.exe';
  BuildToolsUrl = 'https://aka.ms/vs/17/release/vs_BuildTools.exe';
  BuildToolsLicenseUrl = 'https://visualstudio.microsoft.com/license-terms/';

var
  NeedBuildTools: Boolean;
  NeedRustup: Boolean;
  BuildToolsPage: TInputOptionWizardPage;
  DownloadPage: TDownloadWizardPage;
  PreparePage: TOutputProgressWizardPage;

{ --- Where things are ------------------------------------------------- }

function CargoBin(): String;
begin
  Result := GetEnv('CARGO_HOME');
  if Result = '' then
    Result := ExpandConstant('{%USERPROFILE}\.cargo');
  Result := AddBackslash(Result) + 'bin';
end;

function Rustup(): String;
begin
  Result := CargoBin() + '\rustup.exe';
end;

{ Whether the Visual C++ tools Rust links with are installed, asked of
  vswhere, which every Visual Studio installation has. }
function HasBuildTools(): Boolean;
var
  VsWhere, Output: String;
  Lines: TArrayOfString;
  Code: Integer;
begin
  Result := False;
  VsWhere := ExpandConstant('{commonpf32}\Microsoft Visual Studio\Installer\vswhere.exe');
  if not FileExists(VsWhere) then
    Exit;
  Output := ExpandConstant('{tmp}\vswhere.txt');
  if Exec(ExpandConstant('{cmd}'), '/C ""' + VsWhere + '" -latest -products * ' +
      '-requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 ' +
      '-property installationPath > "' + Output + '""',
      '', SW_HIDE, ewWaitUntilTerminated, Code) and (Code = 0) then
    if LoadStringsFromFile(Output, Lines) then
      if GetArrayLength(Lines) > 0 then
        Result := Trim(Lines[0]) <> '';
end;

{ Whether the user's PATH lacks Dir. }
function PathLacks(Dir: String): Boolean;
var
  Path: String;
begin
  if not RegQueryStringValue(HKCU, 'Environment', 'Path', Path) then
  begin
    Result := True;
    Exit;
  end;
  Result := Pos(';' + Uppercase(Dir) + ';', ';' + Uppercase(Path) + ';') = 0;
end;

{ --- Pages ------------------------------------------------------------ }

function OnDownloadProgress(const Url, FileName: String; const Progress, ProgressMax: Int64): Boolean;
begin
  Result := True;
end;

procedure InitializeWizard();
begin
  NeedBuildTools := not HasBuildTools();
  NeedRustup := not FileExists(Rustup());

  BuildToolsPage := CreateInputOptionPage(wpSelectTasks,
    'Microsoft C++ build tools',
    'Rust builds games on Windows with Microsoft''s C++ build tools.',
    'They are not installed on this PC. Setup can download Microsoft''s ' +
    'Visual Studio Build Tools (several GB) and install the C++ part. ' +
    'Windows will ask for administrator permission.' + #13#10#13#10 +
    'They are Microsoft software under Microsoft''s own license, which you ' +
    'must accept yourself. Read it at ' + BuildToolsLicenseUrl + ' before ' +
    'continuing. Its terms limit free use by larger companies.',
    False, False);
  BuildToolsPage.Add('I have read and accept the Microsoft Visual Studio Build Tools license terms');

  DownloadPage := CreateDownloadPage(SetupMessage(msgWizardPreparing),
    'Downloading what Aladdin needs...', @OnDownloadProgress);

  PreparePage := CreateOutputProgressPage('Preparing the engine (one time)',
    'Aladdin compiles its engine once, so new projects take under a minute afterwards.');
end;

function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := (PageID = BuildToolsPage.ID) and not NeedBuildTools;
end;

function NextButtonClick(CurPageID: Integer): Boolean;
begin
  Result := True;
  if (CurPageID = BuildToolsPage.ID) and not BuildToolsPage.Values[0] then
  begin
    MsgBox('Aladdin cannot build games without the C++ build tools. Accept their ' +
      'license to continue, or install Visual Studio Build Tools with the ' +
      '"Desktop development with C++" workload yourself and run Setup again.',
      mbInformation, MB_OK);
    Result := False;
  end
  else if (CurPageID = wpReady) and (NeedBuildTools or NeedRustup) then
  begin
    DownloadPage.Clear;
    if NeedBuildTools then
      DownloadPage.Add(BuildToolsUrl, 'vs_BuildTools.exe', '');
    if NeedRustup then
      DownloadPage.Add(RustupUrl, 'rustup-init.exe', '');
    DownloadPage.Show;
    try
      try
        DownloadPage.Download;
      except
        SuppressibleMsgBox('Download failed: ' + GetExceptionMessage + #13#10 +
          'Check the internet connection and try again.', mbCriticalError, MB_OK, IDOK);
        Result := False;
      end;
    finally
      DownloadPage.Hide;
    end;
  end;
end;

{ --- Prerequisites, before files are copied --------------------------- }

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
  Ran: Boolean;
  Params: String;
begin
  Result := '';
  { The build tools come first: rustup-init offers to install Visual Studio
    itself when they are missing. }
  if NeedBuildTools then
  begin
    WizardForm.PreparingLabel.Caption := 'Installing the Microsoft C++ build tools (this can take a while)...';
    Params := '--passive --wait --norestart --nocache ' +
      '--add Microsoft.VisualStudio.Workload.VCTools --includeRecommended';
    Ran := Exec(ExpandConstant('{tmp}\vs_BuildTools.exe'), Params, '', SW_SHOW,
      ewWaitUntilTerminated, Code);
    { 740: the program asks to run as administrator, which only the shell can start. }
    if not Ran and (Code = 740) then
      Ran := ShellExec('', ExpandConstant('{tmp}\vs_BuildTools.exe'), Params, '', SW_SHOW,
        ewWaitUntilTerminated, Code);
    if Ran and (Code = 3010) then
      NeedsRestart := True;
    { The installer's own exit code is not always available, so ask vswhere. }
    if not HasBuildTools() then
    begin
      Result := 'Installing the Microsoft C++ build tools failed (code ' + IntToStr(Code) + '). ' +
        'Install Visual Studio Build Tools with the "Desktop development with C++" ' +
        'workload yourself, then run Setup again.';
      Exit;
    end;
  end;

  if NeedRustup then
  begin
    WizardForm.PreparingLabel.Caption := 'Installing Rust...';
    if not Exec(ExpandConstant('{tmp}\rustup-init.exe'),
        '-y --default-toolchain {#RustVersion} --profile minimal',
        '', SW_HIDE, ewWaitUntilTerminated, Code) or (Code <> 0) then
    begin
      Result := 'Installing Rust (rustup) failed (code ' + IntToStr(Code) + ').';
      Exit;
    end;
  end;

  WizardForm.PreparingLabel.Caption := 'Installing Rust {#RustVersion}...';
  if not Exec(Rustup(), 'toolchain install {#RustVersion} --profile minimal',
      '', SW_HIDE, ewWaitUntilTerminated, Code) or (Code <> 0) then
    Result := 'Installing Rust {#RustVersion} failed (code ' + IntToStr(Code) + '). ' +
      'Check the internet connection and run Setup again.';
end;

{ --- The one-time engine build, after files are copied ---------------- }

function Elapsed(Seconds: Integer): String;
begin
  if Seconds >= 3600 then
    Result := Format('%dh %.2dm %.2ds', [Seconds div 3600, (Seconds div 60) mod 60, Seconds mod 60])
  else if Seconds >= 60 then
    Result := Format('%dm %.2ds', [Seconds div 60, Seconds mod 60])
  else
    Result := Format('%ds', [Seconds]);
end;

{ The value of Key in the progress file's key=value lines. }
function Field(Lines: TArrayOfString; Key: String): String;
var
  I: Integer;
begin
  Result := '';
  for I := 0 to GetArrayLength(Lines) - 1 do
    if Pos(Key + '=', Lines[I]) = 1 then
    begin
      Result := Copy(Lines[I], Length(Key) + 2, Length(Lines[I]));
      Exit;
    end;
end;

procedure PrepareEngine();
var
  Logs, ProgressFile, ExitFile, Prepare, State, Count, Crate, Reason: String;
  Exited: Boolean;
  Lines: TArrayOfString;
  Code, Done, Total, Seconds, Ticks: Integer;
begin
  Logs := ExpandConstant('{app}\logs');
  ForceDirectories(Logs);
  ProgressFile := Logs + '\prepare.txt';
  DeleteFile(ProgressFile);
  Prepare := ExpandConstant('{#BinDir}\aladdin.exe');

  { rustup may have been installed moments ago, after this process read PATH. }
  ExitFile := ProgressFile + '.exited';
  DeleteFile(ExitFile);
  { The marker after the program says it ended, however it ended. }
  if not Exec(ExpandConstant('{cmd}'),
      '/C set "PATH=' + CargoBin() + ';%PATH%" && "' + Prepare + '" prepare --progress "' +
      ProgressFile + '" & echo exited> "' + ExitFile + '"',
      '', SW_HIDE, ewNoWait, Code) then
  begin
    MsgBox('Could not start the engine build.', mbError, MB_OK);
    Exit;
  end;

  PreparePage.Show;
  Ticks := 0;
  State := 'starting';
  try
    while (State <> 'done') and (State <> 'failed') and (State <> 'stopped') do
    begin
      Sleep(250);
      { Pascal Script has no clock: count the 250 ms waits, and prefer the
        build's own elapsed time once the progress file has it. }
      Ticks := Ticks + 1;
      Seconds := Ticks div 4;
      Exited := FileExists(ExitFile);
      if LoadStringsFromFile(ProgressFile, Lines) then
      begin
        State := Field(Lines, 'state');
        Done := StrToIntDef(Field(Lines, 'done'), 0);
        Total := StrToIntDef(Field(Lines, 'total'), 0);
        Crate := Field(Lines, 'crate');
        Reason := Field(Lines, 'message');
        Seconds := StrToIntDef(Field(Lines, 'elapsed'), Seconds);
      end;
      { Ended without saying how: it crashed or could not start. }
      if Exited and (State <> 'done') and (State <> 'failed') and (State <> 'stopped') then
      begin
        State := 'failed';
        Reason := 'the engine build program stopped unexpectedly';
      end;
      if (Total > 0) and (Done <= Total) then
      begin
        Count := IntToStr(Done) + '/';
        if Field(Lines, 'exact') <> '1' then
          Count := Count + '~';
        Count := Count + IntToStr(Total);
        PreparePage.SetProgress(Done, Total);
      end
      else
        Count := IntToStr(Done);
      if Crate <> '' then
        PreparePage.SetText('Compiling ' + Crate + ' (' + Count + ')',
          'Elapsed ' + Elapsed(Seconds) + '. This happens once.')
      else
        PreparePage.SetText('Getting ready...', 'Elapsed ' + Elapsed(Seconds) + '.');
    end;
  finally
    PreparePage.Hide;
  end;

  if State <> 'done' then
    MsgBox('The engine build did not finish: ' + Reason + #13#10#13#10 +
      'The full log is ' + Logs + '\prepare.txt.log. Run Aladdin Setup again ' +
      'to continue; it picks up where it stopped.', mbError, MB_OK);
end;

{ Defender scans every file the compiler writes, which can double a build's
  time. Only the shared build folder is excluded, and only if the user ticks it. }
procedure ExcludeBuildFolder();
var
  Data: String;
  Code: Integer;
begin
  Data := ExpandConstant('{localappdata}\Aladdin');
  ForceDirectories(Data);
  if not ShellExec('runas', 'powershell.exe',
      '-NoProfile -ExecutionPolicy Bypass -Command "Add-MpPreference -ExclusionPath ''' + Data + '''"',
      '', SW_HIDE, ewWaitUntilTerminated, Code) then
    Log('Could not add the Defender exclusion (code ' + IntToStr(Code) + ').');
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
  begin
    if WizardIsTaskSelected('defender') then
      ExcludeBuildFolder();
    PrepareEngine();
  end;
end;

{ --- Uninstall -------------------------------------------------------- }

procedure RemoveFromPath(Dir: String);
var
  Path: String;
  P: Integer;
begin
  if not RegQueryStringValue(HKCU, 'Environment', 'Path', Path) then
    Exit;
  { Compare with a separator on both sides, so the first and last entries match too. }
  Path := ';' + Path + ';';
  P := Pos(';' + Uppercase(Dir) + ';', Uppercase(Path));
  if P > 0 then
  begin
    Delete(Path, P, Length(Dir) + 1);
    Path := Copy(Path, 2, Length(Path) - 2);
    RegWriteExpandStringValue(HKCU, 'Environment', 'Path', Path);
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Data: String;
begin
  if CurUninstallStep = usUninstall then
    RemoveFromPath(ExpandConstant('{#BinDir}'));
  if CurUninstallStep = usPostUninstall then
  begin
    Data := ExpandConstant('{localappdata}\Aladdin');
    if DirExists(Data) and (MsgBox(
        'Also delete the compiled engine shared by your projects (' + Data +
        ', several GB)? Your projects are not touched; they compile the engine ' +
        'again if Aladdin is reinstalled. Rust and the Microsoft build tools stay ' +
        'installed; remove them from Windows Settings if you no longer need them.',
        mbConfirmation, MB_YESNO) = IDYES) then
      DelTree(Data, True, True, True);
  end;
end;
