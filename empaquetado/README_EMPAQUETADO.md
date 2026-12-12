# Guía de empaquetado y distribución de **bhG**

## Publicación automática multiplataforma (GitHub Actions)
Cada vez que crees y subas un *tag* de versión (por ejemplo `v0.1.0`):
```powershell
git tag v0.1.0
git push origin v0.1.0
```
El workflow [release.yml](../.github/workflows/release.yml) compilará automáticamente y publicará en **GitHub Releases**:
- **Windows:** `bhG-Setup-<ver>-windows-x86_64.exe` (instalador Inno Setup) + `bhG-<ver>-windows-x86_64.zip` (portable).
- **Linux:** `bhg_<ver>_amd64.deb` + `bhG-<ver>-linux-x86_64.tar.gz` (portable).
- **macOS:** `bhG-<ver>-macos-arm64.dmg`.

## Windows (x86_64) en local
1. **Paquete portable:**
   ```powershell
   .\empaquetado\empaquetar_windows.ps1
   ```
   Genera `dist\bhG-v0.1.0-windows-x86_64\` junto con los paquetes `.zip` y `.bhg`.
2. **Instalador clásico `.exe` (con Inno Setup 6 instalado):**
   ```powershell
   iscc empaquetado\windows\bhG.iss
   ```
   Genera `dist\bhG-Setup-0.1.0-windows-x86_64.exe` con asistente en español, opción de añadir `bhg` al `PATH`, asociación de `.bhg`, menú contextual y desinstalador limpio.
