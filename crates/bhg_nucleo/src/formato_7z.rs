//! Soporte completo para el formato estándar **7-Zip** (`.7z`) en Rust puro
//! mediante `sevenz-rust2`.
//!
//! Incluye compresión, listado, verificación de integridad, extracción segura
//! con protección anti *Zip Slip* / *Zip Bomb*, extracción selectiva y soporte
//! de contraseña al abrir archivos `.7z` cifrados.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::Path;
use std::time::Instant;

use sevenz_rust2::{ArchiveEntry, ArchiveReader, ArchiveWriter, Password};
use walkdir::WalkDir;

use crate::error::{ErrorBhg, ResultadoBhg};
use crate::opciones::{OpcionesCompresion, OpcionesExtraccion, PoliticaSobrescritura};
use crate::progreso::{ControlCancelacion, EtapaOperacion, ObservadorProgreso, ProgresoOperacion};
use crate::rasgos::{
    Archivador, EntradaArchivo, Extractor, Inspector, ResumenOperacion, TipoEntrada,
};
use crate::seguridad::{ControladorLimites, resolver_ruta_destino};
use crate::utilidades::{
    GuardiaSalidaParcial, LectorControlado, NotificadorThrottled, coincide_filtro_entrada,
    debe_excluirse, es_mismo_archivo_destino, resolver_destino_canonico,
};

/// Motor de compresión y extracción para archivos estándar `.7z`.
#[derive(Debug, Clone, Copy, Default)]
pub struct FormatoSieteZ;

impl FormatoSieteZ {
    /// Crea una nueva instancia del motor `.7z`.
    #[must_use]
    pub const fn nuevo() -> Self {
        Self
    }
}

impl Archivador for FormatoSieteZ {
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
                "la creación de .7z cifrados aún no está habilitada; usa .bhg para cifrado fuerte Argon2id + XChaCha20-Poly1305".to_owned(),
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
        let mut entradas = recolectar_rutas_7z(origenes, destino_canonico.as_deref(), cancelacion)?;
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

        let mut escritor = ArchiveWriter::create(destino)
            .map_err(|e| ErrorBhg::Compresion(format!("no se pudo crear el archivo .7z: {e}")))?;
        let mut guardia = GuardiaSalidaParcial::nuevo(destino.to_path_buf());
        let mut notificador = NotificadorThrottled::nuevo(observador);

        let mut bytes_procesados: u64 = 0;
        let mut entradas_procesadas: u64 = 0;

        for (ruta_disco, ruta_logica, _tamano, es_dir) in entradas {
            if cancelacion.esta_cancelado() {
                return Err(ErrorBhg::OperacionCancelada);
            }

            let entry = ArchiveEntry::from_path(&ruta_disco, ruta_logica.clone());
            if es_dir {
                escritor
                    .push_archive_entry::<File>(entry, None)
                    .map_err(|e| {
                        ErrorBhg::Compresion(format!(
                            "error añadiendo directorio '{ruta_logica}' a .7z: {e}"
                        ))
                    })?;
            } else {
                let archivo = File::open(&ruta_disco)?;
                let lector = LectorControlado::nuevo(
                    archivo,
                    cancelacion,
                    &mut notificador,
                    EtapaOperacion::Comprimiendo,
                    &mut bytes_procesados,
                    Some(bytes_totales),
                    entradas_procesadas,
                    Some(archivos_totales),
                    ruta_logica.clone(),
                );
                if let Err(e) = escritor.push_archive_entry(entry, Some(lector)) {
                    if cancelacion.esta_cancelado() {
                        return Err(ErrorBhg::OperacionCancelada);
                    }
                    return Err(ErrorBhg::Compresion(format!(
                        "error comprimiendo '{ruta_logica}' en .7z: {e}"
                    )));
                }
            }

            entradas_procesadas += 1;
        }

        escritor
            .finish()
            .map_err(|e| ErrorBhg::Compresion(format!("error finalizando archivo .7z: {e}")))?;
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

impl Inspector for FormatoSieteZ {
    fn listar(&self, origen: &Path, contrasena: Option<&str>) -> ResultadoBhg<Vec<EntradaArchivo>> {
        let pass = contrasena.map_or_else(Password::empty, Password::from);
        let lector = ArchiveReader::open(origen, pass).map_err(|e| {
            ErrorBhg::ArchivoCorrupto(format!("no se pudo abrir el archivo .7z: {e}"))
        })?;

        let entradas = lector
            .archive()
            .files
            .iter()
            .map(|f| EntradaArchivo {
                ruta: f.name().replace('\\', "/"),
                tipo: if f.is_directory() {
                    TipoEntrada::Directorio
                } else {
                    TipoEntrada::Archivo
                },
                tamano_original: f.size(),
                tamano_comprimido: None,
                cifrado: contrasena.is_some(),
                permisos_unix: None,
                huella_blake3: None,
            })
            .collect();

        Ok(entradas)
    }

