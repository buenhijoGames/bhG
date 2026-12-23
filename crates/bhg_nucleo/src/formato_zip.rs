//! Soporte completo para archivos estándar **ZIP** (`.zip`).
//!
//! Características implementadas:
//! - Compresión Deflate compatible con todos los sistemas operativos y soporte ZIP64
//!   automático para archivos grandes (>4 GiB).
//! - Descompresión Deflate y Zstandard.
//! - Protección estricta anti *Zip Slip* y anti *Zip Bomb* mediante [`crate::seguridad`].
//! - Extracción selectiva, verificación de integridad CRC32, progreso y cancelación.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;
use std::time::Instant;

use walkdir::WalkDir;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::error::{ErrorBhg, ResultadoBhg};
use crate::opciones::{
    OpcionesCompresion, OpcionesExtraccion, PerfilCompresion, PoliticaSobrescritura,
};
use crate::progreso::{ControlCancelacion, EtapaOperacion, ObservadorProgreso, ProgresoOperacion};
use crate::rasgos::{
    Archivador, EntradaArchivo, Extractor, Inspector, ResumenOperacion, TipoEntrada,
};
use crate::seguridad::{ControladorLimites, resolver_ruta_destino};
use crate::utilidades::{
    GuardiaSalidaParcial, NotificadorThrottled, coincide_filtro_entrada, debe_excluirse,
    es_mismo_archivo_destino, resolver_destino_canonico,
};

/// Indica si una ruta lógica corresponde a un formato habitualmente ya comprimido,
/// donde aplicar Deflate en ZIP desperdicia CPU sin reducir tamaño.
fn es_extension_ya_comprimida(ruta_logica: &str) -> bool {
    let Some(ext) = Path::new(ruta_logica)
        .extension()
        .and_then(std::ffi::OsStr::to_str)
    else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "jpg"
            | "jpeg"
            | "png"
            | "webp"
            | "avif"
            | "heic"
            | "gif"
            | "mp4"
            | "mov"
            | "mkv"
            | "avi"
            | "webm"
            | "mp3"
            | "aac"
            | "ogg"
            | "flac"
            | "opus"
            | "zip"
            | "7z"
            | "rar"
            | "gz"
            | "tgz"
            | "zst"
            | "tzst"
            | "xz"
            | "txz"
            | "bz2"
            | "bhg"
            | "pdf"
            | "woff2"
    )
}

/// Motor de compresión y extracción para el formato estándar `.zip`.
#[derive(Debug, Clone, Copy, Default)]
pub struct FormatoZip;

impl FormatoZip {
    /// Crea una nueva instancia del motor ZIP.
    #[must_use]
    pub const fn nuevo() -> Self {
        Self
    }
}

