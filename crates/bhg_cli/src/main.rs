//! Punto de entrada de la interfaz de línea de comandos (`bhg`).
//!
//! Ofrece acceso rápido, seguro y elegante desde terminal a todas las
//! capacidades del motor [`bhg_nucleo`].

mod barra;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use bhg_nucleo::{
    ControlCancelacion, FormatoArchivo, MotorBhg, NOMBRE_APLICACION, OpcionesCompresion,
    OpcionesExtraccion, PerfilCompresion, PoliticaSobrescritura, ResultadoBhg, TipoEntrada,
    VERSION_APLICACION,
};
use clap::{CommandFactory, Parser, Subcommand, ValueEnum};
use clap_complete::{Shell, generate};

use crate::barra::{ObservadorCli, formatear_bytes, formatear_velocidad};

/// Texto legal de avisos de terceros incrustado en el binario para garantizar
/// el cumplimiento íntegro de las licencias MIT y Apache-2.0.
const AVISOS_TERCEROS: &str = include_str!("../../../AVISOS_TERCEROS.md");

/// Instrucciones rápidas y ejemplos de uso mostrados en `bhg` y `bhg --help`.
const INSTRUCCIONES_CLI: &str = "\
EJEMPLOS DE USO:
  bhg comprimir carpeta/ -o copia.bhg                Comprimir en formato propio .bhg (atajo: bhg c)
  bhg c a.txt b.pdf -o pack.zip -p ultra             Comprimir en .zip usando el atajo corto 'c'
  bhg comprimir secretos/ -o boveda.bhg -c \"clave\"   Cifrar datos y nombres (Argon2id + XChaCha20)
  bhg listar copia.bhg                               Ver el contenido sin extraer (atajo: bhg l)
  bhg probar copia.bhg                               Verificar integridad BLAKE3 / CRC (atajo: bhg t)
  bhg extraer copia.bhg -d salida/                   Extraer todo autodetectando formato (atajo: bhg x)
  bhg x copia.bhg -d salida/ --solo ruta.txt         Extraer solo un archivo concreto en O(1)
  bhg autocompletado powershell                      Generar autocompletado para PowerShell/Bash/Zsh/Fish

ATAJOS CORTOS Y EQUIVALENCIAS EN INGLÉS:
  c / compress, x / extract, l / list, t / test, i / info, lic / license, comp / completions

FORMATOS SOPORTADOS:
  .bhg (propio de alto rendimiento), .zip, .tar.zst, .tar.gz, .tar.xz, .7z

AYUDA DETALLADA POR COMANDO:
  bhg <comando> --help";

/// Compresor y descompresor de archivos multiplataforma desarrollado por buenhijoGames.
#[derive(Debug, Parser)]
#[command(
    name = "bhg",
    version = VERSION_APLICACION,
    about = "bhG — Compresor y descompresor multiplataforma de alto rendimiento (buenhijoGames)",
    long_about = None,
    arg_required_else_help = true,
    after_help = INSTRUCCIONES_CLI
)]
struct Cli {
    /// Subcomando a ejecutar.
    #[command(subcommand)]
    comando: Comando,
}

/// Perfil de compresión seleccionable desde la línea de comandos.
#[derive(Debug, Clone, Copy, ValueEnum)]
enum PerfilCli {
    /// Prioriza la velocidad máxima.
    #[value(aliases = ["fast", "quick", "r"])]
    Rapido,
    /// Equilibrio óptimo entre velocidad y compresión (recomendado).
    #[value(aliases = ["balanced", "normal", "default", "e"])]
    Equilibrado,
    /// Prioriza la máxima reducción de tamaño.
    #[value(aliases = ["max", "best", "u"])]
    Ultra,
}

impl From<PerfilCli> for PerfilCompresion {
    fn from(valor: PerfilCli) -> Self {
        match valor {
            PerfilCli::Rapido => Self::Rapido,
            PerfilCli::Equilibrado => Self::Equilibrado,
            PerfilCli::Ultra => Self::Ultra,
        }
    }
}

/// Formato explícito seleccionable desde la línea de comandos.
#[derive(Debug, Clone, Copy, ValueEnum)]
enum FormatoCli {
    /// Formato propio de alto rendimiento (`.bhg`).
    Bhg,
    /// Formato estándar ZIP (`.zip`).
    Zip,
    /// Contenedor TAR comprimido con Gzip (`.tar.gz`).
    #[value(aliases = ["targz", "tgz", "tar.gz"])]
    TarGz,
    /// Contenedor TAR comprimido con Zstandard (`.tar.zst`).
    #[value(aliases = ["tarzst", "tzst", "tar.zst"])]
    TarZst,
    /// Contenedor TAR comprimido con XZ/LZMA2 (`.tar.xz`).
    #[value(aliases = ["tarxz", "txz", "tar.xz"])]
    TarXz,
    /// Formato estándar 7-Zip (`.7z`).
    #[value(name = "7z", alias = "sevenz")]
    SieteZ,
}

