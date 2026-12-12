# TODO — Hoja de ruta de **bhG**

> **Autor:** buenhijoGames  
> **Lenguaje:** 100% Rust (código, documentación, comentarios y mensajes en español)  
> **Objetivo:** Compresor/descompresor multiplataforma de gran belleza, extremadamente rápido, robusto y seguro, con soporte para formatos estándar y un formato propio de alto rendimiento (`.bhg`).

---

## Convenciones del proyecto

- [x] **Nombre verificado:** `bhG` (libre en `crates.io` y sin colisiones en software de compresión).
- [x] **Control de versiones:** Repositorio Git inicializado en `main`. Cada funcionalidad o fase se desarrolla en su propia rama (`docs/*`, `feat/*`, `fix/*`, `perf/*`, `test/*`).
- [x] **Código 100% en español:** Identificadores, módulos, tipos, errores, comentarios, documentación `///` y mensajes de interfaz.
- [x] **Calidad y robustez:** `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, tests unitarios y de integración en cada rama.

---

## Fase 0 — Base y arquitectura del proyecto

- [x] `main`: Inicializar repositorio Git y `.gitignore`.
- [x] `docs/plan-inicial`: Crear `TODO.md` y `README.md`.
- [x] `feat/estructura-workspace`: Crear Cargo Workspace modular:
  - [x] `crates/bhg_nucleo` — Motor de compresión, descompresión, cifrado, validación de seguridad e informes de progreso.
  - [x] `crates/bhg_cli` — Interfaz de línea de comandos (`bhg`) rápida y elegante.
  - [x] `crates/bhg_gui` — Interfaz gráfica 100% Rust nativo (Iced o Slint, a decidir).
- [x] `chore/licencia-mit-apache`: Añadir `LICENSE-MIT`, `LICENSE-APACHE` y metadatos `license = "MIT OR Apache-2.0"`.
- [x] **Cumplimiento legal de licencias:** Incluir `AVISOS_TERCEROS.md` (con los avisos de copyright y licencias de Iced y todas las dependencias), comando `bhg licencia` en CLI y ventana **"Acerca de y Licencias"** en la GUI.
- [x] `docs/especificacion-formato-bhg`: Documentar el diseño binario exacto del formato `.bhg` v1 en `docs/ESPECIFICACION_BHG.md` (cabecera mágica, bloques, índice final, cifrado, BLAKE3).

---

## Fase 1 — Núcleo (`bhg_nucleo`) y seguridad

- [x] `feat/nucleo-tipos-y-errores`:
  - [x] Definir `ErrorBhg` (errores tipados y claros en español, sin dependencias externas).
  - [x] Definir `PerfilCompresion` (`Rapido`, `Equilibrado`, `Ultra`).
  - [x] Definir sistema de eventos y callbacks de progreso (`ProgresoOperacion`, cancelación segura vía `AtomicBool`).
  - [x] Definir rasgos (*traits*) comunes: `Archivador`, `Extractor`, `Inspector`.
- [x] `feat/nucleo-seguridad`:
  - [x] Protección anti **Zip Slip** (normalización y validación estricta de rutas relativas, bloqueo de `..` y rutas absolutas).
  - [x] Protección anti **Zip Bomb** (límite configurable de tamaño máximo y ratio de expansión).
  - [x] Manejo seguro de enlaces simbólicos (opción para ignorar o validar que no apunten fuera del destino).
  - [x] Compatibilidad multiplataforma de rutas (bloqueo de prefijos/nombres reservados Windows y normalización de separadores).

---

## Fase 2 — Formato propio de alto rendimiento (`.bhg`)

- [x] `feat/formato-bhg-base`:
  - [x] Cabecera binaria con firma mágica (`BHG\0`), versión de formato y banderas (*flags*).
  - [x] División en bloques independientes con compresión **Zstandard (`zstd`)** paralela mediante `rayon`.
  - [x] Perfiles configurables:
    - [x] **Rápido:** prioridad absoluta a velocidad (niveles bajos Zstd, bloques grandes).
    - [x] **Equilibrado:** mejor relación velocidad/tamaño por defecto.
    - [x] **Ultra:** máxima compresión (niveles altos Zstd, ventana amplia).
  - [x] Verificación de integridad ultrarrápida con **BLAKE3** por bloque y global.
  - [x] Índice central al final del archivo para **acceso aleatorio** (listar contenido y extraer archivos individuales sin descomprimir todo el archivo).
- [x] `feat/formato-bhg-cifrado`:
  - [x] Derivación de claves resistente a fuerza bruta con **Argon2id** + sal aleatoria.
  - [x] Cifrado autenticado **XChaCha20-Poly1305** por bloque e índice cifrado (oculta nombres y estructura de archivos).
  - [x] Borrado seguro de claves en memoria (`zeroize`).

---

## Fase 3 — Formatos estándar (v1.0)

- [x] `feat/formato-zip`:
  - [x] Compresión y descompresión `.zip` (Deflate, Zstd, soporte ZIP64 para archivos >4 GB).
  - [x] Detección correcta de nombres UTF-8 y validación anti Zip Slip / Zip Bomb.
- [x] `feat/formato-tar`:
  - [x] Soporte completo para `.tar.gz`, `.tar.zst` y `.tar.xz`.
  - [x] Preservación de metadatos y protección anti Zip Slip / Zip Bomb.
- [x] `feat/formato-7z`:
  - [x] Compresión y descompresión `.7z` con `sevenz-rust2` y protección anti Zip Slip / Zip Bomb.
- [x] `feat/deteccion-automatica`:
  - [x] Detección inteligente de formato por **números mágicos** (firma binaria) con respaldo por extensión y fachada unificada `MotorBhg`.

---

## Fase 4 — Interfaz CLI (`bhg_cli`)

- [x] `feat/cli-comandos`:
  - [x] Subcomandos intuitivos en español: `comprimir`, `extraer`, `listar`, `probar` (integridad), `info`, `licencia`.
  - [x] Barras de progreso modernas, velocidad en tiempo real (MiB/s), ratio de compresión y ETA (`indicatif`).
  - [x] Cancelación cooperativa segura con `Ctrl+C` (`ctrlc`).
  - [x] Autocompletado para PowerShell, Bash, Zsh y Fish (`bhg autocompletado`).

---

## Fase 5 — Interfaz gráfica de gran belleza (`bhg_gui`)

- [x] **Framework elegido:** **Iced** (100% Rust nativo, licencia MIT, aceleración GPU).
- [x] `feat/gui-sistema-diseno`:
  - [x] Paleta de colores cuidada (tema oscuro grafito cian/esmeralda + tema claro porcelana conmutables), tipografía limpia e identidad visual de **bhG**.
  - [x] Diseño adaptable y fluido 100% Rust nativo con aceleración GPU (**Iced 0.14**).
- [x] `feat/gui-explorador-archivos`:
  - [x] Arrastrar y soltar (*drag & drop*) para comprimir o abrir archivos.
  - [x] Navegación y búsqueda en el contenido de un archivo comprimido sin extraerlo.
  - [x] Extracción selectiva de archivos individuales.
  - [x] Barra de progreso en vivo en segundo plano con botón de cancelación cooperativa.
  - [x] Selector de formato, perfil (`Rápido`/`Equilibrado`/`Ultra`), contraseña y sección **"Acerca de y Licencias"**.

---

## Fase 6 — Rendimiento, pruebas y distribución

- [x] `test/pruebas-robustez`:
  - [x] Tests de *round-trip* (comprimir → verificar → extraer → comparar hash BLAKE3) para todos los formatos (`.bhg`, `.zip`, `.tar.gz`, `.tar.zst`, `.tar.xz`, `.7z`).
  - [x] Tests de seguridad con archivos maliciosos reales (Zip Slip en `.zip`, Zip Bomb en `.bhg`/`.zip`, archivos corruptos, truncados, políticas de sobrescritura) y tests end-to-end de la CLI `bhg`.
- [x] `perf/benchmarks`:
  - [x] Suite comparativa en `--release` (`examples/benchmark_formatos.rs`) midiendo velocidad y ratio de `.bhg` (Rápido/Equilibrado/Ultra/Cifrado) frente a `.zip`, `.tar.zst`, `.tar.gz` y `.7z`.
- [x] `feat/empaquetado-multiplataforma`:
  - [x] Scripts opcionales de integración con el menú contextual de Windows (`HKCU`) y plantillas `.desktop` (Linux) / `Info.plist` (macOS) en `empaquetado/`.
  - [x] Script `empaquetado/empaquetar_windows.ps1` y guía de distribución multiplataforma listos para generar paquetes portables con licencias y avisos incluidos.

---

## Fase 7 — Motor Streaming v0.2 y GUI sin bloqueos (escala multi-GiB)

> Ver diagnóstico completo en [docs/ESTUDIO_PROFUNDO_MEJORAS.md](docs/ESTUDIO_PROFUNDO_MEJORAS.md).

- [x] `fix/nucleo-streaming-bhg`:
  - [x] Extracción y verificación `.bhg` en *streaming* con RAM constante $O(1)$ (~32–64 MiB máximo, eliminando la carga completa de bloques en `BTreeMap`).
  - [x] Fusión de `SegmentoBloque` contiguos (índice 16× más ligero), pool Rayon único y sonda rápida (*fast-probe*) para bloques incompresibles.
- [x] `feat/nucleo-progreso-y-cancelacion-instantanea`:
  - [x] Progreso fluido intra-archivo (cada ~50 ms) y cancelación en <50 ms en todos los formatos (`.bhg`, `.zip`, `.tar.*`, `.7z`).
  - [x] Eliminación automática de archivos destino truncados al cancelar o fallar, exclusión del archivo destino en el escaneo y límites de tamaño aptos para backups masivos.
- [x] `feat/gui-asincrona-y-telemetria`:
  - [x] Apertura/listado asíncrono en segundo plano y diálogos `rfd::AsyncFileDialog` (cero bloqueos `"No responde"`).
  - [x] Paginación fluida para decenas de miles de entradas, extracción recursiva al seleccionar carpetas, selector de sobrescritura y telemetría en vivo (`MiB/s`, `ETA`, archivos).
- [x] `test/escala-y-streaming`:
  - [x] Tests de extracción en streaming, limpieza tras cancelación, exclusión de destino interno y extracción selectiva de subcarpetas.

---

## Futuro (v2.0)

- [ ] Formatos adicionales (`.bz2`, `.lz4`, `.brotli`, lectura de `.rar`).
- [ ] Deduplicación por bloques (FastCDC) en formato `.bhg` v2.
- [ ] División en volúmenes (*split archives*).
