//! Estructuras binarias y serialización del formato propio `.bhg` (v1.0).
//!
//! Implementa de forma exacta el diseño documentado en `docs/ESPECIFICACION_BHG.md`.
//! Todos los enteros multibyte se codifican en **Little-Endian**.

use crate::error::{ErrorBhg, ResultadoBhg};
use crate::opciones::PerfilCompresion;
use crate::rasgos::TipoEntrada;

/// Firma mágica inicial de todo archivo `.bhg`.
pub const FIRMA_MAGICA: [u8; 4] = *b"BHG\0";

/// Firma de cierre al final del pie de 64 bytes.
pub const FIRMA_CIERRE: [u8; 4] = *b"!BHG";

/// Versión mayor del formato soportada por esta implementación.
pub const VERSION_MAYOR: u16 = 1;

/// Versión menor del formato soportada por esta implementación.
pub const VERSION_MENOR: u16 = 0;

/// Tamaño exacto en bytes de la cabecera fija del archivo.
pub const TAMANO_CABECERA: usize = 32;

/// Tamaño exacto en bytes de la cabecera local de cada bloque de datos.
pub const TAMANO_CABECERA_BLOQUE: usize = 76;

/// Tamaño exacto en bytes del pie fijo al final del archivo.
pub const TAMANO_PIE: usize = 64;

/// Límite defensivo máximo (512 MiB) para el tamaño sin comprimir del índice
/// central, evitando agotamiento de memoria ante archivos manipulados.
pub const LIMITE_TAMANO_INDICE_ORIGINAL: u64 = 512 * 1024 * 1024;

/// Bandera que indica que los bloques de datos están cifrados.
pub const BANDERA_CIFRADO: u32 = 0x0000_0001;

/// Bandera que indica que el índice central también está cifrado.
pub const BANDERA_INDICE_CIFRADO: u32 = 0x0000_0002;

/// Bandera que indica que las entradas conservan permisos POSIX.
pub const BANDERA_METADATOS_UNIX: u32 = 0x0000_0004;

/// Algoritmo de compresión aplicado a un bloque concreto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum AlgoritmoBloque {
    /// Datos almacenados tal cual (usado automáticamente si el bloque es incompresible).
    SinCompresion = 0,
    /// Compresión Zstandard.
    Zstd = 1,
}

impl AlgoritmoBloque {
    /// Convierte un byte leído del archivo en [`AlgoritmoBloque`].
    pub fn desde_u8(valor: u8) -> ResultadoBhg<Self> {
        match valor {
            0 => Ok(Self::SinCompresion),
            1 => Ok(Self::Zstd),
            otro => Err(ErrorBhg::ArchivoCorrupto(format!(
                "algoritmo de bloque desconocido: {otro}"
            ))),
        }
    }
}

/// Convierte un [`PerfilCompresion`] a su código binario de 1 byte.
#[must_use]
pub const fn perfil_a_u8(perfil: PerfilCompresion) -> u8 {
    match perfil {
        PerfilCompresion::Rapido => 0,
        PerfilCompresion::Equilibrado => 1,
        PerfilCompresion::Ultra => 2,
    }
}

/// Convierte el código binario de 1 byte en [`PerfilCompresion`].
pub fn perfil_desde_u8(valor: u8) -> ResultadoBhg<PerfilCompresion> {
    match valor {
        0 => Ok(PerfilCompresion::Rapido),
        1 => Ok(PerfilCompresion::Equilibrado),
        2 => Ok(PerfilCompresion::Ultra),
        otro => Err(ErrorBhg::ArchivoCorrupto(format!(
            "perfil de compresión desconocido: {otro}"
        ))),
    }
}

