//! # `bhg_nucleo`
//!
//! Motor principal de **bhG**, el compresor y descompresor de archivos multiplataforma
//! desarrollado por **buenhijoGames**.
//!
//! Este crate centraliza toda la lógica de negocio sin depender de ninguna interfaz
//! concreta (CLI o GUI):
//! - Compresión y descompresión del formato propio de alto rendimiento (`.bhg`).
//! - Soporte para formatos estándar (`.zip`, `.tar.gz`, `.tar.zst`, `.tar.xz`, `.7z`).
//! - Cifrado autenticado moderno y verificación de integridad con BLAKE3.
//! - Validación estricta de seguridad (protección contra *Zip Slip* y *Zip Bombs*).

/// Nombre oficial de la aplicación.
pub const NOMBRE_APLICACION: &str = "bhG";

/// Versión actual del núcleo, sincronizada con `Cargo.toml`.
pub const VERSION_APLICACION: &str = env!("CARGO_PKG_VERSION");

/// Perfil de compresión seleccionable por el usuario.
///
/// Cada perfil ajusta el equilibrio entre velocidad de procesamiento y
/// ratio de compresión final.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PerfilCompresion {
    /// Prioriza la máxima velocidad con un consumo mínimo de CPU.
    Rapido,
    /// Equilibrio óptimo entre velocidad y tamaño final (valor por defecto).
    #[default]
    Equilibrado,
    /// Prioriza la máxima reducción de tamaño posible.
    Ultra,
}

/// Formatos de archivo soportados por **bhG** en su primera versión.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatoArchivo {
    /// Formato propio de alto rendimiento de bhG (`.bhg`).
    Bhg,
    /// Formato estándar ZIP (`.zip`).
    Zip,
    /// Archivo TAR comprimido con Gzip (`.tar.gz`).
    TarGz,
    /// Archivo TAR comprimido con Zstandard (`.tar.zst`).
    TarZst,
    /// Archivo TAR comprimido con XZ/LZMA2 (`.tar.xz`).
    TarXz,
    /// Formato estándar 7-Zip (`.7z`).
    SieteZ,
}

impl FormatoArchivo {
    /// Devuelve la extensión principal asociada al formato (sin el punto inicial).
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Bhg => "bhg",
            Self::Zip => "zip",
            Self::TarGz => "tar.gz",
            Self::TarZst => "tar.zst",
            Self::TarXz => "tar.xz",
            Self::SieteZ => "7z",
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn perfil_por_defecto_es_equilibrado() {
        assert_eq!(PerfilCompresion::default(), PerfilCompresion::Equilibrado);
    }

    #[test]
    fn extensiones_de_formatos_son_correctas() {
        assert_eq!(FormatoArchivo::Bhg.extension(), "bhg");
        assert_eq!(FormatoArchivo::Zip.extension(), "zip");
        assert_eq!(FormatoArchivo::TarGz.extension(), "tar.gz");
        assert_eq!(FormatoArchivo::TarZst.extension(), "tar.zst");
        assert_eq!(FormatoArchivo::TarXz.extension(), "tar.xz");
        assert_eq!(FormatoArchivo::SieteZ.extension(), "7z");
    }
}
