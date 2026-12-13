<div align="center">
  <img src="assets/icono_bhg.png" alt="Icono oficial de bhG" width="128" height="128" />
  <h1>bhG</h1>
  <p><strong>Compresor y descompresor de archivos multiplataforma, rápido y seguro en Rust</strong><br />
  por <strong>buenhijoGames</strong></p>
  <p>
    <a href="README.md">🇬🇧 English</a> &nbsp;|&nbsp; <strong>🇪🇸 Español</strong>
  </p>
</div>

---

## Capturas de pantalla

<table>
  <tr>
    <td align="center">
      <strong>Tema oscuro grafito</strong> (compresión en vivo de 32.73 GiB a 620 MiB/s)<br />
      <img src="assets/captura_oscura.png" alt="Interfaz gráfica bhG en tema oscuro" width="100%" />
    </td>
    <td align="center">
      <strong>Tema claro porcelana</strong> (compresión completada con ahorro del 34.9 %)<br />
      <img src="assets/captura_clara.png" alt="Interfaz gráfica bhG en tema claro" width="100%" />
    </td>
  </tr>
</table>

---

## Pilares principales

- **Gran belleza:** Interfaz gráfica de escritorio 100% Rust nativo con **Iced** (aceleración GPU), tema oscuro grafito + cian/esmeralda y tema claro porcelana conmutables, arrastrar y soltar (*drag & drop*), extracción selectiva y telemetría en vivo (`MiB/s`, `ETA`).
- **Velocidad extrema:** Compresión y descompresión paralela multihilo (**Zstandard + Rayon**), sonda rápida (*fast-probe*) para omitir bloques incompresibles, extracción y verificación en *streaming* con RAM constante $O(1)$ y acceso aleatorio en $O(1)$.
- **Robustez y seguridad:** `unsafe_code = "forbid"` en todo el workspace, protección estricta anti *Zip Slip* y anti *Zip Bomb*, verificación criptográfica **BLAKE3** y cifrado autenticado **Argon2id + XChaCha20-Poly1305** (oculta datos y nombres de archivo) con borrado seguro de claves (`zeroize`).
- **Versatilidad:**
  - **Formato propio de alto rendimiento (`.bhg`)** con perfiles seleccionables (`Rapido`, `Equilibrado`, `Ultra`) — ver [docs/ESPECIFICACION_BHG.md](docs/ESPECIFICACION_BHG.md).
  - **Formatos estándar:** `.zip`, `.tar.zst`, `.tar.gz`, `.tar.xz` y `.7z`, con detección automática por números mágicos.

---

## Uso rápido

### Interfaz gráfica (`bhg-gui`)
```powershell
cargo run --release -p bhg_gui
```

### Línea de comandos (`bhg`)

Todos los subcomandos y opciones admiten **español** (`comprimir`, `extraer`, `listar`, `probar`), **atajos rápidos** (`c`, `x`, `l`, `t`, `i`, `lic`, `comp`) e **inglés** (`compress`, `extract`, `list`, `test`):

```powershell
# Comprimir con el formato propio .bhg (perfiles: rapido, equilibrado, ultra)
bhg comprimir mi_carpeta -o respaldo.bhg --perfil equilibrado
bhg c mi_carpeta -o respaldo.bhg -p rapido

# Comprimir con cifrado autenticado Argon2id + XChaCha20-Poly1305
bhg c secretos/ -o boveda.bhg -c "mi-contraseña"

# Listar (l), analizar (i) y verificar integridad (t) con autodetección por firma mágica
bhg l respaldo.bhg
bhg i respaldo.bhg
bhg t respaldo.bhg

# Extraer todo (x) o extraer solo archivos/carpetas concretas en O(1)
bhg x respaldo.bhg -d salida/
bhg extraer respaldo.bhg -d salida/ --solo mi_carpeta/documento.txt

# Generar autocompletado para PowerShell, Bash, Zsh o Fish
bhg autocompletado powershell

# Consultar licencias y avisos de terceros
bhg licencia
```

<p align="center">
  <img src="assets/captura_cli.png" alt="Salida de bhg CLI al comprimir, inspeccionar, verificar y listar" width="660" />
</p>

---

## Estructura del workspace

