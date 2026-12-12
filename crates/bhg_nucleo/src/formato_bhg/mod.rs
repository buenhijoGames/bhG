//! Implementación completa del formato propio de alto rendimiento `.bhg` (v1.0).
//!
//! Ofrece:
//! - Compresión y descompresión paralela por bloques con **Zstandard** y **Rayon**.
//! - Compresión adaptativa automática para datos ya incompresibles.
//! - Verificación de integridad con **BLAKE3** por bloque, por archivo y en el índice.
//! - Acceso aleatorio en $O(1)$ para listar y extraer entradas individuales sin
//!   descomprimir el resto del archivo.
//! - Protección integrada contra *Zip Slip* y *Zip Bombs*.

pub mod binario;
pub mod cifrado;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Instant, UNIX_EPOCH};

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

/// Número de bloques procesados simultáneamente en cada lote paralelo para
/// equilibrar velocidad máxima con un consumo acotado de memoria RAM.
const BLOQUES_POR_LOTE_PARALELO: usize = 8;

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

        // 1. Escanear todas las rutas de origen.
        observador.actualizar(&ProgresoOperacion {
            etapa: EtapaOperacion::Escaneando,
            bytes_procesados: 0,
            bytes_totales: None,
            archivos_procesados: 0,
            archivos_totales: None,
            archivo_actual: None,
        });

        let elementos = escanear_origenes(origenes, opciones.preservar_metadatos, cancelacion)?;
        let bytes_totales: u64 = elementos.iter().map(|e| e.tamano).sum();
        let archivos_totales = u64::try_from(elementos.len()).unwrap_or(u64::MAX);

        let tamano_bloque = self
            .tamano_bloque_personalizado
            .unwrap_or_else(|| tamano_bloque_para_perfil(opciones.perfil))
            .max(1024);
        let tamano_bloque_usize = usize::try_from(tamano_bloque).unwrap_or(4 * 1024 * 1024);
        let nivel_zstd = opciones.perfil.nivel_zstd();

        // 2. Abrir archivo destino y escribir cabecera fija de 32 bytes.
        if let Some(padre) = destino.parent()
            && !padre.as_os_str().is_empty()
        {
            fs::create_dir_all(padre)?;
        }
        let archivo_salida = File::create(destino)?;
        let mut escritor = BufWriter::with_capacity(256 * 1024, archivo_salida);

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
        let mut buffer_lectura = vec![0u8; 256 * 1024];

        for elem in elementos {
            if cancelacion.esta_cancelado() {
                return Err(ErrorBhg::OperacionCancelada);
            }

            match elem.tipo {
                TipoEntrada::Directorio | TipoEntrada::EnlaceSimbolico => {
                    entradas_indice.push(EntradaIndice {
                        ruta: elem.ruta_logica,
                        tipo: elem.tipo,
                        tamano_original: 0,
                        permisos_unix: elem.permisos_unix,
                        modificado_unix_seg: elem.modificado_unix_seg,
                        hash_blake3_archivo: [0u8; 32],
                        objetivo_enlace: elem.objetivo_enlace,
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
                            segmentos.push(SegmentoBloque {
                                id_bloque: siguiente_id_bloque,
                                desplazamiento_en_bloque,
                                longitud,
                            });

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
                                        opciones.hilos,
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

                    observador.actualizar(&ProgresoOperacion {
                        etapa: EtapaOperacion::Comprimiendo,
                        bytes_procesados,
                        bytes_totales: Some(bytes_totales),
                        archivos_procesados,
                        archivos_totales: Some(archivos_totales),
                        archivo_actual: Some(elem.ruta_logica),
                    });
                }
            }

            archivos_procesados += 1;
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
                opciones.hilos,
                &cabecera_bytes,
                clave_ref,
                &mut escritor,
                &mut desplazamiento_actual,
                &mut tabla_bloques,
            )?;
        }

        // 4. Serializar, comprimir (y cifrar si aplica) índice central + pie fijo.
        observador.actualizar(&ProgresoOperacion {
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
        let mut archivo = BufReader::new(File::open(origen)?);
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

    fn verificar(
        &self,
        origen: &Path,
        contrasena: Option<&str>,
        observador: &dyn ObservadorProgreso,
        cancelacion: &ControlCancelacion,
    ) -> ResultadoBhg<ResumenOperacion> {
        let inicio = Instant::now();
        let mut archivo = BufReader::new(File::open(origen)?);
        let (_cabecera, cabecera_bytes, clave, indice) =
            leer_cabecera_e_indice(&mut archivo, contrasena)?;

        let bytes_totales: u64 = indice.entradas.iter().map(|e| e.tamano_original).sum();
        let archivos_totales = u64::try_from(indice.entradas.len()).unwrap_or(u64::MAX);

        // Descomprimir y verificar todos los bloques.
        let mut bloques_descomprimidos: BTreeMap<u64, Vec<u8>> = BTreeMap::new();
        let total_bloques = u64::try_from(indice.tabla_bloques.len()).unwrap_or(0);
        let mut bytes_comprimidos_leidos: u64 = 0;

        for id_bloque in 0..total_bloques {
            if cancelacion.esta_cancelado() {
                return Err(ErrorBhg::OperacionCancelada);
            }
            let (datos, leidos_comp) = leer_y_descomprimir_bloque(
                &mut archivo,
                &indice,
                id_bloque,
                &cabecera_bytes,
                clave.as_ref(),
            )?;
            bytes_comprimidos_leidos = bytes_comprimidos_leidos.saturating_add(leidos_comp);
            bloques_descomprimidos.insert(id_bloque, datos);
        }

        // Verificar el hash BLAKE3 de cada archivo contra el índice.
        let mut bytes_verificados: u64 = 0;
        let mut entradas_procesadas: u64 = 0;

        for entrada in &indice.entradas {
            if cancelacion.esta_cancelado() {
                return Err(ErrorBhg::OperacionCancelada);
            }

            if entrada.tipo == TipoEntrada::Archivo {
                let mut hasher = blake3::Hasher::new();
                for seg in &entrada.segmentos {
                    let bloque = bloques_descomprimidos.get(&seg.id_bloque).ok_or_else(|| {
                        ErrorBhg::ArchivoCorrupto(format!(
                            "bloque {} inexistente referenciado por '{}'",
                            seg.id_bloque, entrada.ruta
                        ))
                    })?;
                    let trozo = extraer_slice_segmento(bloque, *seg, &entrada.ruta)?;
                    hasher.update(trozo);
                    bytes_verificados = bytes_verificados.saturating_add(u64::from(seg.longitud));
                }

                let hash_calculado = *hasher.finalize().as_bytes();
                if hash_calculado != entrada.hash_blake3_archivo {
                    return Err(ErrorBhg::IntegridadInvalida {
                        entrada: entrada.ruta.clone(),
                        detalle: "la huella BLAKE3 del archivo no coincide con el índice"
                            .to_owned(),
                    });
                }
            }

            entradas_procesadas += 1;
            observador.actualizar(&ProgresoOperacion {
                etapa: EtapaOperacion::Verificando,
                bytes_procesados: bytes_verificados,
                bytes_totales: Some(bytes_totales),
                archivos_procesados: entradas_procesadas,
                archivos_totales: Some(archivos_totales),
                archivo_actual: Some(entrada.ruta.clone()),
            });
        }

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

        let mut archivo = BufReader::new(File::open(origen)?);
        let (_cabecera, cabecera_bytes, clave, indice) =
            leer_cabecera_e_indice(&mut archivo, opciones.contrasena.as_deref())?;

        // Aplicar filtro de extracción selectiva si fue solicitado.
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
                    .is_none_or(|set| set.contains(e.ruta.as_str()))
            })
            .collect();

        let bytes_totales: u64 = seleccionadas.iter().map(|e| e.tamano_original).sum();
        let archivos_totales = u64::try_from(seleccionadas.len()).unwrap_or(u64::MAX);

        // Identificar únicamente los bloques necesarios (acceso aleatorio eficiente).
        let bloques_necesarios: BTreeSet<u64> = seleccionadas
            .iter()
            .flat_map(|e| e.segmentos.iter().map(|s| s.id_bloque))
            .collect();

        let mut controlador_limites = ControladorLimites::nuevo(opciones.limites);
        let mut cache_bloques: BTreeMap<u64, Vec<u8>> = BTreeMap::new();
        let mut bytes_comprimidos_totales: u64 = 0;

        // Leer los bloques necesarios (en lotes paralelos para máxima velocidad).
        let ids_vec: Vec<u64> = bloques_necesarios.into_iter().collect();
        for lote_ids in ids_vec.chunks(BLOQUES_POR_LOTE_PARALELO) {
            if cancelacion.esta_cancelado() {
                return Err(ErrorBhg::OperacionCancelada);
            }

            // Lectura secuencial de los bytes comprimidos del disco.
            let mut bloques_crudos = Vec::with_capacity(lote_ids.len());
            for &id_bloque in lote_ids {
                let (cab_bloque, carga_util) = leer_bloque_crudo(&mut archivo, &indice, id_bloque)?;
                let len_comp = u64::from(cab_bloque.tamano_almacenado);
                controlador_limites.registrar_comprimidos(len_comp);
                bytes_comprimidos_totales = bytes_comprimidos_totales.saturating_add(len_comp);
                bloques_crudos.push((cab_bloque, carga_util));
            }

            // Descompresión, descifrado y verificación en paralelo con Rayon.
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

            for (id_bloque, datos) in descomprimidos? {
                cache_bloques.insert(id_bloque, datos);
            }
        }

        // Escribir todas las entradas seleccionadas al directorio destino.
        let mut bytes_extraidos: u64 = 0;
        let mut entradas_procesadas: u64 = 0;

        for entrada in seleccionadas {
            if cancelacion.esta_cancelado() {
                return Err(ErrorBhg::OperacionCancelada);
            }

            let ruta_destino = resolver_ruta_destino(destino, &entrada.ruta, &opciones.limites)?;

            match entrada.tipo {
                TipoEntrada::Directorio => {
                    fs::create_dir_all(&ruta_destino)?;
                }
                TipoEntrada::EnlaceSimbolico => {
                    let _objetivo = validar_enlace_simbolico(
                        Path::new(&entrada.ruta),
                        &entrada.objetivo_enlace,
                        opciones.enlaces,
                    )?;
                    // En v1.0, los enlaces simbólicos validados se reservan para creación específica por SO.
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

                    if let Some(padre) = ruta_destino.parent() {
                        fs::create_dir_all(padre)?;
                    }

                    controlador_limites.iniciar_entrada();
                    let mut salida = BufWriter::new(File::create(&ruta_destino)?);
                    let mut hasher = blake3::Hasher::new();

                    for seg in &entrada.segmentos {
                        let bloque = cache_bloques.get(&seg.id_bloque).ok_or_else(|| {
                            ErrorBhg::ArchivoCorrupto(format!(
                                "bloque {} faltante para '{}'",
                                seg.id_bloque, entrada.ruta
                            ))
                        })?;
                        let trozo = extraer_slice_segmento(bloque, *seg, &entrada.ruta)?;
                        controlador_limites.registrar_extraidos(u64::from(seg.longitud))?;

                        salida.write_all(trozo)?;
                        hasher.update(trozo);
                        bytes_extraidos = bytes_extraidos.saturating_add(u64::from(seg.longitud));
                    }
                    salida.flush()?;

                    let hash_calculado = *hasher.finalize().as_bytes();
                    if hash_calculado != entrada.hash_blake3_archivo {
                        // Eliminar el archivo corrupto recién escrito para no dejar basura.
                        let _ = fs::remove_file(&ruta_destino);
                        return Err(ErrorBhg::IntegridadInvalida {
                            entrada: entrada.ruta.clone(),
                            detalle: "la huella BLAKE3 del archivo extraído no coincide".to_owned(),
                        });
                    }
                }
            }

            entradas_procesadas += 1;
            observador.actualizar(&ProgresoOperacion {
                etapa: EtapaOperacion::Extrayendo,
                bytes_procesados: bytes_extraidos,
                bytes_totales: Some(bytes_totales),
                archivos_procesados: entradas_procesadas,
                archivos_totales: Some(archivos_totales),
                archivo_actual: Some(entrada.ruta.clone()),
            });
        }

        Ok(ResumenOperacion {
            entradas_procesadas,
            bytes_entrada: bytes_comprimidos_totales,
            bytes_salida: bytes_extraidos,
            duracion: inicio.elapsed(),
        })
    }
}

