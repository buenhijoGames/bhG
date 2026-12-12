//! Sistema de reporte de progreso y cancelación cooperativa.
//!
//! Permite que tanto la interfaz CLI (barras de progreso) como la GUI en Iced
//! (indicadores en tiempo real y botón de cancelar) reciban actualizaciones
//! fluidas sin acoplar el motor a ninguna interfaz concreta.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Etapa actual dentro de una operación de archivado o extracción.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EtapaOperacion {
    /// Recorriendo directorios y calculando archivos a procesar.
    Escaneando,
    /// Comprimiendo bloques o entradas.
    Comprimiendo,
    /// Extrayendo archivos al destino.
    Extrayendo,
    /// Verificando integridad criptográfica o estructural.
    Verificando,
    /// Escribiendo índice final o cerrando recursos.
    Finalizando,
}

/// Instantánea del avance de una operación en curso.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgresoOperacion {
    /// Etapa en la que se encuentra la operación.
    pub etapa: EtapaOperacion,
    /// Bytes ya procesados hasta este momento.
    pub bytes_procesados: u64,
    /// Total estimado de bytes a procesar, si se conoce de antemano.
    pub bytes_totales: Option<u64>,
    /// Cantidad de archivos ya procesados.
    pub archivos_procesados: u64,
    /// Total estimado de archivos, si se conoce de antemano.
    pub archivos_totales: Option<u64>,
    /// Nombre o ruta relativa del archivo que se está procesando actualmente.
    pub archivo_actual: Option<String>,
}

impl ProgresoOperacion {
    /// Calcula el porcentaje de avance entre `0.0` y `100.0`, si se conoce el total.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn porcentaje(&self) -> Option<f64> {
        let total = self.bytes_totales?;
        if total == 0 {
            return Some(100.0);
        }
        let fraccion = (self.bytes_procesados.min(total) as f64) / (total as f64);
        Some(fraccion * 100.0)
    }
}

/// Rasgo que implementan los consumidores (CLI, GUI o pruebas) para recibir
/// notificaciones de progreso durante operaciones potencialmente largas.
pub trait ObservadorProgreso: Send + Sync {
    /// Recibe una nueva actualización de progreso.
    fn actualizar(&self, progreso: &ProgresoOperacion);
}

/// Implementación vacía de [`ObservadorProgreso`] que descarta todos los eventos
/// con coste cero.
#[derive(Debug, Default, Clone, Copy)]
pub struct ObservadorVacio;

impl ObservadorProgreso for ObservadorVacio {
    fn actualizar(&self, _progreso: &ProgresoOperacion) {}
}

/// Mecanismo ligero y seguro entre hilos para solicitar la cancelación
/// cooperativa de una operación en curso.
#[derive(Debug, Clone, Default)]
pub struct ControlCancelacion {
    cancelado: Arc<AtomicBool>,
}

impl ControlCancelacion {
    /// Crea un nuevo controlador en estado activo (no cancelado).
    #[must_use]
    pub fn nuevo() -> Self {
        Self::default()
    }

    /// Señala que la operación debe detenerse tan pronto como sea seguro.
    pub fn cancelar(&self) {
        self.cancelado.store(true, Ordering::SeqCst);
    }

    /// Indica si ya se ha solicitado la cancelación.
    #[must_use]
    pub fn esta_cancelado(&self) -> bool {
        self.cancelado.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn calculo_porcentaje_progreso() {
        let progreso = ProgresoOperacion {
            etapa: EtapaOperacion::Comprimiendo,
            bytes_procesados: 50,
            bytes_totales: Some(200),
            archivos_procesados: 1,
            archivos_totales: Some(4),
            archivo_actual: Some("datos.bin".to_owned()),
        };

        assert_eq!(progreso.porcentaje(), Some(25.0));
    }

    #[test]
    fn cancelacion_es_compartida_entre_clones() {
        let control = ControlCancelacion::nuevo();
        let copia = control.clone();

        assert!(!control.esta_cancelado());
        copia.cancelar();
        assert!(control.esta_cancelado());
    }
}
