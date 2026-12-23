//! Implementación completa del formato propio de alto rendimiento `.bhg` (v1.0).
//!
//! Arquitectura **v0.2 en streaming con memoria acotada $O(1)$**:
//! - Compresión y descompresión paralela por lotes con **Zstandard** y **Rayon**.
//! - Sonda rápida (*fast-probe*) para omitir compresión inútil en bloques ya comprimidos
//!   (vídeo, imágenes, binarios de alta entropía), alcanzando velocidad cercana al SSD.
//! - Extracción y verificación en **streaming** (~32–64 MiB de RAM constantes incluso en
//!   paquetes de decenas o cientos de GiB).
//! - Fusión automática de segmentos contiguos para un índice central ultracompacto.
//! - Verificación **BLAKE3** por bloque, por archivo y en el índice, cifrado autenticado
//!   **Argon2id + XChaCha20-Poly1305**, protección anti *Zip Slip* / *Zip Bomb* y limpieza
//!   automática de archivos parciales al cancelar o fallar.

pub mod binario;
pub mod cifrado;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

use rayon::prelude::*;
use walkdir::WalkDir;

use crate::error::{ErrorBhg, ResultadoBhg};
use crate::formato_bhg::binario::{
    AlgoritmoBloque, BANDERA_CIFRADO, BANDERA_INDICE_CIFRADO, BANDERA_METADATOS_UNIX, CabeceraBhg,
    CabeceraBloque, EntradaIndice, IndiceCentral, PieBhg, SegmentoBloque, TAMANO_CABECERA,
    TAMANO_CABECERA_BLOQUE, TAMANO_PIE, VERSION_MAYOR, VERSION_MENOR, tamano_bloque_para_perfil,
};
use crate::formato_bhg::cifrado::{
    ClaveMaestra, ParametrosCifrado, TAMANO_PARAMETROS_CIFRADO, cifrar_aead, construir_aad_bloque,
    construir_aad_indice, descifrar_aead,
};
use crate::opciones::{OpcionesCompresion, OpcionesExtraccion, PoliticaSobrescritura};
use crate::progreso::{ControlCancelacion, EtapaOperacion, ObservadorProgreso, ProgresoOperacion};
use crate::rasgos::{
    Archivador, EntradaArchivo, Extractor, Inspector, ResumenOperacion, TipoEntrada,
};
use crate::seguridad::{ControladorLimites, resolver_ruta_destino, validar_enlace_simbolico};
use crate::utilidades::{
    GuardiaSalidaParcial, NotificadorThrottled, coincide_filtro_entrada, debe_excluirse,
    es_mismo_archivo_destino, resolver_destino_canonico,
};

/// Número de bloques procesados simultáneamente en cada lote paralelo para
/// equilibrar velocidad máxima (hasta 16 hilos) con un consumo constante de ~32–64 MiB de RAM.
const BLOQUES_POR_LOTE_PARALELO: usize = 16;

/// Tamaño máximo (64 KiB) para leer archivos pequeños en lotes paralelos durante la compresión.
const UMBRAL_ARCHIVO_PEQUENO_PARALELO: u64 = 64 * 1024;

/// Número máximo de archivos pequeños leídos simultáneamente en paralelo (<= 4 MiB de RAM).
const LOTE_ARCHIVOS_PEQUENOS: usize = 64;

/// Tamaño mínimo de bloque (256 KiB) a partir del cual se aplica la sonda rápida
/// de incompresibilidad en perfiles `Equilibrado` y `Ultra`.
const UMBRAL_SONDA_INCOMPRESIBLE: usize = 256 * 1024;

/// Tamaño de cada una de las 3 muestras usadas en la sonda rápida de compresibilidad (16 KiB).
const TAMANO_MUESTRA_SONDA: usize = 16 * 1024;

/// Implementación del motor de archivo propio `.bhg` v1.0.
#[derive(Debug, Clone, Copy, Default)]
pub struct FormatoBhg {
    /// Permite sobrescribir el tamaño de bloque objetivo (útil para pruebas o ajustes avanzados).
    tamano_bloque_personalizado: Option<u32>,
    /// Parámetros Argon2id personalizados `(memoria_kib, iteraciones, paralelismo)` para pruebas rápidas.
    argon2_personalizado: Option<(u32, u32, u32)>,
}

impl FormatoBhg {
    /// Crea una nueva instancia estándar del motor `.bhg`.
    #[must_use]
    pub const fn nuevo() -> Self {
        Self {
            tamano_bloque_personalizado: None,
            argon2_personalizado: None,
        }
    }

    /// Crea una instancia con un tamaño de bloque personalizado (útil en pruebas).
    #[must_use]
    pub const fn con_tamano_bloque(tamano_bloque: u32) -> Self {
        Self {
            tamano_bloque_personalizado: Some(tamano_bloque),
            argon2_personalizado: None,
        }
    }

    /// Crea una instancia con tamaño de bloque y costes Argon2id reducidos (solo pruebas).
    #[cfg(test)]
    #[must_use]
    pub const fn para_pruebas_rapidas(tamano_bloque: u32) -> Self {
        Self {
            tamano_bloque_personalizado: Some(tamano_bloque),
            argon2_personalizado: Some((1024, 1, 1)),
        }
    }
}

/// Elemento descubierto en disco durante la fase de escaneo.
struct ElementoEscaneado {
    ruta_disco: PathBuf,
    ruta_logica: String,
    tipo: TipoEntrada,
    tamano: u64,
    permisos_unix: u32,
    modificado_unix_seg: i64,
    objetivo_enlace: String,
}

/// Bloque en bruto preparado para ser comprimido en paralelo.
struct BloquePendiente {
    id_bloque: u64,
    datos: Vec<u8>,
}

/// Bloque ya comprimido y listo para escribirse secuencialmente al archivo `.bhg`.
struct BloqueComprimido {
    cabecera: CabeceraBloque,
    carga_util: Vec<u8>,
}

/// Referencia a un segmento que debe entregarse a una entrada concreta cuando
/// se descomprime su bloque correspondiente en modo streaming.
#[derive(Debug, Clone, Copy)]
struct TareaSegmento {
    idx_entrada: usize,
    orden_segmento: usize,
    seg: SegmentoBloque,
}

/// Tarea directa para extraer un archivo contenido íntegramente en un único bloque.
struct TareaExtraccionDirecta<'a> {
    ruta_destino: PathBuf,
    datos: &'a [u8],
    hash_esperado: [u8; 32],
    ruta_logica: &'a str,
    modificado_unix_seg: i64,
    permisos_unix: u32,
}

/// Restaura la fecha de modificación (`mtime`) y los permisos POSIX (en Unix,
/// enmascarando bits especiales a `0o777` por seguridad) sobre un archivo extraído.
fn aplicar_metadatos_archivo(archivo: &File, modificado_unix_seg: i64, permisos_unix: u32) {
    if modificado_unix_seg > 0
        && let Ok(segs) = u64::try_from(modificado_unix_seg)
    {
        let _ = archivo.set_modified(UNIX_EPOCH + Duration::from_secs(segs));
    }

    #[cfg(unix)]
    if permisos_unix != 0 {
        use std::os::unix::fs::PermissionsExt;
        let modo_seguro = permisos_unix & 0o777;
        let _ = archivo.set_permissions(fs::Permissions::from_mode(modo_seguro));
    }

    #[cfg(not(unix))]
    let _ = permisos_unix;
}

/// Devuelve la extensión en minúsculas de una ruta lógica, o cadena vacía si no tiene.
fn extension_minusculas(ruta: &str) -> String {
    Path::new(ruta)
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .map_or_else(String::new, str::to_ascii_lowercase)
}

/// Devuelve `1` si la extensión suele corresponder a datos ya comprimidos o binarios
/// de alta entropía, y `0` en caso contrario.
fn prioridad_extension_incompresible(ext: &str) -> u8 {
    u8::from(matches!(
        ext,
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
            | "bin"
    ))
}

/// Estado de un archivo abierto temporalmente mientras recibe sus segmentos en streaming.
struct ArchivoEnExtraccion {
    ruta_destino: PathBuf,
    escritor: BufWriter<File>,
    hasher: blake3::Hasher,
    segmentos_recibidos: usize,
    total_segmentos: usize,
    hash_esperado: [u8; 32],
    ruta_logica: String,
    modificado_unix_seg: i64,
    permisos_unix: u32,
}

impl Archivador for FormatoBhg {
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

        // Preparar cifrado autenticado (Argon2id + XChaCha20-Poly1305) si se proporcionó contraseña.
        let contexto_cifrado = if let Some(contrasena) = opciones.contrasena.as_deref() {
            let params = if let Some((mem, iter, par)) = self.argon2_personalizado {
                ParametrosCifrado::generar_con_parametros(mem, iter, par)?
            } else {
                ParametrosCifrado::generar_por_defecto()?
            };
            let clave = params.derivar_clave(contrasena)?;
            Some((params, clave))
        } else {
            None
        };

        // Crear un único ThreadPool si el usuario especificó número de hilos (evita recrearlo en cada lote).
        let pool_hilos = if let Some(num_hilos) = opciones.hilos.filter(|&n| n > 0) {
            Some(
                rayon::ThreadPoolBuilder::new()
                    .num_threads(num_hilos)
                    .build()
                    .map_err(|e| {
                        ErrorBhg::ConfiguracionInvalida(format!(
                            "no se pudo crear el pool de {num_hilos} hilos: {e}"
                        ))
                    })?,
            )
        } else {
            None
        };

        let mut notificador = NotificadorThrottled::nuevo(observador);

        // 1. Escanear todas las rutas de origen (excluyendo el propio archivo destino).
        notificador.forzar(&ProgresoOperacion {
            etapa: EtapaOperacion::Escaneando,
            bytes_procesados: 0,
            bytes_totales: None,
            archivos_procesados: 0,
            archivos_totales: None,
            archivo_actual: None,
        });