impl Archivador for FormatoZip {
    #[allow(clippy::too_many_lines)]
    fn comprimir(
        &self,
        origenes: &[&Path],
        destino: &Path,
        opciones: &OpcionesCompresion,
        observador: &dyn ObservadorProgreso,
        cancelacion: &ControlCancelacion,
    ) -> ResultadoBhg<ResumenOperacion> {
        let inicio = Instant::now();

        if origenes.is_empty() {
            return Err(ErrorBhg::ConfiguracionInvalida(
                "debe indicarse al menos una ruta de origen para comprimir".to_owned(),
            ));
        }

        if opciones.contrasena.is_some() {
            return Err(ErrorBhg::FormatoNoSoportado(
                "el cifrado en .zip aún no está habilitado; usa .bhg para cifrado fuerte Argon2id + XChaCha20-Poly1305".to_owned(),
            ));
        }

        observador.actualizar(&ProgresoOperacion {
            etapa: EtapaOperacion::Escaneando,
            bytes_procesados: 0,
            bytes_totales: None,
            archivos_procesados: 0,
            archivos_totales: None,
            archivo_actual: None,
        });

        let destino_canonico = resolver_destino_canonico(destino);
        let mut entradas = recolectar_entradas(origenes, destino_canonico.as_deref(), cancelacion)?;
        if !opciones.patrones_exclusion.is_empty() {
            entradas.retain(|(_, ruta, _, _)| !debe_excluirse(ruta, &opciones.patrones_exclusion));
        }
        let bytes_totales: u64 = entradas.iter().map(|(_, _, tam, _)| *tam).sum();
        let archivos_totales = u64::try_from(entradas.len()).unwrap_or(u64::MAX);

        if let Some(padre) = destino.parent()
            && !padre.as_os_str().is_empty()
        {
            fs::create_dir_all(padre)?;
        }

        let archivo_salida = File::create(destino)?;
        let mut guardia = GuardiaSalidaParcial::nuevo(destino.to_path_buf());
        let mut escritor = ZipWriter::new(BufWriter::with_capacity(512 * 1024, archivo_salida));
        let mut notificador = NotificadorThrottled::nuevo(observador);

        let nivel = match opciones.perfil {
            PerfilCompresion::Rapido => 1,
            PerfilCompresion::Equilibrado => 6,
            PerfilCompresion::Ultra => 9,
        };

        let mut buffer = vec![0u8; 256 * 1024];
        let mut bytes_procesados: u64 = 0;
        let mut entradas_procesadas: u64 = 0;

        for (ruta_disco, ruta_logica, tamano, es_dir) in entradas {
            if cancelacion.esta_cancelado() {
                return Err(ErrorBhg::OperacionCancelada);
            }

            if es_dir {
                let ruta_dir = if ruta_logica.ends_with('/') {
                    ruta_logica.clone()
                } else {
                    format!("{ruta_logica}/")
                };
                let opts =
                    SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
                escritor.add_directory(&ruta_dir, opts).map_err(|e| {
                    ErrorBhg::Compresion(format!("error creando directorio ZIP: {e}"))
                })?;
            } else {
                let opts = if tamano == 0 || es_extension_ya_comprimida(&ruta_logica) {
                    SimpleFileOptions::default()
                        .compression_method(CompressionMethod::Stored)
                        .large_file(tamano >= u64::from(u32::MAX))
                } else {
                    SimpleFileOptions::default()
                        .compression_method(CompressionMethod::Deflated)
                        .compression_level(Some(nivel))
                        .large_file(tamano >= u64::from(u32::MAX))
                };

                escritor.start_file(&ruta_logica, opts).map_err(|e| {
                    ErrorBhg::Compresion(format!("error iniciando archivo ZIP: {e}"))
                })?;

                let mut lector = File::open(&ruta_disco)?;
                loop {
                    if cancelacion.esta_cancelado() {
                        return Err(ErrorBhg::OperacionCancelada);
                    }
                    let leidos = lector.read(&mut buffer)?;
                    if leidos == 0 {
                        break;
                    }
                    escritor.write_all(&buffer[..leidos])?;
                    bytes_procesados =
                        bytes_procesados.saturating_add(u64::try_from(leidos).unwrap_or(0));

                    notificador.actualizar_si_toca(&ProgresoOperacion {
                        etapa: EtapaOperacion::Comprimiendo,
                        bytes_procesados,
                        bytes_totales: Some(bytes_totales),
                        archivos_procesados: entradas_procesadas,
                        archivos_totales: Some(archivos_totales),
                        archivo_actual: Some(ruta_logica.clone()),
                    });
                }
            }

            entradas_procesadas += 1;
        }

        let mut archivo_final = escritor
            .finish()
            .map_err(|e| ErrorBhg::Compresion(format!("error cerrando archivo ZIP: {e}")))?;
        archivo_final.flush()?;
        drop(archivo_final);
        guardia.confirmar();

        let bytes_salida = fs::metadata(destino)?.len();

        Ok(ResumenOperacion {
            entradas_procesadas,
            bytes_entrada: bytes_totales,
            bytes_salida,
            duracion: inicio.elapsed(),
        })
    }
}

impl Inspector for FormatoZip {
    fn listar(
        &self,
        origen: &Path,
        _contrasena: Option<&str>,
    ) -> ResultadoBhg<Vec<EntradaArchivo>> {
        let archivo = BufReader::new(File::open(origen)?);
        let mut zip = ZipArchive::new(archivo)
            .map_err(|e| ErrorBhg::ArchivoCorrupto(format!("no es un archivo ZIP válido: {e}")))?;

        let mut resultado = Vec::with_capacity(zip.len());
        for i in 0..zip.len() {
            let entrada = zip.by_index_raw(i).map_err(|e| {
                ErrorBhg::ArchivoCorrupto(format!("error leyendo entrada ZIP #{i}: {e}"))
            })?;

            let tipo = if entrada.is_dir() {
                TipoEntrada::Directorio
            } else if entrada.is_symlink() {
                TipoEntrada::EnlaceSimbolico
            } else {
                TipoEntrada::Archivo
            };

            let ruta = entrada
                .name()
                .map_err(|e| {
                    ErrorBhg::ArchivoCorrupto(format!("nombre inválido en ZIP #{i}: {e}"))
                })?
                .into_owned();

            resultado.push(EntradaArchivo {
                ruta,
                tipo,
                tamano_original: entrada.size(),
                tamano_comprimido: Some(entrada.compressed_size()),
                cifrado: entrada.encrypted(),
                permisos_unix: entrada.unix_mode(),
                huella_blake3: None,
            });
        }

        Ok(resultado)
    }

