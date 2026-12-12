# Elimina las entradas de bhG del menú contextual de Windows (usuario actual).

$rutas = @(
    "HKCU:\Software\Classes\*\shell\bhG_Comprimir",
    "HKCU:\Software\Classes\Directory\shell\bhG_Comprimir",
    "HKCU:\Software\Classes\SystemFileAssociations\.bhg\shell\bhG_Extraer",
    "HKCU:\Software\Classes\SystemFileAssociations\.zip\shell\bhG_Extraer",
    "HKCU:\Software\Classes\SystemFileAssociations\.7z\shell\bhG_Extraer",
    "HKCU:\Software\Classes\SystemFileAssociations\.gz\shell\bhG_Extraer",
    "HKCU:\Software\Classes\SystemFileAssociations\.zst\shell\bhG_Extraer",
    "HKCU:\Software\Classes\SystemFileAssociations\.xz\shell\bhG_Extraer"
)

foreach ($r in $rutas) {
    if (Test-Path $r) {
        Remove-Item -Recurse -Force $r
    }
}

Write-Host "Entradas de bhG eliminadas del menú contextual." -ForegroundColor Green
