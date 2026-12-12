//! Cifrado autenticado del formato `.bhg` (v1.0).
//!
//! Implementa el esquema criptográfico especificado en `docs/ESPECIFICACION_BHG.md`:
//! - **KDF:** `Argon2id` con sal aleatoria de 32 bytes generada por el CSPRNG del SO.
//! - **AEAD:** `XChaCha20-Poly1305` con nonces aleatorios de 24 bytes y Datos Asociados
//!   Autenticados (AAD) vinculados a la cabecera del archivo e identificador de bloque.
//! - **Higiene en memoria:** borrado seguro de claves derivadas mediante [`zeroize::Zeroizing`].

use std::fmt;

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

use crate::error::{ErrorBhg, ResultadoBhg};
use crate::formato_bhg::binario::{AlgoritmoBloque, TAMANO_CABECERA};

/// Tamaño exacto en bytes de la sección de parámetros de cifrado en `.bhg`.
pub const TAMANO_PARAMETROS_CIFRADO: usize = 48;

/// Código de algoritmo KDF para Argon2id.
pub const KDF_ARGON2ID: u8 = 1;

/// Código de algoritmo AEAD para XChaCha20-Poly1305.
pub const AEAD_XCHACHA20_POLY1305: u8 = 1;

/// Memoria por defecto de Argon2id en KiB (64 MiB).
pub const ARGON2_MEMORIA_DEFECTO_KIB: u32 = 65_536;

/// Iteraciones por defecto de Argon2id.
pub const ARGON2_ITERACIONES_DEFECTO: u32 = 3;

/// Carriles de paralelismo por defecto de Argon2id.
pub const ARGON2_PARALELISMO_DEFECTO: u32 = 4;

/// Límite defensivo máximo de memoria Argon2id aceptado al leer un archivo (1 GiB)
/// para evitar ataques de denegación de servicio por agotamiento de RAM.
const LIMITE_MAX_ARGON2_MEMORIA_KIB: u32 = 1024 * 1024;

/// Límite defensivo máximo de iteraciones Argon2id aceptado al leer un archivo.
const LIMITE_MAX_ARGON2_ITERACIONES: u32 = 64;

/// Etiqueta de dominio fija usada en el AAD del índice central.
const ETIQUETA_AAD_INDICE: &[u8; 13] = b"INDICE_BHG_V1";

/// Clave simétrica maestra de 256 bits protegida con borrado seguro en memoria.
pub struct ClaveMaestra {
    bytes: Zeroizing<[u8; 32]>,
}

impl ClaveMaestra {
    /// Expone los bytes de la clave únicamente dentro del módulo de cifrado.
    fn como_bytes(&self) -> &[u8; 32] {
        &self.bytes
    }
}

impl fmt::Debug for ClaveMaestra {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ClaveMaestra([OCULTA])")
    }
}

/// Parámetros criptográficos de 48 bytes almacenados tras la cabecera fija
/// cuando un archivo `.bhg` está cifrado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParametrosCifrado {
    /// Identificador del algoritmo KDF (`1 = Argon2id`).
    pub algoritmo_kdf: u8,
    /// Identificador del algoritmo AEAD (`1 = XChaCha20-Poly1305`).
    pub algoritmo_aead: u8,
    /// Memoria de Argon2id en KiB.
    pub argon2_memoria_kib: u32,
    /// Número de iteraciones de Argon2id.
    pub argon2_iteraciones: u32,
    /// Carriles de paralelismo de Argon2id.
    pub argon2_paralelismo: u32,
    /// Sal criptográfica aleatoria de 32 bytes.
    pub sal_kdf: [u8; 32],
}

impl ParametrosCifrado {
    /// Genera nuevos parámetros seguros con sal aleatoria del CSPRNG del sistema.
    pub fn generar_por_defecto() -> ResultadoBhg<Self> {
        Self::generar_con_parametros(
            ARGON2_MEMORIA_DEFECTO_KIB,
            ARGON2_ITERACIONES_DEFECTO,
            ARGON2_PARALELISMO_DEFECTO,
        )
    }

    /// Genera parámetros con costes Argon2id explícitos y sal aleatoria nueva.
    pub fn generar_con_parametros(
        memoria_kib: u32,
        iteraciones: u32,
        paralelismo: u32,
    ) -> ResultadoBhg<Self> {
        let mut sal_kdf = [0u8; 32];
        llenar_aleatorio(&mut sal_kdf)?;

        Ok(Self {
            algoritmo_kdf: KDF_ARGON2ID,
            algoritmo_aead: AEAD_XCHACHA20_POLY1305,
            argon2_memoria_kib: memoria_kib,
            argon2_iteraciones: iteraciones,
            argon2_paralelismo: paralelismo,
            sal_kdf,
        })
    }