/// Devuelve el tamaño objetivo de bloque (en bytes) recomendado para cada perfil.
///
/// Se usan 2 MiB en todos los perfiles para repartir el trabajo entre más hilos;
/// en `Ultra` multiplica la velocidad con una pérdida de ratio despreciable.
#[must_use]
pub const fn tamano_bloque_para_perfil(perfil: PerfilCompresion) -> u32 {
    // Se mantiene el `match` exhaustivo para obligar a decidir el tamaño de bloque
    // si en el futuro se añade un perfil nuevo.
    match perfil {
        PerfilCompresion::Rapido | PerfilCompresion::Equilibrado | PerfilCompresion::Ultra => {
            2 * 1024 * 1024 // 2 MiB
        }
    }
}

/// Cabecera fija de 32 bytes situada al inicio de todo archivo `.bhg`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CabeceraBhg {
    /// Versión mayor del formato.
    pub version_mayor: u16,
    /// Versión menor del formato.
    pub version_menor: u16,
    /// Máscara de banderas activas.
    pub banderas: u32,
    /// Perfil de compresión empleado.
    pub perfil: PerfilCompresion,
    /// Algoritmo por defecto del archivo.
    pub algoritmo_defecto: AlgoritmoBloque,
    /// Tamaño objetivo de bloque sin comprimir (en bytes).
    pub tamano_bloque_objetivo: u32,
}

impl CabeceraBhg {
    /// Serializa la cabecera en un arreglo fijo de 32 bytes.
    #[must_use]
    pub fn a_bytes(&self) -> [u8; TAMANO_CABECERA] {
        let mut buf = [0u8; TAMANO_CABECERA];
        buf[0..4].copy_from_slice(&FIRMA_MAGICA);
        buf[4..6].copy_from_slice(&self.version_mayor.to_le_bytes());
        buf[6..8].copy_from_slice(&self.version_menor.to_le_bytes());
        buf[8..12].copy_from_slice(&self.banderas.to_le_bytes());
        buf[12] = perfil_a_u8(self.perfil);
        buf[13] = self.algoritmo_defecto as u8;
        // Bytes 14..16 reservados en cero.
        buf[16..20].copy_from_slice(&self.tamano_bloque_objetivo.to_le_bytes());
        // Bytes 20..32 reservados en cero.
        buf
    }

    /// Deserializa y valida una cabecera desde 32 bytes.
    pub fn desde_bytes(buf: &[u8; TAMANO_CABECERA]) -> ResultadoBhg<Self> {
        if buf[0..4] != FIRMA_MAGICA {
            return Err(ErrorBhg::ArchivoCorrupto(
                "firma mágica inválida: no es un archivo .bhg".to_owned(),
            ));
        }

        let version_mayor = u16::from_le_bytes([buf[4], buf[5]]);
        let version_menor = u16::from_le_bytes([buf[6], buf[7]]);

        if version_mayor != VERSION_MAYOR {
            return Err(ErrorBhg::FormatoNoSoportado(format!(
                "versión .bhg {version_mayor}.{version_menor} no soportada por esta versión de bhG"
            )));
        }

        let banderas = u32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]);
        let perfil = perfil_desde_u8(buf[12])?;
        let algoritmo_defecto = AlgoritmoBloque::desde_u8(buf[13])?;
        let tamano_bloque_objetivo = u32::from_le_bytes([buf[16], buf[17], buf[18], buf[19]]);

        if tamano_bloque_objetivo == 0 {
            return Err(ErrorBhg::ArchivoCorrupto(
                "el tamaño objetivo de bloque no puede ser cero".to_owned(),
            ));
        }

        Ok(Self {
            version_mayor,
            version_menor,
            banderas,
            perfil,
            algoritmo_defecto,
            tamano_bloque_objetivo,
        })
    }

    /// Indica si el archivo tiene activa la bandera de cifrado.
    #[must_use]
    pub const fn esta_cifrado(&self) -> bool {
        (self.banderas & BANDERA_CIFRADO) != 0
    }
}

