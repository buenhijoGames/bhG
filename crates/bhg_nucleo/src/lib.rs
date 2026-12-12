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

pub mod error;
pub mod formato_7z;
pub mod formato_bhg;
pub mod formato_tar;
pub mod formato_zip;
pub mod motor;
pub mod opciones;
pub mod progreso;
pub mod rasgos;
pub mod seguridad;
pub mod utilidades;

pub use error::{ErrorBhg, ResultadoBhg};
pub use formato_7z::FormatoSieteZ;
pub use formato_bhg::FormatoBhg;
pub use formato_tar::{CompresionTar, FormatoTar};
pub use formato_zip::FormatoZip;
pub use motor::{MotorBhg, detectar_formato_archivo, detectar_formato_por_firma};
pub use opciones::{
    FormatoArchivo, LimitesSeguridad, OpcionesCompresion, OpcionesExtraccion, PerfilCompresion,
    PoliticaEnlaces, PoliticaSobrescritura,
};
pub use progreso::{
    ControlCancelacion, EtapaOperacion, ObservadorProgreso, ObservadorVacio, ProgresoOperacion,
};
pub use rasgos::{Archivador, EntradaArchivo, Extractor, Inspector, ResumenOperacion, TipoEntrada};
pub use seguridad::{
    ControladorLimites, resolver_ruta_destino, validar_enlace_simbolico, validar_ruta_entrada,
};

/// Nombre oficial de la aplicación.
pub const NOMBRE_APLICACION: &str = "bhG";

/// Versión actual del núcleo, sincronizada con `Cargo.toml`.
pub const VERSION_APLICACION: &str = env!("CARGO_PKG_VERSION");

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