    /// Serializa los parámetros en un arreglo fijo de 48 bytes.
    #[must_use]
    pub fn a_bytes(&self) -> [u8; TAMANO_PARAMETROS_CIFRADO] {
        let mut buf = [0u8; TAMANO_PARAMETROS_CIFRADO];
        buf[0] = self.algoritmo_kdf;
        buf[1] = self.algoritmo_aead;
        // Bytes 2..4 reservados en cero.
        buf[4..8].copy_from_slice(&self.argon2_memoria_kib.to_le_bytes());
        buf[8..12].copy_from_slice(&self.argon2_iteraciones.to_le_bytes());
        buf[12..16].copy_from_slice(&self.argon2_paralelismo.to_le_bytes());
        buf[16..48].copy_from_slice(&self.sal_kdf);
        buf
    }

    /// Deserializa y valida los parámetros de cifrado desde 48 bytes.
    pub fn desde_bytes(buf: &[u8; TAMANO_PARAMETROS_CIFRADO]) -> ResultadoBhg<Self> {
        let algoritmo_kdf = buf[0];
        let algoritmo_aead = buf[1];

        if algoritmo_kdf != KDF_ARGON2ID {
            return Err(ErrorBhg::FormatoNoSoportado(format!(
                "algoritmo KDF no soportado: {algoritmo_kdf}"
            )));
        }
        if algoritmo_aead != AEAD_XCHACHA20_POLY1305 {
            return Err(ErrorBhg::FormatoNoSoportado(format!(
                "algoritmo AEAD no soportado: {algoritmo_aead}"
            )));
        }

        let argon2_memoria_kib = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
        let argon2_iteraciones = u32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]);
        let argon2_paralelismo = u32::from_le_bytes([buf[12], buf[13], buf[14], buf[15]]);

        if argon2_memoria_kib == 0
            || argon2_memoria_kib > LIMITE_MAX_ARGON2_MEMORIA_KIB
            || argon2_iteraciones == 0
            || argon2_iteraciones > LIMITE_MAX_ARGON2_ITERACIONES
            || argon2_paralelismo == 0
        {
            return Err(ErrorBhg::LimiteSeguridadExcedido(
                "parámetros Argon2id fuera de rango seguro".to_owned(),
            ));
        }

        let mut sal_kdf = [0u8; 32];
        sal_kdf.copy_from_slice(&buf[16..48]);

        Ok(Self {
            algoritmo_kdf,
            algoritmo_aead,
            argon2_memoria_kib,
            argon2_iteraciones,
            argon2_paralelismo,
            sal_kdf,
        })
    }

    /// Deriva la clave simétrica maestra de 32 bytes a partir de la contraseña del usuario.
    pub fn derivar_clave(&self, contrasena: &str) -> ResultadoBhg<ClaveMaestra> {
        if contrasena.is_empty() {
            return Err(ErrorBhg::ConfiguracionInvalida(
                "la contraseña no puede estar vacía".to_owned(),
            ));
        }

        let params = Params::new(
            self.argon2_memoria_kib,
            self.argon2_iteraciones,
            self.argon2_paralelismo,
            Some(32),
        )
        .map_err(|e| {
            ErrorBhg::ConfiguracionInvalida(format!("parámetros Argon2id inválidos: {e}"))
        })?;

        let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
        let mut salida = Zeroizing::new([0u8; 32]);
        argon2
            .hash_password_into(contrasena.as_bytes(), &self.sal_kdf, salida.as_mut())
            .map_err(|e| {
                ErrorBhg::Compresion(format!("error derivando clave con Argon2id: {e}"))
            })?;

        Ok(ClaveMaestra { bytes: salida })
    }
}

/// Construye los Datos Asociados Autenticados (AAD) para un bloque de datos.
///
/// Vincula criptográficamente el bloque con la cabecera fija del archivo,
/// su `id_bloque`, su tamaño original y el algoritmo empleado.
#[must_use]
pub fn construir_aad_bloque(
    cabecera_bytes: &[u8; TAMANO_CABECERA],
    id_bloque: u64,
    tamano_original: u32,
    algoritmo: AlgoritmoBloque,
) -> [u8; 45] {
    let mut aad = [0u8; 45];
    aad[0..32].copy_from_slice(cabecera_bytes);
    aad[32..40].copy_from_slice(&id_bloque.to_le_bytes());
    aad[40..44].copy_from_slice(&tamano_original.to_le_bytes());
    aad[44] = algoritmo as u8;
    aad
}