impl From<FormatoCli> for FormatoArchivo {
    fn from(valor: FormatoCli) -> Self {
        match valor {
            FormatoCli::Bhg => Self::Bhg,
            FormatoCli::Zip => Self::Zip,
            FormatoCli::TarGz => Self::TarGz,
            FormatoCli::TarZst => Self::TarZst,
            FormatoCli::TarXz => Self::TarXz,
            FormatoCli::SieteZ => Self::SieteZ,
        }
    }
}

/// Política de sobrescritura en terminal.
#[derive(Debug, Clone, Copy, ValueEnum)]
enum SobrescrituraCli {
    /// Detiene la extracción si el archivo ya existe (por defecto).
    #[value(aliases = ["abort", "fail"])]
    Error,
    /// Sobrescribe archivos existentes.
    #[value(aliases = ["overwrite", "replace", "always"])]
    Sobrescribir,
    /// Conserva archivos existentes y omite los duplicados.
    #[value(aliases = ["skip", "keep", "ignore"])]
    Omitir,
}

impl From<SobrescrituraCli> for PoliticaSobrescritura {
    fn from(valor: SobrescrituraCli) -> Self {
        match valor {
            SobrescrituraCli::Error => Self::Error,
            SobrescrituraCli::Sobrescribir => Self::Sobrescribir,
            SobrescrituraCli::Omitir => Self::Omitir,
        }
    }
}

/// Intérprete de comandos para el que se genera el script de autocompletado.
#[derive(Debug, Clone, Copy, ValueEnum)]
enum InterpreteCli {
    /// Windows PowerShell / PowerShell 7+.
    #[value(alias = "pwsh")]
    Powershell,
    /// GNU Bash.
    Bash,
    /// Zsh.
    Zsh,
    /// Fish.
    Fish,
}

impl From<InterpreteCli> for Shell {
    fn from(valor: InterpreteCli) -> Self {
        match valor {
            InterpreteCli::Powershell => Self::PowerShell,
            InterpreteCli::Bash => Self::Bash,
            InterpreteCli::Zsh => Self::Zsh,
            InterpreteCli::Fish => Self::Fish,
        }
    }
}

