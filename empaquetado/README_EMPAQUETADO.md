# Guía de empaquetado y distribución de **bhG**

## Windows (x86_64)
1. Ejecutar desde la raíz del proyecto:
   ```powershell
   .\empaquetado\empaquetar_windows.ps1
   ```
2. Se generará `dist\bhG-v0.1.0-windows-x86_64\` junto con los paquetes listos para distribuir `.zip` y `.bhg`, incluyendo `LICENSE-MIT`, `LICENSE-APACHE` y `AVISOS_TERCEROS.md`.
3. **Menú contextual opcional:** el usuario final puede ejecutar `instalar_menu_contextual.ps1` (o `desinstalar_menu_contextual.ps1`) dentro de la carpeta portable; opera únicamente en `HKCU` sin requerir permisos de administrador.

## Linux (AppImage / `.deb` / instalación local)
1. Compilar en `--release`:
   ```bash
   cargo build --release --workspace
   ```
2. Copiar `target/release/bhg` y `target/release/bhg-gui` a `/usr/local/bin/` (o `~/.local/bin/`).
3. Instalar `assets/icono_bhg.png` en `~/.local/share/icons/hicolor/256x256/apps/bhg.png` y `empaquetado/linux/bhg.desktop` en `~/.local/share/applications/bhg.desktop`.

## macOS (`.app` bundle)
1. Compilar en `--release` con `cargo build --release --workspace`.
2. Crear la estructura `bhG.app/Contents/MacOS/bhg-gui` y colocar `empaquetado/macos/Info.plist` en `bhG.app/Contents/Info.plist`.