        let destino_canonico = resolver_destino_canonico(destino);
        let mut elementos = escanear_origenes(
            origenes,
            destino_canonico.as_deref(),
            opciones.preservar_metadatos,
            &mut notificador,
            cancelacion,
        )?;
        if !opciones.patrones_exclusion.is_empty() {
            elementos.retain(|e| !debe_excluirse(&e.ruta_logica, &opciones.patrones_exclusion));
        }
        // Ordenación sólida inteligente:
        // 1) Directorios y enlaces simbólicos primero (ordenados por ruta).
        // 2) Archivos compresibles agrupados por extensión (minúsculas) y tamaño creciente,
        //    para maximizar la compresión sólida y las rachas paralelas de archivos pequeños.
        // 3) Archivos con extensiones típicamente ya comprimidas/binarias al final, evitando
        //    que contaminen bloques sólidos de texto y facilitando que la sonda los omita.
        elementos.sort_by(|a, b| {
            let grupo = |t: TipoEntrada| match t {
                TipoEntrada::Directorio => 0_u8,
                TipoEntrada::EnlaceSimbolico => 1_u8,
                TipoEntrada::Archivo => 2_u8,
            };
            grupo(a.tipo).cmp(&grupo(b.tipo)).then_with(|| {
                if a.tipo == TipoEntrada::Archivo {
                    let ext_a = extension_minusculas(&a.ruta_logica);
                    let ext_b = extension_minusculas(&b.ruta_logica);
                    prioridad_extension_incompresible(&ext_a)
                        .cmp(&prioridad_extension_incompresible(&ext_b))
                        .then_with(|| ext_a.cmp(&ext_b))
                        .then_with(|| a.tamano.cmp(&b.tamano))
                        .then_with(|| a.ruta_logica.cmp(&b.ruta_logica))
                } else {
                    a.ruta_logica.cmp(&b.ruta_logica)
                }
            })
        });
        let bytes_totales: u64 = elementos.iter().map(|e| e.tamano).sum();
        let archivos_totales = u64::try_from(elementos.len()).unwrap_or(u64::MAX);

        let tamano_bloque = self
            .tamano_bloque_personalizado
            .unwrap_or_else(|| tamano_bloque_para_perfil(opciones.perfil))
            .max(1024);
        let tamano_bloque_usize = usize::try_from(tamano_bloque).unwrap_or(4 * 1024 * 1024);
        let nivel_zstd = opciones.perfil.nivel_zstd();

        // 2. Abrir archivo destino con guardián de limpieza automática en caso de error/cancelación.
        if let Some(padre) = destino.parent()
            && !padre.as_os_str().is_empty()
        {
            fs::create_dir_all(padre)?;
        }
        let archivo_salida = File::create(destino)?;
        let mut guardia_salida = GuardiaSalidaParcial::nuevo(destino.to_path_buf());
        let mut escritor = BufWriter::with_capacity(1024 * 1024, archivo_salida);

        let mut banderas = if opciones.preservar_metadatos {
            BANDERA_METADATOS_UNIX
        } else {
            0
        };
        if contexto_cifrado.is_some() {
            banderas |= BANDERA_CIFRADO | BANDERA_INDICE_CIFRADO;
        }

        let cabecera = CabeceraBhg {
            version_mayor: VERSION_MAYOR,
            version_menor: VERSION_MENOR,
            banderas,
            perfil: opciones.perfil,
            algoritmo_defecto: AlgoritmoBloque::Zstd,
            tamano_bloque_objetivo: tamano_bloque,
        };
        let cabecera_bytes = cabecera.a_bytes();
        escritor.write_all(&cabecera_bytes)?;
        let mut desplazamiento_actual = u64::try_from(TAMANO_CABECERA).unwrap_or(32);

        if let Some((ref params, _)) = contexto_cifrado {
            escritor.write_all(&params.a_bytes())?;
            desplazamiento_actual = desplazamiento_actual
                .saturating_add(u64::try_from(TAMANO_PARAMETROS_CIFRADO).unwrap_or(48));
        }
        let clave_ref = contexto_cifrado.as_ref().map(|(_, clave)| clave);

        // 3. Empaquetar entradas en bloques y comprimir por lotes en paralelo.
        let mut tabla_bloques: Vec<u64> = Vec::new();
        let mut entradas_indice: Vec<EntradaIndice> = Vec::with_capacity(elementos.len());
        let mut lote_bloques: Vec<BloquePendiente> = Vec::with_capacity(BLOQUES_POR_LOTE_PARALELO);

        let mut bloque_actual: Vec<u8> = Vec::with_capacity(tamano_bloque_usize);
        let mut siguiente_id_bloque: u64 = 0;

        let mut bytes_procesados: u64 = 0;
        let mut archivos_procesados: u64 = 0;
        let mut buffer_lectura = vec![0u8; 1024 * 1024];

        let mut idx_elem = 0;
        while idx_elem < elementos.len() {
            if cancelacion.esta_cancelado() {
                return Err(ErrorBhg::OperacionCancelada);
            }

            // Ruta rápida: leer y calcular BLAKE3 en paralelo para rachas de archivos pequeños (<= 64 KiB).
            if elementos[idx_elem].tipo == TipoEntrada::Archivo
                && elementos[idx_elem].tamano > 0
                && elementos[idx_elem].tamano <= UMBRAL_ARCHIVO_PEQUENO_PARALELO
            {
                let mut fin_lote = idx_elem + 1;
                while fin_lote < elementos.len()
                    && (fin_lote - idx_elem) < LOTE_ARCHIVOS_PEQUENOS
                    && elementos[fin_lote].tipo == TipoEntrada::Archivo
                    && elementos[fin_lote].tamano > 0
                    && elementos[fin_lote].tamano <= UMBRAL_ARCHIVO_PEQUENO_PARALELO
                {
                    fin_lote += 1;
                }

                if fin_lote - idx_elem >= 2 {
                    let lote_elems = &elementos[idx_elem..fin_lote];
                    let leer_lote = || -> ResultadoBhg<Vec<(Vec<u8>, [u8; 32])>> {
                        lote_elems
                            .par_iter()
                            .map(|e| {
                                let datos = fs::read(&e.ruta_disco)?;
                                let hash = *blake3::hash(&datos).as_bytes();
                                Ok((datos, hash))
                            })
                            .collect()
                    };

                    let leidos_paralelo = if let Some(ref pool) = pool_hilos {
                        pool.install(leer_lote)?
                    } else {
                        leer_lote()?
                    };

                    for (elem, (datos, hash_archivo)) in lote_elems.iter().zip(leidos_paralelo) {
                        let tamano_leido_archivo = u64::try_from(datos.len()).unwrap_or(0);
                        let mut segmentos: Vec<SegmentoBloque> = Vec::new();
                        let mut pendiente = datos.as_slice();

                        while !pendiente.is_empty() {
                            let espacio_libre =
                                tamano_bloque_usize.saturating_sub(bloque_actual.len());
                            let a_copiar = pendiente.len().min(espacio_libre);

                            let desplazamiento_en_bloque =
                                u32::try_from(bloque_actual.len()).unwrap_or(0);
                            let longitud = u32::try_from(a_copiar).unwrap_or(0);

                            bloque_actual.extend_from_slice(&pendiente[..a_copiar]);
                            anadir_o_fusionar_segmento(
                                &mut segmentos,
                                siguiente_id_bloque,
                                desplazamiento_en_bloque,
                                longitud,
                            );

                            pendiente = &pendiente[a_copiar..];

                            if bloque_actual.len() >= tamano_bloque_usize {
                                let bloque_lleno = std::mem::replace(
                                    &mut bloque_actual,
                                    Vec::with_capacity(tamano_bloque_usize),
                                );
                                lote_bloques.push(BloquePendiente {
                                    id_bloque: siguiente_id_bloque,
                                    datos: bloque_lleno,
                                });
                                siguiente_id_bloque += 1;

                                if lote_bloques.len() >= BLOQUES_POR_LOTE_PARALELO {
                                    volcar_lote_bloques(
                                        &mut lote_bloques,
                                        nivel_zstd,
                                        pool_hilos.as_ref(),
                                        &cabecera_bytes,
                                        clave_ref,
                                        &mut escritor,
                                        &mut desplazamiento_actual,
                                        &mut tabla_bloques,
                                    )?;
                                }
                            }
                        }

                        bytes_procesados = bytes_procesados.saturating_add(tamano_leido_archivo);
                        archivos_procesados += 1;
                        entradas_indice.push(EntradaIndice {
                            ruta: elem.ruta_logica.clone(),
                            tipo: TipoEntrada::Archivo,
                            tamano_original: tamano_leido_archivo,
                            permisos_unix: elem.permisos_unix,
                            modificado_unix_seg: elem.modificado_unix_seg,
                            hash_blake3_archivo: hash_archivo,
                            objetivo_enlace: String::new(),
                            segmentos,
                        });

                        notificador.actualizar_si_toca(&ProgresoOperacion {
                            etapa: EtapaOperacion::Comprimiendo,
                            bytes_procesados,
                            bytes_totales: Some(bytes_totales),
                            archivos_procesados,
                            archivos_totales: Some(archivos_totales),
                            archivo_actual: Some(elem.ruta_logica.clone()),
                        });
                    }

                    idx_elem = fin_lote;
                    continue;
                }
            }

            let elem = &elementos[idx_elem];
            match elem.tipo {
                TipoEntrada::Directorio | TipoEntrada::EnlaceSimbolico => {
                    entradas_indice.push(EntradaIndice {
                        ruta: elem.ruta_logica.clone(),
                        tipo: elem.tipo,
                        tamano_original: 0,
                        permisos_unix: elem.permisos_unix,
                        modificado_unix_seg: elem.modificado_unix_seg,
                        hash_blake3_archivo: [0u8; 32],
                        objetivo_enlace: elem.objetivo_enlace.clone(),
                        segmentos: Vec::new(),
                    });
                }
                TipoEntrada::Archivo => {
                    let mut lector = File::open(&elem.ruta_disco)?;
                    let mut hasher_archivo = blake3::Hasher::new();
                    let mut segmentos: Vec<SegmentoBloque> = Vec::new();
                    let mut tamano_leido_archivo: u64 = 0;

                    loop {
                        if cancelacion.esta_cancelado() {
                            return Err(ErrorBhg::OperacionCancelada);
                        }

                        let leidos = lector.read(&mut buffer_lectura)?;
                        if leidos == 0 {
                            break;
                        }

                        let datos = &buffer_lectura[..leidos];
                        hasher_archivo.update(datos);
                        tamano_leido_archivo =
                            tamano_leido_archivo.saturating_add(u64::try_from(leidos).unwrap_or(0));

                        let mut pendiente = datos;
                        while !pendiente.is_empty() {
                            let espacio_libre =
                                tamano_bloque_usize.saturating_sub(bloque_actual.len());
                            let a_copiar = pendiente.len().min(espacio_libre);

                            let desplazamiento_en_bloque =
                                u32::try_from(bloque_actual.len()).unwrap_or(0);
                            let longitud = u32::try_from(a_copiar).unwrap_or(0);

                            bloque_actual.extend_from_slice(&pendiente[..a_copiar]);
                            anadir_o_fusionar_segmento(
                                &mut segmentos,
                                siguiente_id_bloque,
                                desplazamiento_en_bloque,
                                longitud,
                            );

                            pendiente = &pendiente[a_copiar..];

                            if bloque_actual.len() >= tamano_bloque_usize {
                                let bloque_lleno = std::mem::replace(
                                    &mut bloque_actual,
                                    Vec::with_capacity(tamano_bloque_usize),
                                );
                                lote_bloques.push(BloquePendiente {
                                    id_bloque: siguiente_id_bloque,
                                    datos: bloque_lleno,
                                });
                                siguiente_id_bloque += 1;

                                if lote_bloques.len() >= BLOQUES_POR_LOTE_PARALELO {
                                    volcar_lote_bloques(
                                        &mut lote_bloques,
                                        nivel_zstd,
                                        pool_hilos.as_ref(),
                                        &cabecera_bytes,
                                        clave_ref,
                                        &mut escritor,
                                        &mut desplazamiento_actual,
                                        &mut tabla_bloques,
                                    )?;
                                }
                            }
                        }

                        bytes_procesados =
                            bytes_procesados.saturating_add(u64::try_from(leidos).unwrap_or(0));

                        // Reporte de progreso intra-archivo (~cada 50 ms) para archivos grandes.
                        notificador.actualizar_si_toca(&ProgresoOperacion {
                            etapa: EtapaOperacion::Comprimiendo,
                            bytes_procesados,
                            bytes_totales: Some(bytes_totales),
                            archivos_procesados,
                            archivos_totales: Some(archivos_totales),
                            archivo_actual: Some(elem.ruta_logica.clone()),
                        });
                    }

                    let hash_archivo = *hasher_archivo.finalize().as_bytes();
                    entradas_indice.push(EntradaIndice {
                        ruta: elem.ruta_logica.clone(),
                        tipo: TipoEntrada::Archivo,
                        tamano_original: tamano_leido_archivo,
                        permisos_unix: elem.permisos_unix,
                        modificado_unix_seg: elem.modificado_unix_seg,
                        hash_blake3_archivo: hash_archivo,
                        objetivo_enlace: String::new(),
                        segmentos,
                    });
                }
            }

            archivos_procesados += 1;
            idx_elem += 1;
        }

