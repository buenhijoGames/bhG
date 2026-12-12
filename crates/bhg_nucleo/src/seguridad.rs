//! Módulo de seguridad defensiva de **bhG**.
//!
//! Protege todas las operaciones de extracción frente a los ataques más comunes
//! en archivos comprimidos maliciosos:
//! - **Zip Slip / Path Traversal:** bloqueo estricto de `..`, rutas absolutas,
//!   prefijos de disco de Windows, nombres reservados de dispositivos y bytes nulos.
//! - **Zip Bombs:** control continuo de bytes extraídos por entrada, total acumulado
//!   y ratio de expansión.
//! - **Enlaces simbólicos maliciosos:** validación para impedir escapes fuera
//!   del directorio de destino.

use std::path::{Component, Path, PathBuf};

use crate::error::{ErrorBhg, ResultadoBhg};
use crate::opciones::{LimitesSeguridad, PoliticaEnlaces};

/// Umbral mínimo de bytes extraídos (1 MiB) a partir del cual se evalúa el ratio
/// máximo de expansión, evitando falsos positivos en archivos pequeños muy repetitivos.
const UMBRAL_EVALUACION_RATIO_BYTES: u64 = 1024 * 1024;

/// Nombres de dispositivos reservados en Windows que nunca deben escribirse
/// desde un archivo comprimido para garantizar seguridad multiplataforma.
const NOMBRES_RESERVADOS_WINDOWS: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Valida y normaliza una ruta lógica procedente de un archivo comprimido.
///
/// Devuelve un [`PathBuf`] relativo estrictamente contenido dentro del destino,
/// o un [`ErrorBhg::RutaInsegura`] si la ruta presenta cualquier vector de ataque.
///
/// # Errores
/// Devuelve [`ErrorBhg::RutaInsegura`] si la ruta está vacía, contiene bytes nulos,
/// es absoluta, incluye prefijos de disco, usa `..`, emplea nombres reservados de
/// dispositivo o supera la profundidad máxima configurada.
pub fn validar_ruta_entrada(ruta_cruda: &str, limites: &LimitesSeguridad) -> ResultadoBhg<PathBuf> {
    if ruta_cruda.is_empty() {
        return Err(ErrorBhg::RutaInsegura {
            ruta: ruta_cruda.to_owned(),
            motivo: "la ruta está vacía".to_owned(),
        });
    }

    if ruta_cruda.bytes().any(|b| b == 0 || b < 0x20) {
        return Err(ErrorBhg::RutaInsegura {
            ruta: ruta_cruda.to_owned(),
            motivo: "contiene bytes nulos o caracteres de control".to_owned(),
        });
    }

    // Bloquear rutas absolutas POSIX o Windows / UNC antes de dividir segmentos.
    if ruta_cruda.starts_with('/') || ruta_cruda.starts_with('\\') {
        return Err(ErrorBhg::RutaInsegura {
            ruta: ruta_cruda.to_owned(),
            motivo: "no se permiten rutas absolutas ni UNC".to_owned(),
        });
    }

    // Normalizar barras invertidas a `/` para inspeccionar todos los segmentos de forma uniforme.
    let normalizada = ruta_cruda.replace('\\', "/");
    let mut ruta_segura = PathBuf::new();
    let mut profundidad: usize = 0;

    for segmento in normalizada.split('/') {
        // Ignorar segmentos vacíos (ej. barra final de directorio) y `.` redundante.
        if segmento.is_empty() || segmento == "." {
            continue;
        }

        if segmento == ".." {
            return Err(ErrorBhg::RutaInsegura {
                ruta: ruta_cruda.to_owned(),
                motivo: "contiene salto a directorio padre ('..')".to_owned(),
            });
        }

        // Bloquear prefijos de unidad Windows (ej. `C:`, `D:archivo.txt`) y flujos NTFS (`archivo:stream`).
        if segmento.contains(':') {
            return Err(ErrorBhg::RutaInsegura {
                ruta: ruta_cruda.to_owned(),
                motivo: format!("el segmento '{segmento}' contiene ':' no permitido"),
            });
        }

        if es_nombre_reservado_windows(segmento) {
            return Err(ErrorBhg::RutaInsegura {
                ruta: ruta_cruda.to_owned(),
                motivo: format!("'{segmento}' es un nombre reservado del sistema"),
            });
        }

        profundidad += 1;
        if profundidad > limites.profundidad_maxima_rutas {
            return Err(ErrorBhg::RutaInsegura {
                ruta: ruta_cruda.to_owned(),
                motivo: format!(
                    "supera la profundidad máxima permitida ({})",
                    limites.profundidad_maxima_rutas
                ),
            });
        }

        ruta_segura.push(segmento);
    }

    if ruta_segura.as_os_str().is_empty() {
        return Err(ErrorBhg::RutaInsegura {
            ruta: ruta_cruda.to_owned(),
            motivo: "no contiene ningún segmento válido".to_owned(),
        });
    }

    // Verificación final usando los componentes nativos del sistema operativo.
    for componente in ruta_segura.components() {
        if !matches!(componente, Component::Normal(_)) {
            return Err(ErrorBhg::RutaInsegura {
                ruta: ruta_cruda.to_owned(),
                motivo: "contiene componentes de ruta no normales".to_owned(),
            });
        }
    }

    Ok(ruta_segura)
}

