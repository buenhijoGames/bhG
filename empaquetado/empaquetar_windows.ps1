# Script de empaquetado portable para Windows (x86_64) — bhG (buenhijoGames)
# Genera la carpeta `dist/bhG-v0.1.0-windows-x86_64` y su archivo comprimido listo para distribuir.

$ErrorActionPreference = "Stop"

$raiz = Split-Path -Parent $PSScriptRoot
Push-Location $raiz

try {
    Write-Host "Compilando bhG en modo --release..." -ForegroundColor Cyan
    cargo build --release --workspace
    if ($LASTEXITCODE -ne 0) {
        throw "Error al compilar bhG en modo release."
    }

    $nombrePaquete = "bhG-v0.1.0-windows-x86_64"
    $dirDist = Join-Path $raiz "dist"
    $dirPaquete = Join-Path $dirDist $nombrePaquete

    if (Test-Path $dirPaquete) {
        Remove-Item -Recurse -Force $dirPaquete
    }
    New-Item -ItemType Directory -Force -Path $dirPaquete | Out-Null

    # Copiar binarios y documentación legal obligatoria (MIT OR Apache-2.0 + avisos de terceros)
    Copy-Item "target\release\bhg.exe" $dirPaquete
    Copy-Item "target\release\bhg-gui.exe" $dirPaquete
    Copy-Item "LICENSE-MIT" $dirPaquete
    Copy-Item "LICENSE-APACHE" $dirPaquete
    Copy-Item "AVISOS_TERCEROS.md" $dirPaquete
    Copy-Item "README.md" $dirPaquete
    Copy-Item "assets\icono_bhg.ico" $dirPaquete
    Copy-Item "empaquetado\windows\instalar_menu_contextual.ps1" $dirPaquete
    Copy-Item "empaquetado\windows\desinstalar_menu_contextual.ps1" $dirPaquete

    # Empaquetar distribución en .zip y .bhg usando el propio bhg.exe
    $salidaZip = Join-Path $dirDist "$nombrePaquete.zip"
    $salidaBhg = Join-Path $dirDist "$nombrePaquete.bhg"
    if (Test-Path $salidaZip) { Remove-Item -Force $salidaZip }
    if (Test-Path $salidaBhg) { Remove-Item -Force $salidaBhg }

    & "target\release\bhg.exe" comprimir $dirPaquete -o $salidaZip --perfil equilibrado
    & "target\release\bhg.exe" comprimir $dirPaquete -o $salidaBhg --perfil ultra

    Write-Host ""
    Write-Host "Paquetes generados en $dirDist :" -ForegroundColor Green
    Get-ChildItem $dirDist | Select-Object Name, @{Name='SizeMB';Expression={[math]::Round($_.Length / 1MB, 2)}} | Format-Table -AutoSize
}
finally {
    Pop-Location
}
