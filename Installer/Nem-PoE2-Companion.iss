#ifndef AppVersion
  #error "AppVersion must be passed via /DAppVersion=X.Y.Z (no leading v)"
#endif
#ifndef AppVerNumeric
  #error "AppVerNumeric must be passed via /DAppVerNumeric=X.Y.Z.0"
#endif
#ifndef SourceDir
  #error "SourceDir must be passed via /DSourceDir=<absolute path>"
#endif
#ifndef OutputDir
  #error "OutputDir must be passed via /DOutputDir=<absolute path>"
#endif
#ifndef AppIdGuid
  #define AppIdGuid "{{A88D47E7-14A6-4170-8E69-88CE87B7634C}"
  #define IsProductionAppId 1
#else
  #define IsProductionAppId 0
#endif
#ifndef InstallDirName
  #define InstallDirName "{localappdata}\Programs\Nem PoE2 Companion"
#endif
#ifndef ShortcutName
  #define ShortcutName "Nem PoE2 Companion"
#endif

[Setup]
AppId={#AppIdGuid}
AppName=Nem PoE2 Companion
AppVersion={#AppVersion}
AppVerName=Nem PoE2 Companion v{#AppVersion}
AppPublisher=Nemreaper
AppPublisherURL=https://github.com/Nemreaper/Nem-PoE2-Companion
AppSupportURL=https://github.com/Nemreaper/Nem-PoE2-Companion/issues
AppUpdatesURL=https://github.com/Nemreaper/Nem-PoE2-Companion/releases
DefaultDirName={#InstallDirName}
DefaultGroupName=Nem PoE2 Companion
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
CloseApplications=force
CloseApplicationsFilter=*.exe
RestartApplications=no
UninstallDisplayName={#ShortcutName}
UninstallDisplayIcon={app}\NemPoE2Companion.exe
SetupIconFile=..\assets\AppIcon.ico
VersionInfoCompany=Nemreaper
VersionInfoProductName=Nem PoE2 Companion
VersionInfoVersion={#AppVerNumeric}
OutputDir={#OutputDir}
OutputBaseFilename=Nem-PoE2-Companion-v{#AppVersion}-windows-x64-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ChangesEnvironment=no

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[InstallDelete]
; Runs in Setup.Install.pas ProcessInstallDeleteEntries strictly AFTER
; ShutdownApplications (CloseApplications=force) and BEFORE CopyFiles.
Type: files; Name: "{app}\.nem-prior-uninstall-sentinel"; BeforeInstall: UninstallPreviousIfNeeded

[Files]
Source: "{#SourceDir}\NemPoE2Companion.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\licenses\*"; DestDir: "{app}\licenses"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\{#ShortcutName}"; Filename: "{app}\NemPoE2Companion.exe"
Name: "{autodesktop}\{#ShortcutName}"; Filename: "{app}\NemPoE2Companion.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\NemPoE2Companion.exe"; Description: "{cm:LaunchProgram,{#StringChange('Nem PoE2 Companion', '&', '&&')}}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: files; Name: "{app}\NemPoE2Companion.exe.old"
Type: files; Name: "{app}\NemPoE2Companion.exe.old.*"
Type: files; Name: "{app}\NemPoE2Companion.exe.new.*"
Type: files; Name: "{app}\.nem-update-write-probe.*"
Type: dirifempty; Name: "{app}"

[Code]
var
  PriorUninstallAttempted: Boolean;

function IsFileLocked(const FileName: string): Boolean;
var
  Stream: TFileStream;
begin
  Result := False;
  if not FileExists(FileName) then
    Exit;
  try
    Stream := TFileStream.Create(FileName, fmOpenReadWrite or fmShareExclusive);
    try
    finally
      Stream.Free;
    end;
  except
    Result := True;
  end;
end;

function AnyAppBinaryLocked(): Boolean;
begin
  Result := IsFileLocked(ExpandConstant('{app}\NemPoE2Companion.exe'));
end;

function ExtractExecutablePath(const CmdLine: string): string;
var
  S: string;
  QuotePos: Integer;
  ExePos: Integer;
begin
  S := Trim(CmdLine);
  Result := '';
  if S = '' then
    Exit;

  if S[1] = '"' then
  begin
    Delete(S, 1, 1);
    QuotePos := Pos('"', S);
    if QuotePos > 0 then
      Result := Trim(Copy(S, 1, QuotePos - 1))
    else
      Result := Trim(S);
    Exit;
  end;

  ExePos := Pos('.exe', LowerCase(S));
  if ExePos > 0 then
    Result := Trim(Copy(S, 1, ExePos + 3))
  else
    Result := S;
end;

function IsLegacyProductionDisplayName(const DisplayName: string): Boolean;
var
  Lower: string;
begin
  Lower := LowerCase(Trim(DisplayName));
  Result := False;
  if Lower = '' then
    Exit;
  if (Pos('smoke', Lower) > 0) or (Pos('test', Lower) > 0) then
    Exit;
  if (Lower = 'nem poe2 companion') or (Pos('nem poe2 companion ', Lower) = 1) then
    Result := True;
end;

function UninstallMatchingEntry(const UninstallRoot, SubKey: string; var ErrorMsg: string): Boolean;
var
  KeyPath: string;
  RawCmd: string;
  UninstExe: string;
  Retries: Integer;
  ResultCode: Integer;
begin
  Result := True;
  KeyPath := UninstallRoot + '\' + SubKey;
  RawCmd := '';
  if not RegQueryStringValue(HKCU, KeyPath, 'UninstallString', RawCmd) then
  begin
    if not RegQueryStringValue(HKCU, KeyPath, 'QuietUninstallString', RawCmd) then
      Exit;
  end;

  UninstExe := ExtractExecutablePath(RawCmd);
  if (UninstExe = '') or (not FileExists(UninstExe)) then
  begin
    Log('Skipping previous uninstall entry with missing executable: ' + KeyPath);
    Exit;
  end;

  // Give CloseApplications=force a brief window to finish releasing file locks.
  Retries := 0;
  while AnyAppBinaryLocked() and (Retries < 10) do
  begin
    Sleep(200);
    Retries := Retries + 1;
  end;
  if AnyAppBinaryLocked() then
  begin
    ErrorMsg := 'Nem PoE2 Companion is still running and could not be closed automatically. Please close it and re-run the installer.';
    Result := False;
    Exit;
  end;

  Log('Silently uninstalling previous version via: ' + UninstExe);
  // /VERYSILENT sets UninstallSilent=True so CurUninstallStepChanged strictly
  // preserves %LOCALAPPDATA%\NemPoE2Companion user data (state.json, filters).
  if (not Exec(UninstExe, '/VERYSILENT /NORESTART /SUPPRESSMSGBOXES', '', SW_HIDE, ewWaitUntilTerminated, ResultCode)) or (ResultCode <> 0) then
  begin
    ErrorMsg := 'Could not uninstall the previous version of Nem PoE2 Companion (exit code ' + IntToStr(ResultCode) + '). Please close the app and retry.';
    Result := False;
    Exit;
  end;

  // Allow Inno Setup''s self-deleting uninstaller stub to release the folder cleanly.
  Sleep(300);
end;

procedure UninstallPreviousIfNeeded;
var
  UninstallRoot: string;
  CurrentUninstallKey: string;
  SubKeys: TArrayOfString;
  I: Integer;
  DisplayName: string;
  ShouldUninstall: Boolean;
  IsProd: Boolean;
  ErrorMsg: string;
begin
  // Guarded [InstallDelete] BeforeInstall callback: executes strictly once,
  // AFTER ShutdownApplications (CloseApplications=force) and BEFORE CopyFiles.
  if PriorUninstallAttempted then
    Exit;
  PriorUninstallAttempted := True;

  UninstallRoot := 'Software\Microsoft\Windows\CurrentVersion\Uninstall';
  CurrentUninstallKey := ExpandConstant('{#AppIdGuid}_is1');
  IsProd := {#IsProductionAppId} = 1;

  if not RegGetSubkeyNames(HKCU, UninstallRoot, SubKeys) then
    Exit;

  for I := 0 to GetArrayLength(SubKeys) - 1 do
  begin
    ShouldUninstall := (CompareText(SubKeys[I], CurrentUninstallKey) = 0);
    if (not ShouldUninstall) and IsProd then
    begin
      DisplayName := '';
      if RegQueryStringValue(HKCU, UninstallRoot + '\' + SubKeys[I], 'DisplayName', DisplayName) then
      begin
        if IsLegacyProductionDisplayName(DisplayName) then
          ShouldUninstall := True;
      end;
    end;

    if ShouldUninstall then
    begin
      ErrorMsg := '';
      if not UninstallMatchingEntry(UninstallRoot, SubKeys[I], ErrorMsg) then
      begin
        Log(ErrorMsg);
        if not WizardSilent then
          MsgBox(ErrorMsg, mbError, MB_OK);
        Abort;
      end;
    end;
  end;
end;

function InitializeUninstall(): Boolean;
begin
  Result := True;
  while AnyAppBinaryLocked() do
  begin
    if UninstallSilent then
    begin
      Result := False;
      Exit;
    end;
    if MsgBox('Nem PoE2 Companion is currently running. Please close it, then click Retry to uninstall.', mbError, MB_RETRYCANCEL) <> IDRETRY then
    begin
      Result := False;
      Exit;
    end;
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  DataDir: string;
  Pob2RuntimeDir: string;
begin
  if (CurUninstallStep = usPostUninstall) and (not UninstallSilent) then
  begin
    DataDir := ExpandConstant('{localappdata}\NemPoE2Companion');
    // Always remove the extracted PoB2 runtime cache (~42 MB) on non-upgrade
    // uninstall before asking whether to preserve user settings (state.json).
    Pob2RuntimeDir := DataDir + '\pob2-runtime';
    if DirExists(Pob2RuntimeDir) then
      DelTree(Pob2RuntimeDir, True, True, True);

    if DirExists(DataDir) then
    begin
      if MsgBox('Also remove saved settings and local data in:' + #13#10 + DataDir + #13#10#13#10 + 'Choose No to keep your data if you plan to reinstall or use the portable ZIP.', mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
        DelTree(DataDir, True, True, True);
    end;
  end;
end;