    fn verificar(
        &self,
        origen: &Path,
        contrasena: Option<&str>,
        observador: &dyn ObservadorProgreso,
        cancelacion: &ControlCancelacion,
    ) -> ResultadoBhg<ResumenOperacion> {
        let inicio = Instant::now();
        let bytes_entrada = fs::metadata(origen)?.len();
        let pass = contrasena.map_or_else(Password::empty, Password::from);
        let mut lector = ArchiveReader::open(origen, pass).map_err(|e| {
            ErrorBhg::ArchivoCorrupto(format!("no se pudo abrir el archivo .7z: {e}"))
        })?;

        let archivos_totales = u64::try_from(lector.archive().files.len()).unwrap_or(u64::MAX);
        let mut bytes_salida: u64 = 0;
        let mut entradas_procesadas: u64 = 0;
        let mut error_capturado: Option<ErrorBhg> = None;
        let mut buffer = vec![0u8; 64 * 1024];

        let resultado = lector.for_each_entries(|entry, reader| {
            if cancelacion.esta_cancelado() {
                error_capturado = Some(ErrorBhg::OperacionCancelada);
                return Ok(false);
            }

            let nombre = entry.name().replace('\\', "/");
            if !entry.is_directory() {
                loop {
                    if cancelacion.esta_cancelado() {
                        error_capturado = Some(ErrorBhg::OperacionCancelada);
                        return Ok(false);
                    }
                    let leidos = match reader.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(n) => n,
                        Err(e) => {
                            error_capturado = Some(ErrorBhg::IntegridadInvalida {
                                entrada: nombre.clone(),
                                detalle: format!("error verificando entrada .7z: {e}"),
                            });
                            return Ok(false);
                        }
                    };
                    bytes_salida = bytes_salida.saturating_add(u64::try_from(leidos).unwrap_or(0));
                }
            }

            entradas_procesadas += 1;
            observador.actualizar(&ProgresoOperacion {
                etapa: EtapaOperacion::Verificando,
                bytes_procesados: bytes_salida,
                bytes_totales: None,
                archivos_procesados: entradas_procesadas,
                archivos_totales: Some(archivos_totales),
                archivo_actual: Some(nombre),
            });

            Ok(true)
        });

        if let Some(err) = error_capturado {
            return Err(err);
        }
        resultado.map_err(|e| ErrorBhg::ArchivoCorrupto(format!("error verificando .7z: {e}")))?;

        Ok(ResumenOperacion {
            entradas_procesadas,
            bytes_entrada,
            bytes_salida,
            duracion: inicio.elapsed(),
        })
    }
}

impl Extractor for FormatoSieteZ {
    #[allow(clippy::too_many_lines)]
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

        let bytes_entrada = fs::metadata(origen)?.len();
        let pass = opciones
            .contrasena
            .as_deref()
            .map_or_else(Password::empty, Password::from);
        let mut lector = ArchiveReader::open(origen, pass).map_err(|e| {
            ErrorBhg::ArchivoCorrupto(format!("no se pudo abrir el archivo .7z: {e}"))
        })?;

        let filtro: Option<HashSet<&str>> = opciones
            .filtro_entradas
            .as_ref()
            .map(|lista| lista.iter().map(String::as_str).collect());

        let archivos_totales = u64::try_from(lector.archive().files.len()).unwrap_or(u64::MAX);
        let mut controlador = ControladorLimites::nuevo(opciones.limites);
        controlador.registrar_comprimidos(bytes_entrada);
        let mut notificador = NotificadorThrottled::nuevo(observador);

        let mut bytes_salida: u64 = 0;
        let mut entradas_procesadas: u64 = 0;
        let mut error_capturado: Option<ErrorBhg> = None;
        let mut buffer = vec![0u8; 256 * 1024];

