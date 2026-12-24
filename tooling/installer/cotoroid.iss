; SPDX-License-Identifier: GPL-3.0-or-later
;
; Inno Setup script for the Windows installer of Cotoroid (ADR-0061 amendment 2).
; Compiled by tooling/package-windows.ps1, which passes:
;   /DAppVersion=<x.y.z[-pre]>  /DAppNumericVersion=<x.y.z.0>  /DAppPublisher=<name>  /DAppCopyright=<text>
;   /DStageDir=<stage folder>  /DOutputDir=<output folder>  /DIconFile=<icon.ico>
;   /DWizardImages=<png list>  /DWizardSmallImages=<png list>  (from installer\make-wizard-art.ps1)
;   optionally /DSignTool=cotoroid with /Scotoroid=<sign command>
;
; The installer carries the engine only (no game, K1CP, mod or save content: AGENTS.md rule 1).
; The player's data lives apart from the install folder (specs/installer.md section 5):
;   %LOCALAPPDATA%\Cotoroid\config, caches, mods, logs, saves-index, manifests
;   %USERPROFILE%\Saved Games\Cotoroid (k1 and k2, one folder per game)
; Uninstalling always deletes the rebuildable data (caches, logs, saves index, manifests, downloaded updates) and asks,
; each unticked, whether to delete the saves, the settings and the added mods as well.

#ifndef AppVersion
  #error AppVersion is not defined; build with tooling/package-windows.ps1
#endif
#ifndef StageDir
  #error StageDir is not defined; build with tooling/package-windows.ps1
#endif
#ifndef OutputDir
  #define OutputDir "."
#endif
#ifndef IconFile
  #error IconFile is not defined; build with tooling/package-windows.ps1
#endif
#ifndef AppNumericVersion
  #error AppNumericVersion is not defined; build with tooling/package-windows.ps1
#endif
#ifndef AppPublisher
  #define AppPublisher "newgamesforold"
#endif
#ifndef AppCopyright
  #define AppCopyright "Copyright (C) the Cotoroid contributors"
#endif
#ifndef WizardImages
  #error WizardImages is not defined; build with tooling/package-windows.ps1
#endif
#ifndef WizardSmallImages
  #error WizardSmallImages is not defined; build with tooling/package-windows.ps1
#endif