        // Volcar el último bloque parcial si contiene datos.
        if !bloque_actual.is_empty() {
            lote_bloques.push(BloquePendiente {
                id_bloque: siguiente_id_bloque,
                datos: bloque_actual,
            });
        }

        // Volcar los bloques restantes del lote.
        if !lote_bloques.is_empty() {
            volcar_lote_bloques(
                &mut lote_bloques,
                nivel_zstd,
                pool_hilos.as_ref(),
                &cabecera_bytes,
                clave_ref,
                &mut escritor,
                &mut desplazamiento_actual,
                &mut tabla_bloques,
            )?;
        }

        // 4. Serializar, comprimir (y cifrar si aplica) índice central + pie fijo.
        notificador.forzar(&ProgresoOperacion {
            etapa: EtapaOperacion::Finalizando,
            bytes_procesados: bytes_totales,
            bytes_totales: Some(bytes_totales),
            archivos_procesados,
            archivos_totales: Some(archivos_totales),
            archivo_actual: None,
        });

        let indice = IndiceCentral {
            tabla_bloques,
            entradas: entradas_indice,
        };
        let total_bloques = u64::try_from(indice.tabla_bloques.len()).unwrap_or(0);
        let indice_sin_comprimir = indice.a_bytes()?;
        let indice_comprimido = zstd::bulk::compress(&indice_sin_comprimir, 6)
            .map_err(|e| ErrorBhg::Compresion(format!("error comprimiendo índice central: {e}")))?;

        let (nonce_indice, indice_almacenado) = if let Some(clave) = clave_ref {
            let aad_indice = construir_aad_indice(&cabecera_bytes, total_bloques);
            cifrar_aead(clave, &indice_comprimido, &aad_indice)?
        } else {
            ([0u8; 24], indice_comprimido)
        };

        let offset_indice = desplazamiento_actual;
        escritor.write_all(&indice_almacenado)?;
        desplazamiento_actual = desplazamiento_actual
            .saturating_add(u64::try_from(indice_almacenado.len()).unwrap_or(0));

        let pie = PieBhg {
            offset_indice,
            tamano_indice_almacenado: u64::try_from(indice_almacenado.len()).unwrap_or(0),
            tamano_indice_original: u64::try_from(indice_sin_comprimir.len()).unwrap_or(0),
            total_bloques,
            nonce_indice,
            version_pie: 1,
        };
        escritor.write_all(&pie.a_bytes())?;
        escritor.flush()?;
        drop(escritor);

        // Confirmar el archivo de salida para que el guardián RAII no lo elimine.
        guardia_salida.confirmar();

        let bytes_salida =
            desplazamiento_actual.saturating_add(u64::try_from(TAMANO_PIE).unwrap_or(64));

        Ok(ResumenOperacion {
            entradas_procesadas: archivos_procesados,
            bytes_entrada: bytes_totales,
            bytes_salida,
            duracion: inicio.elapsed(),
        })
    }
}

impl Inspector for FormatoBhg {
    fn listar(&self, origen: &Path, contrasena: Option<&str>) -> ResultadoBhg<Vec<EntradaArchivo>> {
        let mut archivo = BufReader::with_capacity(256 * 1024, File::open(origen)?);
        let (cabecera, _cabecera_bytes, _clave, indice) =
            leer_cabecera_e_indice(&mut archivo, contrasena)?;

        let cifrado = cabecera.esta_cifrado();
        let entradas = indice
            .entradas
            .into_iter()
            .map(|e| EntradaArchivo {
                ruta: e.ruta,
                tipo: e.tipo,
                tamano_original: e.tamano_original,
                tamano_comprimido: None,
                cifrado,
                permisos_unix: (e.permisos_unix != 0).then_some(e.permisos_unix),
                huella_blake3: (e.tipo == TipoEntrada::Archivo)
                    .then(|| bytes_a_hex(&e.hash_blake3_archivo)),
            })
            .collect();

        Ok(entradas)
    }

