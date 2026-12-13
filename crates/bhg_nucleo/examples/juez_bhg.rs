//! Juez objetivo de rendimiento, ratio de compresión e integridad de **bhG**.
//!
//! Permite medir con precisión el impacto real de cualquier cambio en el motor
//! comparando frente a una línea base versionada (`benchmarks/linea_base.tsv`).
//!
//! # Uso
//! ```powershell
//! # Evaluar cambios actuales frente a la línea base
//! cargo run --release -p bhg_nucleo --example juez_bhg
//!
//! # Crear o actualizar la línea base tras aceptar una mejora
//! cargo run --release -p bhg_nucleo --example juez_bhg -- --actualizar-base
//!
//! # Ajustar repeticiones o tolerancias
//! cargo run --release -p bhg_nucleo --example juez_bhg -- --repeticiones 5 --tolerancia-vel 6.0
//! ```

use std::collections::BTreeMap;
use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use bhg_nucleo::{
    ControlCancelacion, FormatoArchivo, MotorBhg, ObservadorVacio, OpcionesCompresion,
    OpcionesExtraccion, PerfilCompresion, PoliticaSobrescritura,
};
use walkdir::WalkDir;

/// Ruta por defecto donde se guarda la línea base versionada.
const RUTA_LINEA_BASE_DEFECTO: &str = "benchmarks/linea_base.tsv";

/// Configuración de ejecución del juez leída desde argumentos de consola.
struct ConfigJuez {
    ruta_base: PathBuf,
    actualizar_base: bool,
    repeticiones: usize,
    tolerancia_tamano_pct: f64,
    tolerancia_velocidad_pct: f64,
    sin_fallo: bool,
}

impl Default for ConfigJuez {
    fn default() -> Self {
        Self {
            ruta_base: PathBuf::from(RUTA_LINEA_BASE_DEFECTO),
            actualizar_base: false,
            repeticiones: 3,
            tolerancia_tamano_pct: 0.5,
            tolerancia_velocidad_pct: 15.0,
            sin_fallo: false,
        }
    }
}

/// Tipo de corpus sintético determinista usado para evaluar comportamientos distintos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum TipoCorpus {
    Mixto,
    Incompresible,
    MuchosPequenos,
    TextoGrande,
}

impl TipoCorpus {
    /// Identificador corto para tablas y archivo de línea base.
    const fn clave(self) -> &'static str {
        match self {
            Self::Mixto => "mixto",
            Self::Incompresible => "incompresible",
            Self::MuchosPequenos => "pequenos",
            Self::TextoGrande => "texto",
        }
    }
}

/// Información precalculada de un corpus en disco.
struct CorpusGenerado {
    ruta: PathBuf,
    bytes_originales: u64,
    huella_blake3: String,
}

/// Definición de un escenario concreto que evalúa el juez.
struct Escenario {
    id: &'static str,
    corpus: TipoCorpus,
    perfil: PerfilCompresion,
    contrasena: Option<&'static str>,
}

/// Resultado medido para un escenario tras varias repeticiones.
#[derive(Debug, Clone)]
struct Medicion {
    id: String,
    bytes_originales: u64,
    bytes_comprimidos: u64,
    comp_mib_s: f64,
    extr_mib_s: f64,
}

