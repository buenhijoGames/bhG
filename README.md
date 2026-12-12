# bhG

**Compresor y descompresor de archivos multiplataforma en Rust**, desarrollado por **buenhijoGames**.

![Icono oficial de bhG](assets/icono_bhg.png)

## Pilares principales

- **Gran belleza:** Interfaz gráfica de escritorio 100% Rust nativo con **Iced** (aceleración GPU), tema oscuro grafito + cian/esmeralda y tema claro porcelana conmutables, arrastrar y soltar (*drag & drop*) y extracción selectiva.
- **Velocidad extrema:** Compresión y descompresión paralela multihilo con **Zstandard + Rayon**, compresión adaptativa automática y acceso aleatorio en $O(1)$.
- **Robustez y seguridad:** `unsafe_code = "forbid"`, protección estricta anti *Zip Slip* y anti *Zip Bomb*, verificación criptográfica **BLAKE3** y cifrado autenticado **Argon2id + XChaCha20-Poly1305** con ocultación de nombres de archivo y borrado seguro de claves (`zeroize`).
- **Versatilidad:** Formato propio de alto rendimiento (`.bhg`, ver [docs/ESPECIFICACION_BHG.md](docs/ESPECIFICACION_BHG.md)) junto a formatos estándar (`.zip`, `.tar.zst`, `.tar.gz`, `.tar.xz`, `.7z`) con detección automática por números mágicos.

## Uso rápido

### Interfaz gráfica (`bhg-gui`)
```powershell
cargo run --release -p bhg_gui
```

### Línea de comandos (`bhg`)
```powershell
# Comprimir con el formato propio .bhg (perfiles: rapido, equilibrado, ultra)
bhg comprimir mi_carpeta -o respaldo.bhg --perfil equilibrado

# Comprimir con cifrado autenticado Argon2id + XChaCha20-Poly1305
bhg comprimir secretos/ -o boveda.bhg -c "mi-contraseña"

# Listar, analizar y verificar integridad (detección automática por firma mágica)
bhg listar respaldo.bhg
bhg info respaldo.bhg
bhg probar respaldo.bhg

# Extraer todo o extraer solo archivos concretos (acceso aleatorio)
bhg extraer respaldo.bhg -d salida/
bhg extraer respaldo.bhg -d salida/ --solo mi_carpeta/documento.txt

# Generar autocompletado para PowerShell, Bash, Zsh o Fish
bhg autocompletado powershell

# Consultar licencias y avisos de terceros
bhg licencia
```

## Estructura del workspace

```text
Compresor_archivos/
├── Cargo.toml                  # Workspace raíz (edition 2024, unsafe_code = "forbid")
├── GEMINI.md                   # Reglas y convenciones del proyecto
├── TODO.md                     # Hoja de ruta por fases y ramas
├── LICENSE-MIT                 # Licencia MIT
├── LICENSE-APACHE              # Licencia Apache 2.0
├── AVISOS_TERCEROS.md          # Avisos legales de dependencias (incluyendo Iced)
├── assets/                     # Icono oficial PNG, ICO multi-resolución y RGBA
├── docs/                       # Especificación binaria de .bhg v1.0
├── empaquetado/                # Scripts de distribución y menú contextual opcional
└── crates/
    ├── bhg_nucleo/             # Motor común (formatos, cifrado, seguridad, benchmarks)
    ├── bhg_cli/                # Binario CLI (`bhg`)
    └── bhg_gui/                # Aplicación gráfica nativa en Iced (`bhg-gui`)
```

## Licencias

Distribuido bajo licencia dual **`MIT OR Apache-2.0`** ([LICENSE-MIT](LICENSE-MIT) / [LICENSE-APACHE](LICENSE-APACHE)).  
Los avisos de copyright y licencias de terceros (incluyendo **Iced**) están disponibles en [AVISOS_TERCEROS.md](AVISOS_TERCEROS.md), mediante `bhg licencia` y en la sección **Acerca de y Licencias** de la aplicación gráfica.