/// Resuelve de forma segura la ruta final de extracción combinando el directorio
/// de destino con una ruta de entrada validada.
///
/// # Errores
/// Devuelve [`ErrorBhg::RutaInsegura`] si la entrada no supera [`validar_ruta_entrada`].
pub fn resolver_ruta_destino(
    directorio_destino: &Path,
    ruta_cruda: &str,
    limites: &LimitesSeguridad,
) -> ResultadoBhg<PathBuf> {
    let relativa_segura = validar_ruta_entrada(ruta_cruda, limites)?;
    Ok(directorio_destino.join(relativa_segura))
}

/// Valida un enlace simbólico según la [`PoliticaEnlaces`] configurada.
///
/// - Si la política es [`PoliticaEnlaces::Ignorar`], devuelve `Ok(None)`.
/// - Si es [`PoliticaEnlaces::Error`], devuelve `Err(ErrorBhg::RutaInsegura)`.
/// - Si es [`PoliticaEnlaces::PermitirDentroDestino`], verifica que el destino del
///   enlace no sea absoluto ni escape por encima de la raíz de extracción, y devuelve
///   `Ok(Some(objetivo_normalizado))`.
///
/// # Errores
/// Devuelve [`ErrorBhg::RutaInsegura`] si la política prohíbe enlaces o si el
/// objetivo intenta escapar del directorio de extracción.
pub fn validar_enlace_simbolico(
    ruta_enlace: &Path,
    objetivo_crudo: &str,
    politica: PoliticaEnlaces,
) -> ResultadoBhg<Option<PathBuf>> {
    match politica {
        PoliticaEnlaces::Ignorar => Ok(None),
        PoliticaEnlaces::Error => Err(ErrorBhg::RutaInsegura {
            ruta: ruta_enlace.display().to_string(),
            motivo: "los enlaces simbólicos están bloqueados por la política de seguridad"
                .to_owned(),
        }),
        PoliticaEnlaces::PermitirDentroDestino => {
            if objetivo_crudo.is_empty()
                || objetivo_crudo.starts_with('/')
                || objetivo_crudo.starts_with('\\')
                || objetivo_crudo.contains(':')
                || objetivo_crudo.bytes().any(|b| b == 0 || b < 0x20)
            {
                return Err(ErrorBhg::RutaInsegura {
                    ruta: objetivo_crudo.to_owned(),
                    motivo: "objetivo de enlace simbólico absoluto o inválido".to_owned(),
                });
            }

            // Calculamos la profundidad lógica partiendo de la carpeta padre del enlace.
            let mut profundidad_actual: isize = 0;
            if let Some(padre) = ruta_enlace.parent() {
                for comp in padre.components() {
                    if matches!(comp, Component::Normal(_)) {
                        profundidad_actual += 1;
                    }
                }
            }

            let normalizado = objetivo_crudo.replace('\\', "/");
            let mut objetivo_seguro = PathBuf::new();

            for segmento in normalizado.split('/') {
                if segmento.is_empty() || segmento == "." {
                    continue;
                }
                if segmento == ".." {
                    profundidad_actual -= 1;
                    if profundidad_actual < 0 {
                        return Err(ErrorBhg::RutaInsegura {
                            ruta: objetivo_crudo.to_owned(),
                            motivo: "el enlace simbólico escapa fuera del directorio destino"
                                .to_owned(),
                        });
                    }
                } else {
                    profundidad_actual += 1;
                }
                objetivo_seguro.push(segmento);
            }

            Ok(Some(objetivo_seguro))
        }
    }
}