/// Parsea los argumentos de línea de comandos del juez.
fn parsear_argumentos() -> Result<ConfigJuez, String> {
    let mut cfg = ConfigJuez::default();
    let args: Vec<String> = env::args().skip(1).collect();
    let mut i = 0;

    while i < args.len() {
        match args[i].as_str() {
            "--actualizar-base" => cfg.actualizar_base = true,
            "--sin-fallo" => cfg.sin_fallo = true,
            "--base" => {
                i += 1;
                let valor = args
                    .get(i)
                    .ok_or_else(|| "Falta la ruta tras --base".to_string())?;
                cfg.ruta_base = PathBuf::from(valor);
            }
            "--repeticiones" => {
                i += 1;
                let valor = args
                    .get(i)
                    .ok_or_else(|| "Falta el número tras --repeticiones".to_string())?;
                cfg.repeticiones = valor
                    .parse::<usize>()
                    .map_err(|_| format!("Valor inválido para --repeticiones: {valor}"))?;
                if cfg.repeticiones == 0 {
                    return Err("--repeticiones debe ser al menos 1".to_string());
                }
            }
            "--tolerancia-vel" => {
                i += 1;
                let valor = args
                    .get(i)
                    .ok_or_else(|| "Falta el porcentaje tras --tolerancia-vel".to_string())?;
                cfg.tolerancia_velocidad_pct = valor
                    .parse::<f64>()
                    .map_err(|_| format!("Valor inválido para --tolerancia-vel: {valor}"))?;
            }
            "--tolerancia-tam" => {
                i += 1;
                let valor = args
                    .get(i)
                    .ok_or_else(|| "Falta el porcentaje tras --tolerancia-tam".to_string())?;
                cfg.tolerancia_tamano_pct = valor
                    .parse::<f64>()
                    .map_err(|_| format!("Valor inválido para --tolerancia-tam: {valor}"))?;
            }
            "--help" | "-h" => {
                println!(
                    "Juez de rendimiento e integridad de bhG\n\n\
                     Opciones:\n  \
                     --actualizar-base       Guarda los resultados actuales como nueva línea base\n  \
                     --base <RUTA>           Ruta del archivo TSV de línea base (por defecto: {RUTA_LINEA_BASE_DEFECTO})\n  \
                     --repeticiones <N>      Pasadas por escenario para calcular la mediana (por defecto: 3)\n  \
                     --tolerancia-vel <PCT>  Margen máximo de caída en velocidad % (por defecto: 15.0)\n  \
                     --tolerancia-tam <PCT>  Margen máximo de aumento de tamaño % (por defecto: 0.5)\n  \
                     --sin-fallo             Devuelve código 0 aunque existan regresiones"
                );
                std::process::exit(0);
            }
            otro => return Err(format!("Argumento desconocido: {otro}")),
        }
        i += 1;
    }

    Ok(cfg)
}

/// Genera bytes pseudoaleatorios deterministas usando un LCG rápido.
fn generar_ruido(semilla: u64, longitud: usize) -> Vec<u8> {
    let mut estado = semilla;
    let mut salida = Vec::with_capacity(longitud);
    for _ in 0..longitud {
        estado = estado
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        salida.push(u8::try_from((estado >> 33) & 0xFF).unwrap_or(0));
    }
    salida
}

/// Calcula una huella criptográfica determinista (BLAKE3) de todos los archivos de un directorio.
fn huella_directorio(raiz: &Path) -> Result<(u64, String), String> {
    let mut archivos: Vec<(String, PathBuf)> = Vec::new();

    for entrada in WalkDir::new(raiz).into_iter().filter_map(Result::ok) {
        if entrada.file_type().is_file() {
            let relativa = entrada
                .path()
                .strip_prefix(raiz)
                .map_err(|e| format!("Error al obtener ruta relativa: {e}"))?;
            let clave = relativa.to_string_lossy().replace('\\', "/");
            archivos.push((clave, entrada.path().to_path_buf()));
        }
    }

    archivos.sort_by(|a, b| a.0.cmp(&b.0));

    let mut hasher = blake3::Hasher::new();
    let mut total_bytes = 0_u64;

    for (ruta_rel, ruta_abs) in archivos {
        let contenido = fs::read(&ruta_abs)
            .map_err(|e| format!("Error leyendo {}: {e}", ruta_abs.display()))?;
        total_bytes = total_bytes.saturating_add(u64::try_from(contenido.len()).unwrap_or(0));
        hasher.update(ruta_rel.as_bytes());
        hasher.update(&[0]);
        hasher.update(&contenido);
        hasher.update(&[0xFF]);
    }

    Ok((total_bytes, hasher.finalize().to_hex().to_string()))
}

