//! Soporte completo para archivos estándar **TAR** comprimidos:
//! `.tar.gz` (Gzip), `.tar.zst` (Zstandard) y `.tar.xz` (XZ/LZMA2).
//!
//! Todas las operaciones de extracción aplican validación estricta anti *Zip Slip*,
//! control anti *Zip Bomb*, políticas de sobrescritura y cancelación cooperativa.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;
use std::time::Instant;

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use walkdir::WalkDir;
use xz2::read::XzDecoder;
use xz2::write::XzEncoder;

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
    GuardiaSalidaParcial, LectorControlado, NotificadorThrottled, coincide_filtro_entrada,
    debe_excluirse, es_mismo_archivo_destino, resolver_destino_canonico,
};

/// Códec de compresión aplicado sobre el contenedor TAR.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompresionTar {
    /// Gzip (`.tar.gz` / `.tgz`).
    Gzip,
    /// Zstandard (`.tar.zst` / `.tzst`).
    Zstd,
    /// XZ / LZMA2 (`.tar.xz` / `.txz`).
    Xz,
}

/// Motor de compresión y extracción para contenedores `.tar.gz`, `.tar.zst` y `.tar.xz`.
#[derive(Debug, Clone, Copy)]
pub struct FormatoTar {
    compresion: CompresionTar,
}

impl FormatoTar {
    /// Crea un motor para archivos `.tar.gz`.
    #[must_use]
    pub const fn tar_gz() -> Self {
        Self {
            compresion: CompresionTar::Gzip,
        }
    }

    /// Crea un motor para archivos `.tar.zst`.
    #[must_use]
    pub const fn tar_zst() -> Self {
        Self {
            compresion: CompresionTar::Zstd,
        }
    }

    /// Crea un motor para archivos `.tar.xz`.
    #[must_use]
    pub const fn tar_xz() -> Self {
        Self {
            compresion: CompresionTar::Xz,
        }
    }

    /// Devuelve la compresión configurada.
    #[must_use]
    pub const fn compresion(self) -> CompresionTar {
        self.compresion
    }
}

impl Archivador for FormatoTar {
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
                "el formato TAR estándar no soporta cifrado nativo; usa .bhg para cifrado fuerte"
                    .to_owned(),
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
        let mut entradas =
            recolectar_rutas_tar(origenes, destino_canonico.as_deref(), cancelacion)?;
        if !opciones.patrones_exclusion.is_empty() {
            entradas.retain(|(_, ruta, _, _)| !debe_excluirse(ruta, &opciones.patrones_exclusion));
        }
        let bytes_totales: u64 = entradas.iter().map(|(_, _, tam, _)| *tam).sum();

        if let Some(padre) = destino.parent()
            && !padre.as_os_str().is_empty()
        {
            fs::create_dir_all(padre)?;
        }

        let archivo = File::create(destino)?;
        let mut guardia = GuardiaSalidaParcial::nuevo(destino.to_path_buf());
        let escritor_buf = BufWriter::with_capacity(512 * 1024, archivo);

        let entradas_procesadas = match self.compresion {
            CompresionTar::Gzip => {
                let nivel = match opciones.perfil {
                    PerfilCompresion::Rapido => Compression::fast(),
                    PerfilCompresion::Equilibrado => Compression::default(),
                    PerfilCompresion::Ultra => Compression::best(),
                };
                let encoder = GzEncoder::new(escritor_buf, nivel);
                let (procesadas, enc) =
                    escribir_tar(encoder, &entradas, bytes_totales, observador, cancelacion)?;
                let mut buf = enc.finish()?;
                buf.flush()?;
                procesadas
            }
            CompresionTar::Zstd => {
                let mut encoder =
                    zstd::stream::write::Encoder::new(escritor_buf, opciones.perfil.nivel_zstd())
                        .map_err(|e| ErrorBhg::Compresion(format!("error iniciando Zstd: {e}")))?;
                // Activar compresión multihilo nativa de Zstd si está disponible.
                let num_hilos = opciones
                    .hilos
                    .and_then(|h| u32::try_from(h).ok())
                    .unwrap_or_else(|| {
                        std::thread::available_parallelism()
                            .map_or(1, |p| u32::try_from(p.get()).unwrap_or(1))
                    });
                let _ = encoder.multithread(num_hilos);
                let (procesadas, enc) =
                    escribir_tar(encoder, &entradas, bytes_totales, observador, cancelacion)?;
                let mut buf = enc
                    .finish()
                    .map_err(|e| ErrorBhg::Compresion(format!("error cerrando Zstd: {e}")))?;
                buf.flush()?;
                procesadas
            }
            CompresionTar::Xz => {
                let nivel = match opciones.perfil {
                    PerfilCompresion::Rapido => 1,
                    PerfilCompresion::Equilibrado => 6,
                    PerfilCompresion::Ultra => 9,
                };
                let encoder = XzEncoder::new(escritor_buf, nivel);
                let (procesadas, enc) =
                    escribir_tar(encoder, &entradas, bytes_totales, observador, cancelacion)?;
                let mut buf = enc.finish()?;
                buf.flush()?;
                procesadas
            }
        };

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

impl Inspector for FormatoTar {
    fn listar(
        &self,
        origen: &Path,
        _contrasena: Option<&str>,
    ) -> ResultadoBhg<Vec<EntradaArchivo>> {
        let lector = abrir_lector_descomprimido(origen, self.compresion)?;
        let mut archivo = tar::Archive::new(lector);
        let mut salida = Vec::new();

        for entrada_res in archivo.entries()? {
            let entrada = entrada_res?;
            let ruta = entrada.path()?.to_string_lossy().replace('\\', "/");
            let tipo_tar = entrada.header().entry_type();
            let tipo = if tipo_tar.is_dir() {
                TipoEntrada::Directorio
            } else if tipo_tar.is_symlink() {
                TipoEntrada::EnlaceSimbolico
            } else {
                TipoEntrada::Archivo
            };

            salida.push(EntradaArchivo {
                ruta,
                tipo,
                tamano_original: entrada.size(),
                tamano_comprimido: None,
                cifrado: false,
                permisos_unix: entrada.header().mode().ok(),
                huella_blake3: None,
            });
        }

        Ok(salida)
    }