    #[allow(clippy::too_many_lines)]
    fn verificar(
        &self,
        origen: &Path,
        contrasena: Option<&str>,
        observador: &dyn ObservadorProgreso,
        cancelacion: &ControlCancelacion,
    ) -> ResultadoBhg<ResumenOperacion> {
        let inicio = Instant::now();
        let mut archivo = BufReader::with_capacity(1024 * 1024, File::open(origen)?);
        let (_cabecera, cabecera_bytes, clave, indice) =
            leer_cabecera_e_indice(&mut archivo, contrasena)?;

        let bytes_totales: u64 = indice.entradas.iter().map(|e| e.tamano_original).sum();
        let archivos_totales = u64::try_from(indice.entradas.len()).unwrap_or(u64::MAX);
        let mut notificador = NotificadorThrottled::nuevo(observador);

        // Construir plan ligero de segmentos por bloque para verificar en streaming O(1) RAM.
        let mut plan_bloques: BTreeMap<u64, Vec<TareaSegmento>> = BTreeMap::new();
        let mut entradas_procesadas: u64 = 0;

        for (idx_entrada, entrada) in indice.entradas.iter().enumerate() {
            if entrada.tipo != TipoEntrada::Archivo {
                entradas_procesadas += 1;
                continue;
            }
            if entrada.segmentos.is_empty() {
                // Archivo de 0 bytes: validar su BLAKE3 vacío.
                let hash_vacio = *blake3::hash(b"").as_bytes();
                if hash_vacio != entrada.hash_blake3_archivo {
                    return Err(ErrorBhg::IntegridadInvalida {
                        entrada: entrada.ruta.clone(),
                        detalle: "la huella BLAKE3 del archivo vacío no coincide".to_owned(),
                    });
                }
                entradas_procesadas += 1;
                continue;
            }

            for (orden_segmento, &seg) in entrada.segmentos.iter().enumerate() {
                plan_bloques
                    .entry(seg.id_bloque)
                    .or_default()
                    .push(TareaSegmento {
                        idx_entrada,
                        orden_segmento,
                        seg,
                    });
            }
        }

        // Asegurar también que cualquier bloque existente en tabla_bloques se verifica.
        let total_bloques = u64::try_from(indice.tabla_bloques.len()).unwrap_or(0);
        let ids_vec: Vec<u64> = (0..total_bloques).collect();

        let mut hashers_activos: HashMap<usize, (blake3::Hasher, usize)> = HashMap::new();
        let mut bytes_comprimidos_leidos: u64 = 0;
        let mut bytes_verificados: u64 = 0;

        // Procesar por lotes paralelos acotados (~32 MiB en RAM máximo) y liberar tras cada lote.
        for lote_ids in ids_vec.chunks(BLOQUES_POR_LOTE_PARALELO) {
            if cancelacion.esta_cancelado() {
                return Err(ErrorBhg::OperacionCancelada);
            }

            let mut bloques_crudos = Vec::with_capacity(lote_ids.len());
            for &id_bloque in lote_ids {
                let (cab_bloque, carga_util) = leer_bloque_crudo(&mut archivo, &indice, id_bloque)?;
                bytes_comprimidos_leidos = bytes_comprimidos_leidos
                    .saturating_add(u64::from(cab_bloque.tamano_almacenado));
                bloques_crudos.push((cab_bloque, carga_util));
            }

            let clave_ref = clave.as_ref();
            let descomprimidos: ResultadoBhg<Vec<(u64, Vec<u8>)>> = bloques_crudos
                .into_par_iter()
                .map(|(cab_bloque, carga_util)| {
                    let datos = descomprimir_y_verificar_bloque(
                        &cab_bloque,
                        &carga_util,
                        &cabecera_bytes,
                        clave_ref,
                    )?;
                    Ok((cab_bloque.id_bloque, datos))
                })
                .collect();

            for (id_bloque, datos_bloque) in descomprimidos? {
                if let Some(tareas) = plan_bloques.remove(&id_bloque) {
                    for tarea in tareas {
                        let entrada = &indice.entradas[tarea.idx_entrada];
                        let trozo =
                            extraer_slice_segmento(&datos_bloque, tarea.seg, &entrada.ruta)?;

                        let (hasher, recibidos) = hashers_activos
                            .entry(tarea.idx_entrada)
                            .or_insert_with(|| (blake3::Hasher::new(), 0));
                        hasher.update(trozo);
                        *recibidos += 1;
                        bytes_verificados =
                            bytes_verificados.saturating_add(u64::from(tarea.seg.longitud));

                        if *recibidos == entrada.segmentos.len() {
                            if let Some((h_final, _)) = hashers_activos.remove(&tarea.idx_entrada) {
                                let hash_calculado = *h_final.finalize().as_bytes();
                                if hash_calculado != entrada.hash_blake3_archivo {
                                    return Err(ErrorBhg::IntegridadInvalida {
                                        entrada: entrada.ruta.clone(),
                                        detalle:
                                            "la huella BLAKE3 del archivo no coincide con el índice"
                                                .to_owned(),
                                    });
                                }
                            }
                            entradas_procesadas += 1;
                        }

                        notificador.actualizar_si_toca(&ProgresoOperacion {
                            etapa: EtapaOperacion::Verificando,
                            bytes_procesados: bytes_verificados,
                            bytes_totales: Some(bytes_totales),
                            archivos_procesados: entradas_procesadas,
                            archivos_totales: Some(archivos_totales),
                            archivo_actual: Some(entrada.ruta.clone()),
                        });
                    }
                }
                // `datos_bloque` se libera automáticamente al final de esta iteración.
            }
        }

        notificador.forzar(&ProgresoOperacion {
            etapa: EtapaOperacion::Verificando,
            bytes_procesados: bytes_verificados,
            bytes_totales: Some(bytes_totales),
            archivos_procesados: entradas_procesadas,
            archivos_totales: Some(archivos_totales),
            archivo_actual: None,
        });

        Ok(ResumenOperacion {
            entradas_procesadas,
            bytes_entrada: bytes_comprimidos_leidos,
            bytes_salida: bytes_verificados,
            duracion: inicio.elapsed(),
        })
    }
}

impl Extractor for FormatoBhg {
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

        let mut archivo = BufReader::with_capacity(1024 * 1024, File::open(origen)?);
        let (_cabecera, cabecera_bytes, clave, indice) =
            leer_cabecera_e_indice(&mut archivo, opciones.contrasena.as_deref())?;

        // Aplicar filtro de extracción selectiva (soporta archivos y carpetas completas).
        let filtro: Option<HashSet<&str>> = opciones
            .filtro_entradas
            .as_ref()
            .map(|lista| lista.iter().map(String::as_str).collect());

        let seleccionadas: Vec<&EntradaIndice> = indice
            .entradas
            .iter()
            .filter(|e| {
                filtro
                    .as_ref()
                    .is_none_or(|set| coincide_filtro_entrada(&e.ruta, set))
            })
            .collect();

        let bytes_totales: u64 = seleccionadas.iter().map(|e| e.tamano_original).sum();
        let archivos_totales = u64::try_from(seleccionadas.len()).unwrap_or(u64::MAX);
        let mut notificador = NotificadorThrottled::nuevo(observador);
        let mut controlador_limites = ControladorLimites::nuevo(opciones.limites);

        let mut bytes_extraidos: u64 = 0;
        let mut entradas_procesadas: u64 = 0;

        // 1. Validar rutas, crear directorios/archivos vacíos y armar el plan de bloques en streaming.
        let mut plan_bloques: BTreeMap<u64, Vec<TareaSegmento>> = BTreeMap::new();
        let mut rutas_destino_validas: HashMap<usize, PathBuf> = HashMap::new();

        for (idx_sel, entrada) in seleccionadas.iter().enumerate() {
            if cancelacion.esta_cancelado() {
                return Err(ErrorBhg::OperacionCancelada);
            }

            let ruta_destino = resolver_ruta_destino(destino, &entrada.ruta, &opciones.limites)?;

            match entrada.tipo {
                TipoEntrada::Directorio => {
                    fs::create_dir_all(&ruta_destino)?;
                    entradas_procesadas += 1;
                }
                TipoEntrada::EnlaceSimbolico => {
                    let _objetivo = validar_enlace_simbolico(
                        Path::new(&entrada.ruta),
                        &entrada.objetivo_enlace,
                        opciones.enlaces,
                    )?;
                    entradas_procesadas += 1;
                }
                TipoEntrada::Archivo => {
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

                    if entrada.segmentos.is_empty() {
                        if let Some(padre) = ruta_destino.parent() {
                            fs::create_dir_all(padre)?;
                        }
                        let archivo_vacio = File::create(&ruta_destino)?;
                        let hash_vacio = *blake3::hash(b"").as_bytes();
                        if hash_vacio != entrada.hash_blake3_archivo {
                            drop(archivo_vacio);
                            let _ = fs::remove_file(&ruta_destino);
                            return Err(ErrorBhg::IntegridadInvalida {
                                entrada: entrada.ruta.clone(),
                                detalle: "la huella BLAKE3 del archivo vacío no coincide"
                                    .to_owned(),
                            });
                        }
                        aplicar_metadatos_archivo(
                            &archivo_vacio,
                            entrada.modificado_unix_seg,
                            entrada.permisos_unix,
                        );
                        entradas_procesadas += 1;
                    } else {
                        rutas_destino_validas.insert(idx_sel, ruta_destino);
                        for (orden_segmento, &seg) in entrada.segmentos.iter().enumerate() {
                            plan_bloques
                                .entry(seg.id_bloque)
                                .or_default()
                                .push(TareaSegmento {
                                    idx_entrada: idx_sel,
                                    orden_segmento,
                                    seg,
                                });
                        }
                    }
                }
            }
        }

        // 2. Extraer bloques en streaming por lotes paralelos (~32 MiB de RAM constante).
        let ids_vec: Vec<u64> = plan_bloques.keys().copied().collect();
        let mut archivos_activos: HashMap<usize, ArchivoEnExtraccion> = HashMap::new();
        let mut directorios_creados: HashSet<PathBuf> = HashSet::new();
        let mut bytes_comprimidos_totales: u64 = 0;