    fn verificar(
        &self,
        origen: &Path,
        _contrasena: Option<&str>,
        observador: &dyn ObservadorProgreso,
        cancelacion: &ControlCancelacion,
    ) -> ResultadoBhg<ResumenOperacion> {
        let inicio = Instant::now();
        let archivo = BufReader::new(File::open(origen)?);
        let mut zip = ZipArchive::new(archivo)
            .map_err(|e| ErrorBhg::ArchivoCorrupto(format!("no es un archivo ZIP válido: {e}")))?;

        let total = zip.len();
        let mut buffer = vec![0u8; 64 * 1024];
        let mut bytes_entrada: u64 = 0;
        let mut bytes_salida: u64 = 0;
        let mut entradas_procesadas: u64 = 0;

        for i in 0..total {
            if cancelacion.esta_cancelado() {
                return Err(ErrorBhg::OperacionCancelada);
            }

            let mut entrada = zip.by_index(i).map_err(|e| {
                ErrorBhg::ArchivoCorrupto(format!("error abriendo entrada ZIP #{i}: {e}"))
            })?;
            let nombre = entrada
                .name()
                .map_err(|e| {
                    ErrorBhg::ArchivoCorrupto(format!("nombre inválido en ZIP #{i}: {e}"))
                })?
                .into_owned();
            bytes_entrada = bytes_entrada.saturating_add(entrada.compressed_size());

            if !entrada.is_dir() {
                loop {
                    if cancelacion.esta_cancelado() {
                        return Err(ErrorBhg::OperacionCancelada);
                    }
                    let leidos =
                        entrada
                            .read(&mut buffer)
                            .map_err(|e| ErrorBhg::IntegridadInvalida {
                                entrada: nombre.clone(),
                                detalle: format!("error verificando flujo ZIP/CRC32: {e}"),
                            })?;
                    if leidos == 0 {
                        break;
                    }
                    bytes_salida = bytes_salida.saturating_add(u64::try_from(leidos).unwrap_or(0));
                }
            }

            entradas_procesadas += 1;
            observador.actualizar(&ProgresoOperacion {
                etapa: EtapaOperacion::Verificando,
                bytes_procesados: bytes_salida,
                bytes_totales: None,
                archivos_procesados: entradas_procesadas,
                archivos_totales: Some(u64::try_from(total).unwrap_or(u64::MAX)),
                archivo_actual: Some(nombre),
            });
        }

        Ok(ResumenOperacion {
            entradas_procesadas,
            bytes_entrada,
            bytes_salida,
            duracion: inicio.elapsed(),
        })
    }
}