[Setup]
; The AppId identifies this application to Windows and to later versions of the installer: never change it.
AppId={{6B0F3C1E-9C2A-4E8B-A7D5-3F1C0B6E2A41}
AppName=Cotoroid
AppVersion={#AppVersion}
AppVerName=Cotoroid {#AppVersion}
AppPublisher={#AppPublisher}
AppCopyright={#AppCopyright}
; File details of the setup exe (Properties > Details). Cotoroid.exe gets the same from the
; Godot export preset, which the packaging script stamps for the build.
VersionInfoVersion={#AppNumericVersion}
VersionInfoTextVersion={#AppVersion}
VersionInfoProductVersion={#AppNumericVersion}
VersionInfoProductTextVersion={#AppVersion}
VersionInfoProductName=Cotoroid
VersionInfoDescription=Cotoroid Setup
VersionInfoCompany={#AppPublisher}
VersionInfoCopyright={#AppCopyright}
; Per-user by default (no administrator rights); the player may choose an install for all users.
; On an update the previous choice is reused without asking (UsePreviousPrivileges, default yes).
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
DefaultDirName={autopf}\Cotoroid
DefaultGroupName=Cotoroid
DisableProgramGroupPage=yes
; Fewer clicks. A first install shows the folder and the desktop-shortcut pages, then installs.
; An update reuses the previous folder (UsePreviousAppDir, default yes) without the folder page
; (DisableDirPage=auto) and the previous shortcut choice (UsePreviousTasks) without the tasks
; page, so it shows one page, Ready, whose Install button starts it.
DisableWelcomePage=yes
DisableDirPage=auto
UsePreviousAppDir=yes
DisableReadyPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
; Follows Windows' light or dark mode. The images are drawn from frontends/godot/brand at
; build time, one per DPI step (installer\make-wizard-art.ps1).
WizardStyle=modern dynamic
; Dynamic dark mode reads only the DynamicDark directives, so they name the same files (the
; compiler stores them once); the art is dark and suits both modes.
WizardImageFile={#WizardImages}
WizardSmallImageFile={#WizardSmallImages}
WizardImageFileDynamicDark={#WizardImages}
WizardSmallImageFileDynamicDark={#WizardSmallImages}
; Installed apps shows the size of the installed files only (Inno's own estimate). The caches the
; game builds later live in %LOCALAPPDATA%\Cotoroid, run to many gigabytes depending on the profile
; and the mods, and are not known when this entry is written (docs/RELEASING.md).
SetupIconFile={#IconFile}
UninstallDisplayIcon={app}\Cotoroid.exe
UninstallDisplayName=Cotoroid
OutputDir={#OutputDir}
OutputBaseFilename=Cotoroid-{#AppVersion}-Setup
Compression=lzma2/max
SolidCompression=yes
CloseApplications=yes
#ifdef SignTool
SignTool={#SignTool}
SignedUninstaller=yes
#endif

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Messages]
; The tasks page is the last before installing (no Ready page), and its button reads Install.
SelectTasksLabel2=Select the additional tasks you would like Setup to perform while installing [name], then click Install.

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#StageDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\Cotoroid"; Filename: "{app}\Cotoroid.exe"
Name: "{autodesktop}\Cotoroid"; Filename: "{app}\Cotoroid.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\Cotoroid.exe"; Description: "{cm:LaunchProgram,Cotoroid}"; Flags: nowait postinstall skipifsilent
; An update the game started (ADR-0061 amendment 7: /SILENT /WAITPID=<its process>) starts the game again,
; as the player who ran it, not as an administrator.
Filename: "{app}\Cotoroid.exe"; Flags: nowait postinstall skipifnotsilent runasoriginaluser; Check: FromGame

[Code]
var
  { Pascal Script globals start False. }
  RemoveSaves, RemoveSettings, RemoveMods: Boolean;

function DataRoot(): String;
begin
  Result := ExpandConstant('{localappdata}\Cotoroid');
end;

{ The game keeps each game's saves in k1 and k2 under %USERPROFILE%\Saved Games\Cotoroid (cotoroid-setup layout.rs);
  the uninstaller uses the same rule so it deletes what the game wrote. }
function SavesDir(): String;
begin
  Result := ExpandConstant('{%USERPROFILE}') + '\Saved Games\Cotoroid';
end;

function IsUnder(const Path, Root: String): Boolean;
begin
  Result := Pos(Lowercase(AddBackslash(Root)), Lowercase(AddBackslash(Path))) = 1;
end;

{ ---- Setup ---- }

const
  SYNCHRONIZE = $00100000;

function OpenProcess(Access: Cardinal; Inherit: Boolean; Pid: Cardinal): THandle;
  external 'OpenProcess@kernel32.dll stdcall';
function WaitForSingleObject(Handle: THandle; Millis: Cardinal): Cardinal;
  external 'WaitForSingleObject@kernel32.dll stdcall';
function CloseHandle(Handle: THandle): Boolean;
  external 'CloseHandle@kernel32.dll stdcall';

{ The game's process when the game started this Setup for an update (/WAITPID=<pid>), else 0. }
function GamePid(): Cardinal;
begin
  Result := StrToIntDef(ExpandConstant('{param:WAITPID|0}'), 0);
end;

function FromGame(): Boolean;
begin
  Result := GamePid() <> 0;
end;

{ An update from the game waits (up to a minute) for the game to exit, so no file it holds is replaced
  under it; CloseApplications deals with anything still open after that. }
function InitializeSetup(): Boolean;
var
  Handle: THandle;
begin
  if FromGame() then
  begin
    Handle := OpenProcess(SYNCHRONIZE, False, GamePid());
    if Handle <> 0 then
    begin
      Log('Waiting for the game to exit');
      WaitForSingleObject(Handle, 60000);
      CloseHandle(Handle);
    end;
  end;
  Result := True;
end;

{ True when Setup found an earlier install of this AppId: this run is an update. }
function IsUpdate(): Boolean;
begin
  Result := WizardForm.PrevAppDir <> '';
end;

{ An update keeps the previous desktop-shortcut choice (UsePreviousTasks) without asking. }
function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := (PageID = wpSelectTasks) and IsUpdate();
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  { With the Ready page off, the last page before installing gets the Install button. }
  if CurPageID in [wpSelectTasks, wpReady] then
    WizardForm.NextButton.Caption := SetupMessage(msgButtonInstall)
  else if CurPageID = wpFinished then
    WizardForm.NextButton.Caption := SetupMessage(msgButtonFinish)
  else
    WizardForm.NextButton.Caption := SetupMessage(msgButtonNext);
  { An update shows only the Ready page (Inno shows it when no page came before it). }
  if (CurPageID = wpReady) and IsUpdate() then
  begin
    WizardForm.PageNameLabel.Caption := 'Update Cotoroid';
    WizardForm.PageDescriptionLabel.Caption := 'Cotoroid is already installed on this computer.';
    WizardForm.ReadyLabel.Caption := 'Click Install to update it to version {#AppVersion}. '
      + 'Your saved games, settings and mods are kept.';
  end;
end;

{ The install folder must not hold the player's data: an uninstall removes the install folder. }
function NextButtonClick(CurPageID: Integer): Boolean;
begin
  Result := True;
  if CurPageID = wpSelectDir then
  begin
    if IsUnder(WizardDirValue, DataRoot()) or IsUnder(DataRoot(), WizardDirValue)
      or IsUnder(WizardDirValue, SavesDir()) or IsUnder(SavesDir(), WizardDirValue) then
    begin
      MsgBox('Cotoroid keeps your settings and caches in ' + DataRoot() + ' and your saves in '
        + SavesDir() + '. Choose a folder for the game that is apart from both.', mbError, MB_OK);
      Result := False;
    end;
  end;
end;

{ ---- Uninstall ---- }

{ Bytes in the files under Path. Links and junctions are not followed: their target is not
  Cotoroid's, and DelTree removes only the link. -1 when the folder does not exist. }
function FolderBytes(const Path: String): Int64;
var
  FindRec: TFindRec;
begin
  if not DirExists(Path) then
  begin
    Result := -1;
    exit;
  end;
  Result := 0;
  if FindFirst(AddBackslash(Path) + '*', FindRec) then
  begin
    try
      repeat
        if (FindRec.Name <> '.') and (FindRec.Name <> '..')
          and ((FindRec.Attributes and FILE_ATTRIBUTE_REPARSE_POINT) = 0) then
        begin
          if (FindRec.Attributes and FILE_ATTRIBUTE_DIRECTORY) <> 0 then
            Result := Result + FolderBytes(AddBackslash(Path) + FindRec.Name)
          else
            Result := Result + Int64(FindRec.SizeHigh) * 4294967296 + Int64(FindRec.SizeLow);
        end;
      until not FindNext(FindRec);
    finally
      FindClose(FindRec);
    end;
  end;
end;

{ 0 bytes reads "empty"; otherwise KB, MB or GB with one decimal from 1 GB. }
function SizeText(Bytes: Int64): String;
var
  Tenths: Int64;
begin
  if Bytes <= 0 then
    Result := 'empty'
  else if Bytes < 1048576 then
    Result := IntToStr((Bytes + 1023) div 1024) + ' KB'
  else if Bytes < 1073741824 then
    Result := IntToStr((Bytes + 524288) div 1048576) + ' MB'
  else
  begin
    Tenths := (Bytes * 10 + 536870912) div 1073741824;
    Result := IntToStr(Tenths div 10) + '.' + IntToStr(Tenths mod 10) + ' GB';
  end;
end;

{ A missing folder has nothing to delete: its box is greyed out and reads "none". }
function AddCheck(Form: TSetupForm; const Caption: String; Bytes: Int64; var Top: Integer): TNewCheckBox;
begin
  Result := TNewCheckBox.Create(Form);
  Result.Parent := Form;
  Result.Left := ScaleX(16);
  Result.Top := Top;
  Result.Width := Form.ClientWidth - ScaleX(32);
  Result.Height := ScaleY(20);
  Result.Checked := False;
  if Bytes < 0 then
  begin
    Result.Caption := Caption + ' (none)';
    Result.Enabled := False;
  end
  else
    Result.Caption := Caption + ' (' + SizeText(Bytes) + ')';
  Top := Top + ScaleY(26);
end;

function AddUp(A, B: Int64): Int64;
begin
  Result := 0;
  if A > 0 then Result := Result + A;
  if B > 0 then Result := Result + B;
end;

{ Asks, after Windows' own "Are you sure?", which of the player's own data to delete as well.
  Closing the window keeps all of it. }
procedure AskWhatToRemove();
var
  Form: TSetupForm;
  Intro, SavesPath: TNewStaticText;
  Saves, Settings, Mods: TNewCheckBox;
  OkButton: TNewButton;
  Top, W, H: Integer;
  Root: String;
  Rebuildable, SavesBytes, SettingsBytes, ModsBytes: Int64;
  Freed: String;
begin
  UninstallProgressForm.StatusLabel.Caption := 'Measuring Cotoroid''s data folders...';
  Root := DataRoot();
  Rebuildable := AddUp(AddUp(FolderBytes(Root + '\caches'), FolderBytes(Root + '\logs')),
    AddUp(AddUp(FolderBytes(Root + '\saves-index'), FolderBytes(Root + '\manifests')), FolderBytes(Root + '\updates')));
  SavesBytes := FolderBytes(SavesDir());
  SettingsBytes := FolderBytes(Root + '\config');
  { mods\k1 and mods\k2; k2\mods is where KotOR II's used to be. }
  ModsBytes := AddUp(FolderBytes(Root + '\mods'), FolderBytes(Root + '\k2\mods'));

  if Rebuildable > 0 then
    Freed := ' (' + SizeText(Rebuildable) + ')'
  else
    Freed := '';

  { The form scales its size once more for its font, on top of ScaleX/ScaleY, while the controls
    placed on it do not; a probe form measures that factor so the window fits its contents. }
  Form := CreateCustomForm(ScaleX(480), ScaleY(214), True, True);
  W := ScaleX(480) * ScaleX(480) div Form.ClientWidth;
  H := ScaleY(214) * ScaleY(214) div Form.ClientHeight;
  Form.Free();
  Form := CreateCustomForm(W, H, True, True);
  try
    Form.Caption := 'Uninstall Cotoroid';

    Intro := TNewStaticText.Create(Form);
    Intro.Parent := Form;
    Intro.Left := ScaleX(16);
    Intro.Top := ScaleY(14);
    Intro.Width := Form.ClientWidth - ScaleX(32);
    Intro.AutoSize := False;
    Intro.WordWrap := True;
    Intro.Height := ScaleY(48);
    Intro.Caption := 'Cotoroid''s converted caches and logs' + Freed + ' are always deleted; it'
      + ' rebuilds them from your game, which is not touched. Tick anything else you want deleted:';

    Top := ScaleY(70);
    Saves := AddCheck(Form, 'Saved games', SavesBytes, Top);
    SavesPath := TNewStaticText.Create(Form);
    SavesPath.Parent := Form;
    SavesPath.Left := ScaleX(34);
    SavesPath.Top := Top - ScaleY(8);
    SavesPath.Caption := SavesDir();
    SavesPath.Enabled := False;
    Top := Top + ScaleY(14);
    Settings := AddCheck(Form, 'Settings, including where your game is installed', SettingsBytes, Top);
    Mods := AddCheck(Form, 'Mods you added to Cotoroid', ModsBytes, Top);

    OkButton := TNewButton.Create(Form);
    OkButton.Parent := Form;
    OkButton.Caption := 'Continue';
    OkButton.ModalResult := mrOk;
    OkButton.Default := True;
    OkButton.Width := Form.CalculateButtonWidth([OkButton.Caption]);
    OkButton.Height := ScaleY(23);
    OkButton.Left := Form.ClientWidth - ScaleX(16) - OkButton.Width;
    OkButton.Top := Form.ClientHeight - ScaleY(23 + 14);

    Form.ActiveControl := OkButton;
    if Form.ShowModal() = mrOk then
    begin
      RemoveSaves := Saves.Checked;
      RemoveSettings := Settings.Checked;
      RemoveMods := Mods.Checked;
    end;
  finally
    Form.Free();
  end;
end;

procedure RemoveTree(const Path: String);
begin
  if DirExists(Path) then
    if not DelTree(Path, True, True, True) then
      Log('Could not delete all of ' + Path);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Root: String;
begin
  { After the confirmation, before any file is removed. A silent uninstall asks nothing and keeps
    the player's own data. }
  if (CurUninstallStep = usUninstall) and not UninstallSilent() then
    AskWhatToRemove();
  if CurUninstallStep = usPostUninstall then
  begin
    Root := DataRoot();
    { Rebuildable from the game install: always deleted. }
    RemoveTree(Root + '\caches');
    RemoveTree(Root + '\logs');
    RemoveTree(Root + '\saves-index');
    RemoveTree(Root + '\manifests');
    RemoveTree(Root + '\updates');
    if RemoveSettings then
      RemoveTree(Root + '\config');
    if RemoveMods then
    begin
      RemoveTree(Root + '\mods');
      RemoveTree(Root + '\k2\mods');
      RemoveDir(Root + '\k2');
    end;
    if RemoveSaves then
      RemoveTree(SavesDir());
    { Only when nothing the player kept is left in it. }
    RemoveDir(Root);
  end;
end;
