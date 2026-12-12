//! Rasgos (*traits*) comunes y metadatos de entradas para todos los formatos
//! soportados por **bhG**.
//!
//! Gracias a esta abstracción, tanto el formato propio `.bhg` como los formatos
//! estándar (`.zip`, `.tar.*`, `.7z`) se operan de forma homogénea desde la CLI
//! y la interfaz gráfica.

use std::path::Path;
use std::time::Duration;

use crate::error::ResultadoBhg;
use crate::opciones::{OpcionesCompresion, OpcionesExtraccion};
use crate::progreso::{ControlCancelacion, ObservadorProgreso};

/// Tipo de elemento almacenado dentro de un archivo comprimido.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TipoEntrada {
    /// Archivo regular con contenido en bytes.
    Archivo,
    /// Directorio (carpeta).
    Directorio,
    /// Enlace simbólico a otra ruta.
    EnlaceSimbolico,
}

/// Metadatos de una entrada individual dentro de un archivo comprimido.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntradaArchivo {
    /// Ruta relativa normalizada con separador `/` (estilo POSIX).
    pub ruta: String,
    /// Tipo de entrada (archivo, directorio o enlace simbólico).
    pub tipo: TipoEntrada,
    /// Tamaño original sin comprimir en bytes.
    pub tamano_original: u64,
    /// Tamaño comprimido en bytes, si el formato lo expone por entrada.
    pub tamano_comprimido: Option<u64>,
    /// Indica si la entrada está cifrada.
    pub cifrado: bool,
    /// Permisos Unix opcionales (por ejemplo `0o644` o `0o755`).
    pub permisos_unix: Option<u32>,
    /// Huella BLAKE3 hexadecimal opcional para verificación de integridad.
    pub huella_blake3: Option<String>,
}

/// Resumen estadístico devuelto al finalizar una compresión o extracción.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResumenOperacion {
    /// Cantidad total de entradas procesadas.
    pub entradas_procesadas: u64,
    /// Bytes totales de entrada leídos.
    pub bytes_entrada: u64,
    /// Bytes totales de salida escritos.
    pub bytes_salida: u64,
    /// Tiempo total invertido en la operación.
    pub duracion: Duration,
}

impl ResumenOperacion {
    /// Calcula el ahorro de espacio porcentual en compresión (puede ser negativo
    /// si los datos ya eran incompresibles).
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn porcentaje_ahorro(&self) -> f64 {
        if self.bytes_entrada == 0 {
            return 0.0;
        }
        let ratio = (self.bytes_salida as f64) / (self.bytes_entrada as f64);
        (1.0 - ratio) * 100.0
    }
}

/// Capacidad de empaquetar y comprimir rutas de origen en un archivo de destino.
pub trait Archivador {
    /// Comprime las rutas indicadas en `origenes` dentro del archivo `destino`.
    ///
    /// # Errores
    /// Devuelve [`crate::ErrorBhg`] si falla el acceso a disco, el códec,
    /// la configuración o si la operación es cancelada.
    fn comprimir(
        &self,
        origenes: &[&Path],
        destino: &Path,
        opciones: &OpcionesCompresion,
        observador: &dyn ObservadorProgreso,
        cancelacion: &ControlCancelacion,
    ) -> ResultadoBhg<ResumenOperacion>;
}

/// Capacidad de extraer el contenido de un archivo comprimido a un directorio destino.
pub trait Extractor {
    /// Extrae el archivo `origen` en el directorio `destino` aplicando todas las
    /// validaciones de seguridad configuradas en `opciones`.
    ///
    /// # Errores
    /// Devuelve [`crate::ErrorBhg`] si el archivo está corrupto, requiere contraseña,
    /// contiene rutas inseguras, supera los límites de seguridad o es cancelado.
    fn extraer(
        &self,
        origen: &Path,
        destino: &Path,
        opciones: &OpcionesExtraccion,
        observador: &dyn ObservadorProgreso,
        cancelacion: &ControlCancelacion,
    ) -> ResultadoBhg<ResumenOperacion>;
}

/// Capacidad de inspeccionar y verificar un archivo sin extraerlo a disco.
pub trait Inspector {
    /// Lista todas las entradas contenidas en `origen`.
    ///
    /// # Errores
    /// Devuelve [`crate::ErrorBhg`] si el archivo no puede abrirse, está corrupto
    /// o su índice está cifrado y requiere contraseña.
    fn listar(&self, origen: &Path, contrasena: Option<&str>) -> ResultadoBhg<Vec<EntradaArchivo>>;

    /// Comprueba la integridad completa del archivo sin escribir datos en disco.
    ///
    /// # Errores
    /// Devuelve [`crate::ErrorBhg`] si se detecta corrupción, fallo de integridad
    /// o cancelación.
    fn verificar(
        &self,
        origen: &Path,
        contrasena: Option<&str>,
        observador: &dyn ObservadorProgreso,
        cancelacion: &ControlCancelacion,
    ) -> ResultadoBhg<ResumenOperacion>;
}
