# GEMINI.md — Guía y reglas del proyecto **bhG**

Este documento define el propósito, la arquitectura y las **reglas obligatorias** que debe seguir cualquier asistente o desarrollador que trabaje en **bhG**.

---

## 1. Visión del proyecto

**bhG** es un compresor y descompresor de archivos multiplataforma desarrollado en **Rust** por **buenhijoGames**.

Sus cuatro pilares son:
1. **Gran belleza:** Interfaz gráfica de escritorio 100% Rust nativo con **Iced** (aceleración GPU, temas cuidados, diseño moderno y fluido) acompañada de una CLI (`bhg`) limpia y elegante.
2. **Velocidad extrema:** Compresión y descompresión paralela multihilo (`rayon` + `zstd`), compresión adaptativa y acceso aleatorio en $O(1)$.
3. **Robustez y seguridad:** Sin `unsafe` (`unsafe_code = "forbid"`), protección estricta contra *Zip Slip*, *Zip Bombs* y enlaces simbólicos maliciosos, verificación de integridad con **BLAKE3** y cifrado autenticado **Argon2id + XChaCha20-Poly1305** con borrado seguro de claves (`zeroize`).
4. **Versatilidad:**
   - **Formato propio de alto rendimiento (`.bhg`):** Perfiles seleccionables (`Rapido`, `Equilibrado`, `Ultra`), bloques paralelos, índice central cifrable y extracción selectiva. Ver [docs/ESPECIFICACION_BHG.md](docs/ESPECIFICACION_BHG.md).
   - **Formatos estándar (v1.0):** `.zip`, `.tar.gz`, `.tar.zst`, `.tar.xz`, `.7z`, con detección automática por firma mágica.

---

## 2. Reglas estrictas (cumplimiento obligatorio)

### 2.1. Prohibición absoluta de actuar fuera del proyecto
- **PROHIBIDO** crear, modificar, renombrar, mover o borrar cualquier archivo, carpeta o configuración **fuera del directorio raíz de este proyecto** (`c:\proyectos_rust\Compresor_archivos`).
- Toda operación de archivos, pruebas o generación de artefactos temporales debe mantenerse estrictamente contenida en el proyecto (o en el directorio temporal del sistema exclusivamente para tests automatizados que se limpian al terminar).
- Nunca tocar otros proyectos ni configuraciones globales del usuario o del sistema operativo.

### 2.2. Idioma 100% en español
- **Todo el código debe estar en español:** nombres de crates, módulos, estructuras, enumeraciones, rasgos (*traits*), funciones, variables, errores, pruebas, comentarios internos, documentación `///` y `//!`, textos de la CLI, textos de la GUI y mensajes de commit.
- La comunicación con el usuario será siempre en español.

### 2.3. Flujo de trabajo en Git (cada cosa en su propia rama)
- La rama principal es `main` y debe mantenerse siempre compilable, limpia y con todas las pruebas pasando.
- **Cada funcionalidad, corrección, documento o tarea de mantenimiento se desarrolla en su propia rama**, usando prefijos claros:
  - `feat/<nombre>` — nuevas funcionalidades.
  - `fix/<nombre>` — corrección de errores.
  - `docs/<nombre>` — documentación y especificaciones.
  - `chore/<nombre>` — licencias, mantenimiento y configuración.
  - `perf/<nombre>` — optimizaciones y benchmarks.
  - `test/<nombre>` — suites de pruebas adicionales.
- Las ramas terminadas y verificadas se integran en `main` mediante `git merge --no-ff` para conservar un historial trazable.
- Mantener [TODO.md](TODO.md) actualizado en cada rama.

### 2.4. Calidad, documentación y pruebas
- **Todo el código debe estar bien documentado y comentado** (`missing_docs = "warn"` activo en todo el workspace).
- **`unsafe_code = "forbid"`** en todo el workspace.
- Antes de hacer commit e integrar cualquier rama en `main`, deben ejecutarse y pasar sin errores ni advertencias:
  1. `cargo fmt --all`
  2. `cargo test --workspace`
  3. `cargo clippy --workspace --all-targets -- -D warnings`

### 2.5. Licencias y cumplimiento legal obligatorio
- El proyecto se distribuye bajo licencia dual **`MIT OR Apache-2.0`** ([LICENSE-MIT](LICENSE-MIT) y [LICENSE-APACHE](LICENSE-APACHE)).
- La GUI utiliza **Iced** (licencia MIT).
- **Requisito obligatorio:** la aplicación debe cumplir íntegramente todo lo que exijan su licencia y las licencias de terceros (especialmente Iced y las dependencias del workspace):
  - Mantener `LICENSE-MIT`, `LICENSE-APACHE` y un archivo `AVISOS_TERCEROS.md` actualizado con los avisos de copyright y licencias de dependencias.
  - Exponer los avisos legales y licencias de forma accesible tanto en la CLI (ej. `bhg licencia`) como en la GUI (sección **"Acerca de y Licencias"**).
- Antes de añadir una nueva dependencia externa, comprobar que su licencia sea compatible con `MIT OR Apache-2.0` (evitar dependencias GPL/AGPL o propietarias restrictivas en el núcleo).

### 2.6. Toma de decisiones con el usuario
- Ante cualquier duda de diseño, estética, comportamiento o elección técnica relevante, **preguntar al usuario** presentando opciones claras antes de asumir nada.

---

## 3. Estructura del workspace

```text
Compresor_archivos/
├── Cargo.toml                  # Workspace raíz y lints globales
├── GEMINI.md                   # Este archivo de reglas y contexto
├── README.md                   # Presentación general
├── TODO.md                     # Hoja de ruta completa por fases y ramas
├── LICENSE-MIT                 # Licencia MIT
├── LICENSE-APACHE              # Licencia Apache 2.0
├── docs/
│   └── ESPECIFICACION_BHG.md   # Especificación binaria de .bhg v1.0
└── crates/
    ├── bhg_nucleo/             # Motor común (formatos, seguridad, progreso, cifrado)
    ├── bhg_cli/                # Interfaz de línea de comandos (`bhg`)
    └── bhg_gui/                # Interfaz gráfica nativa en Iced (`bhg-gui`)
```

---

## 4. Notas técnicas del entorno

- Si Cargo en Windows (`schannel`) falla al descargar crates detrás de un proxy local con certificado en `SSL_CERT_FILE`, usar las variables estándar de Cargo durante esa sesión:
  ```powershell
  $env:CARGO_HTTP_CAINFO = $env:SSL_CERT_FILE
  $env:CARGO_HTTP_CHECK_REVOKE = "false"
  ```