impl Extractor for FormatoZip {
    fn extraer(
        &self,
        origen: &Path,
        destino: &Path,
        opciones: &OpcionesExtraccion,
        observador: &dyn ObservadorProgreso,
        cancelacion: &ControlCancelacion,
    ) -> ResultadoBhg<ResumenOperacion> {
        let inicio = Instant::now();
        fs::create_dir_all(destino)?;

        let archivo = BufReader::new(File::open(origen)?);
        let mut zip = ZipArchive::new(archivo)
            .map_err(|e| ErrorBhg::ArchivoCorrupto(format!("no es un archivo ZIP válido: {e}")))?;

        let filtro: Option<HashSet<&str>> = opciones
            .filtro_entradas
            .as_ref()
            .map(|lista| lista.iter().map(String::as_str).collect());

        let total = zip.len();
        let mut controlador = ControladorLimites::nuevo(opciones.limites);
        let mut notificador = NotificadorThrottled::nuevo(observador);
        let mut buffer = vec![0u8; 256 * 1024];
        let mut bytes_entrada: u64 = 0;
        let mut bytes_salida: u64 = 0;
        let mut entradas_procesadas: u64 = 0;

        for i in 0..total {
            if cancelacion.esta_cancelado() {
                return Err(ErrorBhg::OperacionCancelada);
            }

            let mut entrada = zip.by_index(i).map_err(|e| {
                ErrorBhg::ArchivoCorrupto(format!("error abriendo entrada ZIP #{i}: {e}"))
            })?;

            let nombre = entrada
                .name()
                .map_err(|e| {
                    ErrorBhg::ArchivoCorrupto(format!("nombre inválido en ZIP #{i}: {e}"))
                })?
                .into_owned();
            if let Some(ref set) = filtro
                && !coincide_filtro_entrada(&nombre, set)
            {
                continue;
            }

            let ruta_destino = resolver_ruta_destino(destino, &nombre, &opciones.limites)?;

            if entrada.is_dir() {
                fs::create_dir_all(&ruta_destino)?;
            } else {
                if ruta_destino.exists() {
                    match opciones.sobrescritura {
                        PoliticaSobrescritura::Error => {
                            return Err(ErrorBhg::ArchivoYaExiste(ruta_destino));
                        }
                        PoliticaSobrescritura::Omitir => {
                            entradas_procesadas += 1;
                            continue;
                        }
                        PoliticaSobrescritura::Sobrescribir => {}
                    }
                }

                if let Some(padre) = ruta_destino.parent() {
                    fs::create_dir_all(padre)?;
                }

                controlador.iniciar_entrada();
                let comp = entrada.compressed_size();
                controlador.registrar_comprimidos(comp);
                bytes_entrada = bytes_entrada.saturating_add(comp);

                let mut salida = BufWriter::new(File::create(&ruta_destino)?);
                loop {
                    if cancelacion.esta_cancelado() {
                        drop(salida);
                        let _ = fs::remove_file(&ruta_destino);
                        return Err(ErrorBhg::OperacionCancelada);
                    }
                    let leidos = entrada.read(&mut buffer).map_err(|e| {
                        ErrorBhg::Descompresion(format!("error extrayendo '{nombre}': {e}"))
                    })?;
                    if leidos == 0 {
                        break;
                    }
                    let leidos_u64 = u64::try_from(leidos).unwrap_or(0);
                    controlador.registrar_extraidos(leidos_u64)?;
                    salida.write_all(&buffer[..leidos])?;
                    bytes_salida = bytes_salida.saturating_add(leidos_u64);

                    notificador.actualizar_si_toca(&ProgresoOperacion {
                        etapa: EtapaOperacion::Extrayendo,
                        bytes_procesados: bytes_salida,
                        bytes_totales: None,
                        archivos_procesados: entradas_procesadas,
                        archivos_totales: Some(u64::try_from(total).unwrap_or(u64::MAX)),
                        archivo_actual: Some(nombre.clone()),
                    });
                }
                salida.flush()?;
            }

            entradas_procesadas += 1;
        }

        Ok(ResumenOperacion {
            entradas_procesadas,
            bytes_entrada,
            bytes_salida,
            duracion: inicio.elapsed(),
        })
    }
}

