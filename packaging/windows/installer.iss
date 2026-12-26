; Built by .github/workflows/release.yml:
;   ISCC /DAppVersion=1.2.3 /DStage=C:\path\to\ChibiCompanion packaging\windows\installer.iss
; Installs per user, so it needs no admin rights and the app can update itself and
; import characters.

[Setup]
AppId=io.vasitos.chibi-companion
AppName=Chibi Companion
AppVersion={#AppVersion}
AppPublisher=Vasitos
AppPublisherURL=https://github.com/Vasitos/chibi-companion
DefaultDirName={localappdata}\Programs\Chibi Companion
DefaultGroupName=Chibi Companion
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
SetupIconFile=..\..\assets\app-icon.ico
UninstallDisplayIcon={app}\ChibiCompanion.exe
ChangesAssociations=yes
; Closing the Studio window only hides it, so it has to be forced.
CloseApplications=force
RestartApplications=no
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#Stage}\*"; Excludes: "\characters"; DestDir: "{app}"; Flags: ignoreversion
; Reinstalling must not undo changes made to a character in the editor.
Source: "{#Stage}\characters\*"; DestDir: "{app}\characters"; Flags: recursesubdirs onlyifdoesntexist

[Icons]
Name: "{group}\Chibi Companion"; Filename: "{app}\ChibiCompanion.exe"
Name: "{group}\{cm:UninstallProgram,Chibi Companion}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\Chibi Companion"; Filename: "{app}\ChibiCompanion.exe"; Tasks: desktopicon

; Same values as src/studio/file_icon.rs, which repairs them when the app starts.
[Registry]
Root: HKCU; Subkey: "Software\Classes\.chibipack"; ValueType: string; ValueData: "ChibiCompanion.Pack"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\ChibiCompanion.Pack"; ValueType: string; ValueData: "Personaje de Chibi Companion"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\ChibiCompanion.Pack\DefaultIcon"; ValueType: string; ValueData: """{app}\ChibiCompanion.exe"",0"
Root: HKCU; Subkey: "Software\Classes\ChibiCompanion.Pack\shell\open\command"; ValueType: string; ValueData: """{app}\ChibiCompanion.exe"" ""%1"""

[Run]
Filename: "{app}\ChibiCompanion.exe"; Description: "{cm:LaunchProgram,Chibi Companion}"; Flags: nowait postinstall skipifsilent