/// Subcomandos disponibles en `bhg`.
#[derive(Debug, Subcommand)]
enum Comando {
    /// Comprime uno o más archivos o carpetas en un paquete.
    #[command(
        visible_alias = "c",
        aliases = ["compress", "pack"],
        after_help = "EJEMPLOS:\n  bhg comprimir docs/ -o docs.bhg\n  bhg c foto.png notas.txt -o pack.zip -p rapido\n  bhg comprimir privado/ -o caja.bhg -c \"mi-contraseña\""
    )]
    Comprimir {
        /// Rutas de archivos o directorios de origen.
        #[arg(required = true)]
        origenes: Vec<PathBuf>,

        /// Ruta del archivo comprimido de salida (ej. `copia.bhg`, `datos.zip`).
        #[arg(short = 'o', long = "salida", alias = "output")]
        salida: PathBuf,

        /// Perfil de compresión a emplear.
        #[arg(short = 'p', long = "perfil", alias = "profile", value_enum, default_value_t = PerfilCli::Equilibrado)]
        perfil: PerfilCli,

        /// Fuerza el formato de salida en lugar de deducirlo por la extensión.
        #[arg(short = 'f', long = "formato", alias = "format", value_enum)]
        formato: Option<FormatoCli>,

        /// Número de hilos a emplear (por defecto, todos los núcleos disponibles).
        #[arg(short = 'j', long = "hilos", aliases = ["threads", "jobs"])]
        hilos: Option<usize>,

        /// Contraseña para cifrar el archivo (Argon2id + XChaCha20-Poly1305 en `.bhg`).
        #[arg(short = 'c', long = "contrasena", aliases = ["password", "pass", "contraseña"])]
        contrasena: Option<String>,

        /// Patrones a excluir (repetible: ej. `-x target -x node_modules -x "*.tmp"`).
        #[arg(short = 'x', long = "excluir", alias = "exclude")]
        excluir: Vec<String>,
    },

    /// Extrae un archivo comprimido detectando su formato automáticamente.
    #[command(
        visible_alias = "x",
        aliases = ["extract", "unpack", "e"],
        after_help = "EJEMPLOS:\n  bhg extraer docs.bhg -d ./destino\n  bhg x respaldo.zip -d ./out -s sobrescribir\n  bhg x docs.bhg -d ./out --solo docs/leeme.md"
    )]
    Extraer {
        /// Ruta del archivo comprimido a extraer.
        archivo: PathBuf,

        /// Directorio de destino (por defecto, el directorio actual).
        #[arg(short = 'd', long = "destino", aliases = ["dest", "destination", "output-dir", "out"], default_value = ".")]
        destino: PathBuf,

        /// Política al encontrar archivos que ya existen en el destino.
        #[arg(short = 's', long = "sobrescribir", alias = "overwrite", value_enum, default_value_t = SobrescrituraCli::Error)]
        sobrescribir: SobrescrituraCli,

        /// Contraseña si el archivo está cifrado.
        #[arg(short = 'c', long = "contrasena", aliases = ["password", "pass", "contraseña"])]
        contrasena: Option<String>,

        /// Extrae únicamente las rutas internas indicadas (extracción selectiva).
        #[arg(long = "solo", aliases = ["only", "filter"])]
        solo: Vec<String>,
    },

    /// Lista el contenido de un archivo comprimido sin extraerlo.
    #[command(visible_alias = "l", aliases = ["list", "ls"])]
    Listar {
        /// Ruta del archivo comprimido a inspeccionar.
        archivo: PathBuf,

        /// Contraseña si el índice del archivo está cifrado.
        #[arg(short = 'c', long = "contrasena", aliases = ["password", "pass", "contraseña"])]
        contrasena: Option<String>,
    },

    /// Verifica la integridad completa de un archivo sin escribir en disco.
    #[command(visible_alias = "t", aliases = ["test", "verify", "check", "p"])]
    Probar {
        /// Ruta del archivo comprimido a verificar.
        archivo: PathBuf,

        /// Contraseña si el archivo está cifrado.
        #[arg(short = 'c', long = "contrasena", aliases = ["password", "pass", "contraseña"])]
        contrasena: Option<String>,
    },

    /// Muestra información resumida del archivo (formato, ahorro, entradas y cifrado).
    #[command(visible_alias = "i", alias = "stat")]
    Info {
        /// Ruta del archivo comprimido a analizar.
        archivo: PathBuf,

        /// Contraseña si el índice del archivo está cifrado.
        #[arg(short = 'c', long = "contrasena", aliases = ["password", "pass", "contraseña"])]
        contrasena: Option<String>,
    },

    /// Muestra la licencia de bhG y los avisos legales de componentes de terceros.
    #[command(visible_alias = "lic", aliases = ["license", "licenses", "licencias"])]
    Licencia,

    /// Genera el script de autocompletado para PowerShell, Bash, Zsh o Fish.
    #[command(visible_alias = "comp", aliases = ["completions", "completion", "autocomplete"])]
    Autocompletado {
        /// Intérprete de comandos objetivo.
        #[arg(value_enum)]
        interprete: InterpreteCli,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let cancelacion = ControlCancelacion::nuevo();

    // Configurar manejador de Ctrl+C para cancelación cooperativa limpia.
    let cancelacion_ctrlc = cancelacion.clone();
    let _ = ctrlc::set_handler(move || {
        cancelacion_ctrlc.cancelar();
    });

    match ejecutar(cli.comando, &cancelacion) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("Error: {err}");
            ExitCode::FAILURE
        }
    }
}

