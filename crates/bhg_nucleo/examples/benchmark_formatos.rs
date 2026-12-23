//! Benchmark comparativo de rendimiento y ratio de compresión de **bhG**.
//!
//! Ejecutar siempre en modo optimizado para obtener cifras reales:
//! ```powershell
//! cargo run --release -p bhg_nucleo --example benchmark_formatos
//! ```

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use bhg_nucleo::{
    ControlCancelacion, FormatoArchivo, MotorBhg, ObservadorVacio, OpcionesCompresion,
    OpcionesExtraccion, PerfilCompresion, PoliticaSobrescritura,
};

/// Crea un corpus sintético realista de ~16 MiB (texto/código + registros + binario).
fn generar_corpus(raiz: &Path) -> u64 {
    fs::create_dir_all(raiz).expect("crear carpeta corpus");

    // 1. 8 MiB de código / texto estructurado
    let bloque_texto = concat!(
        "pub fn procesar_bloque_paralelo(id: u64, datos: &[u8]) -> Result<Vec<u8>, ErrorBhg> {\n",
        "    // Compresión paralela con Zstandard y verificación criptográfica BLAKE3.\n",
        "    let huella = blake3::hash(datos);\n",
        "    Ok(huella.as_bytes().to_vec())\n",
        "}\n"
    );
    let texto_grande = bloque_texto.repeat(32_000);
    fs::write(raiz.join("codigo_fuente.rs"), &texto_grande).expect("escribir texto");

    // 2. 6 MiB de registros semi-estructurados (estilo JSON/logs)
    let mut logs = String::with_capacity(6 * 1024 * 1024);
    for i in 0..75_000_u32 {
        use std::fmt::Write;
        let _ = writeln!(
            logs,
            "{{\"id\":{i},\"nivel\":\"INFO\",\"modulo\":\"bhg_nucleo\",\"bytes\":{},\"ok\":true}}",
            (i * 37) % 65_536
        );
    }
    fs::write(raiz.join("eventos.jsonl"), &logs).expect("escribir logs");

    // 3. 2 MiB de datos binarios pseudo-aleatorios (incompresibles)
    let mut estado: u64 = 0x1234_5678_9ABC_DEF0;
    let mut binario = Vec::with_capacity(2 * 1024 * 1024);
    for _ in 0..(2 * 1024 * 1024) {
        estado = estado
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        binario.push(u8::try_from((estado >> 33) & 0xFF).unwrap_or(0));
    }
    fs::write(raiz.join("textura_ruido.bin"), &binario).expect("escribir binario");

    u64::try_from(texto_grande.len() + logs.len() + binario.len()).unwrap_or(0)
}

#[allow(clippy::cast_precision_loss)]
fn mib_por_seg(bytes: u64, segundos: f64) -> f64 {
    if segundos <= 0.000_001 {
        return 0.0;
    }
    (bytes as f64) / (1024.0 * 1024.0) / segundos
}

#[allow(clippy::cast_precision_loss, clippy::too_many_lines)]
fn main() {
    let base: PathBuf = std::env::temp_dir().join(format!("bhg_bench_{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let corpus = base.join("corpus");

    let bytes_originales = generar_corpus(&corpus);
    let mib_original = (bytes_originales as f64) / (1024.0 * 1024.0);

    println!(
        "=========================================================================================="
    );
    println!(
        "  Benchmark comparativo de bhG — Corpus mixto: {mib_original:.2} MiB (texto + JSONL + binario)"
    );
    println!(
        "=========================================================================================="
    );
    println!(
        "{:<24} {:>10} {:>8} {:>12} {:>12}",
        "FORMATO / PERFIL", "TAMAÑO", "AHORRO", "COMP (MiB/s)", "EXTR (MiB/s)"
    );
    println!("{}", "-".repeat(90));

    let motor = MotorBhg::nuevo();
    let cancelacion = ControlCancelacion::nuevo();

    let escenarios: &[(&str, FormatoArchivo, PerfilCompresion, Option<&str>)] = &[
        (
            ".bhg (Rápido)",
            FormatoArchivo::Bhg,
            PerfilCompresion::Rapido,
            None,
        ),
        (
            ".bhg (Equilibrado)",
            FormatoArchivo::Bhg,
            PerfilCompresion::Equilibrado,
            None,
        ),
        (
            ".bhg (Ultra)",
            FormatoArchivo::Bhg,
            PerfilCompresion::Ultra,
            None,
        ),
        (
            ".bhg (Cifrado Eq.)",
            FormatoArchivo::Bhg,
            PerfilCompresion::Equilibrado,
            Some("clave-bench-bhg"),
        ),
        (
            ".tar.zst (Equilibrado)",
            FormatoArchivo::TarZst,
            PerfilCompresion::Equilibrado,
            None,
        ),
        (
            ".zip (Equilibrado)",
            FormatoArchivo::Zip,
            PerfilCompresion::Equilibrado,
            None,
        ),
        (
            ".tar.gz (Equilibrado)",
            FormatoArchivo::TarGz,
            PerfilCompresion::Equilibrado,
            None,
        ),
        (
            ".7z (Estándar)",
            FormatoArchivo::SieteZ,
            PerfilCompresion::Equilibrado,
            None,
        ),
    ];

    for (idx, &(etiqueta, formato, perfil, contrasena)) in escenarios.iter().enumerate() {
        let paquete = base.join(format!("caso_{idx}.{}", formato.extension()));
        let dir_out = base.join(format!("out_{idx}"));

        let t0 = Instant::now();
        let res_comp = motor
            .comprimir(
                &[corpus.as_path()],
                &paquete,
                Some(formato),
                &OpcionesCompresion {
                    perfil,
                    hilos: None,
                    contrasena: contrasena.map(str::to_owned),
                    preservar_metadatos: true,
                    ..OpcionesCompresion::default()
                },
                &ObservadorVacio,
                &cancelacion,
            )
            .expect("compresión benchmark");
        let dur_comp = t0.elapsed().as_secs_f64();

        let t1 = Instant::now();
        motor
            .extraer(
                &paquete,
                &dir_out,
                &OpcionesExtraccion {
                    sobrescritura: PoliticaSobrescritura::Sobrescribir,
                    contrasena: contrasena.map(str::to_owned),
                    ..OpcionesExtraccion::default()
                },
                &ObservadorVacio,
                &cancelacion,
            )
            .expect("extracción benchmark");
        let dur_extr = t1.elapsed().as_secs_f64();

        let tam_mib = (res_comp.bytes_salida as f64) / (1024.0 * 1024.0);
        let ahorro = res_comp.porcentaje_ahorro();
        let vel_comp = mib_por_seg(bytes_originales, dur_comp);
        let vel_extr = mib_por_seg(bytes_originales, dur_extr);

        println!(
            "{etiqueta:<24} {tam_mib:>7.2} MiB {ahorro:>7.1}% {vel_comp:>12.1} {vel_extr:>12.1}"
        );
    }

    println!(
        "=========================================================================================="
    );
    let _ = fs::remove_dir_all(&base);
}
