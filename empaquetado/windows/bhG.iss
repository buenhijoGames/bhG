; Script de instalador oficial para Windows (Inno Setup 6) — bhG (buenhijoGames)
; Genera el instalador clásico `bhG-Setup-<version>-windows-x86_64.exe`.
; Se compila con `iscc /DVersionApp=0.1.0 empaquetado\windows\bhG.iss`.

#ifndef VersionApp
  #define VersionApp "0.1.0"
#endif

#define NombreApp "bhG"
#define EditorApp "buenhijoGames"
#define UrlApp "https://github.com/buenhijoGames/bhG"
#define EjecutableGui "bhg-gui.exe"
#define EjecutableCli "bhg.exe"

[Setup]
AppId={{8D6B2A1E-5B94-4C88-9F1B-42F9C3A80E10}
AppName={#NombreApp}
AppVersion={#VersionApp}
AppVerName={#NombreApp} v{#VersionApp}
AppPublisher={#EditorApp}
AppPublisherURL={#UrlApp}
AppSupportURL={#UrlApp}
AppUpdatesURL={#UrlApp}/releases
DefaultDirName={localappdata}\Programs\bhG
DefaultGroupName={#NombreApp}
AllowNoIcons=yes
LicenseFile=..\..\LICENSE-MIT
InfoAfterFile=..\..\AVISOS_TERCEROS.md
OutputDir=..\..\dist
OutputBaseFilename=bhG-Setup-{#VersionApp}-windows-x86_64
SetupIconFile=..\..\assets\icono_bhg.ico
UninstallDisplayIcon={app}\icono_bhg.ico
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=lowest
ChangesEnvironment=yes
ChangesAssociations=yes

[Languages]
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "escritorio"; Description: "Crear acceso directo en el Escritorio"; GroupDescription: "Accesos directos:"
Name: "anadir_path"; Description: "Añadir 'bhg' al PATH (usar desde cualquier terminal)"; GroupDescription: "Integración con el sistema:"
Name: "asociar_bhg"; Description: "Asociar archivos .bhg con bhG (abrir con doble clic)"; GroupDescription: "Integración con el sistema:"
Name: "menu_contextual"; Description: "Añadir opciones al menú contextual del clic derecho"; GroupDescription: "Integración con el sistema:"

[Files]
Source: "..\..\target\release\{#EjecutableGui}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\target\release\{#EjecutableCli}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\assets\icono_bhg.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE-MIT"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE-APACHE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\AVISOS_TERCEROS.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\README.es.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#NombreApp}"; Filename: "{app}\{#EjecutableGui}"; IconFilename: "{app}\icono_bhg.ico"
Name: "{group}\Desinstalar {#NombreApp}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#NombreApp}"; Filename: "{app}\{#EjecutableGui}"; IconFilename: "{app}\icono_bhg.ico"; Tasks: escritorio

[Registry]
; Asociación de archivos .bhg (usuario actual)
Root: HKCU; Subkey: "Software\Classes\.bhg"; ValueType: string; ValueName: ""; ValueData: "bhG.Archivo"; Flags: uninsdeletevalue; Tasks: asociar_bhg
Root: HKCU; Subkey: "Software\Classes\bhG.Archivo"; ValueType: string; ValueName: ""; ValueData: "Archivo comprimido bhG"; Flags: uninsdeletekey; Tasks: asociar_bhg
Root: HKCU; Subkey: "Software\Classes\bhG.Archivo\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\icono_bhg.ico,0"; Tasks: asociar_bhg
Root: HKCU; Subkey: "Software\Classes\bhG.Archivo\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#EjecutableGui}"" ""%1"""; Tasks: asociar_bhg

; Menú contextual opcional (usuario actual)
Root: HKCU; Subkey: "Software\Classes\*\shell\bhG_Comprimir"; ValueType: string; ValueName: ""; ValueData: "Comprimir a .bhg con bhG"; Flags: uninsdeletekey; Tasks: menu_contextual
Root: HKCU; Subkey: "Software\Classes\*\shell\bhG_Comprimir"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\icono_bhg.ico"; Tasks: menu_contextual
Root: HKCU; Subkey: "Software\Classes\*\shell\bhG_Comprimir\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#EjecutableCli}"" comprimir ""%1"" -o ""%1.bhg"""; Tasks: menu_contextual

Root: HKCU; Subkey: "Software\Classes\Directory\shell\bhG_Comprimir"; ValueType: string; ValueName: ""; ValueData: "Comprimir carpeta a .bhg con bhG"; Flags: uninsdeletekey; Tasks: menu_contextual
Root: HKCU; Subkey: "Software\Classes\Directory\shell\bhG_Comprimir"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\icono_bhg.ico"; Tasks: menu_contextual
Root: HKCU; Subkey: "Software\Classes\Directory\shell\bhG_Comprimir\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#EjecutableCli}"" comprimir ""%1"" -o ""%1.bhg"""; Tasks: menu_contextual

Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.bhg\shell\bhG_Extraer"; ValueType: string; ValueName: ""; ValueData: "Extraer aquí con bhG"; Flags: uninsdeletekey; Tasks: menu_contextual
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.bhg\shell\bhG_Extraer"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\icono_bhg.ico"; Tasks: menu_contextual
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.bhg\shell\bhG_Extraer\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#EjecutableCli}"" extraer ""%1"" -d ""%V\.."""; Tasks: menu_contextual

[Run]
Filename: "{app}\{#EjecutableGui}"; Description: "Ejecutar {#NombreApp}"; Flags: nowait postinstall skipifsilent

[Code]
const
  ClaveEntorno = 'Environment';

procedure AnadirAlPath(Ruta: string);
var
  Paths: string;
begin
  if not RegQueryStringValue(HKEY_CURRENT_USER, ClaveEntorno, 'Path', Paths) then
    Paths := '';

  if Pos(';' + Uppercase(Ruta) + ';', ';' + Uppercase(Paths) + ';') = 0 then
  begin
    if (Paths <> '') and (Paths[Length(Paths)] <> ';') then
      Paths := Paths + ';';
    Paths := Paths + Ruta;
    RegWriteExpandStringValue(HKEY_CURRENT_USER, ClaveEntorno, 'Path', Paths);
  end;
end;

procedure QuitarDelPath(Ruta: string);
var
  Paths, Limpio: string;
  P: Integer;
begin
  if not RegQueryStringValue(HKEY_CURRENT_USER, ClaveEntorno, 'Path', Paths) then
    Exit;

  Limpio := ';' + Paths + ';';
  P := Pos(';' + Uppercase(Ruta) + ';', Uppercase(Limpio));
  while P > 0 do
  begin
    Delete(Limpio, P, Length(Ruta) + 1);
    P := Pos(';' + Uppercase(Ruta) + ';', Uppercase(Limpio));
  end;

  if (Length(Limpio) > 0) and (Limpio[1] = ';') then
    Delete(Limpio, 1, 1);
  if (Length(Limpio) > 0) and (Limpio[Length(Limpio)] = ';') then
    Delete(Limpio, Length(Limpio), 1);

  RegWriteExpandStringValue(HKEY_CURRENT_USER, ClaveEntorno, 'Path', Limpio);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and WizardIsTaskSelected('anadir_path') then
    AnadirAlPath(ExpandConstant('{app}'));
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    QuitarDelPath(ExpandConstant('{app}'));
end;