/// Recolecta las rutas a archivar devolviendo `(ruta_disco, ruta_logica, tamano, es_dir)`.
fn recolectar_entradas(
    origenes: &[&Path],
    destino_canonico: Option<&Path>,
    cancelacion: &ControlCancelacion,
) -> ResultadoBhg<Vec<(std::path::PathBuf, String, u64, bool)>> {
    let mut lista = Vec::new();

    for &origen in origenes {
        if cancelacion.esta_cancelado() {
            return Err(ErrorBhg::OperacionCancelada);
        }
        if es_mismo_archivo_destino(origen, destino_canonico) {
            continue;
        }

        if !origen.exists() {
            return Err(ErrorBhg::EntradaSalida(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("la ruta de origen no existe: {}", origen.display()),
            )));
        }

        let nombre_base = origen.file_name().and_then(|n| n.to_str()).ok_or_else(|| {
            ErrorBhg::ConfiguracionInvalida(format!(
                "no se pudo obtener el nombre base de '{}'",
                origen.display()
            ))
        })?;

        if origen.is_file() {
            let tam = fs::metadata(origen)?.len();
            lista.push((origen.to_path_buf(), nombre_base.to_owned(), tam, false));
        } else if origen.is_dir() {
            for res in WalkDir::new(origen).follow_links(false) {
                if cancelacion.esta_cancelado() {
                    return Err(ErrorBhg::OperacionCancelada);
                }
                let entry = res.map_err(|e| {
                    ErrorBhg::EntradaSalida(std::io::Error::other(format!(
                        "error recorriendo directorio: {e}"
                    )))
                })?;
                let ruta = entry.path();
                if es_mismo_archivo_destino(ruta, destino_canonico) {
                    continue;
                }
                let relativa = ruta.strip_prefix(origen).unwrap_or(ruta);
                let ruta_logica = if relativa.as_os_str().is_empty() {
                    nombre_base.to_owned()
                } else {
                    let texto = relativa.to_str().ok_or_else(|| {
                        ErrorBhg::ConfiguracionInvalida(format!(
                            "ruta no UTF-8: {}",
                            relativa.display()
                        ))
                    })?;
                    format!("{nombre_base}/{}", texto.replace('\\', "/"))
                };

                if entry.file_type().is_dir() {
                    lista.push((ruta.to_path_buf(), ruta_logica, 0, true));
                } else if entry.file_type().is_file() {
                    let tam = fs::symlink_metadata(ruta)?.len();
                    lista.push((ruta.to_path_buf(), ruta_logica, tam, false));
                }
            }
        }
    }

    Ok(lista)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::progreso::ObservadorVacio;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static CONTADOR: AtomicU64 = AtomicU64::new(1);

    fn dir_temp(etiqueta: &str) -> PathBuf {
        let id = CONTADOR.fetch_add(1, Ordering::Relaxed);
        let ruta = std::env::temp_dir().join(format!(
            "bhg_zip_{}_{}_{}",
            std::process::id(),
            etiqueta,
            id
        ));
        let _ = fs::remove_dir_all(&ruta);
        fs::create_dir_all(&ruta).expect("crear temporal");
        ruta
    }

    #[test]
    fn roundtrip_zip_listar_verificar_y_extraccion_selectiva() {
        let base = dir_temp("roundtrip");
        let origen = base.join("carpeta");
        fs::create_dir_all(origen.join("sub")).expect("crear sub");

        let texto = "Prueba de formato estándar ZIP en bhG. ".repeat(120);
        fs::write(origen.join("notas.txt"), &texto).expect("escribir notas");
        fs::write(origen.join("sub/otro.txt"), "segundo archivo").expect("escribir otro");

        let archivo_zip = base.join("salida.zip");
        let motor = FormatoZip::nuevo();
        let cancelacion = ControlCancelacion::nuevo();

        motor
            .comprimir(
                &[origen.as_path()],
                &archivo_zip,
                &OpcionesCompresion::default(),
                &ObservadorVacio,
                &cancelacion,
            )
            .expect("compresión ZIP exitosa");

        let listado = motor.listar(&archivo_zip, None).expect("listado ZIP");
        assert!(listado.iter().any(|e| e.ruta == "carpeta/notas.txt"));
        assert!(listado.iter().any(|e| e.ruta == "carpeta/sub/otro.txt"));

        motor
            .verificar(&archivo_zip, None, &ObservadorVacio, &cancelacion)
            .expect("verificación ZIP");

        let destino = base.join("extraido");
        motor
            .extraer(
                &archivo_zip,
                &destino,
                &OpcionesExtraccion::default(),
                &ObservadorVacio,
                &cancelacion,
            )
            .expect("extracción ZIP");

        assert_eq!(
            fs::read_to_string(destino.join("carpeta/notas.txt")).expect("leer notas"),
            texto
        );

        let destino_sel = base.join("selectivo");
        motor
            .extraer(
                &archivo_zip,
                &destino_sel,
                &OpcionesExtraccion {
                    filtro_entradas: Some(vec!["carpeta/sub/otro.txt".to_owned()]),
                    ..OpcionesExtraccion::default()
                },
                &ObservadorVacio,
                &cancelacion,
            )
            .expect("extracción selectiva ZIP");
        assert!(destino_sel.join("carpeta/sub/otro.txt").exists());
        assert!(!destino_sel.join("carpeta/notas.txt").exists());

        let _ = fs::remove_dir_all(&base);
    }
}