/// Construye los Datos Asociados Autenticados (AAD) para el índice central.
#[must_use]
pub fn construir_aad_indice(
    cabecera_bytes: &[u8; TAMANO_CABECERA],
    total_bloques: u64,
) -> [u8; 53] {
    let mut aad = [0u8; 53];
    aad[0..32].copy_from_slice(cabecera_bytes);
    aad[32..45].copy_from_slice(ETIQUETA_AAD_INDICE);
    aad[45..53].copy_from_slice(&total_bloques.to_le_bytes());
    aad
}

/// Cifra `datos` usando `XChaCha20-Poly1305` con un nonce aleatorio nuevo de 24 bytes.
pub fn cifrar_aead(
    clave: &ClaveMaestra,
    datos: &[u8],
    aad: &[u8],
) -> ResultadoBhg<([u8; 24], Vec<u8>)> {
    let mut nonce_bytes = [0u8; 24];
    llenar_aleatorio(&mut nonce_bytes)?;

    let cifrador = XChaCha20Poly1305::new(clave.como_bytes().into());
    let nonce = XNonce::from_slice(&nonce_bytes);
    let texto_cifrado = cifrador
        .encrypt(nonce, Payload { msg: datos, aad })
        .map_err(|_| {
            ErrorBhg::Compresion("fallo al cifrar bloque con XChaCha20-Poly1305".to_owned())
        })?;

    Ok((nonce_bytes, texto_cifrado))
}

/// Descifra y autentica `texto_cifrado` usando `XChaCha20-Poly1305`.
///
/// Si la contraseña es incorrecta o si los datos o el AAD han sido alterados,
/// devuelve [`ErrorBhg::ContrasenaIncorrecta`].
pub fn descifrar_aead(
    clave: &ClaveMaestra,
    nonce_bytes: &[u8; 24],
    texto_cifrado: &[u8],
    aad: &[u8],
) -> ResultadoBhg<Vec<u8>> {
    let cifrador = XChaCha20Poly1305::new(clave.como_bytes().into());
    let nonce = XNonce::from_slice(nonce_bytes);
    cifrador
        .decrypt(
            nonce,
            Payload {
                msg: texto_cifrado,
                aad,
            },
        )
        .map_err(|_| ErrorBhg::ContrasenaIncorrecta)
}

/// Llena un búfer con bytes criptográficamente aleatorios del sistema operativo.
fn llenar_aleatorio(destino: &mut [u8]) -> ResultadoBhg<()> {
    getrandom::fill(destino).map_err(|e| {
        ErrorBhg::Compresion(format!(
            "no se pudieron obtener bytes aleatorios seguros del sistema: {e}"
        ))
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn roundtrip_parametros_y_cifrado_aead() {
        // Parámetros ligeros exclusivamente para rapidez en pruebas unitarias.
        let params =
            ParametrosCifrado::generar_con_parametros(1024, 1, 1).expect("generar parámetros");
        let bytes = params.a_bytes();
        assert_eq!(
            ParametrosCifrado::desde_bytes(&bytes).expect("deserializar parámetros"),
            params
        );

        let clave = params
            .derivar_clave("clave-super-secreta")
            .expect("derivar clave");
        let clave_erronea = params
            .derivar_clave("otra-clave")
            .expect("derivar clave errónea");

        let aad = b"cabecera_prueba_aad";
        let mensaje = b"Datos confidenciales de bhG";

        let (nonce, cifrado) = cifrar_aead(&clave, mensaje, aad).expect("cifrar");
        assert_ne!(cifrado.as_slice(), mensaje);

        let recuperado = descifrar_aead(&clave, &nonce, &cifrado, aad).expect("descifrar");
        assert_eq!(recuperado.as_slice(), mensaje);

        // Contraseña errónea debe fallar autenticación.
        assert!(matches!(
            descifrar_aead(&clave_erronea, &nonce, &cifrado, aad),
            Err(ErrorBhg::ContrasenaIncorrecta)
        ));

        // Alterar AAD debe fallar autenticación.
        assert!(matches!(
            descifrar_aead(&clave, &nonce, &cifrado, b"aad_distinto"),
            Err(ErrorBhg::ContrasenaIncorrecta)
        ));
    }
}