        for lote_ids in ids_vec.chunks(BLOQUES_POR_LOTE_PARALELO) {
            if cancelacion.esta_cancelado() {
                limpiar_archivos_activos(&mut archivos_activos);
                return Err(ErrorBhg::OperacionCancelada);
            }

            let mut bloques_crudos = Vec::with_capacity(lote_ids.len());
            for &id_bloque in lote_ids {
                let (cab_bloque, carga_util) = leer_bloque_crudo(&mut archivo, &indice, id_bloque)?;
                let len_comp = u64::from(cab_bloque.tamano_almacenado);
                controlador_limites.registrar_comprimidos(len_comp);
                bytes_comprimidos_totales = bytes_comprimidos_totales.saturating_add(len_comp);
                bloques_crudos.push((cab_bloque, carga_util));
            }

            let clave_ref = clave.as_ref();
            let descomprimidos: ResultadoBhg<Vec<(u64, Vec<u8>)>> = bloques_crudos
                .into_par_iter()
                .map(|(cab_bloque, carga_util)| {
                    let datos = descomprimir_y_verificar_bloque(
                        &cab_bloque,
                        &carga_util,
                        &cabecera_bytes,
                        clave_ref,
                    )?;
                    Ok((cab_bloque.id_bloque, datos))
                })
                .collect();

            let lista_descomprimida = match descomprimidos {
                Ok(v) => v,
                Err(e) => {
                    limpiar_archivos_activos(&mut archivos_activos);
                    return Err(e);
                }
            };

            for (id_bloque, datos_bloque) in lista_descomprimida {
                if let Some(tareas) = plan_bloques.remove(&id_bloque) {
                    let mut tareas_un_segmento: Vec<TareaExtraccionDirecta<'_>> = Vec::new();
                    let mut tareas_multi: Vec<TareaSegmento> = Vec::new();

                    for tarea in tareas {
                        let entrada = seleccionadas[tarea.idx_entrada];
                        if entrada.segmentos.len() == 1 {
                            let trozo =
                                extraer_slice_segmento(&datos_bloque, tarea.seg, &entrada.ruta)?;
                            controlador_limites.iniciar_entrada();
                            if let Err(e) = controlador_limites
                                .registrar_extraidos(u64::from(tarea.seg.longitud))
                            {
                                limpiar_archivos_activos(&mut archivos_activos);
                                return Err(e);
                            }
                            let ruta_dest = rutas_destino_validas
                                .remove(&tarea.idx_entrada)
                                .ok_or_else(|| {
                                    ErrorBhg::ArchivoCorrupto(
                                        "ruta destino faltante en extracción streaming".to_owned(),
                                    )
                                })?;
                            if let Some(padre) = ruta_dest.parent()
                                && !padre.as_os_str().is_empty()
                                && directorios_creados.insert(padre.to_path_buf())
                            {
                                fs::create_dir_all(padre)?;
                            }
                            tareas_un_segmento.push(TareaExtraccionDirecta {
                                ruta_destino: ruta_dest,
                                datos: trozo,
                                hash_esperado: entrada.hash_blake3_archivo,
                                ruta_logica: entrada.ruta.as_str(),
                                modificado_unix_seg: entrada.modificado_unix_seg,
                                permisos_unix: entrada.permisos_unix,
                            });
                        } else {
                            tareas_multi.push(tarea);
                        }
                    }

                    // Ruta rápida para archivos contenidos en un solo bloque: verifica BLAKE3
                    // en memoria y escribe en disco sin BufWriter de 512 KiB (en paralelo si hay >= 2).
                    if !tareas_un_segmento.is_empty() {
                        let bytes_lote_directo: u64 = tareas_un_segmento
                            .iter()
                            .map(|t| u64::try_from(t.datos.len()).unwrap_or(0))
                            .sum();
                        let cantidad_directa = u64::try_from(tareas_un_segmento.len()).unwrap_or(0);
                        let ultima_ruta =
                            tareas_un_segmento.last().map(|t| t.ruta_logica.to_owned());

                        let escribir_uno = |t: &TareaExtraccionDirecta<'_>| -> ResultadoBhg<()> {
                            let hash_calculado = *blake3::hash(t.datos).as_bytes();
                            if hash_calculado != t.hash_esperado {
                                return Err(ErrorBhg::IntegridadInvalida {
                                    entrada: t.ruta_logica.to_owned(),
                                    detalle: "la huella BLAKE3 del archivo extraído no coincide"
                                        .to_owned(),
                                });
                            }
                            let mut f = File::create(&t.ruta_destino)?;
                            f.write_all(t.datos)?;
                            aplicar_metadatos_archivo(&f, t.modificado_unix_seg, t.permisos_unix);
                            Ok(())
                        };

                        let resultado_directo: ResultadoBhg<()> = if tareas_un_segmento.len() >= 2 {
                            tareas_un_segmento.par_iter().try_for_each(escribir_uno)
                        } else {
                            tareas_un_segmento.iter().try_for_each(escribir_uno)
                        };

                        if let Err(e) = resultado_directo {
                            limpiar_archivos_activos(&mut archivos_activos);
                            return Err(e);
                        }

                        bytes_extraidos = bytes_extraidos.saturating_add(bytes_lote_directo);
                        entradas_procesadas = entradas_procesadas.saturating_add(cantidad_directa);
                        notificador.actualizar_si_toca(&ProgresoOperacion {
                            etapa: EtapaOperacion::Extrayendo,
                            bytes_procesados: bytes_extraidos,
                            bytes_totales: Some(bytes_totales),
                            archivos_procesados: entradas_procesadas,
                            archivos_totales: Some(archivos_totales),
                            archivo_actual: ultima_ruta,
                        });
                    }

                    for tarea in tareas_multi {
                        let entrada = seleccionadas[tarea.idx_entrada];
                        let trozo =
                            extraer_slice_segmento(&datos_bloque, tarea.seg, &entrada.ruta)?;

                        if tarea.orden_segmento == 0 {
                            controlador_limites.iniciar_entrada();
                        }
                        if let Err(e) =
                            controlador_limites.registrar_extraidos(u64::from(tarea.seg.longitud))
                        {
                            limpiar_archivos_activos(&mut archivos_activos);
                            return Err(e);
                        }

                        let estado_archivo = match archivos_activos.entry(tarea.idx_entrada) {
                            std::collections::hash_map::Entry::Occupied(o) => o.into_mut(),
                            std::collections::hash_map::Entry::Vacant(v) => {
                                let ruta_dest = rutas_destino_validas
                                    .remove(&tarea.idx_entrada)
                                    .ok_or_else(|| {
                                        ErrorBhg::ArchivoCorrupto(
                                            "ruta destino faltante en extracción streaming"
                                                .to_owned(),
                                        )
                                    })?;
                                if let Some(padre) = ruta_dest.parent()
                                    && !padre.as_os_str().is_empty()
                                    && directorios_creados.insert(padre.to_path_buf())
                                {
                                    fs::create_dir_all(padre)?;
                                }
                                let f = File::create(&ruta_dest)?;
                                v.insert(ArchivoEnExtraccion {
                                    ruta_destino: ruta_dest,
                                    escritor: BufWriter::with_capacity(512 * 1024, f),
                                    hasher: blake3::Hasher::new(),
                                    segmentos_recibidos: 0,
                                    total_segmentos: entrada.segmentos.len(),
                                    hash_esperado: entrada.hash_blake3_archivo,
                                    ruta_logica: entrada.ruta.clone(),
                                    modificado_unix_seg: entrada.modificado_unix_seg,
                                    permisos_unix: entrada.permisos_unix,
                                })
                            }
                        };

                        estado_archivo.escritor.write_all(trozo)?;
                        estado_archivo.hasher.update(trozo);
                        estado_archivo.segmentos_recibidos += 1;
                        bytes_extraidos =
                            bytes_extraidos.saturating_add(u64::from(tarea.seg.longitud));

                        if estado_archivo.segmentos_recibidos == estado_archivo.total_segmentos {
                            let mut terminado =
                                archivos_activos.remove(&tarea.idx_entrada).ok_or_else(|| {
                                    ErrorBhg::ArchivoCorrupto(
                                        "estado de archivo perdido al cerrar".to_owned(),
                                    )
                                })?;
                            terminado.escritor.flush()?;
                            let archivo_final = terminado
                                .escritor
                                .into_inner()
                                .map_err(|e| ErrorBhg::EntradaSalida(e.into_error()))?;

                            let hash_calculado = *terminado.hasher.finalize().as_bytes();
                            if hash_calculado != terminado.hash_esperado {
                                drop(archivo_final);
                                let _ = fs::remove_file(&terminado.ruta_destino);
                                limpiar_archivos_activos(&mut archivos_activos);
                                return Err(ErrorBhg::IntegridadInvalida {
                                    entrada: terminado.ruta_logica,
                                    detalle: "la huella BLAKE3 del archivo extraído no coincide"
                                        .to_owned(),
                                });
                            }
                            aplicar_metadatos_archivo(
                                &archivo_final,
                                terminado.modificado_unix_seg,
                                terminado.permisos_unix,
                            );
                            drop(archivo_final);
                            entradas_procesadas += 1;
                        }

                        notificador.actualizar_si_toca(&ProgresoOperacion {
                            etapa: EtapaOperacion::Extrayendo,
                            bytes_procesados: bytes_extraidos,
                            bytes_totales: Some(bytes_totales),
                            archivos_procesados: entradas_procesadas,
                            archivos_totales: Some(archivos_totales),
                            archivo_actual: Some(entrada.ruta.clone()),
                        });
                    }
                }
                // `datos_bloque` (~4 MiB) se libera inmediatamente aquí.
            }
        }

        notificador.forzar(&ProgresoOperacion {
            etapa: EtapaOperacion::Extrayendo,
            bytes_procesados: bytes_extraidos,
            bytes_totales: Some(bytes_totales),
            archivos_procesados: entradas_procesadas,
            archivos_totales: Some(archivos_totales),
            archivo_actual: None,
        });

        Ok(ResumenOperacion {
            entradas_procesadas,
            bytes_entrada: bytes_comprimidos_totales,
            bytes_salida: bytes_extraidos,
            duracion: inicio.elapsed(),
        })
    }
}

/// Cierra y elimina los archivos parcialmente extraídos si la operación se aborta.
fn limpiar_archivos_activos(activos: &mut HashMap<usize, ArchivoEnExtraccion>) {
    for (_, archivo) in activos.drain() {
        let ruta = archivo.ruta_destino;
        drop(archivo.escritor);
        let _ = fs::remove_file(ruta);
    }
}

/// Añade un segmento a la lista o lo fusiona con el último si es contiguo en el
/// mismo `id_bloque`, reduciendo hasta 16× el tamaño del índice central.
fn anadir_o_fusionar_segmento(
    segmentos: &mut Vec<SegmentoBloque>,
    id_bloque: u64,
    desplazamiento_en_bloque: u32,
    longitud: u32,
) {
    if let Some(ultimo) = segmentos.last_mut()
        && ultimo.id_bloque == id_bloque
        && ultimo.desplazamiento_en_bloque.checked_add(ultimo.longitud)
            == Some(desplazamiento_en_bloque)
        && let Some(nueva_long) = ultimo.longitud.checked_add(longitud)
    {
        ultimo.longitud = nueva_long;
        return;
    }

    segmentos.push(SegmentoBloque {
        id_bloque,
        desplazamiento_en_bloque,
        longitud,
    });
}

/// Comprime (y cifra si aplica) un lote de bloques en paralelo usando Rayon
/// y los escribe en orden al disco.
#[allow(clippy::too_many_arguments)]
fn volcar_lote_bloques<W: Write>(
    lote: &mut Vec<BloquePendiente>,
    nivel_zstd: i32,
    pool_hilos: Option<&rayon::ThreadPool>,
    cabecera_bytes: &[u8; TAMANO_CABECERA],
    clave: Option<&ClaveMaestra>,
    escritor: &mut W,
    desplazamiento_actual: &mut u64,
    tabla_bloques: &mut Vec<u64>,
) -> ResultadoBhg<()> {
    let pendientes = std::mem::take(lote);

    let comprimir_todos = || -> ResultadoBhg<Vec<BloqueComprimido>> {
        pendientes
            .into_par_iter()
            .map(|bloque| comprimir_un_bloque(bloque, nivel_zstd, cabecera_bytes, clave))
            .collect()
    };

    let comprimidos = if let Some(pool) = pool_hilos {
        pool.install(comprimir_todos)?
    } else {
        comprimir_todos()?
    };

    for bloque in comprimidos {
        tabla_bloques.push(*desplazamiento_actual);
        escritor.write_all(&bloque.cabecera.a_bytes())?;
        escritor.write_all(&bloque.carga_util)?;

        let bytes_escritos = u64::try_from(TAMANO_CABECERA_BLOQUE)
            .unwrap_or(76)
            .saturating_add(u64::try_from(bloque.carga_util.len()).unwrap_or(0));
        *desplazamiento_actual = desplazamiento_actual.saturating_add(bytes_escritos);
    }

    Ok(())
}