    fn verificar(
        &self,
        origen: &Path,
        _contrasena: Option<&str>,
        observador: &dyn ObservadorProgreso,
        cancelacion: &ControlCancelacion,
    ) -> ResultadoBhg<ResumenOperacion> {
        let inicio = Instant::now();
        let bytes_entrada = fs::metadata(origen)?.len();
        let lector = abrir_lector_descomprimido(origen, self.compresion)?;
        let mut archivo = tar::Archive::new(lector);

        let mut buffer = vec![0u8; 64 * 1024];
        let mut bytes_salida: u64 = 0;
        let mut entradas_procesadas: u64 = 0;

        for entrada_res in archivo.entries()? {
            if cancelacion.esta_cancelado() {
                return Err(ErrorBhg::OperacionCancelada);
            }
            let mut entrada = entrada_res?;
            let nombre = entrada.path()?.to_string_lossy().replace('\\', "/");

            loop {
                if cancelacion.esta_cancelado() {
                    return Err(ErrorBhg::OperacionCancelada);
                }
                let leidos =
                    entrada
                        .read(&mut buffer)
                        .map_err(|e| ErrorBhg::IntegridadInvalida {
                            entrada: nombre.clone(),
                            detalle: format!("error verificando flujo TAR: {e}"),
                        })?;
                if leidos == 0 {
                    break;
                }
                bytes_salida = bytes_salida.saturating_add(u64::try_from(leidos).unwrap_or(0));
            }

            entradas_procesadas += 1;
            observador.actualizar(&ProgresoOperacion {
                etapa: EtapaOperacion::Verificando,
                bytes_procesados: bytes_salida,
                bytes_totales: None,
                archivos_procesados: entradas_procesadas,
                archivos_totales: None,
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

impl Extractor for FormatoTar {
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

        let bytes_comprimidos = fs::metadata(origen)?.len();
        let lector = abrir_lector_descomprimido(origen, self.compresion)?;
        let mut archivo = tar::Archive::new(lector);

        let filtro: Option<HashSet<&str>> = opciones
            .filtro_entradas
            .as_ref()
            .map(|lista| lista.iter().map(String::as_str).collect());

        let mut controlador = ControladorLimites::nuevo(opciones.limites);
        controlador.registrar_comprimidos(bytes_comprimidos);
        let mut notificador = NotificadorThrottled::nuevo(observador);

        let mut buffer = vec![0u8; 256 * 1024];
        let mut bytes_salida: u64 = 0;
        let mut entradas_procesadas: u64 = 0;

        for entrada_res in archivo.entries()? {
            if cancelacion.esta_cancelado() {
                return Err(ErrorBhg::OperacionCancelada);
            }
            let mut entrada = entrada_res?;
            let nombre = entrada.path()?.to_string_lossy().replace('\\', "/");

            if let Some(ref set) = filtro
                && !coincide_filtro_entrada(&nombre, set)
            {
                continue;
            }

            let ruta_destino = resolver_ruta_destino(destino, &nombre, &opciones.limites)?;
            let tipo = entrada.header().entry_type();

            if tipo.is_dir() {
                fs::create_dir_all(&ruta_destino)?;
            } else if tipo.is_file() {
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
                let mut salida = BufWriter::new(File::create(&ruta_destino)?);
                loop {
                    if cancelacion.esta_cancelado() {
                        return Err(ErrorBhg::OperacionCancelada);
                    }
                    let leidos = entrada.read(&mut buffer)?;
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
                        archivos_totales: None,
                        archivo_actual: Some(nombre.clone()),
                    });
                }
                salida.flush()?;
            }

            entradas_procesadas += 1;
        }

        Ok(ResumenOperacion {
            entradas_procesadas,
            bytes_entrada: bytes_comprimidos,
            bytes_salida,
            duracion: inicio.elapsed(),
        })
    }
}

/// Abre un lector dinámico descomprimido según el algoritmo TAR elegido.
fn abrir_lector_descomprimido(
    origen: &Path,
    compresion: CompresionTar,
) -> ResultadoBhg<Box<dyn Read>> {
    let archivo = BufReader::with_capacity(256 * 1024, File::open(origen)?);
    let lector: Box<dyn Read> = match compresion {
        CompresionTar::Gzip => Box::new(GzDecoder::new(archivo)),
        CompresionTar::Zstd => Box::new(
            zstd::stream::read::Decoder::new(archivo)
                .map_err(|e| ErrorBhg::Descompresion(format!("error abriendo flujo Zstd: {e}")))?,
        ),
        CompresionTar::Xz => Box::new(XzDecoder::new(archivo)),
    };
    Ok(lector)
}

/// Escribe todas las entradas recolectadas dentro de un [`tar::Builder`] con
/// progreso intra-archivo y cancelación instantánea.
fn escribir_tar<W: Write>(
    escritor: W,
    entradas: &[(std::path::PathBuf, String, u64, bool)],
    bytes_totales: u64,
    observador: &dyn ObservadorProgreso,
    cancelacion: &ControlCancelacion,
) -> ResultadoBhg<(u64, W)> {
    let mut builder = tar::Builder::new(escritor);
    let archivos_totales = u64::try_from(entradas.len()).unwrap_or(u64::MAX);
    let mut notificador = NotificadorThrottled::nuevo(observador);
    let mut bytes_procesados: u64 = 0;
    let mut procesadas: u64 = 0;

    for (ruta_disco, ruta_logica, tamano, es_dir) in entradas {
        if cancelacion.esta_cancelado() {
            return Err(ErrorBhg::OperacionCancelada);
        }

        if *es_dir {
            builder.append_dir(ruta_logica, ruta_disco)?;
        } else {
            let archivo = File::open(ruta_disco)?;
            let meta = archivo.metadata()?;
            let mut header = tar::Header::new_gnu();
            header.set_metadata(&meta);
            header.set_size(*tamano);
            header.set_cksum();

            let mut lector = LectorControlado::nuevo(
                archivo,
                cancelacion,
                &mut notificador,
                EtapaOperacion::Comprimiendo,
                &mut bytes_procesados,
                Some(bytes_totales),
                procesadas,
                Some(archivos_totales),
                ruta_logica.clone(),
            );
            if let Err(err) = builder.append_data(&mut header, ruta_logica, &mut lector) {
                if cancelacion.esta_cancelado() {
                    return Err(ErrorBhg::OperacionCancelada);
                }
                return Err(ErrorBhg::EntradaSalida(err));
            }
        }

        procesadas += 1;
    }

    let escritor_final = builder.into_inner()?;
    Ok((procesadas, escritor_final))
}

/// Recolecta las rutas a empaquetar en TAR.
fn recolectar_rutas_tar(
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
            "bhg_tar_{}_{}_{}",
            std::process::id(),
            etiqueta,
            id
        ));
        let _ = fs::remove_dir_all(&ruta);
        fs::create_dir_all(&ruta).expect("crear temporal");
        ruta
    }

