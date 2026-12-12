//! Utilidades compartidas de alto rendimiento y robustez para todos los formatos
//! de `bhg_nucleo`.
//!
//! Incluye:
//! - [`GuardiaSalidaParcial`]: borra automáticamente el archivo de salida si una
//!   compresión falla o es cancelada.
//! - [`NotificadorThrottled`]: limita la frecuencia de notificaciones de progreso
//!   (~50 ms) para evitar contención de mutex manteniendo la UI fluida a 20 Hz.
//! - [`LectorControlado`]: envoltorio de [`std::io::Read`] que aporta cancelación
//!   instantánea (<50 ms) y progreso intra-archivo a cualquier formato (ZIP, TAR, 7z).
//! - [`coincide_filtro_entrada`]: extracción selectiva que soporta tanto archivos
//!   individuales como carpetas completas (`carpeta/...`).

use std::collections::HashSet;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::error::ErrorBhg;
use crate::progreso::{ControlCancelacion, EtapaOperacion, ObservadorProgreso, ProgresoOperacion};

/// Intervalo mínimo entre notificaciones de progreso intra-archivo (~50 ms).
const INTERVALO_PROGRESO: Duration = Duration::from_millis(50);

/// Guardián RAII que elimina automáticamente un archivo de salida incompleto si
/// la operación termina con error o cancelación antes de llamar a [`Self::confirmar`].
pub struct GuardiaSalidaParcial {
    ruta: PathBuf,
    confirmado: bool,
}

impl GuardiaSalidaParcial {
    /// Crea un guardián sobre el archivo `ruta`.
    #[must_use]
    pub fn nuevo(ruta: PathBuf) -> Self {
        Self {
            ruta,
            confirmado: false,
        }
    }

    /// Marca el archivo como completado correctamente para que no sea borrado al salir.
    pub const fn confirmar(&mut self) {
        self.confirmado = true;
    }
}

impl Drop for GuardiaSalidaParcial {
    fn drop(&mut self) {
        if !self.confirmado {
            let _ = fs::remove_file(&self.ruta);
        }
    }
}

/// Controlador de frecuencia (*throttling*) para emitir progreso fluido sin
/// saturar el mutex del observador en bucles muy rápidos.
pub struct NotificadorThrottled<'a> {
    observador: &'a dyn ObservadorProgreso,
    ultimo_envio: Instant,
    ha_enviado: bool,
}

impl<'a> NotificadorThrottled<'a> {
    /// Crea un nuevo notificador sobre `observador`.
    #[must_use]
    pub fn nuevo(observador: &'a dyn ObservadorProgreso) -> Self {
        Self {
            observador,
            ultimo_envio: Instant::now(),
            ha_enviado: false,
        }
    }

    /// Emite el progreso solo si han pasado al menos 50 ms desde el último envío
    /// (o si es el primer envío).
    pub fn actualizar_si_toca(&mut self, progreso: &ProgresoOperacion) {
        if !self.ha_enviado || self.ultimo_envio.elapsed() >= INTERVALO_PROGRESO {
            self.observador.actualizar(progreso);
            self.ultimo_envio = Instant::now();
            self.ha_enviado = true;
        }
    }

    /// Emite el progreso inmediatamente sin esperar al intervalo.
    pub fn forzar(&mut self, progreso: &ProgresoOperacion) {
        self.observador.actualizar(progreso);
        self.ultimo_envio = Instant::now();
        self.ha_enviado = true;
    }
}

/// Lector envoltorio que inyecta cancelación cooperativa instantánea y progreso
/// intra-archivo en bibliotecas externas (`tar`, `sevenz-rust2`, etc.).
pub struct LectorControlado<'a, 'b, R: Read> {
    interno: R,
    cancelacion: &'a ControlCancelacion,
    notificador: &'a mut NotificadorThrottled<'b>,
    etapa: EtapaOperacion,
    bytes_acumulados: &'a mut u64,
    bytes_totales: Option<u64>,
    archivos_procesados: u64,
    archivos_totales: Option<u64>,
    archivo_actual: String,
}