/// Pre-filtro ultrarrápido (sin asignaciones) que estima si una muestra de 4 KiB
/// tiene distribución casi uniforme de bytes (típica de vídeo, imágenes o datos cifrados).
///
/// Devuelve `false` al instante para texto, código, JSON o binarios estructurados,
/// evitando invocar Zstd innecesariamente en la sonda.
fn muestra_parece_alta_entropia(muestra: &[u8]) -> bool {
    let mut conteos = [0u16; 256];
    let mut distintos = 0u16;
    for &b in muestra {
        let c = &mut conteos[usize::from(b)];
        if *c == 0 {
            distintos += 1;
        }
        *c = c.saturating_add(1);
    }
    // En 4 KiB de datos ya comprimidos/aleatorios aparecen prácticamente los 256 valores
    // posibles (normalmente >= 245). En texto/código/JSON raramente superan ~110.
    distintos >= 240
}

/// Comprueba rápidamente con 3 muestras distribuidas (inicio, centro y final, de 16 KiB cada una)
/// si un bloque grande es prácticamente incompresible en toda su extensión (vídeo, imágenes,
/// archivos ya comprimidos).
///
/// Usar un pre-filtro de entropía de 4 KiB + tres puntos evita tanto penalizar bloques
/// compresibles en perfil `Rapido` como descartar bloques mixtos (texto + binario).
fn es_probablemente_incompresible(datos: &[u8]) -> bool {
    if datos.len() < UMBRAL_SONDA_INCOMPRESIBLE {
        return false;
    }

    let max_inicio = datos.len().saturating_sub(TAMANO_MUESTRA_SONDA);
    let posiciones = [
        (datos.len() / 6).min(max_inicio),
        (datos.len() / 2)
            .saturating_sub(TAMANO_MUESTRA_SONDA / 2)
            .min(max_inicio),
        (datos.len().saturating_mul(5) / 6).min(max_inicio),
    ];

    // Pre-filtro en ~2 µs por punto: si cualquiera de los 3 puntos tiene baja entropía,
    // el bloque es claramente compresible y no invocamos Zstd en la sonda.
    for inicio in posiciones {
        if !muestra_parece_alta_entropia(&datos[inicio..inicio + 4096]) {
            return false;
        }
    }

    for inicio in posiciones {
        let muestra = &datos[inicio..inicio + TAMANO_MUESTRA_SONDA];
        let Ok(comp) = zstd::bulk::compress(muestra, 1) else {
            return false;
        };
        // Si alguna de las 3 muestras ahorra al menos un 2%, merece la pena comprimir el bloque.
        if comp.len().saturating_mul(100) < muestra.len().saturating_mul(98) {
            return false;
        }
    }

    true
}

/// Comprime un bloque individual con Zstd de forma adaptativa y, si existe clave,
/// lo cifra con `XChaCha20-Poly1305` vinculado mediante AAD.
fn comprimir_un_bloque(
    bloque: BloquePendiente,
    nivel_zstd: i32,
    cabecera_bytes: &[u8; TAMANO_CABECERA],
    clave: Option<&ClaveMaestra>,
) -> ResultadoBhg<BloqueComprimido> {
    let tamano_original = u32::try_from(bloque.datos.len())
        .map_err(|_| ErrorBhg::Compresion("bloque supera el tamaño máximo u32".to_owned()))?;

    // Calcular hash en claro solo cuando el bloque no va cifrado (en modo cifrado se usa ceros).
    let hash_claro = if clave.is_none() {
        *blake3::hash(&bloque.datos).as_bytes()
    } else {
        [0u8; 32]
    };

    // Sonda rápida multi-punto: evita quemar CPU comprimiendo bloques de vídeo/ruido en cualquier perfil.
    let (algoritmo, carga_clara) = if es_probablemente_incompresible(&bloque.datos) {
        (AlgoritmoBloque::SinCompresion, bloque.datos)
    } else {
        let comprimido = zstd::bulk::compress(&bloque.datos, nivel_zstd).map_err(|e| {
            ErrorBhg::Compresion(format!("error Zstd en bloque {}: {e}", bloque.id_bloque))
        })?;

        // Compresión adaptativa: si Zstd no ahorra espacio, mover los datos originales sin copiar.
        if comprimido.len() < bloque.datos.len() {
            (AlgoritmoBloque::Zstd, comprimido)
        } else {
            (AlgoritmoBloque::SinCompresion, bloque.datos)
        }
    };

    let (nonce_aead, hash_blake3, carga_util) = if let Some(clave_maestra) = clave {
        let aad =
            construir_aad_bloque(cabecera_bytes, bloque.id_bloque, tamano_original, algoritmo);
        let (nonce, cifrado) = cifrar_aead(clave_maestra, &carga_clara, &aad)?;
        (nonce, [0u8; 32], cifrado)
    } else {
        ([0u8; 24], hash_claro, carga_clara)
    };

    let tamano_almacenado = u32::try_from(carga_util.len())
        .map_err(|_| ErrorBhg::Compresion("bloque comprimido supera u32".to_owned()))?;

    let cabecera = CabeceraBloque {
        id_bloque: bloque.id_bloque,
        tamano_original,
        tamano_almacenado,
        algoritmo,
        nonce_aead,
        hash_blake3,
    };

    Ok(BloqueComprimido {
        cabecera,
        carga_util,
    })
}

/// Lee la cabecera fija, parámetros de cifrado opcionales y el índice central desde un `.bhg`.
fn leer_cabecera_e_indice<R: Read + Seek>(
    lector: &mut R,
    contrasena: Option<&str>,
) -> ResultadoBhg<(
    CabeceraBhg,
    [u8; TAMANO_CABECERA],
    Option<ClaveMaestra>,
    IndiceCentral,
)> {
    let tamano_archivo = lector.seek(SeekFrom::End(0))?;
    let minimo = u64::try_from(TAMANO_CABECERA + TAMANO_PIE).unwrap_or(96);
    if tamano_archivo < minimo {
        return Err(ErrorBhg::ArchivoCorrupto(
            "el archivo es demasiado pequeño para ser un .bhg válido".to_owned(),
        ));
    }

    lector.seek(SeekFrom::Start(0))?;
    let mut buf_cab = [0u8; TAMANO_CABECERA];
    lector.read_exact(&mut buf_cab)?;
    let cabecera = CabeceraBhg::desde_bytes(&buf_cab)?;

    let clave = if cabecera.esta_cifrado() {
        let pass = contrasena.ok_or(ErrorBhg::ContrasenaRequerida)?;
        let mut buf_params = [0u8; TAMANO_PARAMETROS_CIFRADO];
        lector.read_exact(&mut buf_params)?;
        let params = ParametrosCifrado::desde_bytes(&buf_params)?;
        Some(params.derivar_clave(pass)?)
    } else {
        None
    };

    let offset_pie = i64::try_from(TAMANO_PIE).unwrap_or(64);
    lector.seek(SeekFrom::End(-offset_pie))?;
    let mut buf_pie = [0u8; TAMANO_PIE];
    lector.read_exact(&mut buf_pie)?;
    let pie = PieBhg::desde_bytes(&buf_pie)?;

    let fin_indice = pie
        .offset_indice
        .checked_add(pie.tamano_indice_almacenado)
        .ok_or_else(|| ErrorBhg::ArchivoCorrupto("desplazamiento de índice inválido".to_owned()))?;
    if fin_indice > tamano_archivo.saturating_sub(u64::try_from(TAMANO_PIE).unwrap_or(64)) {
        return Err(ErrorBhg::ArchivoCorrupto(
            "el índice central apunta fuera de los límites del archivo".to_owned(),
        ));
    }

    lector.seek(SeekFrom::Start(pie.offset_indice))?;
    let len_almacenado = usize::try_from(pie.tamano_indice_almacenado).map_err(|_| {
        ErrorBhg::ArchivoCorrupto("tamaño de índice almacenado fuera de rango".to_owned())
    })?;
    let mut indice_almacenado = vec![0u8; len_almacenado];
    lector.read_exact(&mut indice_almacenado)?;

    let indice_comprimido = if (cabecera.banderas & BANDERA_INDICE_CIFRADO) != 0 {
        let clave_maestra = clave.as_ref().ok_or(ErrorBhg::ContrasenaRequerida)?;
        let aad_indice = construir_aad_indice(&buf_cab, pie.total_bloques);
        descifrar_aead(
            clave_maestra,
            &pie.nonce_indice,
            &indice_almacenado,
            &aad_indice,
        )?
    } else {
        indice_almacenado
    };

    let cap_original = usize::try_from(pie.tamano_indice_original).map_err(|_| {
        ErrorBhg::ArchivoCorrupto("tamaño original de índice fuera de rango".to_owned())
    })?;
    let indice_descomprimido =
        zstd::bulk::decompress(&indice_comprimido, cap_original).map_err(|e| {
            ErrorBhg::Descompresion(format!("error descomprimiendo índice central: {e}"))
        })?;

    let indice = IndiceCentral::desde_bytes(&indice_descomprimido)?;
    Ok((cabecera, buf_cab, clave, indice))
}

/// Lee la cabecera y carga útil comprimida de un bloque por su `id_bloque`.
fn leer_bloque_crudo<R: Read + Seek>(
    lector: &mut R,
    indice: &IndiceCentral,
    id_bloque: u64,
) -> ResultadoBhg<(CabeceraBloque, Vec<u8>)> {
    let idx = usize::try_from(id_bloque)
        .map_err(|_| ErrorBhg::ArchivoCorrupto("id de bloque fuera de rango".to_owned()))?;
    let &offset = indice.tabla_bloques.get(idx).ok_or_else(|| {
        ErrorBhg::ArchivoCorrupto(format!(
            "bloque {id_bloque} no existe en la tabla de bloques"
        ))
    })?;

    lector.seek(SeekFrom::Start(offset))?;
    let mut buf_cab = [0u8; TAMANO_CABECERA_BLOQUE];
    lector.read_exact(&mut buf_cab)?;
    let cab = CabeceraBloque::desde_bytes(&buf_cab)?;

    if cab.id_bloque != id_bloque {
        return Err(ErrorBhg::ArchivoCorrupto(format!(
            "se esperaba el bloque {id_bloque} pero se encontró {}",
            cab.id_bloque
        )));
    }

    let len_almacenado = usize::try_from(cab.tamano_almacenado)
        .map_err(|_| ErrorBhg::ArchivoCorrupto("tamaño de bloque fuera de rango".to_owned()))?;
    let mut carga = vec![0u8; len_almacenado];
    lector.read_exact(&mut carga)?;

    Ok((cab, carga))
}