/// Construye los 4 corpus deterministas en la carpeta temporal.
#[allow(clippy::too_many_lines)]
fn preparar_todos_los_corpus(
    base_temp: &Path,
) -> Result<BTreeMap<TipoCorpus, CorpusGenerado>, String> {
    let mut mapa = BTreeMap::new();

    // 1. Corpus mixto (~16 MiB): texto estructurado + JSONL + binario incompresible
    {
        let dir = base_temp.join("corpus_mixto");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

        let bloque_texto = concat!(
            "pub fn procesar_bloque_paralelo(id: u64, datos: &[u8]) -> Result<Vec<u8>, ErrorBhg> {\n",
            "    // Compresión paralela con Zstandard y verificación criptográfica BLAKE3.\n",
            "    let huella = blake3::hash(datos);\n",
            "    Ok(huella.as_bytes().to_vec())\n",
            "}\n"
        );
        fs::write(dir.join("codigo_fuente.rs"), bloque_texto.repeat(32_000))
            .map_err(|e| e.to_string())?;

        let mut logs = String::with_capacity(6 * 1024 * 1024);
        for i in 0..75_000_u32 {
            let _ = writeln!(
                logs,
                "{{\"id\":{i},\"nivel\":\"INFO\",\"modulo\":\"bhg_nucleo\",\"bytes\":{},\"ok\":true}}",
                (i * 37) % 65_536
            );
        }
        fs::write(dir.join("eventos.jsonl"), &logs).map_err(|e| e.to_string())?;
        fs::write(
            dir.join("textura_ruido.bin"),
            generar_ruido(0x1234_5678_9ABC_DEF0, 2 * 1024 * 1024),
        )
        .map_err(|e| e.to_string())?;

        let (bytes, huella) = huella_directorio(&dir)?;
        mapa.insert(
            TipoCorpus::Mixto,
            CorpusGenerado {
                ruta: dir,
                bytes_originales: bytes,
                huella_blake3: huella,
            },
        );
    }

    // 2. Corpus incompresible (~12 MiB): simula vídeos/imágenes/archivos ya comprimidos
    {
        let dir = base_temp.join("corpus_incompresible");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

        let mut video = vec![
            0x00, 0x00, 0x00, 0x18, b'f', b't', b'y', b'p', b'm', b'p', b'4', b'2',
        ];
        video.extend(generar_ruido(0xCAFE_BABE_1122_3344, 8 * 1024 * 1024));
        fs::write(dir.join("clip_simulado.mp4"), &video).map_err(|e| e.to_string())?;

        let mut imagen = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F'];
        imagen.extend(generar_ruido(0xDEAD_BEEF_5566_7788, 4 * 1024 * 1024));
        fs::write(dir.join("foto_simulada.jpg"), &imagen).map_err(|e| e.to_string())?;

        let (bytes, huella) = huella_directorio(&dir)?;
        mapa.insert(
            TipoCorpus::Incompresible,
            CorpusGenerado {
                ruta: dir,
                bytes_originales: bytes,
                huella_blake3: huella,
            },
        );
    }

    // 3. Corpus de muchos archivos pequeños (~4 MiB repartidos en 800 archivos)
    {
        let dir = base_temp.join("corpus_pequenos");
        for carpeta in 0..16_u32 {
            let sub = dir.join(format!("modulo_{carpeta:02}"));
            fs::create_dir_all(&sub).map_err(|e| e.to_string())?;
            for archivo in 0..50_u32 {
                let mut contenido = String::with_capacity(5120);
                for linea in 0..70_u32 {
                    let _ = writeln!(
                        contenido,
                        "clave_{carpeta}_{archivo}_{linea} = \"valor_determinista_{}\";",
                        (carpeta * 131 + archivo * 17 + linea) % 997
                    );
                }
                fs::write(sub.join(format!("fichero_{archivo:03}.toml")), contenido)
                    .map_err(|e| e.to_string())?;
            }
        }

        let (bytes, huella) = huella_directorio(&dir)?;
        mapa.insert(
            TipoCorpus::MuchosPequenos,
            CorpusGenerado {
                ruta: dir,
                bytes_originales: bytes,
                huella_blake3: huella,
            },
        );
    }

    // 4. Corpus de texto grande con alta variabilidad (~16 MiB)
    {
        let dir = base_temp.join("corpus_texto");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

        let mut documento = String::with_capacity(16 * 1024 * 1024);
        for i in 0..180_000_u32 {
            let _ = writeln!(
                documento,
                "2026-12-13T18:{:02}:{:02}Z [hilo-{:02}] proceso_bloque={} estado=OK checksum={:08x} latencia_us={}",
                (i / 60) % 60,
                i % 60,
                i % 16,
                i,
                i.wrapping_mul(2_654_435_761),
                (i * 19) % 4096
            );
        }
        fs::write(dir.join("registro_extenso.log"), &documento).map_err(|e| e.to_string())?;

        let (bytes, huella) = huella_directorio(&dir)?;
        mapa.insert(
            TipoCorpus::TextoGrande,
            CorpusGenerado {
                ruta: dir,
                bytes_originales: bytes,
                huella_blake3: huella,
            },
        );
    }

    Ok(mapa)
}

