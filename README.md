<div align="center">
  <img src="assets/icono_bhg.png" alt="bhG official icon" width="128" height="128" />
  <h1>bhG</h1>
  <p><strong>High-performance, secure, cross-platform file archiver &amp; compressor written in Rust</strong><br />
  by <strong>buenhijoGames</strong></p>
  <p>
    <strong>🇬🇧 English</strong> &nbsp;|&nbsp; <a href="README.es.md">🇪🇸 Español</a>
  </p>
</div>

---

## Screenshots

<table>
  <tr>
    <td align="center">
      <strong>Graphite Dark Theme</strong> (live 32.73 GiB compression at 620 MiB/s)<br />
      <img src="assets/captura_oscura.png" alt="bhG GUI Dark Theme" width="100%" />
    </td>
    <td align="center">
      <strong>Porcelain Light Theme</strong> (multi-file compression completed)<br />
      <img src="assets/captura_clara.png" alt="bhG GUI Light Theme" width="100%" />
    </td>
  </tr>
</table>

---

## Core Pillars

- **Beauty & Ergonomics:** 100% native Rust desktop GUI built with **Iced** (GPU-accelerated), featuring a sleek graphite + cyan/emerald dark theme and porcelain light theme toggle, drag & drop, selective extraction, and live telemetry (`MiB/s`, `ETA`).
- **Extreme Speed:** Parallel multi-threaded compression and decompression (**Zstandard + Rayon**), automatic *fast-probe* skipping incompressible blocks, $O(1)$ RAM streaming extraction/verification, and $O(1)$ random-access file extraction.
- **Robustness & Security:** `#![forbid(unsafe_code)]` across the entire workspace, strict **Zip Slip** & **Zip Bomb** protection, **BLAKE3** cryptographic integrity verification, and optional **Argon2id + XChaCha20-Poly1305** authenticated encryption (encrypting both data and filenames) with `zeroize`.
- **Versatility:**
  - **Custom high-performance `.bhg` format** with selectable profiles (`Rapido`, `Equilibrado`, `Ultra`) — see [docs/ESPECIFICACION_BHG.md](docs/ESPECIFICACION_BHG.md).
  - **Standard formats:** `.zip`, `.tar.zst`, `.tar.gz`, `.tar.xz`, and `.7z`, with automatic magic-number format detection.

---

## Quick Start

### Desktop GUI (`bhg-gui`)
```powershell
cargo run --release -p bhg_gui
```

### Command-Line Interface (`bhg`)

All subcommands and flags support **short 1-letter aliases** (`c`, `x`, `l`, `t`, `i`), **English** (`compress`, `extract`, `list`, `test`), and **Spanish** (`comprimir`, `extraer`, `listar`, `probar`):

```powershell
# Compress files or folders into .bhg (profiles: fast/rapido, balanced/equilibrado, ultra)
bhg c my_folder -o backup.bhg -p balanced
bhg compress my_folder --output backup.bhg --profile fast

# Compress with Argon2id + XChaCha20-Poly1305 authenticated encryption
bhg c secrets/ -o vault.bhg --password "my-password"

# List contents, inspect info, or verify integrity (magic-number auto-detection)
bhg l backup.bhg
bhg i backup.bhg
bhg t backup.bhg

# Extract all or selectively extract a single file/folder in O(1)
bhg x backup.bhg -d output/
bhg extract backup.bhg --dest output/ --only my_folder/document.txt

# Generate shell completions (PowerShell, Bash, Zsh, Fish)
bhg completions powershell

# View license & third-party notices
bhg license
```

<p align="center">
  <img src="assets/captura_cli.png" alt="bhG CLI compression, info, verify and list output" width="660" />
</p>

---

## Workspace Structure