    #[test]
    fn roundtrip_tar_gz_zst_y_xz() {
        let variantes = [
            ("gz", FormatoTar::tar_gz()),
            ("zst", FormatoTar::tar_zst()),
            ("xz", FormatoTar::tar_xz()),
        ];

        for (etiqueta, motor) in variantes {
            let base = dir_temp(etiqueta);
            let origen = base.join("paquete");
            fs::create_dir_all(&origen).expect("crear origen");
            let contenido = format!("Datos de prueba para TAR.{etiqueta} en bhG. ").repeat(80);
            fs::write(origen.join("archivo.txt"), &contenido).expect("escribir archivo");

            let destino_tar = base.join(format!("salida.tar.{etiqueta}"));
            let cancelacion = ControlCancelacion::nuevo();

            motor
                .comprimir(
                    &[origen.as_path()],
                    &destino_tar,
                    &OpcionesCompresion {
                        perfil: PerfilCompresion::Rapido,
                        ..OpcionesCompresion::default()
                    },
                    &ObservadorVacio,
                    &cancelacion,
                )
                .expect("compresión TAR exitosa");

            let listado = motor.listar(&destino_tar, None).expect("listado TAR");
            assert!(listado.iter().any(|e| e.ruta == "paquete/archivo.txt"));

            motor
                .verificar(&destino_tar, None, &ObservadorVacio, &cancelacion)
                .expect("verificación TAR");

            let salida = base.join("extraido");
            motor
                .extraer(
                    &destino_tar,
                    &salida,
                    &OpcionesExtraccion::default(),
                    &ObservadorVacio,
                    &cancelacion,
                )
                .expect("extracción TAR");

            assert_eq!(
                fs::read_to_string(salida.join("paquete/archivo.txt")).expect("leer extraído"),
                contenido
            );

            let _ = fs::remove_dir_all(&base);
        }
    }
}
