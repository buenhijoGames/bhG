//! Barra de progreso visual y utilidades de formato para la CLI `bhg`.

use std::sync::Mutex;
use std::time::Duration;

use bhg_nucleo::{EtapaOperacion, ObservadorProgreso, ProgresoOperacion};
use indicatif::{ProgressBar, ProgressStyle};

/// Observador de progreso basado en `indicatif` para mostrar barras fluidas en terminal.
pub struct ObservadorCli {
    barra: Mutex<ProgressBar>,
}

impl ObservadorCli {
    /// Crea un nuevo observador con una barra de progreso estilizada.
    #[must_use]
    pub fn nuevo() -> Self {
        let barra = ProgressBar::new_spinner();
        let estilo = ProgressStyle::with_template(
            "{spinner:.cyan} [{elapsed_precise}] {prefix:.bold} {wide_bar:.cyan/blue} {bytes}/{total_bytes} ({bytes_per_sec}, ETA {eta}) {msg}",
        )
        .unwrap_or_else(|_| ProgressStyle::default_bar())
        .progress_chars("█▓▒░ ");
        barra.set_style(estilo);
        barra.enable_steady_tick(Duration::from_millis(80));
        Self {
            barra: Mutex::new(barra),
        }
    }

    /// Finaliza y limpia la barra de progreso al terminar la operación.
    pub fn finalizar(&self) {
        if let Ok(barra) = self.barra.lock() {
            barra.finish_and_clear();
        }
    }
}

impl ObservadorProgreso for ObservadorCli {
    fn actualizar(&self, progreso: &ProgresoOperacion) {
        let Ok(barra) = self.barra.lock() else {
            return;
        };

        let etiqueta = match progreso.etapa {
            EtapaOperacion::Escaneando => "Escaneando",
            EtapaOperacion::Comprimiendo => "Comprimiendo",
            EtapaOperacion::Extrayendo => "Extrayendo",
            EtapaOperacion::Verificando => "Verificando",
            EtapaOperacion::Finalizando => "Finalizando",
        };
        barra.set_prefix(etiqueta);

        if let Some(total) = progreso.bytes_totales {
            barra.set_length(total.max(1));
            barra.set_position(progreso.bytes_procesados.min(total.max(1)));
        } else {
            barra.set_position(progreso.bytes_procesados);
        }

        if let Some(ref archivo) = progreso.archivo_actual {
            barra.set_message(archivo.clone());
        } else {
            barra.set_message(String::new());
        }
    }
}

/// Formatea una cantidad de bytes en unidades legibles (B, KiB, MiB, GiB, TiB).
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn formatear_bytes(bytes: u64) -> String {
    const UNIDADES: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut valor = bytes as f64;
    let mut idx = 0;

    while valor >= 1024.0 && idx < UNIDADES.len() - 1 {
        valor /= 1024.0;
        idx += 1;
    }

    if idx == 0 {
        format!("{bytes} B")
    } else {
        format!("{valor:.2} {}", UNIDADES[idx])
    }
}

/// Formatea la velocidad media en MB/s a partir de los bytes y la duración.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn formatear_velocidad(bytes: u64, duracion: Duration) -> String {
    let segs = duracion.as_secs_f64();
    if segs <= 0.000_001 {
        return "instantáneo".to_owned();
    }
    let mib_por_seg = (bytes as f64) / (1024.0 * 1024.0) / segs;
    format!("{mib_por_seg:.1} MiB/s")
}
