//! Detección automática de formatos por firma mágica y fachada unificada [`MotorBhg`].
//!
//! Este módulo es el punto de entrada recomendado para `bhg_cli` y `bhg_gui`:
//! permite comprimir, listar, verificar y extraer cualquier formato soportado
//! sin acoplar la interfaz a cada implementación individual.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::error::{ErrorBhg, ResultadoBhg};
use crate::formato_7z::FormatoSieteZ;
use crate::formato_bhg::FormatoBhg;
use crate::formato_bhg::binario::FIRMA_MAGICA as FIRMA_BHG;
use crate::formato_tar::FormatoTar;
use crate::formato_zip::FormatoZip;
use crate::opciones::{FormatoArchivo, OpcionesCompresion, OpcionesExtraccion};
use crate::progreso::{ControlCancelacion, ObservadorProgreso};
use crate::rasgos::{Archivador, EntradaArchivo, Extractor, Inspector, ResumenOperacion};

/// Detecta el formato inspeccionando los primeros bytes (números mágicos) del archivo.
#[must_use]
pub fn detectar_formato_por_firma(bytes: &[u8]) -> Option<FormatoArchivo> {
    if bytes.starts_with(&FIRMA_BHG) {
        return Some(FormatoArchivo::Bhg);
    }
    if bytes.starts_with(b"PK\x03\x04")
        || bytes.starts_with(b"PK\x05\x06")
        || bytes.starts_with(b"PK\x07\x08")
    {
        return Some(FormatoArchivo::Zip);
    }
    if bytes.starts_with(&[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C]) {
        return Some(FormatoArchivo::SieteZ);
    }
    if bytes.starts_with(&[0xFD, 0x37, 0x7A, 0x58, 0x5A, 0x00]) {
        return Some(FormatoArchivo::TarXz);
    }
    if bytes.starts_with(&[0x28, 0xB5, 0x2F, 0xFD]) {
        return Some(FormatoArchivo::TarZst);
    }
    if bytes.starts_with(&[0x1F, 0x8B]) {
        return Some(FormatoArchivo::TarGz);
    }
    None
}

/// Detecta el formato de un archivo existente en disco mediante su firma mágica,
/// usando la extensión del nombre únicamente como respaldo.
pub fn detectar_formato_archivo(ruta: &Path) -> ResultadoBhg<FormatoArchivo> {
    let mut archivo = File::open(ruta)?;
    let mut cabecera = [0u8; 16];
    let leidos = archivo.read(&mut cabecera)?;

    if let Some(formato) = detectar_formato_por_firma(&cabecera[..leidos]) {
        return Ok(formato);
    }

    FormatoArchivo::desde_ruta(ruta).ok_or_else(|| {
        ErrorBhg::FormatoNoSoportado(format!(
            "no se pudo identificar el formato de '{}'",
            ruta.display()
        ))
    })
}

/// Fachada unificada de alto nivel para operar con todos los formatos de **bhG**.
#[derive(Debug, Clone, Copy, Default)]
pub struct MotorBhg;

impl MotorBhg {
    /// Crea una nueva instancia del motor unificado.
    #[must_use]
    pub const fn nuevo() -> Self {
        Self
    }

    /// Comprime `origenes` en `destino`.
    ///
    /// Si `formato` es `None`, deduce el formato a partir de la extensión de `destino`.
    pub fn comprimir(
        &self,
        origenes: &[&Path],
        destino: &Path,
        formato: Option<FormatoArchivo>,
        opciones: &OpcionesCompresion,
        observador: &dyn ObservadorProgreso,
        cancelacion: &ControlCancelacion,
    ) -> ResultadoBhg<ResumenOperacion> {
        let formato_elegido = formato
            .or_else(|| FormatoArchivo::desde_ruta(destino))
            .ok_or_else(|| {
                ErrorBhg::FormatoNoSoportado(format!(
                    "no se pudo deducir el formato de destino a partir de '{}'",
                    destino.display()
                ))
            })?;

        match formato_elegido {
            FormatoArchivo::Bhg => {
                FormatoBhg::nuevo().comprimir(origenes, destino, opciones, observador, cancelacion)
            }
            FormatoArchivo::Zip => {
                FormatoZip::nuevo().comprimir(origenes, destino, opciones, observador, cancelacion)
            }
            FormatoArchivo::TarGz => {
                FormatoTar::tar_gz().comprimir(origenes, destino, opciones, observador, cancelacion)
            }
            FormatoArchivo::TarZst => FormatoTar::tar_zst().comprimir(
                origenes,
                destino,
                opciones,
                observador,
                cancelacion,
            ),
            FormatoArchivo::TarXz => {
                FormatoTar::tar_xz().comprimir(origenes, destino, opciones, observador, cancelacion)
            }
            FormatoArchivo::SieteZ => FormatoSieteZ::nuevo().comprimir(
                origenes,
                destino,
                opciones,
                observador,
                cancelacion,
            ),
        }
    }