/// Calcula la mediana de un vector no vacío de muestras.
fn mediana(mut valores: Vec<f64>) -> f64 {
    valores.sort_by(f64::total_cmp);
    let mitad = valores.len() / 2;
    if valores.len() % 2 == 1 {
        valores[mitad]
    } else {
        f64::midpoint(valores[mitad - 1], valores[mitad])
    }
}

/// Convierte bytes y duración en segundos a MiB/s.
#[allow(clippy::cast_precision_loss)]
fn mib_por_seg(bytes: u64, segundos: f64) -> f64 {
    if segundos <= 0.000_001 {
        return 0.0;
    }
    (bytes as f64) / (1024.0 * 1024.0) / segundos
}

/// Ejecuta un escenario `repeticiones` veces, valida integridad bit a bit y devuelve la mediana.
fn evaluar_escenario(
    motor: MotorBhg,
    cancelacion: &ControlCancelacion,
    escenario: &Escenario,
    corpus: &CorpusGenerado,
    dir_trabajo: &Path,
    repeticiones: usize,
) -> Result<Medicion, String> {
    let ruta_archivo = dir_trabajo.join(format!("{}.bhg", escenario.id));
    let dir_extraccion = dir_trabajo.join(format!("extr_{}", escenario.id));

    let mut velocidades_comp = Vec::with_capacity(repeticiones);
    let mut velocidades_extr = Vec::with_capacity(repeticiones);
    let mut bytes_comprimidos = 0_u64;

    for intento in 0..repeticiones {
        let _ = fs::remove_file(&ruta_archivo);
        let _ = fs::remove_dir_all(&dir_extraccion);

        let opciones_comp = OpcionesCompresion {
            perfil: escenario.perfil,
            hilos: None,
            contrasena: escenario.contrasena.map(str::to_string),
            ..OpcionesCompresion::default()
        };

        let inicio_comp = Instant::now();
        let resumen_comp = motor
            .comprimir(
                &[corpus.ruta.as_path()],
                &ruta_archivo,
                Some(FormatoArchivo::Bhg),
                &opciones_comp,
                &ObservadorVacio,
                cancelacion,
            )
            .map_err(|e| format!("Fallo comprimiendo {}: {e}", escenario.id))?;
        let seg_comp = inicio_comp.elapsed().as_secs_f64();
        bytes_comprimidos = resumen_comp.bytes_salida;
        velocidades_comp.push(mib_por_seg(corpus.bytes_originales, seg_comp));

        let opciones_extr = OpcionesExtraccion {
            sobrescritura: PoliticaSobrescritura::Sobrescribir,
            contrasena: escenario.contrasena.map(str::to_string),
            ..OpcionesExtraccion::default()
        };

        let inicio_extr = Instant::now();
        motor
            .extraer(
                &ruta_archivo,
                &dir_extraccion,
                &opciones_extr,
                &ObservadorVacio,
                cancelacion,
            )
            .map_err(|e| format!("Fallo extrayendo {}: {e}", escenario.id))?;
        let seg_extr = inicio_extr.elapsed().as_secs_f64();
        velocidades_extr.push(mib_por_seg(corpus.bytes_originales, seg_extr));

        // En la última repetición verificamos integridad bit a bit contra el corpus original
        if intento + 1 == repeticiones {
            let nombre_raiz = corpus
                .ruta
                .file_name()
                .ok_or_else(|| "Nombre de carpeta corpus inválido".to_string())?;
            let extraido_raiz = dir_extraccion.join(nombre_raiz);
            let (bytes_extr, huella_extr) = huella_directorio(&extraido_raiz)?;
            if bytes_extr != corpus.bytes_originales || huella_extr != corpus.huella_blake3 {
                return Err(format!(
                    "CORRUPCIÓN DETECTADA en {}: bytes {} != {} o huella {} != {}",
                    escenario.id,
                    bytes_extr,
                    corpus.bytes_originales,
                    huella_extr,
                    corpus.huella_blake3
                ));
            }
        }
    }

    let _ = fs::remove_file(&ruta_archivo);
    let _ = fs::remove_dir_all(&dir_extraccion);

    Ok(Medicion {
        id: escenario.id.to_string(),
        bytes_originales: corpus.bytes_originales,
        bytes_comprimidos,
        comp_mib_s: mediana(velocidades_comp),
        extr_mib_s: mediana(velocidades_extr),
    })
}