/// Cabecera local de 76 bytes que precede a cada bloque de datos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CabeceraBloque {
    /// Identificador secuencial del bloque (`0, 1, 2, ...`).
    pub id_bloque: u64,
    /// Tamaño original sin comprimir del bloque en bytes.
    pub tamano_original: u32,
    /// Tamaño almacenado de la carga útil que sigue a esta cabecera.
    pub tamano_almacenado: u32,
    /// Algoritmo usado efectivamente en este bloque.
    pub algoritmo: AlgoritmoBloque,
    /// Nonce AEAD (ceros si el archivo no está cifrado).
    pub nonce_aead: [u8; 24],
    /// Huella BLAKE3 del bloque sin comprimir (ceros si el archivo está cifrado).
    pub hash_blake3: [u8; 32],
}

impl CabeceraBloque {
    /// Serializa la cabecera local del bloque en 76 bytes.
    #[must_use]
    pub fn a_bytes(&self) -> [u8; TAMANO_CABECERA_BLOQUE] {
        let mut buf = [0u8; TAMANO_CABECERA_BLOQUE];
        buf[0..8].copy_from_slice(&self.id_bloque.to_le_bytes());
        buf[8..12].copy_from_slice(&self.tamano_original.to_le_bytes());
        buf[12..16].copy_from_slice(&self.tamano_almacenado.to_le_bytes());
        buf[16] = self.algoritmo as u8;
        // Bytes 17..20 reservados en cero.
        buf[20..44].copy_from_slice(&self.nonce_aead);
        buf[44..76].copy_from_slice(&self.hash_blake3);
        buf
    }

    /// Deserializa la cabecera local de un bloque desde 76 bytes.
    pub fn desde_bytes(buf: &[u8; TAMANO_CABECERA_BLOQUE]) -> ResultadoBhg<Self> {
        let id_bloque = u64::from_le_bytes([
            buf[0], buf[1], buf[2], buf[3], buf[4], buf[5], buf[6], buf[7],
        ]);
        let tamano_original = u32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]);
        let tamano_almacenado = u32::from_le_bytes([buf[12], buf[13], buf[14], buf[15]]);
        let algoritmo = AlgoritmoBloque::desde_u8(buf[16])?;

        let mut nonce_aead = [0u8; 24];
        nonce_aead.copy_from_slice(&buf[20..44]);

        let mut hash_blake3 = [0u8; 32];
        hash_blake3.copy_from_slice(&buf[44..76]);

        Ok(Self {
            id_bloque,
            tamano_original,
            tamano_almacenado,
            algoritmo,
            nonce_aead,
            hash_blake3,
        })
    }
}

/// Referencia a un fragmento de datos de un archivo dentro de un bloque concreto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SegmentoBloque {
    /// Identificador del bloque donde reside este fragmento.
    pub id_bloque: u64,
    /// Desplazamiento en bytes dentro del bloque descomprimido.
    pub desplazamiento_en_bloque: u32,
    /// Longitud en bytes del fragmento.
    pub longitud: u32,
}

/// Entrada completa almacenada en el índice central del archivo `.bhg`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntradaIndice {
    /// Ruta relativa UTF-8 normalizada con `/`.
    pub ruta: String,
    /// Tipo de entrada (archivo, directorio o enlace simbólico).
    pub tipo: TipoEntrada,
    /// Tamaño original sin comprimir en bytes.
    pub tamano_original: u64,
    /// Permisos POSIX (`0` si no aplica).
    pub permisos_unix: u32,
    /// Marca de tiempo de modificación en segundos desde época Unix.
    pub modificado_unix_seg: i64,
    /// Huella BLAKE3 del contenido completo del archivo (ceros en directorios/enlaces).
    pub hash_blake3_archivo: [u8; 32],
    /// Objetivo del enlace simbólico (vacío si no es enlace).
    pub objetivo_enlace: String,
    /// Lista ordenada de segmentos que reconstruyen el contenido del archivo.
    pub segmentos: Vec<SegmentoBloque>,
}

/// Índice central completo de un archivo `.bhg`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndiceCentral {
    /// Desplazamiento absoluto en bytes dentro del `.bhg` para cada bloque `0..N`.
    pub tabla_bloques: Vec<u64>,
    /// Lista de todas las entradas contenidas en el archivo.
    pub entradas: Vec<EntradaIndice>,
}