    /// Lista el contenido de cualquier archivo soportado detectando su formato automáticamente.
    pub fn listar(
        &self,
        origen: &Path,
        contrasena: Option<&str>,
    ) -> ResultadoBhg<(FormatoArchivo, Vec<EntradaArchivo>)> {
        let formato = detectar_formato_archivo(origen)?;
        let entradas = match formato {
            FormatoArchivo::Bhg => FormatoBhg::nuevo().listar(origen, contrasena)?,
            FormatoArchivo::Zip => FormatoZip::nuevo().listar(origen, contrasena)?,
            FormatoArchivo::TarGz => FormatoTar::tar_gz().listar(origen, contrasena)?,
            FormatoArchivo::TarZst => FormatoTar::tar_zst().listar(origen, contrasena)?,
            FormatoArchivo::TarXz => FormatoTar::tar_xz().listar(origen, contrasena)?,
            FormatoArchivo::SieteZ => FormatoSieteZ::nuevo().listar(origen, contrasena)?,
        };
        Ok((formato, entradas))
    }

    /// Verifica la integridad de cualquier archivo soportado detectando su formato automáticamente.
    pub fn verificar(
        &self,
        origen: &Path,
        contrasena: Option<&str>,
        observador: &dyn ObservadorProgreso,
        cancelacion: &ControlCancelacion,
    ) -> ResultadoBhg<(FormatoArchivo, ResumenOperacion)> {
        let formato = detectar_formato_archivo(origen)?;
        let resumen = match formato {
            FormatoArchivo::Bhg => {
                FormatoBhg::nuevo().verificar(origen, contrasena, observador, cancelacion)?
            }
            FormatoArchivo::Zip => {
                FormatoZip::nuevo().verificar(origen, contrasena, observador, cancelacion)?
            }
            FormatoArchivo::TarGz => {
                FormatoTar::tar_gz().verificar(origen, contrasena, observador, cancelacion)?
            }
            FormatoArchivo::TarZst => {
                FormatoTar::tar_zst().verificar(origen, contrasena, observador, cancelacion)?
            }
            FormatoArchivo::TarXz => {
                FormatoTar::tar_xz().verificar(origen, contrasena, observador, cancelacion)?
            }
            FormatoArchivo::SieteZ => {
                FormatoSieteZ::nuevo().verificar(origen, contrasena, observador, cancelacion)?
            }
        };
        Ok((formato, resumen))
    }