/// Descifra (si aplica), descomprime un bloque y verifica su integridad.
fn descomprimir_y_verificar_bloque(
    cab: &CabeceraBloque,
    carga_util: &[u8],
    cabecera_bytes: &[u8; TAMANO_CABECERA],
    clave: Option<&ClaveMaestra>,
) -> ResultadoBhg<Vec<u8>> {
    let carga_clara_propia;
    let carga_clara: &[u8] = if let Some(clave_maestra) = clave {
        let aad = construir_aad_bloque(
            cabecera_bytes,
            cab.id_bloque,
            cab.tamano_original,
            cab.algoritmo,
        );
        carga_clara_propia = descifrar_aead(clave_maestra, &cab.nonce_aead, carga_util, &aad)?;
        &carga_clara_propia
    } else {
        carga_util
    };

    let datos = match cab.algoritmo {
        AlgoritmoBloque::SinCompresion => carga_clara.to_vec(),
        AlgoritmoBloque::Zstd => {
            let cap = usize::try_from(cab.tamano_original).map_err(|_| {
                ErrorBhg::ArchivoCorrupto("tamaño original de bloque fuera de rango".to_owned())
            })?;
            zstd::bulk::decompress(carga_clara, cap).map_err(|e| {
                ErrorBhg::Descompresion(format!("error Zstd en bloque {}: {e}", cab.id_bloque))
            })?
        }
    };

    if u32::try_from(datos.len()).unwrap_or(u32::MAX) != cab.tamano_original {
        return Err(ErrorBhg::ArchivoCorrupto(format!(
            "el bloque {} no coincide con su tamaño original declarado",
            cab.id_bloque
        )));
    }

    if clave.is_none() {
        let hash_actual = *blake3::hash(&datos).as_bytes();
        if hash_actual != cab.hash_blake3 {
            return Err(ErrorBhg::IntegridadInvalida {
                entrada: format!("<bloque #{}>", cab.id_bloque),
                detalle: "la huella BLAKE3 del bloque no coincide".to_owned(),
            });
        }
    }

    Ok(datos)
}

/// Extrae con comprobación de límites el fragmento correspondiente a un [`SegmentoBloque`].
fn extraer_slice_segmento<'a>(
    bloque: &'a [u8],
    seg: SegmentoBloque,
    ruta_entrada: &str,
) -> ResultadoBhg<&'a [u8]> {
    let inicio = usize::try_from(seg.desplazamiento_en_bloque)
        .map_err(|_| ErrorBhg::ArchivoCorrupto("desplazamiento de segmento inválido".to_owned()))?;
    let longitud = usize::try_from(seg.longitud)
        .map_err(|_| ErrorBhg::ArchivoCorrupto("longitud de segmento inválida".to_owned()))?;
    let fin = inicio
        .checked_add(longitud)
        .ok_or_else(|| ErrorBhg::ArchivoCorrupto("desbordamiento en segmento".to_owned()))?;

    bloque.get(inicio..fin).ok_or_else(|| {
        ErrorBhg::ArchivoCorrupto(format!(
            "el segmento de '{ruta_entrada}' apunta fuera de los límites del bloque {}",
            seg.id_bloque
        ))
    })
}

/// Recorre todas las rutas de origen y devuelve la lista ordenada de elementos a archivar,
/// excluyendo automáticamente el archivo destino y reportando progreso durante el escaneo.
#[allow(clippy::too_many_lines)]
fn escanear_origenes(
    origenes: &[&Path],
    destino_canonico: Option<&Path>,
    preservar_metadatos: bool,
    notificador: &mut NotificadorThrottled<'_>,
    cancelacion: &ControlCancelacion,
) -> ResultadoBhg<Vec<ElementoEscaneado>> {
    let mut elementos = Vec::new();
    let mut bytes_vistos: u64 = 0;

    for &origen in origenes {
        if cancelacion.esta_cancelado() {
            return Err(ErrorBhg::OperacionCancelada);
        }

        if !origen.exists() {
            return Err(ErrorBhg::EntradaSalida(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("la ruta de origen no existe: {}", origen.display()),
            )));
        }

        if es_mismo_archivo_destino(origen, destino_canonico) {
            continue;
        }

        let nombre_base = origen.file_name().and_then(|n| n.to_str()).ok_or_else(|| {
            ErrorBhg::ConfiguracionInvalida(format!(
                "no se pudo obtener el nombre base de '{}'",
                origen.display()
            ))
        })?;

        if origen.is_file() {
            let meta = fs::metadata(origen)?;
            bytes_vistos = bytes_vistos.saturating_add(meta.len());
            elementos.push(ElementoEscaneado {
                ruta_disco: origen.to_path_buf(),
                ruta_logica: nombre_base.to_owned(),
                tipo: TipoEntrada::Archivo,
                tamano: meta.len(),
                permisos_unix: extraer_permisos(&meta, preservar_metadatos),
                modificado_unix_seg: extraer_modificado(&meta, preservar_metadatos),
                objetivo_enlace: String::new(),
            });
        } else if origen.is_dir() {
            for entrada_res in WalkDir::new(origen).follow_links(false) {
                if cancelacion.esta_cancelado() {
                    return Err(ErrorBhg::OperacionCancelada);
                }

                let entrada = entrada_res.map_err(|e| {
                    ErrorBhg::EntradaSalida(std::io::Error::other(format!(
                        "error recorriendo directorio: {e}"
                    )))
                })?;

                let ruta_completa = entrada.path();
                if es_mismo_archivo_destino(ruta_completa, destino_canonico) {
                    continue;
                }

                let relativa = ruta_completa.strip_prefix(origen).unwrap_or(ruta_completa);

                let ruta_logica = if relativa.as_os_str().is_empty() {
                    nombre_base.to_owned()
                } else {
                    let parte = normalizar_separadores(relativa)?;
                    format!("{nombre_base}/{parte}")
                };

                let meta = fs::symlink_metadata(ruta_completa)?;

                let tipo_archivo = entrada.file_type();
                if tipo_archivo.is_symlink() {
                    let objetivo = fs::read_link(ruta_completa)?;
                    elementos.push(ElementoEscaneado {
                        ruta_disco: ruta_completa.to_path_buf(),
                        ruta_logica,
                        tipo: TipoEntrada::EnlaceSimbolico,
                        tamano: 0,
                        permisos_unix: 0,
                        modificado_unix_seg: 0,
                        objetivo_enlace: normalizar_separadores(&objetivo)?,
                    });
                } else if tipo_archivo.is_dir() {
                    elementos.push(ElementoEscaneado {
                        ruta_disco: ruta_completa.to_path_buf(),
                        ruta_logica,
                        tipo: TipoEntrada::Directorio,
                        tamano: 0,
                        permisos_unix: extraer_permisos(&meta, preservar_metadatos),
                        modificado_unix_seg: extraer_modificado(&meta, preservar_metadatos),
                        objetivo_enlace: String::new(),
                    });
                } else if tipo_archivo.is_file() {
                    bytes_vistos = bytes_vistos.saturating_add(meta.len());
                    elementos.push(ElementoEscaneado {
                        ruta_disco: ruta_completa.to_path_buf(),
                        ruta_logica: ruta_logica.clone(),
                        tipo: TipoEntrada::Archivo,
                        tamano: meta.len(),
                        permisos_unix: extraer_permisos(&meta, preservar_metadatos),
                        modificado_unix_seg: extraer_modificado(&meta, preservar_metadatos),
                        objetivo_enlace: String::new(),
                    });

                    notificador.actualizar_si_toca(&ProgresoOperacion {
                        etapa: EtapaOperacion::Escaneando,
                        bytes_procesados: bytes_vistos,
                        bytes_totales: None,
                        archivos_procesados: u64::try_from(elementos.len()).unwrap_or(u64::MAX),
                        archivos_totales: None,
                        archivo_actual: Some(ruta_logica),
                    });
                }
            }
        }
    }

    Ok(elementos)
}

/// Convierte una ruta relativa del sistema operativo a una cadena UTF-8 con separador `/`.
fn normalizar_separadores(ruta: &Path) -> ResultadoBhg<String> {
    let texto = ruta.to_str().ok_or_else(|| {
        ErrorBhg::ConfiguracionInvalida(format!(
            "la ruta contiene caracteres no UTF-8: {}",
            ruta.display()
        ))
    })?;
    Ok(texto.replace('\\', "/"))
}

/// Extrae permisos POSIX si la plataforma es Unix y se solicitó preservar metadatos.
#[cfg(unix)]
fn extraer_permisos(meta: &fs::Metadata, preservar: bool) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    if preservar {
        meta.permissions().mode()
    } else {
        0
    }
}

/// En plataformas no Unix (como Windows) devuelve `0` como permisos POSIX.
#[cfg(not(unix))]
const fn extraer_permisos(_meta: &fs::Metadata, _preservar: bool) -> u32 {
    0
}

/// Extrae la marca de tiempo de modificación en segundos desde época Unix.
fn extraer_modificado(meta: &fs::Metadata, preservar: bool) -> i64 {
    if !preservar {
        return 0;
    }
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0)
}

