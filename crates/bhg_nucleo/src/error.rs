//! Definición de errores tipados del núcleo de **bhG**.
//!
//! Todos los errores se expresan en español claro y descriptivo para poder
//! mostrarse directamente al usuario tanto en la CLI como en la GUI.
//! Implementado con la biblioteca estándar sin dependencias externas.

use std::error::Error;
use std::fmt;
use std::path::PathBuf;

/// Alias de resultado estándar para todas las operaciones de `bhg_nucleo`.
pub type ResultadoBhg<T> = Result<T, ErrorBhg>;

/// Errores que pueden producirse durante el archivado, extracción, cifrado
/// o verificación de archivos en **bhG**.
#[derive(Debug)]
pub enum ErrorBhg {
    /// Error de lectura o escritura en disco o flujo de datos.
    EntradaSalida(std::io::Error),

    /// El formato solicitado o detectado no está soportado.
    FormatoNoSoportado(String),

    /// El archivo comprimido está dañado, truncado o no cumple la especificación.
    ArchivoCorrupto(String),

    /// La verificación de integridad (por ejemplo, BLAKE3 o CRC) ha fallado.
    IntegridadInvalida {
        /// Ruta lógica de la entrada afectada.
        entrada: String,
        /// Detalle técnico del fallo de verificación.
        detalle: String,
    },

    /// El archivo está cifrado y no se proporcionó contraseña.
    ContrasenaRequerida,

    /// La contraseña introducida no descifra el archivo correctamente.
    ContrasenaIncorrecta,

    /// Se detectó una ruta potencialmente peligrosa (por ejemplo, intento de *Zip Slip*).
    RutaInsegura {
        /// Ruta sospechosa encontrada dentro del archivo comprimido.
        ruta: String,
        /// Motivo concreto por el que fue rechazada.
        motivo: String,
    },

    /// Se superó un límite de seguridad configurado (por ejemplo, posible *Zip Bomb*).
    LimiteSeguridadExcedido(String),

    /// La operación fue cancelada explícitamente por el usuario.
    OperacionCancelada,

    /// El archivo de destino ya existe y la política impide sobrescribirlo.
    ArchivoYaExiste(PathBuf),

    /// Error interno del códec durante la compresión.
    Compresion(String),

    /// Error interno del códec durante la descompresión.
    Descompresion(String),

    /// Algún parámetro de configuración proporcionado es inválido.
    ConfiguracionInvalida(String),
}

impl fmt::Display for ErrorBhg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EntradaSalida(err) => write!(f, "Error de entrada/salida: {err}"),
            Self::FormatoNoSoportado(fmt_nombre) => {
                write!(f, "Formato no soportado: {fmt_nombre}")
            }
            Self::ArchivoCorrupto(detalle) => write!(f, "Archivo dañado o inválido: {detalle}"),
            Self::IntegridadInvalida { entrada, detalle } => {
                write!(f, "Fallo de integridad en '{entrada}': {detalle}")
            }
            Self::ContrasenaRequerida => {
                write!(f, "Este archivo está cifrado y requiere contraseña.")
            }
            Self::ContrasenaIncorrecta => {
                write!(f, "Contraseña incorrecta o datos autenticados alterados.")
            }
            Self::RutaInsegura { ruta, motivo } => {
                write!(
                    f,
                    "Ruta insegura bloqueada por seguridad ('{ruta}'): {motivo}"
                )
            }
            Self::LimiteSeguridadExcedido(detalle) => {
                write!(f, "Límite de seguridad excedido: {detalle}")
            }
            Self::OperacionCancelada => write!(f, "Operación cancelada por el usuario."),
            Self::ArchivoYaExiste(ruta) => {
                write!(
                    f,
                    "El destino ya existe y no se permite sobrescribir: {}",
                    ruta.display()
                )
            }
            Self::Compresion(detalle) => write!(f, "Error durante la compresión: {detalle}"),
            Self::Descompresion(detalle) => write!(f, "Error durante la descompresión: {detalle}"),
            Self::ConfiguracionInvalida(detalle) => {
                write!(f, "Configuración inválida: {detalle}")
            }
        }
    }
}

impl Error for ErrorBhg {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::EntradaSalida(err) => Some(err),
            _ => None,
        }
    }
}

impl From<std::io::Error> for ErrorBhg {
    fn from(err: std::io::Error) -> Self {
        Self::EntradaSalida(err)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn mensajes_de_error_en_espanol_son_claros() {
        let error = ErrorBhg::RutaInsegura {
            ruta: "../../etc/passwd".to_owned(),
            motivo: "contiene salto a directorio padre".to_owned(),
        };
        let texto = error.to_string();
        assert!(texto.contains("Ruta insegura bloqueada"));
        assert!(texto.contains("../../etc/passwd"));
    }
}
