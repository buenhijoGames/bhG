# Opciones de instalador y distribución para **bhG**

> **Proyecto:** bhG — buenhijoGames  
> **Licencia:** `MIT OR Apache-2.0`  
> **Propósito:** Comparativa detallada de las opciones para ofrecer un archivo instalable a los usuarios finales (Windows, Linux y macOS), incluyendo el uso desde terminal (`bhg`) tras la instalación.

---

## 1. Uso desde la terminal tras la instalación (común a todas las opciones)

Para que el usuario pueda ejecutar `bhg` desde **cualquier carpeta** en PowerShell, CMD o Windows Terminal sin escribir rutas absolutas, el instalador añade el directorio de instalación (por ejemplo `%LOCALAPPDATA%\Programs\bhG` o `C:\Program Files\bhG`) a la variable de entorno **`PATH`** del sistema o del usuario.

### Qué hace el usuario después de instalar
1. Abre una **terminal nueva** (PowerShell, CMD o Windows Terminal; las terminales que ya estaban abiertas antes de instalar no recargan el `PATH`).
2. Ya puede usar `bhg` y `bhg-gui` directamente desde cualquier directorio:
   ```powershell
   bhg                                         # Muestra ayuda y ejemplos en español
   bhg comprimir MisFotos/ -o fotos.bhg        # Comprime una carpeta en .bhg
   bhg comprimir docs/ -o docs.bhg -c "clave"  # Comprime con cifrado Argon2id + XChaCha20
   bhg listar fotos.bhg                        # Lista el contenido en O(1)
   bhg probar fotos.bhg                        # Verifica integridad BLAKE3 sin extraer
   bhg extraer fotos.bhg -d ./destino          # Extrae todo (detección automática)
   bhg extraer fotos.bhg -d ./out --solo a.txt # Extracción selectiva en O(1)
   bhg-gui                                     # Abre la interfaz gráfica
   ```
3. **Al desinstalar:** el desinstalador elimina automáticamente la carpeta de instalación del `PATH`, sin dejar restos.

---

## 2. Opciones para Windows

### Opción A — Instalador clásico con **Inno Setup** (`bhG-Setup-0.1.0.exe`) *(Recomendada)*

#### Experiencia paso a paso del usuario final
1. Descarga un único archivo: `bhG-Setup-0.1.0.exe` (~6 MB).
2. Hace **doble clic** sobre el archivo. *(Si aún no lleva firma digital, Windows SmartScreen mostrará el aviso inicial: "Más información → Ejecutar de todas formas").*
3. Se abre el asistente gráfico en español:
   - **Licencia:** Muestra la licencia `MIT / Apache-2.0` y los avisos legales. Pulsa *Siguiente*.
   - **Carpeta de destino:** Por defecto `C:\Users\<Usuario>\AppData\Local\Programs\bhG` (no pide permisos de administrador) o `C:\Program Files\bhG` (si se configura para todos los usuarios). Pulsa *Siguiente*.
   - **Tareas opcionales (casillas seleccionables):**
     - `[✓] Crear acceso directo en el Escritorio`
     - `[✓] Añadir 'bhg' al PATH (usar desde la terminal)`
     - `[✓] Asociar archivos .bhg con bhG (doble clic abre bhG)`
     - `[✓] Añadir opciones al menú contextual del clic derecho ("Comprimir con bhG" / "Extraer aquí")`
   - **Instalar → Finalizar:** Opción `[✓] Ejecutar bhG`.
4. **Resultado para el usuario:**
   - Aparece **"bhG"** en el Menú Inicio con su icono oficial.
   - Doble clic en cualquier `.bhg` abre directamente **bhG**.
   - Clic derecho sobre archivos/carpetas permite comprimir y extraer.
   - `bhg` funciona desde cualquier terminal.
   - **Desinstalación limpia:** *Configuración de Windows → Aplicaciones → bhG → Desinstalar* (elimina binarios, accesos directos, asociaciones, menú contextual y entrada en `PATH`).

#### Qué requiere del desarrollador
- Instalar **Inno Setup 6** una sola vez en Windows (`winget install JRSoftware.InnoSetup`), **o** delegar la compilación a **GitHub Actions** en la nube sin instalar nada localmente.
- Mantener el archivo `empaquetado/windows/bhG.iss` en el repositorio.