/// Convierte un arreglo de 32 bytes a cadena hexadecimal en minúsculas.
fn bytes_a_hex(bytes: &[u8; 32]) -> String {
    use std::fmt::Write;
    let mut salida = String::with_capacity(64);
    for b in bytes {
        let _ = write!(&mut salida, "{b:02x}");
    }
    salida
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::opciones::{LimitesSeguridad, PerfilCompresion};
    use crate::progreso::ObservadorVacio;
    use std::sync::atomic::{AtomicU64, Ordering};

    static CONTADOR_TEMP: AtomicU64 = AtomicU64::new(1);

    /// Crea un directorio temporal aislado para cada prueba.
    fn crear_dir_temporal(etiqueta: &str) -> PathBuf {
        let id = CONTADOR_TEMP.fetch_add(1, Ordering::Relaxed);
        let ruta = std::env::temp_dir().join(format!(
            "bhg_prueba_{}_{}_{}",
            std::process::id(),
            etiqueta,
            id
        ));
        let _ = fs::remove_dir_all(&ruta);
        fs::create_dir_all(&ruta).expect("crear directorio temporal");
        ruta
    }

    #[test]
    fn roundtrip_completo_multibloque_y_extraccion_selectiva() {
        let base = crear_dir_temporal("roundtrip");
        let origen = base.join("proyecto");
        let sub = origen.join("subcarpeta");
        fs::create_dir_all(&sub).expect("crear subcarpeta");

        // Archivo repetitivo (muy compresible) + archivo multi-bloque + archivo vacío.
        let contenido_a = "bhG compresor ultrarrápido en Rust! ".repeat(500);
        let contenido_b: Vec<u8> = (0..12_000_u32)
            .map(|i| u8::try_from(i % 251).unwrap_or(0))
            .collect();
        fs::write(origen.join("saludo.txt"), &contenido_a).expect("escribir saludo");
        fs::write(sub.join("datos.bin"), &contenido_b).expect("escribir datos");
        fs::write(sub.join("vacio.txt"), b"").expect("escribir vacio");

        let archivo_bhg = base.join("paquete.bhg");
        // Usamos bloques pequeños de 4 KiB para forzar múltiples bloques y compresión paralela.
        let motor = FormatoBhg::con_tamano_bloque(4096);
        let cancelacion = ControlCancelacion::nuevo();

        let resumen_comp = motor
            .comprimir(
                &[origen.as_path()],
                &archivo_bhg,
                &OpcionesCompresion {
                    perfil: PerfilCompresion::Equilibrado,
                    ..OpcionesCompresion::default()
                },
                &ObservadorVacio,
                &cancelacion,
            )
            .expect("compresión exitosa");
        assert!(resumen_comp.entradas_procesadas >= 5);
        assert!(archivo_bhg.exists());

        // Listar entradas sin extraer.
        let listado = motor.listar(&archivo_bhg, None).expect("listado exitoso");
        assert!(listado.iter().any(|e| e.ruta == "proyecto/saludo.txt"));
        assert!(
            listado
                .iter()
                .any(|e| e.ruta == "proyecto/subcarpeta/datos.bin")
        );

        // Verificar integridad completa en streaming.
        motor
            .verificar(&archivo_bhg, None, &ObservadorVacio, &cancelacion)
            .expect("verificación exitosa");

        // Extracción completa en streaming.
        let destino_total = base.join("extraido_total");
        motor
            .extraer(
                &archivo_bhg,
                &destino_total,
                &OpcionesExtraccion::default(),
                &ObservadorVacio,
                &cancelacion,
            )
            .expect("extracción total exitosa");

        assert_eq!(
            fs::read_to_string(destino_total.join("proyecto/saludo.txt")).expect("leer saludo"),
            contenido_a
        );
        assert_eq!(
            fs::read(destino_total.join("proyecto/subcarpeta/datos.bin")).expect("leer datos"),
            contenido_b
        );
        assert_eq!(
            fs::read(destino_total.join("proyecto/subcarpeta/vacio.txt")).expect("leer vacio"),
            b""
        );

        // Extracción selectiva de una carpeta completa (debe extraer sus hijos).
        let destino_selectivo = base.join("extraido_selectivo");
        motor
            .extraer(
                &archivo_bhg,
                &destino_selectivo,
                &OpcionesExtraccion {
                    filtro_entradas: Some(vec!["proyecto/subcarpeta".to_owned()]),
                    ..OpcionesExtraccion::default()
                },
                &ObservadorVacio,
                &cancelacion,
            )
            .expect("extracción selectiva de carpeta exitosa");

        assert!(
            destino_selectivo
                .join("proyecto/subcarpeta/datos.bin")
                .exists()
        );
        assert!(
            destino_selectivo
                .join("proyecto/subcarpeta/vacio.txt")
                .exists()
        );
        assert!(!destino_selectivo.join("proyecto/saludo.txt").exists());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn detecta_corrupcion_en_bloque_al_verificar_y_extraer() {
        let base = crear_dir_temporal("corrupcion");
        let origen = base.join("documento.txt");
        fs::write(&origen, "Contenido crítico de prueba ".repeat(300)).expect("escribir origen");

        let archivo_bhg = base.join("corrupto.bhg");
        let motor = FormatoBhg::nuevo();
        let cancelacion = ControlCancelacion::nuevo();

        motor
            .comprimir(
                &[origen.as_path()],
                &archivo_bhg,
                &OpcionesCompresion::default(),
                &ObservadorVacio,
                &cancelacion,
            )
            .expect("compresión correcta");

        // Corromper un byte dentro de la carga útil del primer bloque (después de 32 + 76 = 108).
        let mut bytes = fs::read(&archivo_bhg).expect("leer .bhg");
        bytes[112] ^= 0xFF;
        fs::write(&archivo_bhg, &bytes).expect("sobrescribir .bhg corrupto");

        let res_verificar = motor.verificar(&archivo_bhg, None, &ObservadorVacio, &cancelacion);
        assert!(
            res_verificar.is_err(),
            "debe fallar al verificar archivo corrupto"
        );

        let destino = base.join("salida");
        let res_extraer = motor.extraer(
            &archivo_bhg,
            &destino,
            &OpcionesExtraccion {
                limites: LimitesSeguridad::default(),
                ..OpcionesExtraccion::default()
            },
            &ObservadorVacio,
            &cancelacion,
        );
        assert!(
            res_extraer.is_err(),
            "debe fallar al extraer archivo corrupto"
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn respeta_cancelacion_cooperativa_y_limpia_archivo_parcial() {
        let base = crear_dir_temporal("cancelacion");
        let origen = base.join("archivo.txt");
        fs::write(&origen, b"hola").expect("escribir origen");
        let archivo_bhg = base.join("cancelado.bhg");

        let motor = FormatoBhg::nuevo();
        let cancelacion = ControlCancelacion::nuevo();
        cancelacion.cancelar();

        let res = motor.comprimir(
            &[origen.as_path()],
            &archivo_bhg,
            &OpcionesCompresion::default(),
            &ObservadorVacio,
            &cancelacion,
        );
        assert!(matches!(res, Err(ErrorBhg::OperacionCancelada)));
        assert!(
            !archivo_bhg.exists(),
            "no debe quedar un archivo .bhg parcial tras cancelar"
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn roundtrip_cifrado_oculta_nombres_y_rechaza_clave_incorrecta() {
        let base = crear_dir_temporal("cifrado");
        let origen = base.join("boveda");
        fs::create_dir_all(&origen).expect("crear carpeta origen");

        let nombre_secreto = "plano_secreto_buenhijo.txt";
        let contenido_secreto =
            "Información confidencial cifrada con Argon2id + XChaCha20-Poly1305. ".repeat(150);
        fs::write(origen.join(nombre_secreto), &contenido_secreto).expect("escribir secreto");

        let archivo_bhg = base.join("boveda.bhg");
        let motor = FormatoBhg::para_pruebas_rapidas(4096);
        let cancelacion = ControlCancelacion::nuevo();
        let clave_buena = "buenhijoGames-2026!";

        motor
            .comprimir(
                &[origen.as_path()],
                &archivo_bhg,
                &OpcionesCompresion {
                    contrasena: Some(clave_buena.to_owned()),
                    ..OpcionesCompresion::default()
                },
                &ObservadorVacio,
                &cancelacion,
            )
            .expect("compresión cifrada exitosa");

        // Verificar que el nombre del archivo NO aparece en claro dentro del .bhg.
        let crudo = fs::read(&archivo_bhg).expect("leer .bhg cifrado");
        assert!(
            !crudo
                .windows(nombre_secreto.len())
                .any(|w| w == nombre_secreto.as_bytes()),
            "el nombre del archivo no debe filtrarse en texto plano"
        );

        // Sin contraseña debe devolver ContrasenaRequerida.
        assert!(matches!(
            motor.listar(&archivo_bhg, None),
            Err(ErrorBhg::ContrasenaRequerida)
        ));

        // Con contraseña incorrecta debe devolver ContrasenaIncorrecta.
        assert!(matches!(
            motor.listar(&archivo_bhg, Some("clave-falsa")),
            Err(ErrorBhg::ContrasenaIncorrecta)
        ));

        // Con contraseña correcta: listar, verificar y extraer deben funcionar perfectamente.
        let listado = motor
            .listar(&archivo_bhg, Some(clave_buena))
            .expect("listado cifrado exitoso");
        assert!(listado.iter().all(|e| e.cifrado));
        assert!(
            listado
                .iter()
                .any(|e| e.ruta == format!("boveda/{nombre_secreto}"))
        );

        motor
            .verificar(
                &archivo_bhg,
                Some(clave_buena),
                &ObservadorVacio,
                &cancelacion,
            )
            .expect("verificación cifrada exitosa");

        let destino = base.join("extraido");
        motor
            .extraer(
                &archivo_bhg,
                &destino,
                &OpcionesExtraccion {
                    contrasena: Some(clave_buena.to_owned()),
                    ..OpcionesExtraccion::default()
                },
                &ObservadorVacio,
                &cancelacion,
            )
            .expect("extracción cifrada exitosa");

        assert_eq!(
            fs::read_to_string(destino.join("boveda").join(nombre_secreto))
                .expect("leer archivo extraído"),
            contenido_secreto
        );

        let _ = fs::remove_dir_all(&base);
    }
}