impl<'a, 'b, R: Read> LectorControlado<'a, 'b, R> {
    /// Crea un nuevo lector controlado sobre `interno`.
    #[allow(clippy::too_many_arguments)]
    pub fn nuevo(
        interno: R,
        cancelacion: &'a ControlCancelacion,
        notificador: &'a mut NotificadorThrottled<'b>,
        etapa: EtapaOperacion,
        bytes_acumulados: &'a mut u64,
        bytes_totales: Option<u64>,
        archivos_procesados: u64,
        archivos_totales: Option<u64>,
        archivo_actual: String,
    ) -> Self {
        Self {
            interno,
            cancelacion,
            notificador,
            etapa,
            bytes_acumulados,
            bytes_totales,
            archivos_procesados,
            archivos_totales,
            archivo_actual,
        }
    }
}

impl<R: Read> Read for LectorControlado<'_, '_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.cancelacion.esta_cancelado() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                ErrorBhg::OperacionCancelada.to_string(),
            ));
        }
        let leidos = self.interno.read(buf)?;
        if leidos > 0 {
            *self.bytes_acumulados = self
                .bytes_acumulados
                .saturating_add(u64::try_from(leidos).unwrap_or(0));
            self.notificador.actualizar_si_toca(&ProgresoOperacion {
                etapa: self.etapa,
                bytes_procesados: *self.bytes_acumulados,
                bytes_totales: self.bytes_totales,
                archivos_procesados: self.archivos_procesados,
                archivos_totales: self.archivos_totales,
                archivo_actual: Some(self.archivo_actual.clone()),
            });
        }
        Ok(leidos)
    }
}

/// Comprueba si `ruta_entrada` coincide con el conjunto de selección del usuario.
///
/// Soporta tanto coincidencias exactas de archivo como selección de carpetas
/// completas: si el usuario seleccionó `"proyecto/sub"`, coinciden tanto
/// `"proyecto/sub"` como cualquier descendiente `"proyecto/sub/..."`.
#[must_use]
pub fn coincide_filtro_entrada<S: std::hash::BuildHasher>(
    ruta_entrada: &str,
    filtro: &HashSet<&str, S>,
) -> bool {
    let limpia = ruta_entrada.trim_end_matches('/');
    if filtro.contains(ruta_entrada) || filtro.contains(limpia) {
        return true;
    }

    for &sel in filtro {
        let prefijo = sel.trim_end_matches('/');
        if !prefijo.is_empty()
            && let Some(resto) = limpia.strip_prefix(prefijo)
            && resto.starts_with('/')
        {
            return true;
        }
    }

    false
}

/// Comprueba si una ruta de entrada en disco coincide con el archivo destino de
/// salida (para evitar auto-inclusión recursiva si se guarda el paquete dentro
/// de la misma carpeta que se está comprimiendo).
#[must_use]
pub fn es_mismo_archivo_destino(candidato: &Path, destino_canonico: Option<&Path>) -> bool {
    let Some(dest) = destino_canonico else {
        return false;
    };
    fs::canonicalize(candidato).is_ok_and(|c| c == dest)
}

/// Resuelve una ruta canónica aproximada para el archivo destino (incluso si
/// todavía no existe en disco) combinando la carpeta padre canónica con el nombre.
#[must_use]
pub fn resolver_destino_canonico(destino: &Path) -> Option<PathBuf> {
    if let Ok(canon) = fs::canonicalize(destino) {
        return Some(canon);
    }
    let padre = destino.parent()?;
    let padre_canon = if padre.as_os_str().is_empty() {
        fs::canonicalize(".").ok()?
    } else {
        fs::canonicalize(padre).ok()?
    };
    Some(padre_canon.join(destino.file_name()?))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn filtro_soporta_archivos_y_carpetas_recursivas() {
        let filtro: HashSet<&str> = ["proyecto/docs", "leeme.md"].into_iter().collect();

        assert!(coincide_filtro_entrada("leeme.md", &filtro));
        assert!(coincide_filtro_entrada("proyecto/docs", &filtro));
        assert!(coincide_filtro_entrada("proyecto/docs/", &filtro));
        assert!(coincide_filtro_entrada("proyecto/docs/guia.pdf", &filtro));
        assert!(coincide_filtro_entrada(
            "proyecto/docs/sub/capitulo1.txt",
            &filtro
        ));

        // No debe coincidir con prefijos parciales de nombre (`docs_extra`).
        assert!(!coincide_filtro_entrada(
            "proyecto/docs_extra/a.txt",
            &filtro
        ));
        assert!(!coincide_filtro_entrada("otro.txt", &filtro));
    }
}