/// Comprime (y cifra si aplica) un lote de bloques en paralelo usando Rayon
/// y los escribe en orden al disco.
#[allow(clippy::too_many_arguments)]
fn volcar_lote_bloques<W: Write>(
    lote: &mut Vec<BloquePendiente>,
    nivel_zstd: i32,
    hilos: Option<usize>,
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

    let comprimidos = if let Some(num_hilos) = hilos.filter(|&n| n > 0) {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(num_hilos)
            .build()
            .map_err(|e| {
                ErrorBhg::ConfiguracionInvalida(format!(
                    "no se pudo crear el pool de {num_hilos} hilos: {e}"
                ))
            })?;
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

    let comprimido = zstd::bulk::compress(&bloque.datos, nivel_zstd).map_err(|e| {
        ErrorBhg::Compresion(format!("error Zstd en bloque {}: {e}", bloque.id_bloque))
    })?;

    // Calcular hash en claro solo cuando el bloque no va cifrado (en modo cifrado se usa ceros).
    let hash_claro = if clave.is_none() {
        *blake3::hash(&bloque.datos).as_bytes()
    } else {
        [0u8; 32]
    };

    // Compresión adaptativa: si Zstd no ahorra espacio, mover los datos originales sin copiar.
    let (algoritmo, carga_clara) = if comprimido.len() < bloque.datos.len() {
        (AlgoritmoBloque::Zstd, comprimido)
    } else {
        (AlgoritmoBloque::SinCompresion, bloque.datos)
    };

    let (nonce_aead, hash_blake3, carga_util) = if let Some(clave_maestra) = clave {
        // En modo cifrado no se guarda el BLAKE3 en claro (evita filtrar contenido repetido).
        // La integridad queda autenticada por Poly1305 y por el BLAKE3 de cada archivo en el índice cifrado.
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

/// Lee, descifra/descomprime y verifica un bloque individual devolviendo los bytes comprimidos leídos.
fn leer_y_descomprimir_bloque<R: Read + Seek>(
    lector: &mut R,
    indice: &IndiceCentral,
    id_bloque: u64,
    cabecera_bytes: &[u8; TAMANO_CABECERA],
    clave: Option<&ClaveMaestra>,
) -> ResultadoBhg<(Vec<u8>, u64)> {
    let (cab, carga) = leer_bloque_crudo(lector, indice, id_bloque)?;
    let bytes_comp = u64::from(cab.tamano_almacenado);
    let datos = descomprimir_y_verificar_bloque(&cab, &carga, cabecera_bytes, clave)?;
    Ok((datos, bytes_comp))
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

/// Recorre todas las rutas de origen y devuelve la lista ordenada de elementos a archivar.
fn escanear_origenes(
    origenes: &[&Path],
    preservar_metadatos: bool,
    cancelacion: &ControlCancelacion,
) -> ResultadoBhg<Vec<ElementoEscaneado>> {
    let mut elementos = Vec::new();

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

        let nombre_base = origen.file_name().and_then(|n| n.to_str()).ok_or_else(|| {
            ErrorBhg::ConfiguracionInvalida(format!(
                "no se pudo obtener el nombre base de '{}'",
                origen.display()
            ))
        })?;

        if origen.is_file() {
            let meta = fs::metadata(origen)?;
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
                    elementos.push(ElementoEscaneado {
                        ruta_disco: ruta_completa.to_path_buf(),
                        ruta_logica,
                        tipo: TipoEntrada::Archivo,
                        tamano: meta.len(),
                        permisos_unix: extraer_permisos(&meta, preservar_metadatos),
                        modificado_unix_seg: extraer_modificado(&meta, preservar_metadatos),
                        objetivo_enlace: String::new(),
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

        // Verificar integridad completa.
        motor
            .verificar(&archivo_bhg, None, &ObservadorVacio, &cancelacion)
            .expect("verificación exitosa");

        // Extracción completa.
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

        // Extracción selectiva de un único archivo.
        let destino_selectivo = base.join("extraido_selectivo");
        motor
            .extraer(
                &archivo_bhg,
                &destino_selectivo,
                &OpcionesExtraccion {
                    filtro_entradas: Some(vec!["proyecto/subcarpeta/datos.bin".to_owned()]),
                    ..OpcionesExtraccion::default()
                },
                &ObservadorVacio,
                &cancelacion,
            )
            .expect("extracción selectiva exitosa");

        assert!(
            destino_selectivo
                .join("proyecto/subcarpeta/datos.bin")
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
    fn respeta_cancelacion_cooperativa() {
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