impl IndiceCentral {
    /// Serializa el índice central a bytes e incluye su huella BLAKE3 de 32 bytes al final.
    pub fn a_bytes(&self) -> ResultadoBhg<Vec<u8>> {
        let mut salida =
            Vec::with_capacity(self.tabla_bloques.len() * 8 + self.entradas.len() * 96);

        let cantidad_bloques = u64::try_from(self.tabla_bloques.len())
            .map_err(|_| ErrorBhg::ArchivoCorrupto("demasiados bloques en el índice".to_owned()))?;
        salida.extend_from_slice(&cantidad_bloques.to_le_bytes());
        for &offset in &self.tabla_bloques {
            salida.extend_from_slice(&offset.to_le_bytes());
        }

        let cantidad_entradas = u64::try_from(self.entradas.len()).map_err(|_| {
            ErrorBhg::ArchivoCorrupto("demasiadas entradas en el índice".to_owned())
        })?;
        salida.extend_from_slice(&cantidad_entradas.to_le_bytes());

        for entrada in &self.entradas {
            let ruta_bytes = entrada.ruta.as_bytes();
            let ruta_len = u16::try_from(ruta_bytes.len()).map_err(|_| {
                ErrorBhg::ConfiguracionInvalida(format!(
                    "ruta demasiado larga (>65535 bytes): {}",
                    entrada.ruta
                ))
            })?;
            salida.extend_from_slice(&ruta_len.to_le_bytes());
            salida.extend_from_slice(ruta_bytes);

            let tipo_byte: u8 = match entrada.tipo {
                TipoEntrada::Archivo => 0,
                TipoEntrada::Directorio => 1,
                TipoEntrada::EnlaceSimbolico => 2,
            };
            salida.push(tipo_byte);
            salida.extend_from_slice(&entrada.tamano_original.to_le_bytes());
            salida.extend_from_slice(&entrada.permisos_unix.to_le_bytes());
            salida.extend_from_slice(&entrada.modificado_unix_seg.to_le_bytes());
            salida.extend_from_slice(&entrada.hash_blake3_archivo);

            let enlace_bytes = entrada.objetivo_enlace.as_bytes();
            let enlace_len = u16::try_from(enlace_bytes.len()).map_err(|_| {
                ErrorBhg::ConfiguracionInvalida("objetivo de enlace demasiado largo".to_owned())
            })?;
            salida.extend_from_slice(&enlace_len.to_le_bytes());
            salida.extend_from_slice(enlace_bytes);

            let cant_segmentos = u32::try_from(entrada.segmentos.len()).map_err(|_| {
                ErrorBhg::ArchivoCorrupto("demasiados segmentos en una entrada".to_owned())
            })?;
            salida.extend_from_slice(&cant_segmentos.to_le_bytes());

            for seg in &entrada.segmentos {
                salida.extend_from_slice(&seg.id_bloque.to_le_bytes());
                salida.extend_from_slice(&seg.desplazamiento_en_bloque.to_le_bytes());
                salida.extend_from_slice(&seg.longitud.to_le_bytes());
            }
        }

        // Añadir huella BLAKE3 del índice completo.
        let huella = blake3::hash(&salida);
        salida.extend_from_slice(huella.as_bytes());
        Ok(salida)
    }