/// Controlador de cuotas en tiempo real para neutralizar ataques tipo *Zip Bomb*.
#[derive(Debug, Clone)]
pub struct ControladorLimites {
    limites: LimitesSeguridad,
    bytes_comprimidos_leidos: u64,
    bytes_extraidos_totales: u64,
    bytes_extraidos_entrada: u64,
}

impl ControladorLimites {
    /// Crea un nuevo controlador a partir de los límites configurados.
    #[must_use]
    pub const fn nuevo(limites: LimitesSeguridad) -> Self {
        Self {
            limites,
            bytes_comprimidos_leidos: 0,
            bytes_extraidos_totales: 0,
            bytes_extraidos_entrada: 0,
        }
    }

    /// Reinicia el contador de la entrada individual antes de extraer un nuevo archivo.
    pub const fn iniciar_entrada(&mut self) {
        self.bytes_extraidos_entrada = 0;
    }

    /// Registra los bytes comprimidos leídos del archivo fuente.
    pub const fn registrar_comprimidos(&mut self, bytes: u64) {
        self.bytes_comprimidos_leidos = self.bytes_comprimidos_leidos.saturating_add(bytes);
    }

    /// Registra nuevos bytes descomprimidos y comprueba inmediatamente todos los
    /// límites de seguridad configurados.
    ///
    /// # Errores
    /// Devuelve [`ErrorBhg::LimiteSeguridadExcedido`] si se supera el límite por
    /// archivo, el límite total acumulado o el ratio máximo de expansión.
    pub fn registrar_extraidos(&mut self, bytes: u64) -> ResultadoBhg<()> {
        self.bytes_extraidos_entrada = self.bytes_extraidos_entrada.saturating_add(bytes);
        self.bytes_extraidos_totales = self.bytes_extraidos_totales.saturating_add(bytes);

        if let Some(max_archivo) = self.limites.tamano_maximo_archivo
            && self.bytes_extraidos_entrada > max_archivo
        {
            return Err(ErrorBhg::LimiteSeguridadExcedido(format!(
                "una entrada superó el tamaño máximo permitido ({max_archivo} bytes)"
            )));
        }

        if let Some(max_total) = self.limites.tamano_maximo_total
            && self.bytes_extraidos_totales > max_total
        {
            return Err(ErrorBhg::LimiteSeguridadExcedido(format!(
                "la extracción superó el tamaño total máximo permitido ({max_total} bytes)"
            )));
        }

        if let Some(ratio_maximo) = self.limites.ratio_maximo_expansion
            && self.bytes_extraidos_totales >= UMBRAL_EVALUACION_RATIO_BYTES
        {
            let comprimidos = self.bytes_comprimidos_leidos.max(1);
            let ratio_actual = self.bytes_extraidos_totales / comprimidos;
            if ratio_actual > ratio_maximo {
                return Err(ErrorBhg::LimiteSeguridadExcedido(format!(
                    "ratio de expansión sospechoso ({ratio_actual}:1 > límite {ratio_maximo}:1); posible Zip Bomb"
                )));
            }
        }

        Ok(())
    }

    /// Devuelve el total acumulado de bytes extraídos hasta el momento.
    #[must_use]
    pub const fn bytes_extraidos_totales(&self) -> u64 {
        self.bytes_extraidos_totales
    }
}

