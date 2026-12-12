# Instala entradas opcionales de bhG en el menú contextual de Windows (solo usuario actual, sin admin).
# Uso: ejecutar desde la carpeta donde estén `bhg.exe` y `bhg-gui.exe`.

$ErrorActionPreference = "Stop"
$dirActual = $PSScriptRoot
$rutaCli = Join-Path $dirActual "bhg.exe"
$rutaIcono = Join-Path $dirActual "icono_bhg.ico"

if (-not (Test-Path $rutaCli)) {
    throw "No se encontró bhg.exe en $dirActual. Ejecuta este script desde la carpeta portable de bhG."
}

# 1. Comprimir archivo a .bhg
$claveArchivo = "HKCU:\Software\Classes\*\shell\bhG_Comprimir"
New-Item -Path "$claveArchivo\command" -Force | Out-Null
Set-ItemProperty -Path $claveArchivo -Name "(Default)" -Value "Comprimir a .bhg con bhG"
if (Test-Path $rutaIcono) { Set-ItemProperty -Path $claveArchivo -Name "Icon" -Value $rutaIcono }
Set-ItemProperty -Path "$claveArchivo\command" -Name "(Default)" -Value "`"$rutaCli`" comprimir `"%1`" -o `"%1.bhg`""

# 2. Comprimir carpeta a .bhg
$claveCarpeta = "HKCU:\Software\Classes\Directory\shell\bhG_Comprimir"
New-Item -Path "$claveCarpeta\command" -Force | Out-Null
Set-ItemProperty -Path $claveCarpeta -Name "(Default)" -Value "Comprimir carpeta a .bhg con bhG"
if (Test-Path $rutaIcono) { Set-ItemProperty -Path $claveCarpeta -Name "Icon" -Value $rutaIcono }
Set-ItemProperty -Path "$claveCarpeta\command" -Name "(Default)" -Value "`"$rutaCli`" comprimir `"%1`" -o `"%1.bhg`""

# 3. Extraer archivo aquí con bhG (para .bhg, .zip, .7z, .gz, .zst, .xz)
foreach ($ext in @(".bhg", ".zip", ".7z", ".gz", ".zst", ".xz")) {
    $claveExt = "HKCU:\Software\Classes\SystemFileAssociations\$ext\shell\bhG_Extraer"
    New-Item -Path "$claveExt\command" -Force | Out-Null
    Set-ItemProperty -Path $claveExt -Name "(Default)" -Value "Extraer aquí con bhG"
    if (Test-Path $rutaIcono) { Set-ItemProperty -Path $claveExt -Name "Icon" -Value $rutaIcono }
    Set-ItemProperty -Path "$claveExt\command" -Name "(Default)" -Value "`"$rutaCli`" extraer `"%1`" -d `"%V\..`""
}

Write-Host "Menú contextual de bhG instalado para el usuario actual." -ForegroundColor Green