    /// Deserializa y verifica la integridad BLAKE3 del índice central.
    pub fn desde_bytes(datos: &[u8]) -> ResultadoBhg<Self> {
        if datos.len() < 32 {
            return Err(ErrorBhg::ArchivoCorrupto(
                "índice central truncado (menor de 32 bytes)".to_owned(),
            ));
        }

        let (cuerpo, hash_guardado) = datos.split_at(datos.len() - 32);
        let hash_calculado = blake3::hash(cuerpo);
        if hash_calculado.as_bytes() != hash_guardado {
            return Err(ErrorBhg::IntegridadInvalida {
                entrada: "<índice central>".to_owned(),
                detalle: "la huella BLAKE3 del índice central no coincide".to_owned(),
            });
        }

        let mut cursor = LectorSlice::nuevo(cuerpo);

        let cantidad_bloques = usize::try_from(cursor.leer_u64()?).map_err(|_| {
            ErrorBhg::ArchivoCorrupto("cantidad de bloques fuera de rango".to_owned())
        })?;
        // Verificación rápida para evitar asignaciones desproporcionadas ante datos corruptos.
        if cantidad_bloques.saturating_mul(8) > cursor.restantes() {
            return Err(ErrorBhg::ArchivoCorrupto(
                "tabla de bloques inconsistente con el tamaño del índice".to_owned(),
            ));
        }
        let mut tabla_bloques = Vec::with_capacity(cantidad_bloques);
        for _ in 0..cantidad_bloques {
            tabla_bloques.push(cursor.leer_u64()?);
        }

        let cantidad_entradas = usize::try_from(cursor.leer_u64()?).map_err(|_| {
            ErrorBhg::ArchivoCorrupto("cantidad de entradas fuera de rango".to_owned())
        })?;
        let mut entradas = Vec::with_capacity(cantidad_entradas.min(4096));

        for _ in 0..cantidad_entradas {
            let ruta_len = usize::from(cursor.leer_u16()?);
            let ruta_bytes = cursor.leer_bytes(ruta_len)?;
            let ruta = std::str::from_utf8(ruta_bytes)
                .map_err(|_| ErrorBhg::ArchivoCorrupto("ruta no es UTF-8 válido".to_owned()))?
                .to_owned();

            let tipo = match cursor.leer_u8()? {
                0 => TipoEntrada::Archivo,
                1 => TipoEntrada::Directorio,
                2 => TipoEntrada::EnlaceSimbolico,
                otro => {
                    return Err(ErrorBhg::ArchivoCorrupto(format!(
                        "tipo de entrada desconocido en índice: {otro}"
                    )));
                }
            };

            let tamano_original = cursor.leer_u64()?;
            let permisos_unix = cursor.leer_u32()?;
            let modificado_unix_seg = cursor.leer_i64()?;
            let hash_slice = cursor.leer_bytes(32)?;
            let mut hash_blake3_archivo = [0u8; 32];
            hash_blake3_archivo.copy_from_slice(hash_slice);

            let enlace_len = usize::from(cursor.leer_u16()?);
            let enlace_bytes = cursor.leer_bytes(enlace_len)?;
            let objetivo_enlace = std::str::from_utf8(enlace_bytes)
                .map_err(|_| {
                    ErrorBhg::ArchivoCorrupto("objetivo de enlace no es UTF-8 válido".to_owned())
                })?
                .to_owned();

            let cant_segmentos = usize::try_from(cursor.leer_u32()?).map_err(|_| {
                ErrorBhg::ArchivoCorrupto("cantidad de segmentos fuera de rango".to_owned())
            })?;
            if cant_segmentos.saturating_mul(16) > cursor.restantes() {
                return Err(ErrorBhg::ArchivoCorrupto(
                    "lista de segmentos inconsistente con el tamaño del índice".to_owned(),
                ));
            }
            let mut segmentos = Vec::with_capacity(cant_segmentos);
            for _ in 0..cant_segmentos {
                let id_bloque = cursor.leer_u64()?;
                let desplazamiento_en_bloque = cursor.leer_u32()?;
                let longitud = cursor.leer_u32()?;
                segmentos.push(SegmentoBloque {
                    id_bloque,
                    desplazamiento_en_bloque,
                    longitud,
                });
            }

            entradas.push(EntradaIndice {
                ruta,
                tipo,
                tamano_original,
                permisos_unix,
                modificado_unix_seg,
                hash_blake3_archivo,
                objetivo_enlace,
                segmentos,
            });
        }

        if cursor.restantes() != 0 {
            return Err(ErrorBhg::ArchivoCorrupto(
                "sobran bytes inesperados al final del índice central".to_owned(),
            ));
        }

        Ok(Self {
            tabla_bloques,
            entradas,
        })
    }
}