/// Carga la línea base desde un archivo TSV versionado.
fn cargar_linea_base(ruta: &Path) -> Result<BTreeMap<String, Medicion>, String> {
    let contenido =
        fs::read_to_string(ruta).map_err(|e| format!("No se pudo leer {}: {e}", ruta.display()))?;
    let mut mapa = BTreeMap::new();

    for (num_linea, linea) in contenido.lines().enumerate() {
        let limpia = linea.trim();
        if limpia.is_empty() || limpia.starts_with('#') || limpia.starts_with("id\t") {
            continue;
        }
        let cols: Vec<&str> = limpia.split('\t').collect();
        if cols.len() != 5 {
            return Err(format!(
                "Formato inválido en {} línea {}",
                ruta.display(),
                num_linea + 1
            ));
        }
        let medicion = Medicion {
            id: cols[0].to_string(),
            bytes_originales: cols[1]
                .parse()
                .map_err(|_| format!("bytes_originales inválido en línea {}", num_linea + 1))?,
            bytes_comprimidos: cols[2]
                .parse()
                .map_err(|_| format!("bytes_comprimidos inválido en línea {}", num_linea + 1))?,
            comp_mib_s: cols[3]
                .parse()
                .map_err(|_| format!("comp_mib_s inválido en línea {}", num_linea + 1))?,
            extr_mib_s: cols[4]
                .parse()
                .map_err(|_| format!("extr_mib_s inválido en línea {}", num_linea + 1))?,
        };
        mapa.insert(medicion.id.clone(), medicion);
    }

    Ok(mapa)
}

/// Guarda las mediciones actuales como nueva línea base en formato TSV legible.
fn guardar_linea_base(ruta: &Path, mediciones: &[Medicion]) -> Result<(), String> {
    if let Some(padre) = ruta.parent()
        && !padre.as_os_str().is_empty()
    {
        fs::create_dir_all(padre).map_err(|e| e.to_string())?;
    }

    let mut salida = String::from(
        "# Línea base oficial del juez de rendimiento de bhG\n\
         # Generado con: cargo run --release -p bhg_nucleo --example juez_bhg -- --actualizar-base\n\
         id\tbytes_originales\tbytes_comprimidos\tcomp_mib_s\textr_mib_s\n",
    );

    for m in mediciones {
        let _ = writeln!(
            salida,
            "{}\t{}\t{}\t{:.2}\t{:.2}",
            m.id, m.bytes_originales, m.bytes_comprimidos, m.comp_mib_s, m.extr_mib_s
        );
    }

    fs::write(ruta, salida).map_err(|e| format!("Error escribiendo {}: {e}", ruta.display()))
}

/// Calcula variación porcentual `(actual - base) / base * 100`.
fn delta_pct(actual: f64, base: f64) -> f64 {
    if base.abs() <= 0.000_001 {
        return 0.0;
    }
    ((actual - base) / base) * 100.0
}