```text
bhG/
├── Cargo.toml                  # Workspace raíz (edition 2024, unsafe_code = "forbid")
├── LICENSE-MIT                 # Licencia MIT
├── LICENSE-APACHE              # Licencia Apache 2.0
├── AVISOS_TERCEROS.md          # Avisos legales de dependencias (incluyendo Iced)
├── PRIVACY.md                  # Política de privacidad (Inglés y Español)
├── assets/                     # Icono oficial PNG, ICO multi-resolución y RGBA
├── docs/                       # Especificación binaria de .bhg v1.0
├── empaquetado/                # Scripts de distribución y menú contextual opcional
└── crates/
    ├── bhg_nucleo/             # Motor común (formatos, cifrado, seguridad, benchmarks)
    ├── bhg_cli/                # Binario CLI (`bhg`)
    └── bhg_gui/                # Aplicación gráfica nativa en Iced (`bhg-gui`)
```

---

## Compilación desde el código fuente

```powershell
# Ejecutar todas las pruebas unitarias y de integración
cargo test --workspace

# Ejecutar clippy estricto
cargo clippy --workspace --all-targets -- -D warnings

# Compilar binarios optimizados en modo release
cargo build --release --workspace
```

---

## Rendimiento (*Benchmarks*)

Medido sobre un corpus mixto (**14.66 MiB** de texto + JSONL + datos binarios) en Windows (`Intel Core i7-10870H @ 2.20GHz`, 16 hilos) compilado en modo `--release`:

| Formato / Perfil | Tamaño final | Ahorro | Compresión (MiB/s) | Extracción (MiB/s) |
| :--- | ---: | ---: | ---: | ---: |
| `.bhg (Rápido)` *(primera ejecución en frío)* | 2.28 MiB | 84.5% | 49.9 | 560.6 |
| `.bhg (Equilibrado)` | 2.95 MiB | 79.9% | **351.2** | 625.0 |
| `.bhg (Ultra)` | 2.20 MiB | 85.0% | 4.2 | 488.6 |
| `.bhg (Cifrado Eq.)` | 2.95 MiB | 79.9% | 104.7 | 112.1 |
| `.tar.zst (Equilibrado)` | 2.34 MiB | 84.0% | 319.5 | **789.7** |
| `.zip (Equilibrado)` | 2.50 MiB | 82.9% | 178.9 | 224.0 |
| `.tar.gz (Equilibrado)` | 2.50 MiB | 83.0% | 164.8 | 353.8 |
| `.7z (Estándar)` | 2.16 MiB | **85.3%** | 4.3 | 212.3 |

Para reproducirlo en tu equipo:
```powershell
cargo run --release -p bhg_nucleo --example benchmark_formatos
```

---

## Política de firma y verificación (*Code Signing Policy*)

- **Estado actual de la firma:** Los binarios de lanzamiento para Windows (`bhg.exe`, `bhg-gui.exe` y `bhG-Setup-*.exe`) **aún no llevan firma digital Authenticode**, mientras el proyecto reúne la visibilidad pública necesaria para volver a solicitar firma gratuita de código abierto en [SignPath Foundation](https://signpath.org/) / [SignPath.io](https://signpath.io/). Por ello, Windows SmartScreen puede mostrar un aviso preventivo la primera vez: tras comprobar la suma de verificación, pulsa **Más información → Ejecutar de todas formas**, utiliza el paquete portable `.zip` o compila directamente desde el código fuente con `cargo`.
- **Verificación por SHA-256:** A partir de la próxima versión, cada Release en GitHub incluye un archivo `SHA256SUMS.txt` para comprobar la integridad de tu descarga:
  ```powershell
  Get-FileHash .\bhG-Setup-0.1.0.exe -Algorithm SHA256
  ```
- **Compilación y procedencia:** Los binarios oficiales de lanzamiento se compilan exclusivamente a partir de *tags* en `main` mediante *runners* alojados en GitHub a través de [`.github/workflows/release.yml`](.github/workflows/release.yml).
- **Roles y aprobación:** Los cambios de código, revisiones y lanzamientos son gestionados por el mantenedor del proyecto (**buenhijoGames**).
- **Privacidad e integridad:** Este software no transmite datos personales, no incluye instaladores de terceros ni contiene componentes de código cerrado. Consulta nuestra [Política de privacidad](PRIVACY.md).

---

## Licencias

Distribuido bajo licencia dual **`MIT OR Apache-2.0`** ([LICENSE-MIT](LICENSE-MIT) / [LICENSE-APACHE](LICENSE-APACHE)).  
Los avisos de copyright y licencias de terceros (incluyendo **Iced**) están disponibles en [AVISOS_TERCEROS.md](AVISOS_TERCEROS.md), mediante `bhg licencia` y en la sección **Acerca de y Licencias** de la aplicación gráfica.