/// Pie fijo de 64 bytes situado al final de todo archivo `.bhg`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PieBhg {
    /// Desplazamiento absoluto donde comienza el índice central.
    pub offset_indice: u64,
    /// Tamaño almacenado del índice central en bytes.
    pub tamano_indice_almacenado: u64,
    /// Tamaño original sin comprimir del índice central en bytes.
    pub tamano_indice_original: u64,
    /// Número total de bloques escritos.
    pub total_bloques: u64,
    /// Nonce AEAD del índice (ceros si no está cifrado).
    pub nonce_indice: [u8; 24],
    /// Versión del pie (siempre `1` en v1.0).
    pub version_pie: u32,
}

impl PieBhg {
    /// Serializa el pie fijo en 64 bytes.
    #[must_use]
    pub fn a_bytes(&self) -> [u8; TAMANO_PIE] {
        let mut buf = [0u8; TAMANO_PIE];
        buf[0..8].copy_from_slice(&self.offset_indice.to_le_bytes());
        buf[8..16].copy_from_slice(&self.tamano_indice_almacenado.to_le_bytes());
        buf[16..24].copy_from_slice(&self.tamano_indice_original.to_le_bytes());
        buf[24..32].copy_from_slice(&self.total_bloques.to_le_bytes());
        buf[32..56].copy_from_slice(&self.nonce_indice);
        buf[56..60].copy_from_slice(&self.version_pie.to_le_bytes());
        buf[60..64].copy_from_slice(&FIRMA_CIERRE);
        buf
    }

    /// Deserializa y valida el pie fijo desde 64 bytes.
    pub fn desde_bytes(buf: &[u8; TAMANO_PIE]) -> ResultadoBhg<Self> {
        if buf[60..64] != FIRMA_CIERRE {
            return Err(ErrorBhg::ArchivoCorrupto(
                "firma de cierre inválida: el archivo .bhg puede estar truncado".to_owned(),
            ));
        }

        let offset_indice = u64::from_le_bytes([
            buf[0], buf[1], buf[2], buf[3], buf[4], buf[5], buf[6], buf[7],
        ]);
        let tamano_indice_almacenado = u64::from_le_bytes([
            buf[8], buf[9], buf[10], buf[11], buf[12], buf[13], buf[14], buf[15],
        ]);
        let tamano_indice_original = u64::from_le_bytes([
            buf[16], buf[17], buf[18], buf[19], buf[20], buf[21], buf[22], buf[23],
        ]);
        let total_bloques = u64::from_le_bytes([
            buf[24], buf[25], buf[26], buf[27], buf[28], buf[29], buf[30], buf[31],
        ]);

        let mut nonce_indice = [0u8; 24];
        nonce_indice.copy_from_slice(&buf[32..56]);

        let version_pie = u32::from_le_bytes([buf[56], buf[57], buf[58], buf[59]]);
        if version_pie != 1 {
            return Err(ErrorBhg::FormatoNoSoportado(format!(
                "versión de pie .bhg no soportada: {version_pie}"
            )));
        }

        if tamano_indice_original > LIMITE_TAMANO_INDICE_ORIGINAL {
            return Err(ErrorBhg::LimiteSeguridadExcedido(format!(
                "el índice central supera el límite seguro ({LIMITE_TAMANO_INDICE_ORIGINAL} bytes)"
            )));
        }

        Ok(Self {
            offset_indice,
            tamano_indice_almacenado,
            tamano_indice_original,
            total_bloques,
            nonce_indice,
            version_pie,
        })
    }
}

/// Lector auxiliar seguro sobre un slice de bytes sin `unsafe`.
struct LectorSlice<'a> {
    datos: &'a [u8],
    pos: usize,
}

impl<'a> LectorSlice<'a> {
    const fn nuevo(datos: &'a [u8]) -> Self {
        Self { datos, pos: 0 }
    }