---

### Opción B — Instalador **`.msi`** con **WiX Toolset** (`bhG-0.1.0-x86_64.msi`)

#### Experiencia paso a paso del usuario final
1. Descarga `bhG-0.1.0-x86_64.msi`.
2. Hace doble clic → asistente estándar de Windows Installer (*Siguiente → Aceptar licencia → Instalar*).
3. Se instala habitualmente en `C:\Program Files\bhG` (requiere permisos UAC de administrador), añade `bhg` al `PATH` y crea el acceso directo en el Menú Inicio.
4. **Desinstalación:** desde *Aplicaciones instaladas* de Windows o clic derecho en el `.msi` → *Desinstalar*.

#### Cuándo elegirla
- Ideal para **entornos corporativos** con despliegue silencioso (`msiexec /i bhG.msi /quiet`).
- Más rígida que Inno Setup para personalizar pantallas en español, casillas de menú contextual y asociaciones de archivos.

---

### Opción C — Instalador propio **100% en Rust** (`bhG-Instalador.exe`) *(Sin herramientas externas)*

#### Experiencia paso a paso del usuario final
1. Descarga `bhG-Instalador.exe` (~6–7 MB, con los binarios comprimidos dentro).
2. Hace doble clic → se abre una ventana gráfica con la misma estética grafito + cian/esmeralda de **bhG**:
   - Casillas: `[✓] Menú Inicio`, `[✓] Acceso directo en Escritorio`, `[✓] Añadir 'bhg' a la terminal (PATH)`, `[✓] Menú contextual`.
   - Botón **"Instalar bhG"** (y, si ya existe una instalación previa, **"Actualizar"** y **"Desinstalar"**).
3. Instala en `%LOCALAPPDATA%\Programs\bhG` sin pedir permisos de administrador y registra el desinstalador en *"Aplicaciones instaladas"* de Windows.

#### Qué requiere del desarrollador
- **Cero dependencias externas:** se compila directamente con `cargo build --release` dentro del propio workspace.

---

## 3. Opciones multiplataforma (Linux y macOS)

| Sistema operativo | Formato recomendado | Qué hace el usuario final | Uso en terminal (`bhg`) |
| --- | --- | --- | --- |
| **Linux (Ubuntu/Debian/Mint)** | `.deb` (`bhg_0.1.0_amd64.deb`) | Doble clic o `sudo apt install ./bhg_0.1.0_amd64.deb` | Disponible al instante en `/usr/bin/bhg` |
| **Linux (universal)** | `AppImage` | Dar permiso de ejecución y abrir directamente | Portable (o copiar `bhg` a `~/.local/bin`) |
| **macOS** | `.dmg` (`bhG-0.1.0.dmg`) | Abrir `.dmg` y arrastrar `bhG.app` a *Aplicaciones* | Enlace simbólico a `/usr/local/bin/bhg` o fórmula Homebrew (`brew install bhg`) |

---

## 4. Automatización con GitHub Actions y firma digital

Si **bhG** se publica en abierto en GitHub:
1. **Releases automáticas:** Un workflow de GitHub Actions puede compilar y adjuntar automáticamente en cada *tag* (ej. `v0.1.0`):
   - Windows: `bhG-Setup-0.1.0.exe` (Inno Setup) + `.zip` portable.
   - Linux: `.deb` + `AppImage`.
   - macOS: `.dmg`.
2. **Windows SmartScreen:** Cualquier `.exe`/`.msi` distribuido en internet sin firma digital muestra inicialmente el aviso azul de SmartScreen hasta que adquiere reputación o se firma. Para proyectos open-source en GitHub, servicios como **SignPath Foundation** ofrecen firma de código gratuita.

---

## 5. Recomendación resumida

- **Mejor experiencia estándar para usuarios de Windows + mínimo mantenimiento:** **Opción A (Inno Setup `.iss`)**, combinada con **GitHub Actions** para generar también `.deb` (Linux) y `.dmg` (macOS) en cada versión.
- **Si quieres generar el `.exe` instalable hoy mismo en tu PC solo con `cargo` (sin instalar software externo):** **Opción C (instalador propio en Rust)**.
