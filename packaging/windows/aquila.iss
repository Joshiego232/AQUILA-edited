; Copyright (C) 2026 AQUILA contributors
; SPDX-License-Identifier: GPL-3.0-or-later
; This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

; AQUILA's installer for Windows (Inno Setup 6). It puts the same folder as the .zip into the user's own programs, where no
; administrator is asked, with a Start menu entry, a desktop icon if wanted, and its own uninstaller. Songs and settings are
; elsewhere and stay, also when AQUILA is removed.
;   ISCC with AQUILA_VERSION, AQUILA_STAGE (that folder) and AQUILA_OUT in the environment.
; AppId is how a new version finds the old one: never change it.
#define Version GetEnv("AQUILA_VERSION")
#define Stage GetEnv("AQUILA_STAGE")
#if Version == "" || Stage == ""
  #error AQUILA_VERSION and AQUILA_STAGE are needed
#endif

[Setup]
AppId={{F2EEECEE-923E-4223-90CC-C907BDC93620}
AppName=AQUILA
AppVersion={#Version}
AppVerName=AQUILA {#Version}
AppPublisher=AQUILA contributors
AppPublisherURL=https://github.com/ajdohaxhia/AQUILA
AppSupportURL=https://github.com/ajdohaxhia/AQUILA/issues
AppUpdatesURL=https://github.com/ajdohaxhia/AQUILA/releases
VersionInfoVersion={#Version}
DefaultDirName={autopf}\AQUILA
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
DisableProgramGroupPage=yes
DisableReadyPage=yes
UsePreviousTasks=yes
CloseApplications=yes
RestartApplications=no
WizardStyle=modern
SetupIconFile=..\..\crates\os-app\assets\lemonstudio.ico
UninstallDisplayIcon={app}\AQUILA.exe
UninstallDisplayName=AQUILA
OutputDir={#GetEnv("AQUILA_OUT")}
OutputBaseFilename=AQUILA-{#Version}-windows-x86_64-setup
Compression=lzma2/normal
SolidCompression=no

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "it"; MessagesFile: "compiler:Languages\Italian.isl"
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"
Name: "pt"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "ja"; MessagesFile: "compiler:Languages\Japanese.isl"

[Tasks]
Name: "desktop"; Description: "{cm:CreateDesktopIcon}"

; The included plug-ins of the version before, whose names carry their version: only in AQUILA's own folder.
[InstallDelete]
Type: filesandordirs; Name: "{app}\Plugins"

[Files]
Source: "{#Stage}\Plugins\*"; DestDir: "{app}\Plugins"; Flags: ignoreversion recursesubdirs nocompression
Source: "{#Stage}\*"; DestDir: "{app}"; Excludes: "\Plugins"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{autoprograms}\AQUILA"; Filename: "{app}\AQUILA.exe"
Name: "{autodesktop}\AQUILA"; Filename: "{app}\AQUILA.exe"; Tasks: desktop

[Run]
Filename: "{app}\AQUILA.exe"; Description: "{cm:LaunchProgram,AQUILA}"; Flags: nowait postinstall skipifsilent