/// Comprueba si un nombre de archivo (con o sin extensión) coincide con un
/// dispositivo reservado de Windows.
fn es_nombre_reservado_windows(segmento: &str) -> bool {
    let base = segmento
        .split('.')
        .next()
        .unwrap_or(segmento)
        .trim_end_matches(' ');
    NOMBRES_RESERVADOS_WINDOWS
        .iter()
        .any(|reservado| base.eq_ignore_ascii_case(reservado))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn acepta_rutas_relativas_validas() {
        let limites = LimitesSeguridad::default();
        let ruta = validar_ruta_entrada("docs/proyecto/leeme.md", &limites).expect("ruta válida");
        assert_eq!(
            ruta,
            PathBuf::from("docs").join("proyecto").join("leeme.md")
        );

        let ruta_win = validar_ruta_entrada(r"assets\texturas\heroe.png", &limites)
            .expect("ruta con barras invertidas válida");
        assert_eq!(
            ruta_win,
            PathBuf::from("assets").join("texturas").join("heroe.png")
        );
    }

    #[test]
    fn bloquea_intentos_de_zip_slip_y_rutas_peligrosas() {
        let limites = LimitesSeguridad::default();
        let casos_maliciosos = [
            "",
            "../secreto.txt",
            "a/b/../../../etc/passwd",
            "/etc/passwd",
            r"\Windows\System32\cmd.exe",
            r"\\servidor\recurso\mal.exe",
            r"C:\Windows\win.ini",
            "C:relativa.txt",
            "archivo\0oculto.txt",
            "carpeta/CON.txt",
            "nul",
        ];

        for caso in casos_maliciosos {
            assert!(
                matches!(
                    validar_ruta_entrada(caso, &limites),
                    Err(ErrorBhg::RutaInsegura { .. })
                ),
                "debió bloquear la ruta maliciosa: {caso:?}"
            );
        }
    }

    #[test]
    fn bloquea_profundidad_excesiva() {
        let limites = LimitesSeguridad {
            profundidad_maxima_rutas: 3,
            ..LimitesSeguridad::default()
        };
        assert!(validar_ruta_entrada("a/b/c", &limites).is_ok());
        assert!(matches!(
            validar_ruta_entrada("a/b/c/d", &limites),
            Err(ErrorBhg::RutaInsegura { .. })
        ));
    }

    #[test]
    fn valida_enlaces_simbolicos_segun_politica() {
        let enlace = Path::new("sub/enlace");

        assert_eq!(
            validar_enlace_simbolico(enlace, "../archivo.txt", PoliticaEnlaces::Ignorar)
                .expect("ignorar no falla"),
            None
        );

        assert!(matches!(
            validar_enlace_simbolico(enlace, "../archivo.txt", PoliticaEnlaces::Error),
            Err(ErrorBhg::RutaInsegura { .. })
        ));

        // Dentro del destino: `sub/enlace -> ../archivo.txt` apunta a `archivo.txt` (válido).
        assert!(
            validar_enlace_simbolico(
                enlace,
                "../archivo.txt",
                PoliticaEnlaces::PermitirDentroDestino
            )
            .expect("enlace dentro del destino debe permitirse")
            .is_some()
        );

        // Escape fuera del destino: `sub/enlace -> ../../fuera.txt` debe bloquearse.
        assert!(matches!(
            validar_enlace_simbolico(
                enlace,
                "../../fuera.txt",
                PoliticaEnlaces::PermitirDentroDestino
            ),
            Err(ErrorBhg::RutaInsegura { .. })
        ));
    }

    #[test]
    fn detecta_zip_bomb_por_tamano_y_ratio() {
        // 1) Límite por archivo individual
        let mut ctrl = ControladorLimites::nuevo(LimitesSeguridad {
            tamano_maximo_archivo: Some(1024),
            ..LimitesSeguridad::default()
        });
        ctrl.registrar_comprimidos(500);
        assert!(ctrl.registrar_extraidos(1024).is_ok());
        assert!(matches!(
            ctrl.registrar_extraidos(1),
            Err(ErrorBhg::LimiteSeguridadExcedido(_))
        ));

        // 2) Límite por ratio de expansión (1000 bytes comprimidos -> 2 MiB extraídos = >2000:1)
        let mut ctrl_ratio = ControladorLimites::nuevo(LimitesSeguridad {
            ratio_maximo_expansion: Some(100),
            ..LimitesSeguridad::default()
        });
        ctrl_ratio.registrar_comprimidos(1024);
        assert!(matches!(
            ctrl_ratio.registrar_extraidos(2 * 1024 * 1024),
            Err(ErrorBhg::LimiteSeguridadExcedido(_))
        ));
    }
}
