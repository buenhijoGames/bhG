# bhG

**Compresor y descompresor de archivos multiplataforma en Rust**, desarrollado por **buenhijoGames**.

Diseñado con cuatro pilares fundamentales:
- **Gran belleza:** Interfaz gráfica 100% Rust nativo y CLI cuidada al detalle.
- **Velocidad extrema:** Compresión y descompresión paralela multihilo.
- **Robustez y seguridad:** Protección contra *Zip Slip*, *Zip Bombs*, verificación BLAKE3 y cifrado autenticado moderno.
- **Versatilidad:** Formatos estándar (`.zip`, `.tar.gz`, `.tar.zst`, `.tar.xz`, `.7z`) junto a un formato propio de alto rendimiento (`.bhg`).

## Estructura del proyecto

```text
bhG/
├── Cargo.toml              # Workspace raíz
├── TODO.md                 # Hoja de ruta completa
└── crates/
    ├── bhg_nucleo/         # Motor de compresión, cifrado y seguridad
    ├── bhg_cli/            # Aplicación de línea de comandos (bhg)
    └── bhg_gui/            # Aplicación de escritorio 100% Rust nativo
```

## Estado actual

En fase de planificación y arquitectura inicial. Consulta [TODO.md](TODO.md) para ver el progreso detallado por fases y ramas.