        let resultado = lector.for_each_entries(|entry, reader| {
            if cancelacion.esta_cancelado() {
                error_capturado = Some(ErrorBhg::OperacionCancelada);
                return Ok(false);
            }

            let nombre = entry.name().replace('\\', "/");
            if let Some(ref set) = filtro
                && !coincide_filtro_entrada(&nombre, set)
            {
                return Ok(true);
            }

            let ruta_destino = match resolver_ruta_destino(destino, &nombre, &opciones.limites) {
                Ok(r) => r,
                Err(e) => {
                    error_capturado = Some(e);
                    return Ok(false);
                }
            };

            if entry.is_directory() {
                if let Err(e) = fs::create_dir_all(&ruta_destino) {
                    error_capturado = Some(ErrorBhg::EntradaSalida(e));
                    return Ok(false);
                }
            } else {
                if ruta_destino.exists() {
                    match opciones.sobrescritura {
                        PoliticaSobrescritura::Error => {
                            error_capturado = Some(ErrorBhg::ArchivoYaExiste(ruta_destino));
                            return Ok(false);
                        }
                        PoliticaSobrescritura::Omitir => {
                            entradas_procesadas += 1;
                            return Ok(true);
                        }
                        PoliticaSobrescritura::Sobrescribir => {}
                    }
                }

                if let Some(padre) = ruta_destino.parent()
                    && let Err(e) = fs::create_dir_all(padre)
                {
                    error_capturado = Some(ErrorBhg::EntradaSalida(e));
                    return Ok(false);
                }

                let archivo_out = match File::create(&ruta_destino) {
                    Ok(f) => f,
                    Err(e) => {
                        error_capturado = Some(ErrorBhg::EntradaSalida(e));
                        return Ok(false);
                    }
                };
                let mut salida = BufWriter::new(archivo_out);
                controlador.iniciar_entrada();

                loop {
                    if cancelacion.esta_cancelado() {
                        error_capturado = Some(ErrorBhg::OperacionCancelada);
                        return Ok(false);
                    }
                    let leidos = match reader.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(n) => n,
                        Err(e) => {
                            error_capturado = Some(ErrorBhg::Descompresion(format!(
                                "error extrayendo '{nombre}' de .7z: {e}"
                            )));
                            return Ok(false);
                        }
                    };
                    let leidos_u64 = u64::try_from(leidos).unwrap_or(0);
                    if let Err(e) = controlador.registrar_extraidos(leidos_u64) {
                        error_capturado = Some(e);
                        return Ok(false);
                    }
                    if let Err(e) = salida.write_all(&buffer[..leidos]) {
                        error_capturado = Some(ErrorBhg::EntradaSalida(e));
                        return Ok(false);
                    }
                    bytes_salida = bytes_salida.saturating_add(leidos_u64);
                    notificador.actualizar_si_toca(&ProgresoOperacion {
                        etapa: EtapaOperacion::Extrayendo,
                        bytes_procesados: bytes_salida,
                        bytes_totales: None,
                        archivos_procesados: entradas_procesadas,
                        archivos_totales: Some(archivos_totales),
                        archivo_actual: Some(nombre.clone()),
                    });
                }
                if let Err(e) = salida.flush() {
                    error_capturado = Some(ErrorBhg::EntradaSalida(e));
                    return Ok(false);
                }
            }

            entradas_procesadas += 1;

            Ok(true)
        });

        if let Some(err) = error_capturado {
            return Err(err);
        }
        resultado.map_err(|e| ErrorBhg::Descompresion(format!("error extrayendo .7z: {e}")))?;

        Ok(ResumenOperacion {
            entradas_procesadas,
            bytes_entrada,
            bytes_salida,
            duracion: inicio.elapsed(),
        })
    }
}

/// Recolecta las rutas a empaquetar en `.7z`.
fn recolectar_rutas_7z(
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
        let ruta =
            std::env::temp_dir().join(format!("bhg_7z_{}_{}_{}", std::process::id(), etiqueta, id));
        let _ = fs::remove_dir_all(&ruta);
        fs::create_dir_all(&ruta).expect("crear temporal");
        ruta
    }

    #[test]
    fn roundtrip_7z_listar_verificar_y_extraer() {
        let base = dir_temp("roundtrip");
        let origen = base.join("datos");
        fs::create_dir_all(origen.join("nivel")).expect("crear sub");

        let texto = "Prueba completa de 7-Zip en Rust puro para bhG. ".repeat(100);
        fs::write(origen.join("doc.txt"), &texto).expect("escribir doc");
        fs::write(origen.join("nivel/hoja.txt"), "contenido hoja").expect("escribir hoja");

        let archivo_7z = base.join("paquete.7z");
        let motor = FormatoSieteZ::nuevo();
        let cancelacion = ControlCancelacion::nuevo();

        motor
            .comprimir(
                &[origen.as_path()],
                &archivo_7z,
                &OpcionesCompresion::default(),
                &ObservadorVacio,
                &cancelacion,
            )
            .expect("compresión 7z exitosa");

        let listado = motor.listar(&archivo_7z, None).expect("listado 7z");
        assert!(listado.iter().any(|e| e.ruta == "datos/doc.txt"));
        assert!(listado.iter().any(|e| e.ruta == "datos/nivel/hoja.txt"));

        motor
            .verificar(&archivo_7z, None, &ObservadorVacio, &cancelacion)
            .expect("verificación 7z");

        let salida = base.join("extraido");
        motor
            .extraer(
                &archivo_7z,
                &salida,
                &OpcionesExtraccion::default(),
                &ObservadorVacio,
                &cancelacion,
            )
            .expect("extracción 7z");

        assert_eq!(
            fs::read_to_string(salida.join("datos/doc.txt")).expect("leer doc"),
            texto
        );
        assert_eq!(
            fs::read_to_string(salida.join("datos/nivel/hoja.txt")).expect("leer hoja"),
            "contenido hoja"
        );

        let _ = fs::remove_dir_all(&base);
    }
}