#[allow(clippy::cast_precision_loss, clippy::too_many_lines)]
fn main() -> ExitCode {
    let cfg = match parsear_argumentos() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Error en argumentos: {e}");
            return ExitCode::from(2);
        }
    };

    let base_temp = env::temp_dir().join(format!("bhg_juez_{}", std::process::id()));
    let _ = fs::remove_dir_all(&base_temp);
    if let Err(e) = fs::create_dir_all(&base_temp) {
        eprintln!("No se pudo crear el directorio temporal: {e}");
        return ExitCode::from(1);
    }

    println!(
        "========================================================================================================="
    );
    println!(
        "  Juez de rendimiento, compresión e integridad de bhG (repeticiones={}, mediana)",
        cfg.repeticiones
    );
    println!(
        "========================================================================================================="
    );

    let corpus_mapa = match preparar_todos_los_corpus(&base_temp) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("Error generando corpus determinista: {e}");
            let _ = fs::remove_dir_all(&base_temp);
            return ExitCode::from(1);
        }
    };

    let motor = MotorBhg::nuevo();
    let cancelacion = ControlCancelacion::nuevo();

    // Calentamiento breve del pool de hilos y cachés del sistema (resultado descartado)
    let calentamiento = Escenario {
        id: "_calentamiento",
        corpus: TipoCorpus::Mixto,
        perfil: PerfilCompresion::Equilibrado,
        contrasena: None,
    };
    if let Err(e) = evaluar_escenario(
        motor,
        &cancelacion,
        &calentamiento,
        &corpus_mapa[&TipoCorpus::Mixto],
        &base_temp,
        1,
    ) {
        eprintln!("Error en calentamiento: {e}");
        let _ = fs::remove_dir_all(&base_temp);
        return ExitCode::from(1);
    }

    let escenarios = [
        Escenario {
            id: "rapido_mixto",
            corpus: TipoCorpus::Mixto,
            perfil: PerfilCompresion::Rapido,
            contrasena: None,
        },
        Escenario {
            id: "equilibrado_mixto",
            corpus: TipoCorpus::Mixto,
            perfil: PerfilCompresion::Equilibrado,
            contrasena: None,
        },
        Escenario {
            id: "ultra_mixto",
            corpus: TipoCorpus::Mixto,
            perfil: PerfilCompresion::Ultra,
            contrasena: None,
        },
        Escenario {
            id: "cifrado_mixto",
            corpus: TipoCorpus::Mixto,
            perfil: PerfilCompresion::Equilibrado,
            contrasena: Some("clave-juez-bhg-2026"),
        },
        Escenario {
            id: "rapido_incompresible",
            corpus: TipoCorpus::Incompresible,
            perfil: PerfilCompresion::Rapido,
            contrasena: None,
        },
        Escenario {
            id: "equilibrado_incompresible",
            corpus: TipoCorpus::Incompresible,
            perfil: PerfilCompresion::Equilibrado,
            contrasena: None,
        },
        Escenario {
            id: "rapido_pequenos",
            corpus: TipoCorpus::MuchosPequenos,
            perfil: PerfilCompresion::Rapido,
            contrasena: None,
        },
        Escenario {
            id: "equilibrado_pequenos",
            corpus: TipoCorpus::MuchosPequenos,
            perfil: PerfilCompresion::Equilibrado,
            contrasena: None,
        },
        Escenario {
            id: "equilibrado_texto",
            corpus: TipoCorpus::TextoGrande,
            perfil: PerfilCompresion::Equilibrado,
            contrasena: None,
        },
    ];

    let mut mediciones = Vec::with_capacity(escenarios.len());
    for esc in &escenarios {
        let corpus = &corpus_mapa[&esc.corpus];
        match evaluar_escenario(
            motor,
            &cancelacion,
            esc,
            corpus,
            &base_temp,
            cfg.repeticiones,
        ) {
            Ok(med) => mediciones.push(med),
            Err(e) => {
                eprintln!("\n[VETO DE INTEGRIDAD] {e}");
                let _ = fs::remove_dir_all(&base_temp);
                return ExitCode::from(1);
            }
        }
    }

    let _ = fs::remove_dir_all(&base_temp);

    if cfg.actualizar_base {
        if let Err(e) = guardar_linea_base(&cfg.ruta_base, &mediciones) {
            eprintln!("Error guardando línea base: {e}");
            return ExitCode::from(1);
        }
        println!(
            "{:<26} {:<13} {:>10} {:>8} {:>13} {:>13}",
            "ESCENARIO", "CORPUS", "TAMAÑO", "AHORRO", "COMP (MiB/s)", "EXTR (MiB/s)"
        );
        println!("{}", "-".repeat(90));
        for (esc, m) in escenarios.iter().zip(&mediciones) {
            let mib_comp = (m.bytes_comprimidos as f64) / (1024.0 * 1024.0);
            let ahorro = (1.0 - (m.bytes_comprimidos as f64 / m.bytes_originales as f64)) * 100.0;
            println!(
                "{:<26} {:<13} {:>7.2} MiB {:>7.1}% {:>13.1} {:>13.1}",
                m.id,
                esc.corpus.clave(),
                mib_comp,
                ahorro,
                m.comp_mib_s,
                m.extr_mib_s
            );
        }
        println!(
            "\nIntegridad BLAKE3 verificada en los {} escenarios. Línea base guardada en: {}",
            mediciones.len(),
            cfg.ruta_base.display()
        );
        return ExitCode::SUCCESS;
    }

    let linea_base = match cargar_linea_base(&cfg.ruta_base) {
        Ok(b) => b,
        Err(e) => {
            eprintln!(
                "No se encontró una línea base válida ({e}).\n\
                 Ejecuta primero con --actualizar-base para crearla."
            );
            return ExitCode::from(1);
        }
    };

    println!(
        "{:<26} {:>10} {:>9} {:>12} {:>9} {:>12} {:>9}  ESTADO",
        "ESCENARIO", "TAMAÑO", "Δ TAM", "COMP MiB/s", "Δ COMP", "EXTR MiB/s", "Δ EXTR"
    );
    println!("{}", "-".repeat(105));

    let mut regresiones = 0_usize;
    let mut suma_indice = 0.0_f64;
    let mut comparados = 0_usize;

    for m in &mediciones {
        let mib_comp = (m.bytes_comprimidos as f64) / (1024.0 * 1024.0);
        if let Some(base) = linea_base.get(&m.id) {
            let d_tam = delta_pct(m.bytes_comprimidos as f64, base.bytes_comprimidos as f64);
            let d_comp = delta_pct(m.comp_mib_s, base.comp_mib_s);
            let d_extr = delta_pct(m.extr_mib_s, base.extr_mib_s);

            let falla_tam = d_tam > cfg.tolerancia_tamano_pct;
            let falla_comp = d_comp < -cfg.tolerancia_velocidad_pct;
            let falla_extr = d_extr < -cfg.tolerancia_velocidad_pct;

            let estado = if falla_tam || falla_comp || falla_extr {
                regresiones += 1;
                "REGRESIÓN"
            } else if d_tam < -0.5 || d_comp > 5.0 || d_extr > 5.0 {
                "MEJORA"
            } else {
                "OK"
            };

            // Índice compuesto por escenario: 100 = igual que base (>100 mejor, <100 peor)
            let factor_tam = (base.bytes_comprimidos as f64) / (m.bytes_comprimidos.max(1) as f64);
            let factor_comp = m.comp_mib_s / base.comp_mib_s.max(0.01);
            let factor_extr = m.extr_mib_s / base.extr_mib_s.max(0.01);
            let indice_escenario =
                100.0 * (0.30 * factor_tam + 0.40 * factor_comp + 0.30 * factor_extr);
            suma_indice += indice_escenario;
            comparados += 1;

            println!(
                "{:<26} {:>7.2} MiB {:>+8.2}% {:>12.1} {:>+8.1}% {:>12.1} {:>+8.1}%  {}",
                m.id, mib_comp, d_tam, m.comp_mib_s, d_comp, m.extr_mib_s, d_extr, estado
            );
        } else {
            println!(
                "{:<26} {:>7.2} MiB {:>9} {:>12.1} {:>9} {:>12.1} {:>9}  NUEVO",
                m.id, mib_comp, "-", m.comp_mib_s, "-", m.extr_mib_s, "-"
            );
        }
    }

    let indice_global = if comparados > 0 {
        suma_indice / (comparados as f64)
    } else {
        100.0
    };

    println!("{}", "-".repeat(105));
    println!(
        "Integridad BLAKE3: 100% OK | Índice global frente a línea base: {indice_global:.2} (100.00 = base) | Regresiones: {regresiones}"
    );

    if (regresiones > 0 || indice_global < 97.0) && !cfg.sin_fallo {
        println!(
            "VEREDICTO DEL JUEZ: RECHAZADO (regresiones={regresiones}, índice={indice_global:.2})"
        );
        ExitCode::from(1)
    } else if indice_global >= 102.0 {
        println!("VEREDICTO DEL JUEZ: MEJORA CLARA");
        ExitCode::SUCCESS
    } else {
        println!("VEREDICTO DEL JUEZ: APROBADO");
        ExitCode::SUCCESS
    }
}