```text
bhG/
├── Cargo.toml                  # Root workspace (Rust edition 2024, unsafe_code = "forbid")
├── LICENSE-MIT                 # MIT License
├── LICENSE-APACHE              # Apache License 2.0
├── AVISOS_TERCEROS.md          # Third-party copyright & license notices (including Iced)
├── PRIVACY.md                  # Privacy Policy (English & Spanish)
├── assets/                     # Official PNG, multi-res ICO, and RGBA icons
├── docs/                       # .bhg v1.0 binary specification
├── empaquetado/                # Cross-platform packaging scripts & optional context-menu helpers
└── crates/
    ├── bhg_nucleo/             # Core engine (formats, encryption, security, benchmarks)
    ├── bhg_cli/                # CLI binary (`bhg`)
    └── bhg_gui/                # Native Iced GPU desktop app (`bhg-gui`)
```

---

## Building from Source

```powershell
# Run all unit & integration tests
cargo test --workspace

# Run clippy with strict warnings
cargo clippy --workspace --all-targets -- -D warnings

# Build optimized release binaries
cargo build --release --workspace
```

---

## Benchmarks

Measured on a mixed corpus (**14.66 MiB** of text + JSONL + binary data) on Windows (`Intel Core i7-10870H @ 2.20GHz`, 16 threads) running `--release`:

| Format / Profile | Output Size | Savings | Compress (MiB/s) | Extract (MiB/s) |
| :--- | ---: | ---: | ---: | ---: |
| `.bhg (Rapido)` *(cold first run)* | 2.28 MiB | 84.5% | 49.9 | 560.6 |
| `.bhg (Equilibrado)` | 2.95 MiB | 79.9% | **351.2** | 625.0 |
| `.bhg (Ultra)` | 2.20 MiB | 85.0% | 4.2 | 488.6 |
| `.bhg (Encrypted Eq.)` | 2.95 MiB | 79.9% | 104.7 | 112.1 |
| `.tar.zst (Equilibrado)` | 2.34 MiB | 84.0% | 319.5 | **789.7** |
| `.zip (Equilibrado)` | 2.50 MiB | 82.9% | 178.9 | 224.0 |
| `.tar.gz (Equilibrado)` | 2.50 MiB | 83.0% | 164.8 | 353.8 |
| `.7z (Standard)` | 2.16 MiB | **85.3%** | 4.3 | 212.3 |

Reproduce locally:
```powershell
cargo run --release -p bhg_nucleo --example benchmark_formatos
```

---

## Code Signing & Verification Policy

- **Current signing status:** Windows release binaries (`bhg.exe`, `bhg-gui.exe`, and `bhG-Setup-*.exe`) are **currently unsigned** while the project builds the public visibility required to reapply for free open-source signing through [SignPath Foundation](https://signpath.org/) / [SignPath.io](https://signpath.io/). Because of this, Windows SmartScreen may show an initial warning on first launch — click **More info → Run anyway** after verifying the checksum, use the portable `.zip` archive, or build directly from source with `cargo`.
- **Checksum verification:** Every GitHub Release starting from the next tag includes `SHA256SUMS.txt` so you can verify downloaded files locally:
  ```powershell
  Get-FileHash .\bhG-Setup-0.1.0.exe -Algorithm SHA256
  ```
- **Build & Provenance:** Official release binaries are compiled exclusively from tagged commits on `main` using GitHub-hosted runners via [`.github/workflows/release.yml`](.github/workflows/release.yml).
- **Roles & Approval:** Source changes, reviews, and releases are managed by the project maintainer (**buenhijoGames**).
- **Privacy & Integrity:** This software does not transmit personal data, bundle third-party installers, or include any closed-source components. See our [Privacy Policy](PRIVACY.md).

---

## License

Dual-licensed under **`MIT OR Apache-2.0`** ([LICENSE-MIT](LICENSE-MIT) / [LICENSE-APACHE](LICENSE-APACHE)).  
Third-party copyright and license notices (including **Iced**) are available in [AVISOS_TERCEROS.md](AVISOS_TERCEROS.md), via `bhg licencia`, and inside the **Acerca de y Licencias** view of the GUI.
