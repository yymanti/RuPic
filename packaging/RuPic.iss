; RuPic Inno Setup 6 安装包脚本
; 使用方式: iscc /DMyAppVersion=0.1.0 packaging\RuPic.iss

#ifndef MyAppVersion
  #define MyAppVersion "0.1.0"
#endif

#define MyAppName "RuPic"
#define MyAppPublisher "RuPic"
#define MyAppURL "https://github.com/your-username/RuPic"
#define MyAppExeName "rupic.exe"

[Setup]
AppId={{7A9B4C2E-3D1F-4E5A-9B8C-6F0D2E1A4C5B}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
OutputDir=..\dist
OutputBaseFilename=RuPic-v{#MyAppVersion}-windows-x64-setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
UninstallDisplayIcon={app}\{#MyAppExeName}

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "创建桌面快捷方式 (&D)"; GroupDescription: "快捷方式:"; Flags: unchecked
Name: "contextmenu"; Description: "添加资源管理器右键菜单「在此处打开 RuPic」"; GroupDescription: "系统集成:"
Name: "quicklook"; Description: "开机自启 QuickLook 空格键快速预览守护进程"; GroupDescription: "系统集成:"; Flags: unchecked

[Files]
Source: "..\target\release\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\CHANGELOG.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "sparse-msix\*"; DestDir: "{app}\sparse-msix"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Registry]
; 注册应用能力，便于在 Windows「默认应用」中设为默认看图软件
Root: HKCU; Subkey: "Software\RuPic\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "RuPic"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\RuPic\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "极速原生 Rust 看图与图片库管理软件"
Root: HKCU; Subkey: "Software\RuPic\Capabilities\FileAssociations"; ValueType: string; ValueName: ".jpg"; ValueData: "RuPic.Image"
Root: HKCU; Subkey: "Software\RuPic\Capabilities\FileAssociations"; ValueType: string; ValueName: ".jpeg"; ValueData: "RuPic.Image"
Root: HKCU; Subkey: "Software\RuPic\Capabilities\FileAssociations"; ValueType: string; ValueName: ".png"; ValueData: "RuPic.Image"
Root: HKCU; Subkey: "Software\RuPic\Capabilities\FileAssociations"; ValueType: string; ValueName: ".webp"; ValueData: "RuPic.Image"
Root: HKCU; Subkey: "Software\RuPic\Capabilities\FileAssociations"; ValueType: string; ValueName: ".gif"; ValueData: "RuPic.Image"
Root: HKCU; Subkey: "Software\RuPic\Capabilities\FileAssociations"; ValueType: string; ValueName: ".bmp"; ValueData: "RuPic.Image"
Root: HKCU; Subkey: "Software\RuPic\Capabilities\FileAssociations"; ValueType: string; ValueName: ".tif"; ValueData: "RuPic.Image"
Root: HKCU; Subkey: "Software\RuPic\Capabilities\FileAssociations"; ValueType: string; ValueName: ".tiff"; ValueData: "RuPic.Image"
Root: HKCU; Subkey: "Software\RuPic\Capabilities\FileAssociations"; ValueType: string; ValueName: ".svg"; ValueData: "RuPic.Image"
Root: HKCU; Subkey: "Software\RuPic\Capabilities\FileAssociations"; ValueType: string; ValueName: ".psd"; ValueData: "RuPic.Image"
Root: HKCU; Subkey: "Software\RuPic\Capabilities\FileAssociations"; ValueType: string; ValueName: ".jxl"; ValueData: "RuPic.Image"
Root: HKCU; Subkey: "Software\RuPic\Capabilities\FileAssociations"; ValueType: string; ValueName: ".heic"; ValueData: "RuPic.Image"
Root: HKCU; Subkey: "Software\RuPic\Capabilities\FileAssociations"; ValueType: string; ValueName: ".avif"; ValueData: "RuPic.Image"
Root: HKCU; Subkey: "Software\RuPic\Capabilities\FileAssociations"; ValueType: string; ValueName: ".dng"; ValueData: "RuPic.Image"
Root: HKCU; Subkey: "Software\RuPic\Capabilities\FileAssociations"; ValueType: string; ValueName: ".cr2"; ValueData: "RuPic.Image"
Root: HKCU; Subkey: "Software\RuPic\Capabilities\FileAssociations"; ValueType: string; ValueName: ".nef"; ValueData: "RuPic.Image"
Root: HKCU; Subkey: "Software\RuPic\Capabilities\FileAssociations"; ValueType: string; ValueName: ".arw"; ValueData: "RuPic.Image"
Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "RuPic"; ValueData: "Software\RuPic\Capabilities"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\RuPic.Image"; ValueType: string; ValueName: ""; ValueData: "RuPic 图像文件"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\RuPic.Image\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\{#MyAppExeName},0"
Root: HKCU; Subkey: "Software\Classes\RuPic.Image\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#MyAppExeName}"" ""%1"""

; 可选：传统资源管理器右键菜单（HKCU 免管理员权限）
Root: HKCU; Subkey: "Software\Classes\Directory\Background\shell\RuPic"; ValueType: string; ValueName: ""; ValueData: "在此处打开 RuPic"; Tasks: contextmenu; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Directory\Background\shell\RuPic"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#MyAppExeName}"",0"; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\Directory\Background\shell\RuPic\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#MyAppExeName}"" --dir ""%V"""; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\Directory\shell\RuPic"; ValueType: string; ValueName: ""; ValueData: "在此处打开 RuPic"; Tasks: contextmenu; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Directory\shell\RuPic"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#MyAppExeName}"",0"; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\Directory\shell\RuPic\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#MyAppExeName}"" --dir ""%1"""; Tasks: contextmenu

; 可选：开机自启 QuickLook 空格键预览
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "RuPicQuickLook"; ValueData: """{app}\{#MyAppExeName}"" --quicklook"; Tasks: quicklook; Flags: uninsdeletevalue

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "启动 {#MyAppName}"; Flags: nowait postinstall skipifsilent