    const fn restantes(&self) -> usize {
        self.datos.len().saturating_sub(self.pos)
    }

    fn leer_bytes(&mut self, cantidad: usize) -> ResultadoBhg<&'a [u8]> {
        let fin = self
            .pos
            .checked_add(cantidad)
            .ok_or_else(|| ErrorBhg::ArchivoCorrupto("desbordamiento leyendo índice".to_owned()))?;
        if fin > self.datos.len() {
            return Err(ErrorBhg::ArchivoCorrupto(
                "fin inesperado de datos en el índice central".to_owned(),
            ));
        }
        let trozo = &self.datos[self.pos..fin];
        self.pos = fin;
        Ok(trozo)
    }

    fn leer_u8(&mut self) -> ResultadoBhg<u8> {
        Ok(self.leer_bytes(1)?[0])
    }

    fn leer_u16(&mut self) -> ResultadoBhg<u16> {
        let b = self.leer_bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn leer_u32(&mut self) -> ResultadoBhg<u32> {
        let b = self.leer_bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn leer_u64(&mut self) -> ResultadoBhg<u64> {
        let b = self.leer_bytes(8)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn leer_i64(&mut self) -> ResultadoBhg<i64> {
        let b = self.leer_bytes(8)?;
        Ok(i64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn roundtrip_cabecera_bloque_y_pie() {
        let cab = CabeceraBhg {
            version_mayor: VERSION_MAYOR,
            version_menor: VERSION_MENOR,
            banderas: BANDERA_METADATOS_UNIX,
            perfil: PerfilCompresion::Ultra,
            algoritmo_defecto: AlgoritmoBloque::Zstd,
            tamano_bloque_objetivo: 8 * 1024 * 1024,
        };
        let bytes = cab.a_bytes();
        assert_eq!(
            CabeceraBhg::desde_bytes(&bytes).expect("cabecera válida"),
            cab
        );

        let bloque = CabeceraBloque {
            id_bloque: 42,
            tamano_original: 1024,
            tamano_almacenado: 512,
            algoritmo: AlgoritmoBloque::Zstd,
            nonce_aead: [7u8; 24],
            hash_blake3: [9u8; 32],
        };
        let bytes_b = bloque.a_bytes();
        assert_eq!(
            CabeceraBloque::desde_bytes(&bytes_b).expect("bloque válido"),
            bloque
        );

        let pie = PieBhg {
            offset_indice: 12_345,
            tamano_indice_almacenado: 300,
            tamano_indice_original: 900,
            total_bloques: 5,
            nonce_indice: [0u8; 24],
            version_pie: 1,
        };
        let bytes_p = pie.a_bytes();
        assert_eq!(PieBhg::desde_bytes(&bytes_p).expect("pie válido"), pie);
    }

    #[test]
    fn roundtrip_indice_central_y_deteccion_alteracion() {
        let indice = IndiceCentral {
            tabla_bloques: vec![32, 4096],
            entradas: vec![EntradaIndice {
                ruta: "carpeta/hola.txt".to_owned(),
                tipo: TipoEntrada::Archivo,
                tamano_original: 12,
                permisos_unix: 0o644,
                modificado_unix_seg: 1_700_000_000,
                hash_blake3_archivo: *blake3::hash(b"hola mundo!\n").as_bytes(),
                objetivo_enlace: String::new(),
                segmentos: vec![SegmentoBloque {
                    id_bloque: 0,
                    desplazamiento_en_bloque: 0,
                    longitud: 12,
                }],
            }],
        };

        let mut serializado = indice.a_bytes().expect("serialización correcta");
        let recuperado =
            IndiceCentral::desde_bytes(&serializado).expect("deserialización correcta");
        assert_eq!(recuperado, indice);

        // Alterar un solo bit debe disparar ErrorBhg::IntegridadInvalida.
        serializado[0] ^= 0x01;
        assert!(matches!(
            IndiceCentral::desde_bytes(&serializado),
            Err(ErrorBhg::IntegridadInvalida { .. })
        ));
    }
}
