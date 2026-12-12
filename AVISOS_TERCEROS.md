# Avisos de licencias de terceros — **bhG**

**bhG** (Copyright © 2026 buenhijoGames) se distribuye bajo licencia dual **`MIT OR Apache-2.0`**.
Consulta los textos completos en `LICENSE-MIT` y `LICENSE-APACHE`.

Este proyecto utiliza los siguientes componentes de código abierto, todos ellos bajo licencias permisivas compatibles con `MIT OR Apache-2.0`:

| Componente | Uso en bhG | Licencia |
| --- | --- | --- |
| `zstd` / `zstd-sys` (Zstandard) | Compresión y descompresión de alto rendimiento (`.bhg`, `.tar.zst`, `.zip`) | MIT / BSD-3-Clause |
| `blake3` | Verificación criptográfica de integridad ultrarrápida | CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception |
| `rayon` | Paralelismo multihilo seguro por bloques | MIT OR Apache-2.0 |
| `argon2` (RustCrypto) | Derivación de claves resistente a fuerza bruta (`Argon2id`) | MIT OR Apache-2.0 |
| `chacha20poly1305` (RustCrypto) | Cifrado autenticado AEAD (`XChaCha20-Poly1305`) | Apache-2.0 OR MIT |
| `zeroize` (RustCrypto) | Borrado seguro de claves secretas en memoria | Apache-2.0 OR MIT |
| `getrandom` | Generación criptográfica de sal y nonces vía CSPRNG del SO | MIT OR Apache-2.0 |
| `walkdir` | Recorrido multiplataforma de árboles de directorios | Unlicense OR MIT |
| `zip` | Lectura y escritura del formato estándar `.zip` | MIT |
| `tar` | Empaquetado y extracción de contenedores `.tar` | MIT OR Apache-2.0 |
| `flate2` | Compresión y descompresión Gzip / Deflate | MIT OR Apache-2.0 |
| `xz2` / `lzma-sys` | Compresión y descompresión XZ / LZMA2 | MIT OR Apache-2.0 |
| `sevenz-rust2` | Compresión y descompresión `.7z` en Rust puro | Apache-2.0 |
| `clap` / `clap_complete` | Análisis de argumentos y autocompletado de shells (`bhg`) | MIT OR Apache-2.0 |
| `indicatif` | Barras de progreso y métricas en terminal | MIT |
| `ctrlc` | Cancelación segura mediante señal `Ctrl+C` | MIT OR Apache-2.0 |
| `iced` | Interfaz gráfica de escritorio 100% Rust nativo con aceleración GPU | MIT |
| `rfd` | Diálogos nativos multiplataforma de selección de archivos y carpetas | MIT |
| `winresource` | Incrustación de icono y metadatos nativos en el ejecutable de Windows | MIT |

## Cumplimiento de licencia MIT (Iced y componentes MIT)

> Permission is hereby granted, free of charge, to any person obtaining a copy
> of this software and associated documentation files (the "Software"), to deal
> in the Software without restriction, including without limitation the rights
> to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
> copies of the Software, and to permit persons to whom the Software is
> furnished to do so, subject to the following conditions:
>
> The above copyright notice and this permission notice shall be included in all
> copies or substantial portions of the Software.
>
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
> IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
> FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
> AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
> LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
> OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
> SOFTWARE.