    /// Extrae cualquier archivo soportado detectando su formato automáticamente por firma mágica.
    pub fn extraer(
        &self,
        origen: &Path,
        destino: &Path,
        opciones: &OpcionesExtraccion,
        observador: &dyn ObservadorProgreso,
        cancelacion: &ControlCancelacion,
    ) -> ResultadoBhg<(FormatoArchivo, ResumenOperacion)> {
        let formato = detectar_formato_archivo(origen)?;
        let resumen = match formato {
            FormatoArchivo::Bhg => {
                FormatoBhg::nuevo().extraer(origen, destino, opciones, observador, cancelacion)?
            }
            FormatoArchivo::Zip => {
                FormatoZip::nuevo().extraer(origen, destino, opciones, observador, cancelacion)?
            }
            FormatoArchivo::TarGz => {
                FormatoTar::tar_gz().extraer(origen, destino, opciones, observador, cancelacion)?
            }
            FormatoArchivo::TarZst => {
                FormatoTar::tar_zst().extraer(origen, destino, opciones, observador, cancelacion)?
            }
            FormatoArchivo::TarXz => {
                FormatoTar::tar_xz().extraer(origen, destino, opciones, observador, cancelacion)?
            }
            FormatoArchivo::SieteZ => FormatoSieteZ::nuevo().extraer(
                origen,
                destino,
                opciones,
                observador,
                cancelacion,
            )?,
        };
        Ok((formato, resumen))
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::progreso::ObservadorVacio;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static CONTADOR: AtomicU64 = AtomicU64::new(1);

    fn dir_temp(etiqueta: &str) -> PathBuf {
        let id = CONTADOR.fetch_add(1, Ordering::Relaxed);
        let ruta = std::env::temp_dir().join(format!(
            "bhg_motor_{}_{}_{}",
            std::process::id(),
            etiqueta,
            id
        ));
        let _ = fs::remove_dir_all(&ruta);
        fs::create_dir_all(&ruta).expect("crear temporal");
        ruta
    }

    #[test]
    fn deteccion_por_firma_magica_todos_los_formatos() {
        assert_eq!(
            detectar_formato_por_firma(b"BHG\x00xxxx"),
            Some(FormatoArchivo::Bhg)
        );
        assert_eq!(
            detectar_formato_por_firma(b"PK\x03\x04xxxx"),
            Some(FormatoArchivo::Zip)
        );
        assert_eq!(
            detectar_formato_por_firma(&[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C, 0x00]),
            Some(FormatoArchivo::SieteZ)
        );
        assert_eq!(
            detectar_formato_por_firma(&[0x1F, 0x8B, 0x08, 0x00]),
            Some(FormatoArchivo::TarGz)
        );
        assert_eq!(
            detectar_formato_por_firma(&[0x28, 0xB5, 0x2F, 0xFD, 0x00]),
            Some(FormatoArchivo::TarZst)
        );
        assert_eq!(
            detectar_formato_por_firma(&[0xFD, 0x37, 0x7A, 0x58, 0x5A, 0x00]),
            Some(FormatoArchivo::TarXz)
        );
        assert_eq!(detectar_formato_por_firma(b"texto normal"), None);
    }

    #[test]
    fn motor_detecta_y_extrae_archivos_sin_extension() {
        let base = dir_temp("sin_ext");
        let origen = base.join("mensaje.txt");
        fs::write(&origen, "Detección mágica en bhG!").expect("escribir mensaje");

        let motor = MotorBhg::nuevo();
        let cancelacion = ControlCancelacion::nuevo();

        for (ext, esperado) in [
            ("bhg", FormatoArchivo::Bhg),
            ("zip", FormatoArchivo::Zip),
            ("tar.zst", FormatoArchivo::TarZst),
            ("7z", FormatoArchivo::SieteZ),
        ] {
            let archivo_con_ext = base.join(format!("prueba.{ext}"));
            motor
                .comprimir(
                    &[origen.as_path()],
                    &archivo_con_ext,
                    None,
                    &OpcionesCompresion::default(),
                    &ObservadorVacio,
                    &cancelacion,
                )
                .expect("comprimir");

            // Renombrar quitando la extensión para validar detección 100% por firma mágica.
            let archivo_sin_ext = base.join(format!("misterioso_{}", ext.replace('.', "_")));
            fs::rename(&archivo_con_ext, &archivo_sin_ext).expect("renombrar");

            let (fmt_detectado, entradas) = motor
                .listar(&archivo_sin_ext, None)
                .expect("listar sin extensión");
            assert_eq!(fmt_detectado, esperado);
            assert!(entradas.iter().any(|e| e.ruta == "mensaje.txt"));

            let salida = base.join(format!("out_{}", ext.replace('.', "_")));
            let (fmt_ext, _) = motor
                .extraer(
                    &archivo_sin_ext,
                    &salida,
                    &OpcionesExtraccion::default(),
                    &ObservadorVacio,
                    &cancelacion,
                )
                .expect("extraer sin extensión");
            assert_eq!(fmt_ext, esperado);
            assert_eq!(
                fs::read_to_string(salida.join("mensaje.txt")).expect("leer extraído"),
                "Detección mágica en bhG!"
            );
        }

        let _ = fs::remove_dir_all(&base);
    }
}