/// Ejecuta el subcomando elegido devolviendo un resultado tipado de `bhg_nucleo`.
#[allow(clippy::too_many_lines)]
fn ejecutar(comando: Comando, cancelacion: &ControlCancelacion) -> ResultadoBhg<()> {
    let motor = MotorBhg::nuevo();

    match comando {
        Comando::Comprimir {
            origenes,
            salida,
            perfil,
            formato,
            hilos,
            contrasena,
            excluir,
        } => {
            let rutas_origen: Vec<&Path> = origenes.iter().map(PathBuf::as_path).collect();
            let opciones = OpcionesCompresion {
                perfil: perfil.into(),
                hilos,
                contrasena,
                preservar_metadatos: true,
                patrones_exclusion: excluir,
            };

            let observador = ObservadorCli::nuevo();
            let res = motor.comprimir(
                &rutas_origen,
                &salida,
                formato.map(Into::into),
                &opciones,
                &observador,
                cancelacion,
            );
            observador.finalizar();
            let resumen = res?;

            println!(
                "✔ Comprimido correctamente en {} ({} entradas)",
                salida.display(),
                resumen.entradas_procesadas
            );
            println!(
                "  Original: {}  →  Comprimido: {}  (ahorro: {:.1}%)",
                formatear_bytes(resumen.bytes_entrada),
                formatear_bytes(resumen.bytes_salida),
                resumen.porcentaje_ahorro()
            );
            println!(
                "  Tiempo: {:.2} s  ({})",
                resumen.duracion.as_secs_f64(),
                formatear_velocidad(resumen.bytes_entrada, resumen.duracion)
            );
        }

        Comando::Extraer {
            archivo,
            destino,
            sobrescribir,
            contrasena,
            solo,
        } => {
            let opciones = OpcionesExtraccion {
                sobrescritura: sobrescribir.into(),
                contrasena,
                filtro_entradas: (!solo.is_empty()).then_some(solo),
                ..OpcionesExtraccion::default()
            };

            let observador = ObservadorCli::nuevo();
            let res = motor.extraer(&archivo, &destino, &opciones, &observador, cancelacion);
            observador.finalizar();
            let (formato, resumen) = res?;

            println!(
                "✔ Extraído ({}) en {} ({} entradas)",
                formato.extension(),
                destino.display(),
                resumen.entradas_procesadas
            );
            println!(
                "  Extraídos: {} en {:.2} s ({})",
                formatear_bytes(resumen.bytes_salida),
                resumen.duracion.as_secs_f64(),
                formatear_velocidad(resumen.bytes_salida, resumen.duracion)
            );
        }

        Comando::Listar {
            archivo,
            contrasena,
        } => {
            let (formato, entradas) = motor.listar(&archivo, contrasena.as_deref())?;
            println!(
                "{NOMBRE_APLICACION} v{VERSION_APLICACION} — Contenido de {} (formato: .{})",
                archivo.display(),
                formato.extension()
            );
            println!("{:<6} {:>12}  {:<4}  RUTA", "TIPO", "TAMAÑO", "CIF");
            println!("{}", "-".repeat(68));

            let mut total_bytes: u64 = 0;
            for entrada in &entradas {
                let tipo_str = match entrada.tipo {
                    TipoEntrada::Archivo => "ARCH",
                    TipoEntrada::Directorio => "DIR",
                    TipoEntrada::EnlaceSimbolico => "LINK",
                };
                let cif_str = if entrada.cifrado { "SÍ" } else { "NO" };
                total_bytes = total_bytes.saturating_add(entrada.tamano_original);
                println!(
                    "{:<6} {:>12}  {:<4}  {}",
                    tipo_str,
                    formatear_bytes(entrada.tamano_original),
                    cif_str,
                    entrada.ruta
                );
            }
            println!("{}", "-".repeat(68));
            println!(
                "Total: {} entradas ({})",
                entradas.len(),
                formatear_bytes(total_bytes)
            );
        }

        Comando::Probar {
            archivo,
            contrasena,
        } => {
            let observador = ObservadorCli::nuevo();
            let res = motor.verificar(&archivo, contrasena.as_deref(), &observador, cancelacion);
            observador.finalizar();
            let (formato, resumen) = res?;

            println!(
                "✔ Integridad verificada sin errores (.{}) — {} entradas ({}) en {:.2} s",
                formato.extension(),
                resumen.entradas_procesadas,
                formatear_bytes(resumen.bytes_salida),
                resumen.duracion.as_secs_f64()
            );
        }

        Comando::Info {
            archivo,
            contrasena,
        } => {
            let tamano_disco = fs::metadata(&archivo)?.len();
            let (formato, entradas) = motor.listar(&archivo, contrasena.as_deref())?;
            let tamano_original: u64 = entradas.iter().map(|e| e.tamano_original).sum();
            let cifrado = entradas.iter().any(|e| e.cifrado);

            #[allow(clippy::cast_precision_loss)]
            let ahorro = if tamano_original == 0 {
                0.0
            } else {
                (1.0 - (tamano_disco as f64) / (tamano_original as f64)) * 100.0
            };

            println!("Información de {}", archivo.display());
            println!("  Formato detectado : .{}", formato.extension());
            println!(
                "  Cifrado           : {}",
                if cifrado { "Sí" } else { "No" }
            );
            println!("  Entradas          : {}", entradas.len());
            println!("  Tamaño original   : {}", formatear_bytes(tamano_original));
            println!("  Tamaño en disco   : {}", formatear_bytes(tamano_disco));
            println!("  Ahorro estimado   : {ahorro:.1}%");
        }

        Comando::Licencia => {
            println!(
                "{NOMBRE_APLICACION} v{VERSION_APLICACION} — Copyright (c) 2026 buenhijoGames"
            );
            println!("Distribuido bajo licencia dual: MIT OR Apache-2.0\n");
            println!("{AVISOS_TERCEROS}");
        }

        Comando::Autocompletado { interprete } => {
            let mut cmd = Cli::command();
            let shell: Shell = interprete.into();
            generate(shell, &mut cmd, "bhg", &mut std::io::stdout());
        }
    }

    Ok(())
}
