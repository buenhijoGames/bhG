#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Interfaz gráfica de escritorio 100% Rust nativo (**Iced**) para **bhG**.
//!
//! Arquitectura **v0.2 100% asíncrona y sin bloqueos**:
//! - Diálogos nativos no bloqueantes (`rfd::AsyncFileDialog` + `Task::perform`).
//! - Apertura/indexación, compresión, verificación y extracción siempre en hilos
//!   de fondo (el hilo de renderizado de Iced nunca se bloquea).
//! - Paginación virtualizada con índices filtrados cacheados (60 FPS constantes
//!   incluso con cientos de miles de archivos).
//! - Barra de progreso con telemetría en vivo (`MiB/s`, `ETA`, bytes y etapa)
//!   y cancelación cooperativa instantánea.

mod preferencias;
mod tema;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bhg_nucleo::{
    ControlCancelacion, EntradaArchivo, EtapaOperacion, FormatoArchivo, MotorBhg,
    NOMBRE_APLICACION, ObservadorProgreso, OpcionesCompresion, OpcionesExtraccion,
    PerfilCompresion, PoliticaSobrescritura, ProgresoOperacion, ResumenOperacion, TipoEntrada,
    VERSION_APLICACION,
};
use iced::widget::{
    Column, Row, Space, button, checkbox, column, container, progress_bar, row, scrollable, text,
    text_input,
};
use iced::{Alignment, Element, Event, Length, Subscription, Task, Theme, window};

use crate::preferencias::{PreferenciasGui, abrir_carpeta_en_sistema};
use crate::tema::{
    ModoTema, estilo_barra_lateral, estilo_barra_progreso, estilo_boton_nav, estilo_boton_peligro,
    estilo_boton_primario, estilo_boton_secundario, estilo_entrada_texto, estilo_fila_interactiva,
    estilo_tarjeta, estilo_zona_arrastre, estilo_zona_suave,
};

/// Texto legal completo de avisos de terceros incrustado en el binario GUI.
const AVISOS_TERCEROS: &str = include_str!("../../../AVISOS_TERCEROS.md");

/// Icono oficial de **bhG** en formato RGBA crudo (64×64 píxeles) para la ventana.
const ICONO_RGBA_64: &[u8] = include_bytes!("../../../assets/icono_bhg_64.rgba");

/// Número de filas mostradas por página en la tabla de exploración para mantener
/// 60 FPS constantes incluso con cientos de miles de archivos.
const ENTRADAS_POR_PAGINA: usize = 150;

/// Secciones principales de navegación de la ventana.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Seccion {
    /// Crear nuevos archivos comprimidos.
    #[default]
    Comprimir,
    /// Inspeccionar, verificar y extraer archivos existentes.
    Explorar,
    /// Información del proyecto, licencia propia y avisos de terceros (Iced, etc.).
    AcercaDe,
}

/// Estado compartido entre el hilo de trabajo y la interfaz para mostrar progreso fluido.
#[derive(Default)]
struct EstadoTrabajo {
    progreso: Mutex<Option<ProgresoOperacion>>,
    resultado: Mutex<Option<ResultadoTrabajo>>,
}

/// Resultado devuelto al finalizar una operación en segundo plano.
#[derive(Debug, Clone)]
enum ResultadoTrabajo {
    /// Compresión finalizada con éxito.
    CompresionOk {
        destino: PathBuf,
        resumen: ResumenOperacion,
    },
    /// Apertura e indexación de un archivo en la vista Explorar.
    ListadoOk {
        ruta: PathBuf,
        formato: FormatoArchivo,
        entradas: Vec<EntradaArchivo>,
        tamano_disco: u64,
    },
    /// Extracción finalizada con éxito.
    ExtraccionOk {
        destino: PathBuf,
        formato: FormatoArchivo,
        resumen: ResumenOperacion,
    },
    /// Verificación de integridad finalizada sin errores.
    VerificacionOk {
        formato: FormatoArchivo,
        resumen: ResumenOperacion,
    },
    /// Error devuelto por el motor.
    Error(String),
}

/// Observador que actualiza el progreso compartido desde el hilo de trabajo.
struct ObservadorGui {
    estado: Arc<EstadoTrabajo>,
}

impl ObservadorProgreso for ObservadorGui {
    fn actualizar(&self, progreso: &ProgresoOperacion) {
        if let Ok(mut guardia) = self.estado.progreso.lock() {
            *guardia = Some(progreso.clone());
        }
    }
}

/// Mensajes de eventos de la arquitectura Elm de Iced.
#[derive(Debug, Clone)]
enum Mensaje {
    CambiarSeccion(Seccion),
    AlternarTema,

    // Comprimir
    AnadirArchivos,
    ArchivosElegidos(Option<Vec<PathBuf>>),
    AnadirCarpeta,
    CarpetaElegida(Option<PathBuf>),
    QuitarOrigen(usize),
    LimpiarOrigenes,
    SeleccionarFormato(FormatoArchivo),
    SeleccionarPerfil(PerfilCompresion),
    CambiarContrasenaComp(String),
    AlternarMostrarContrasenaComp,
    CambiarExclusionesComp(String),
    IniciarCompresion,
    DestinoCompresionElegido(Option<PathBuf>),

    // Explorar y extraer
    AbrirArchivoDialogo,
    ArchivoExplorarElegido(Option<PathBuf>),
    CambiarContrasenaExp(String),
    AlternarMostrarContrasenaExp,
    RecargarArchivo,
    CambiarFiltro(String),
    CambiarOrdenExplorar(OrdenExplorar),
    PaginaAnterior,
    PaginaSiguiente,
    AlternarSeleccionEntrada(String, bool),
    SeleccionarFiltrados,
    LimpiarSeleccion,
    SeleccionarSobrescritura(PoliticaSobrescritura),
    IniciarExtraccion {
        solo_seleccion: bool,
    },
    DestinoExtraccionElegido {
        solo_seleccion: bool,
        destino: Option<PathBuf>,
    },
    IniciarVerificacion,

    // Operación en curso y eventos de ventana
    TickProgreso,
    CancelarOperacion,
    AbrirUltimaCarpeta,
    ArchivoSobreVentana,
    ArchivoSalioVentana,
    ArchivoArrastrado(PathBuf),
    AtajoAbrir,
    AtajoEscape,
}

/// Criterio de ordenación de entradas en la vista **Explorar y Extraer**.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum OrdenExplorar {
    /// Orden alfabético por ruta.
    #[default]
    Nombre,
    /// Orden descendente por tamaño original (desempate por ruta).
    TamanoDesc,
}

/// Entrada añadida a la cola de compresión con metadatos cacheados al añadirla
/// para evitar consultar el disco en cada fotograma de renderizado.
#[derive(Debug, Clone)]
struct OrigenComprimir {
    ruta: PathBuf,
    es_dir: bool,
    tamano: Option<u64>,
}

impl OrigenComprimir {
    /// Crea una entrada consultando `metadata` una sola vez.
    fn desde_ruta(ruta: PathBuf) -> Self {
        let meta = std::fs::metadata(&ruta).ok();
        let es_dir = meta
            .as_ref()
            .map_or_else(|| ruta.is_dir(), std::fs::Metadata::is_dir);
        let tamano = if es_dir { None } else { meta.map(|m| m.len()) };
        Self {
            ruta,
            es_dir,
            tamano,
        }
    }
}

/// Estado global de la aplicación gráfica **bhG**.
#[allow(clippy::struct_excessive_bools)]
struct AplicacionBhg {
    seccion: Seccion,
    modo_tema: ModoTema,

    // Estado de compresión
    origenes: Vec<OrigenComprimir>,
    formato_salida: FormatoArchivo,
    perfil: PerfilCompresion,
    contrasena_comp: String,
    mostrar_contrasena_comp: bool,
    exclusiones_comp: String,

    // Estado de exploración (con caché de totales y filtro para 60 FPS)
    archivo_abierto: Option<PathBuf>,
    formato_abierto: Option<FormatoArchivo>,
    contrasena_exp: String,
    mostrar_contrasena_exp: bool,
    entradas: Vec<EntradaArchivo>,
    total_bytes_abierto: u64,
    tamano_disco_abierto: u64,
    filtro_busqueda: String,
    orden_explorar: OrdenExplorar,
    indices_filtrados: Vec<usize>,
    pagina_actual: usize,
    seleccionadas: BTreeSet<String>,
    sobrescritura_exp: PoliticaSobrescritura,

    // Estado de trabajo en segundo plano
    en_curso: bool,
    etiqueta_tarea: String,
    inicio_operacion: Option<Instant>,
    progreso_actual: Option<ProgresoOperacion>,
    cancelacion: ControlCancelacion,
    trabajo: Arc<EstadoTrabajo>,
    mensaje_estado: Option<(String, bool)>,
    ultima_carpeta_salida: Option<PathBuf>,
    arrastrando_archivo: bool,
}

impl Default for AplicacionBhg {
    fn default() -> Self {
        Self {
            seccion: Seccion::Comprimir,
            modo_tema: ModoTema::Oscuro,
            origenes: Vec::new(),
            formato_salida: FormatoArchivo::Bhg,
            perfil: PerfilCompresion::Equilibrado,
            contrasena_comp: String::new(),
            mostrar_contrasena_comp: false,
            exclusiones_comp: String::new(),
            archivo_abierto: None,
            formato_abierto: None,
            contrasena_exp: String::new(),
            mostrar_contrasena_exp: false,
            entradas: Vec::new(),
            total_bytes_abierto: 0,
            tamano_disco_abierto: 0,
            filtro_busqueda: String::new(),
            orden_explorar: OrdenExplorar::Nombre,
            indices_filtrados: Vec::new(),
            pagina_actual: 0,
            seleccionadas: BTreeSet::new(),
            sobrescritura_exp: PoliticaSobrescritura::Sobrescribir,
            en_curso: false,
            etiqueta_tarea: String::new(),
            inicio_operacion: None,
            progreso_actual: None,
            cancelacion: ControlCancelacion::nuevo(),
            trabajo: Arc::new(EstadoTrabajo::default()),
            mensaje_estado: None,
            ultima_carpeta_salida: None,
            arrastrando_archivo: false,
        }
    }
}

impl AplicacionBhg {
    /// Inicializa la aplicación cargando las preferencias del usuario y procesando
    /// posibles rutas pasadas al ejecutable (doble clic en `.bhg` o «Abrir con bhG»).
    fn nuevo() -> (Self, Task<Mensaje>) {
        let prefs = PreferenciasGui::cargar();
        let mut app = Self {
            modo_tema: prefs.modo_tema,
            formato_salida: prefs.formato_salida,
            perfil: prefs.perfil,
            ..Self::default()
        };
        let rutas: Vec<PathBuf> = std::env::args_os()
            .skip(1)
            .map(PathBuf::from)
            .filter(|ruta| ruta.exists())
            .collect();

        if rutas.len() == 1
            && rutas[0].is_file()
            && bhg_nucleo::detectar_formato_archivo(&rutas[0]).is_ok()
        {
            app.seccion = Seccion::Explorar;
            app.cargar_archivo_explorar_asincrono(rutas[0].clone());
        } else if !rutas.is_empty() {
            app.seccion = Seccion::Comprimir;
            for ruta in rutas {
                if !app.origenes.iter().any(|o| o.ruta == ruta) {
                    app.origenes.push(OrigenComprimir::desde_ruta(ruta));
                }
            }
        }

        (app, Task::none())
    }

    /// Título dinámico de la ventana.
    #[allow(clippy::unused_self)]
    fn titulo(&self) -> String {
        format!("{NOMBRE_APLICACION} v{VERSION_APLICACION} — buenhijoGames")
    }

    /// Tema activo de Iced.
    fn tema(&self) -> Theme {
        self.modo_tema.a_tema_iced()
    }

    /// Suscripciones activas (arrastrar/soltar, atajos de teclado y refresco de progreso).
    fn suscripcion(&self) -> Subscription<Mensaje> {
        let eventos_ventana = iced::event::listen_with(|evento, _, _| match evento {
            Event::Window(window::Event::FileHovered(_)) => Some(Mensaje::ArchivoSobreVentana),
            Event::Window(window::Event::FilesHoveredLeft) => Some(Mensaje::ArchivoSalioVentana),
            Event::Window(window::Event::FileDropped(ruta)) => {
                Some(Mensaje::ArchivoArrastrado(ruta))
            }
            Event::Keyboard(iced::keyboard::Event::KeyPressed { key, modifiers, .. }) => {
                if modifiers.command() {
                    if let iced::keyboard::Key::Character(ref c) = key {
                        match c.as_str() {
                            "1" => return Some(Mensaje::CambiarSeccion(Seccion::Comprimir)),
                            "2" => return Some(Mensaje::CambiarSeccion(Seccion::Explorar)),
                            "3" => return Some(Mensaje::CambiarSeccion(Seccion::AcercaDe)),
                            "o" | "O" => return Some(Mensaje::AtajoAbrir),
                            _ => {}
                        }
                    }
                } else if matches!(
                    key,
                    iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape)
                ) {
                    return Some(Mensaje::AtajoEscape);
                }
                None
            }
            _ => None,
        });

        if self.en_curso {
            let reloj = iced::time::every(Duration::from_millis(60)).map(|_| Mensaje::TickProgreso);
            Subscription::batch([eventos_ventana, reloj])
        } else {
            eventos_ventana
        }
    }

    /// Recalcula la lista cacheada de índices filtrados (evita iterar en `vista()`).
    fn recalcular_filtro(&mut self) {
        let filtro_lower = self.filtro_busqueda.to_ascii_lowercase();
        self.indices_filtrados = self
            .entradas
            .iter()
            .enumerate()
            .filter_map(|(idx, e)| {
                (filtro_lower.is_empty() || e.ruta.to_ascii_lowercase().contains(&filtro_lower))
                    .then_some(idx)
            })
            .collect();
        match self.orden_explorar {
            OrdenExplorar::Nombre => {
                self.indices_filtrados
                    .sort_by(|&a, &b| self.entradas[a].ruta.cmp(&self.entradas[b].ruta));
            }
            OrdenExplorar::TamanoDesc => {
                self.indices_filtrados.sort_by(|&a, &b| {
                    self.entradas[b]
                        .tamano_original
                        .cmp(&self.entradas[a].tamano_original)
                        .then_with(|| self.entradas[a].ruta.cmp(&self.entradas[b].ruta))
                });
            }
        }
        self.pagina_actual = 0;
    }

    /// Procesa todos los mensajes de usuario y eventos del sistema sin bloquear la UI.
    #[allow(clippy::too_many_lines)]
    fn actualizar(&mut self, mensaje: Mensaje) -> Task<Mensaje> {
        match mensaje {
            Mensaje::CambiarSeccion(sec) => {
                self.seccion = sec;
            }
            Mensaje::AlternarTema => {
                self.modo_tema = self.modo_tema.alternar();
                self.guardar_preferencias();
            }

            // Diálogos asíncronos no bloqueantes (rfd::AsyncFileDialog)
            Mensaje::AnadirArchivos => {
                return Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .set_title("Seleccionar archivos para comprimir")
                            .pick_files()
                            .await
                            .map(|lista| {
                                lista.into_iter().map(|h| h.path().to_path_buf()).collect()
                            })
                    },
                    Mensaje::ArchivosElegidos,
                );
            }
            Mensaje::ArchivosElegidos(Some(archivos)) => {
                for ruta in archivos {
                    if !self.origenes.iter().any(|o| o.ruta == ruta) {
                        self.origenes.push(OrigenComprimir::desde_ruta(ruta));
                    }
                }
            }
            Mensaje::ArchivosElegidos(None)
            | Mensaje::CarpetaElegida(None)
            | Mensaje::DestinoCompresionElegido(None)
            | Mensaje::ArchivoExplorarElegido(None)
            | Mensaje::DestinoExtraccionElegido { destino: None, .. } => {}

            Mensaje::AnadirCarpeta => {
                return Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .set_title("Seleccionar carpeta para comprimir")
                            .pick_folder()
                            .await
                            .map(|h| h.path().to_path_buf())
                    },
                    Mensaje::CarpetaElegida,
                );
            }
            Mensaje::CarpetaElegida(Some(carpeta)) => {
                if !self.origenes.iter().any(|o| o.ruta == carpeta) {
                    self.origenes.push(OrigenComprimir::desde_ruta(carpeta));
                }
            }
            Mensaje::QuitarOrigen(idx) => {
                if idx < self.origenes.len() {
                    self.origenes.remove(idx);
                }
            }
            Mensaje::LimpiarOrigenes => {
                self.origenes.clear();
            }
            Mensaje::SeleccionarFormato(fmt) => {
                self.formato_salida = fmt;
                if !fmt.soporta_cifrado() {
                    self.contrasena_comp.clear();
                }
                self.guardar_preferencias();
            }
            Mensaje::SeleccionarPerfil(perfil) => {
                self.perfil = perfil;
                self.guardar_preferencias();
            }
            Mensaje::CambiarContrasenaComp(texto) => {
                self.contrasena_comp = texto;
            }
            Mensaje::AlternarMostrarContrasenaComp => {
                self.mostrar_contrasena_comp = !self.mostrar_contrasena_comp;
            }
            Mensaje::CambiarExclusionesComp(texto) => {
                self.exclusiones_comp = texto;
            }
            Mensaje::IniciarCompresion => {
                if self.en_curso || self.origenes.is_empty() {
                    return Task::none();
                }
                let ext = self.formato_salida.extension();
                let nombre_base = if self.origenes.len() == 1 {
                    let primero = &self.origenes[0];
                    let crudo = if primero.es_dir {
                        primero.ruta.file_name()
                    } else {
                        primero.ruta.file_stem()
                    };
                    crudo
                        .and_then(std::ffi::OsStr::to_str)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("paquete")
                        .to_owned()
                } else {
                    "paquete".to_owned()
                };
                let carpeta_inicial = self
                    .origenes
                    .first()
                    .and_then(|o| o.ruta.parent())
                    .filter(|p| !p.as_os_str().is_empty() && p.exists())
                    .map(std::path::Path::to_path_buf);

                let nombre_sugerido = format!("{nombre_base}.{ext}");
                let etiqueta_filtro = format!("Archivo .{ext}");
                return Task::perform(
                    async move {
                        let mut dialogo = rfd::AsyncFileDialog::new()
                            .set_title("Guardar archivo comprimido")
                            .set_file_name(&nombre_sugerido)
                            .add_filter(etiqueta_filtro, &[ext]);
                        if let Some(dir) = carpeta_inicial {
                            dialogo = dialogo.set_directory(dir);
                        }
                        dialogo.save_file().await.map(|h| h.path().to_path_buf())
                    },
                    Mensaje::DestinoCompresionElegido,
                );
            }
            Mensaje::DestinoCompresionElegido(Some(mut destino)) => {
                if self.en_curso || self.origenes.is_empty() {
                    return Task::none();
                }
                let ext = self.formato_salida.extension();
                let nombre_actual = destino
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                if !nombre_actual.ends_with(&format!(".{ext}")) {
                    let mut nueva_ruta = destino.as_os_str().to_os_string();
                    nueva_ruta.push(format!(".{ext}"));
                    destino = PathBuf::from(nueva_ruta);
                }

                let origenes: Vec<PathBuf> = self.origenes.iter().map(|o| o.ruta.clone()).collect();
                let formato = self.formato_salida;
                let patrones_exclusion: Vec<String> = self
                    .exclusiones_comp
                    .split([',', ';'])
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned)
                    .collect();
                let opciones = OpcionesCompresion {
                    perfil: self.perfil,
                    hilos: None,
                    contrasena: (!self.contrasena_comp.is_empty()
                        && formato == FormatoArchivo::Bhg)
                        .then(|| self.contrasena_comp.clone()),
                    preservar_metadatos: true,
                    patrones_exclusion,
                };

                self.iniciar_tarea_fondo(
                    "Preparando compresión...",
                    move |observador, cancelacion| {
                        let refs: Vec<&std::path::Path> =
                            origenes.iter().map(PathBuf::as_path).collect();
                        match MotorBhg::nuevo().comprimir(
                            &refs,
                            &destino,
                            Some(formato),
                            &opciones,
                            &observador,
                            &cancelacion,
                        ) {
                            Ok(resumen) => ResultadoTrabajo::CompresionOk { destino, resumen },
                            Err(e) => ResultadoTrabajo::Error(e.to_string()),
                        }
                    },
                );
            }

            Mensaje::AbrirArchivoDialogo => {
                if self.en_curso {
                    return Task::none();
                }
                return Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .set_title("Abrir archivo comprimido")
                            .add_filter(
                                "Archivos soportados por bhG",
                                &["bhg", "zip", "7z", "gz", "zst", "xz", "tgz", "tzst", "txz"],
                            )
                            .pick_file()
                            .await
                            .map(|h| h.path().to_path_buf())
                    },
                    Mensaje::ArchivoExplorarElegido,
                );
            }
            Mensaje::ArchivoExplorarElegido(Some(ruta)) => {
                self.cargar_archivo_explorar_asincrono(ruta);
            }
            Mensaje::CambiarContrasenaExp(texto) => {
                self.contrasena_exp = texto;
            }
            Mensaje::AlternarMostrarContrasenaExp => {
                self.mostrar_contrasena_exp = !self.mostrar_contrasena_exp;
            }
            Mensaje::RecargarArchivo => {
                if let Some(ruta) = self.archivo_abierto.clone() {
                    self.cargar_archivo_explorar_asincrono(ruta);
                }
            }
            Mensaje::CambiarFiltro(texto) => {
                self.filtro_busqueda = texto;
                self.recalcular_filtro();
            }
            Mensaje::CambiarOrdenExplorar(orden) => {
                if self.orden_explorar != orden {
                    self.orden_explorar = orden;
                    self.recalcular_filtro();
                }
            }
            Mensaje::PaginaAnterior => {
                self.pagina_actual = self.pagina_actual.saturating_sub(1);
            }
            Mensaje::PaginaSiguiente => {
                let total_paginas = self.indices_filtrados.len().div_ceil(ENTRADAS_POR_PAGINA);
                if self.pagina_actual + 1 < total_paginas {
                    self.pagina_actual += 1;
                }
            }
            Mensaje::AlternarSeleccionEntrada(ruta, marcado) => {
                if marcado {
                    self.seleccionadas.insert(ruta);
                } else {
                    self.seleccionadas.remove(&ruta);
                }
            }
            Mensaje::SeleccionarFiltrados => {
                for &idx in &self.indices_filtrados {
                    if let Some(entrada) = self.entradas.get(idx) {
                        self.seleccionadas.insert(entrada.ruta.clone());
                    }
                }
            }
            Mensaje::LimpiarSeleccion => {
                self.seleccionadas.clear();
            }
            Mensaje::SeleccionarSobrescritura(politica) => {
                self.sobrescritura_exp = politica;
            }
            Mensaje::IniciarExtraccion { solo_seleccion } => {
                if self.en_curso || self.archivo_abierto.is_none() {
                    return Task::none();
                }
                return Task::perform(
                    async move {
                        let destino = rfd::AsyncFileDialog::new()
                            .set_title("Seleccionar carpeta de destino")
                            .pick_folder()
                            .await
                            .map(|h| h.path().to_path_buf());
                        (solo_seleccion, destino)
                    },
                    |(solo_seleccion, destino)| Mensaje::DestinoExtraccionElegido {
                        solo_seleccion,
                        destino,
                    },
                );
            }
            Mensaje::DestinoExtraccionElegido {
                solo_seleccion,
                destino: Some(destino),
            } => {
                if self.en_curso {
                    return Task::none();
                }
                let Some(origen) = self.archivo_abierto.clone() else {
                    return Task::none();
                };

                let filtro_entradas = if solo_seleccion && !self.seleccionadas.is_empty() {
                    Some(self.seleccionadas.iter().cloned().collect())
                } else {
                    None
                };

                let opciones = OpcionesExtraccion {
                    sobrescritura: self.sobrescritura_exp,
                    contrasena: (!self.contrasena_exp.is_empty())
                        .then(|| self.contrasena_exp.clone()),
                    filtro_entradas,
                    ..OpcionesExtraccion::default()
                };

                self.iniciar_tarea_fondo(
                    "Preparando extracción...",
                    move |observador, cancelacion| match MotorBhg::nuevo().extraer(
                        &origen,
                        &destino,
                        &opciones,
                        &observador,
                        &cancelacion,
                    ) {
                        Ok((formato, resumen)) => ResultadoTrabajo::ExtraccionOk {
                            destino,
                            formato,
                            resumen,
                        },
                        Err(e) => ResultadoTrabajo::Error(e.to_string()),
                    },
                );
            }
            Mensaje::IniciarVerificacion => {
                if self.en_curso {
                    return Task::none();
                }
                let Some(origen) = self.archivo_abierto.clone() else {
                    return Task::none();
                };
                let contrasena =
                    (!self.contrasena_exp.is_empty()).then(|| self.contrasena_exp.clone());

                self.iniciar_tarea_fondo(
                    "Verificando integridad...",
                    move |observador, cancelacion| match MotorBhg::nuevo().verificar(
                        &origen,
                        contrasena.as_deref(),
                        &observador,
                        &cancelacion,
                    ) {
                        Ok((formato, resumen)) => {
                            ResultadoTrabajo::VerificacionOk { formato, resumen }
                        }
                        Err(e) => ResultadoTrabajo::Error(e.to_string()),
                    },
                );
            }

            Mensaje::TickProgreso => {
                if let Ok(guardia) = self.trabajo.progreso.lock() {
                    self.progreso_actual.clone_from(&guardia);
                }
                let resultado_listo = self
                    .trabajo
                    .resultado
                    .lock()
                    .ok()
                    .and_then(|mut g| g.take());

                if let Some(resultado) = resultado_listo {
                    self.en_curso = false;
                    self.inicio_operacion = None;
                    self.progreso_actual = None;
                    self.procesar_resultado(resultado);
                }
            }
            Mensaje::CancelarOperacion => {
                if self.en_curso {
                    self.cancelacion.cancelar();
                    "Cancelando operación de forma segura...".clone_into(&mut self.etiqueta_tarea);
                }
            }
            Mensaje::AbrirUltimaCarpeta => {
                if let Some(ref carpeta) = self.ultima_carpeta_salida {
                    abrir_carpeta_en_sistema(carpeta);
                }
            }
            Mensaje::ArchivoSobreVentana => {
                self.arrastrando_archivo = true;
            }
            Mensaje::ArchivoSalioVentana => {
                self.arrastrando_archivo = false;
            }
            Mensaje::ArchivoArrastrado(ruta) => {
                self.arrastrando_archivo = false;
                match self.seccion {
                    Seccion::Comprimir => {
                        if !self.origenes.iter().any(|o| o.ruta == ruta) {
                            self.origenes.push(OrigenComprimir::desde_ruta(ruta));
                        }
                    }
                    Seccion::Explorar | Seccion::AcercaDe => {
                        self.seccion = Seccion::Explorar;
                        if !self.en_curso {
                            self.cargar_archivo_explorar_asincrono(ruta);
                        }
                    }
                }
            }
            Mensaje::AtajoAbrir => {
                if !self.en_curso {
                    match self.seccion {
                        Seccion::Comprimir => return self.actualizar(Mensaje::AnadirArchivos),
                        Seccion::Explorar => return self.actualizar(Mensaje::AbrirArchivoDialogo),
                        Seccion::AcercaDe => {}
                    }
                }
            }
            Mensaje::AtajoEscape => {
                if self.en_curso {
                    return self.actualizar(Mensaje::CancelarOperacion);
                }
                if self.seccion == Seccion::Explorar && !self.filtro_busqueda.is_empty() {
                    self.filtro_busqueda.clear();
                    self.recalcular_filtro();
                }
            }
        }

        Task::none()
    }

    /// Guarda las preferencias actuales de la GUI en disco.
    fn guardar_preferencias(&self) {
        PreferenciasGui {
            modo_tema: self.modo_tema,
            formato_salida: self.formato_salida,
            perfil: self.perfil,
        }
        .guardar();
    }

    /// Lanza una operación pesada en un hilo independiente del SO sin congelar la GUI.
    fn iniciar_tarea_fondo<F>(&mut self, etiqueta: &str, tarea: F)
    where
        F: FnOnce(ObservadorGui, ControlCancelacion) -> ResultadoTrabajo + Send + 'static,
    {
        self.en_curso = true;
        etiqueta.clone_into(&mut self.etiqueta_tarea);
        self.inicio_operacion = Some(Instant::now());
        self.progreso_actual = None;
        self.mensaje_estado = None;
        self.ultima_carpeta_salida = None;
        self.cancelacion = ControlCancelacion::nuevo();
        self.trabajo = Arc::new(EstadoTrabajo::default());

        let estado_compartido = Arc::clone(&self.trabajo);
        let cancelacion = self.cancelacion.clone();

        std::thread::spawn(move || {
            let observador = ObservadorGui {
                estado: Arc::clone(&estado_compartido),
            };
            let resultado = tarea(observador, cancelacion);
            if let Ok(mut guardia) = estado_compartido.resultado.lock() {
                *guardia = Some(resultado);
            }
        });
    }

    /// Abre e indexa un archivo en segundo plano sin congelar nunca la ventana.
    fn cargar_archivo_explorar_asincrono(&mut self, ruta: PathBuf) {
        if self.en_curso {
            return;
        }
        self.seleccionadas.clear();
        self.formato_abierto = None;
        self.entradas.clear();
        self.indices_filtrados.clear();
        self.total_bytes_abierto = 0;
        self.tamano_disco_abierto = 0;
        self.archivo_abierto = Some(ruta.clone());
        let clave = (!self.contrasena_exp.is_empty()).then(|| self.contrasena_exp.clone());

        self.iniciar_tarea_fondo("Abriendo e indexando archivo...", move |_obs, _canc| {
            let tamano_disco = std::fs::metadata(&ruta).map_or(0, |m| m.len());
            match MotorBhg::nuevo().listar(&ruta, clave.as_deref()) {
                Ok((formato, entradas)) => ResultadoTrabajo::ListadoOk {
                    ruta,
                    formato,
                    entradas,
                    tamano_disco,
                },
                Err(e) => ResultadoTrabajo::Error(e.to_string()),
            }
        });
    }

    /// Procesa el resultado de una tarea finalizada y actualiza el banner de estado.
    fn procesar_resultado(&mut self, resultado: ResultadoTrabajo) {
        match resultado {
            ResultadoTrabajo::CompresionOk { destino, resumen } => {
                let vel = formatear_velocidad(resumen.bytes_entrada, resumen.duracion);
                let msg = format!(
                    "Comprimido en {} — {} → {} (ahorro {:.1}%) en {:.2} s ({vel})",
                    destino.display(),
                    formatear_bytes(resumen.bytes_entrada),
                    formatear_bytes(resumen.bytes_salida),
                    resumen.porcentaje_ahorro(),
                    resumen.duracion.as_secs_f64()
                );
                self.ultima_carpeta_salida = destino.parent().map(std::path::Path::to_path_buf);
                self.mensaje_estado = Some((msg, false));
            }
            ResultadoTrabajo::ListadoOk {
                ruta,
                formato,
                entradas,
                tamano_disco,
            } => {
                self.archivo_abierto = Some(ruta);
                self.formato_abierto = Some(formato);
                self.total_bytes_abierto = entradas.iter().map(|e| e.tamano_original).sum();
                self.tamano_disco_abierto = tamano_disco;
                let cantidad = entradas.len();
                self.entradas = entradas;
                self.recalcular_filtro();
                self.mensaje_estado = Some((
                    format!(
                        "Archivo cargado (.{}): {cantidad} entradas ({})",
                        formato.extension(),
                        formatear_bytes(self.total_bytes_abierto)
                    ),
                    false,
                ));
            }
            ResultadoTrabajo::ExtraccionOk {
                destino,
                formato,
                resumen,
            } => {
                let vel = formatear_velocidad(resumen.bytes_salida, resumen.duracion);
                let msg = format!(
                    "Extraído (.{}) en {} — {} entradas ({}) en {:.2} s ({vel})",
                    formato.extension(),
                    destino.display(),
                    resumen.entradas_procesadas,
                    formatear_bytes(resumen.bytes_salida),
                    resumen.duracion.as_secs_f64()
                );
                self.ultima_carpeta_salida = Some(destino);
                self.mensaje_estado = Some((msg, false));
            }
            ResultadoTrabajo::VerificacionOk { formato, resumen } => {
                let vel = formatear_velocidad(resumen.bytes_salida, resumen.duracion);
                let msg = format!(
                    "Integridad verificada sin errores (.{}) — {} entradas ({}) en {:.2} s ({vel})",
                    formato.extension(),
                    resumen.entradas_procesadas,
                    formatear_bytes(resumen.bytes_salida),
                    resumen.duracion.as_secs_f64()
                );
                self.mensaje_estado = Some((msg, false));
            }
            ResultadoTrabajo::Error(err) => {
                self.mensaje_estado = Some((err, true));
            }
        }
    }

    /// Renderiza toda la ventana principal.
    fn vista(&self) -> Element<'_, Mensaje> {
        let barra_lateral = self.vista_barra_lateral();
        let contenido_principal = match self.seccion {
            Seccion::Comprimir => self.vista_comprimir(),
            Seccion::Explorar => self.vista_explorar(),
            Seccion::AcercaDe => self.vista_acerca_de(),
        };

        let pie_estado = self.vista_pie_estado();

        let area_derecha = column![
            container(contenido_principal)
                .width(Length::Fill)
                .height(Length::Fill)
                .padding(24),
            pie_estado,
        ]
        .width(Length::Fill)
        .height(Length::Fill);

        row![barra_lateral, area_derecha]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    /// Renderiza la barra lateral con la marca **bhG** y la navegación.
    fn vista_barra_lateral(&self) -> Element<'_, Mensaje> {
        let p = self.modo_tema.paleta();

        let cabecera_marca = column![
            text(NOMBRE_APLICACION).size(30).color(p.acento),
            text(format!("v{VERSION_APLICACION} · buenhijoGames"))
                .size(12)
                .color(p.texto_suave),
        ]
        .spacing(2);

        let nav_comprimir = button(text("  Comprimir").size(15))
            .width(Length::Fill)
            .padding([11, 14])
            .style(estilo_boton_nav(
                self.modo_tema,
                self.seccion == Seccion::Comprimir,
            ))
            .on_press(Mensaje::CambiarSeccion(Seccion::Comprimir));

        let nav_explorar = button(text("  Explorar y Extraer").size(15))
            .width(Length::Fill)
            .padding([11, 14])
            .style(estilo_boton_nav(
                self.modo_tema,
                self.seccion == Seccion::Explorar,
            ))
            .on_press(Mensaje::CambiarSeccion(Seccion::Explorar));

        let nav_acerca = button(text("  Acerca de y Licencias").size(15))
            .width(Length::Fill)
            .padding([11, 14])
            .style(estilo_boton_nav(
                self.modo_tema,
                self.seccion == Seccion::AcercaDe,
            ))
            .on_press(Mensaje::CambiarSeccion(Seccion::AcercaDe));

        let etiqueta_tema = match self.modo_tema {
            ModoTema::Oscuro => "Cambiar a tema claro",
            ModoTema::Claro => "Cambiar a tema oscuro",
        };
        let boton_tema = button(text(etiqueta_tema).size(13))
            .width(Length::Fill)
            .padding([10, 12])
            .style(estilo_boton_secundario(self.modo_tema))
            .on_press(Mensaje::AlternarTema);

        container(
            column![
                cabecera_marca,
                Space::new().height(24),
                nav_comprimir,
                nav_explorar,
                nav_acerca,
                Space::new().height(Length::Fill),
                boton_tema,
            ]
            .spacing(8)
            .height(Length::Fill),
        )
        .width(215)
        .height(Length::Fill)
        .padding(18)
        .style(estilo_barra_lateral(self.modo_tema))
        .into()
    }

    /// Renderiza la pantalla de compresión de archivos y carpetas.
    #[allow(clippy::too_many_lines)]
    fn vista_comprimir(&self) -> Element<'_, Mensaje> {
        let p = self.modo_tema.paleta();

        let titulo = column![
            text("Comprimir archivos").size(24).color(p.texto),
            text("Arrastra archivos o carpetas aquí, o selecciónalos con los botones.")
                .size(13)
                .color(p.texto_suave),
        ]
        .spacing(4);

        let contador_origenes = if self.origenes.is_empty() {
            String::new()
        } else {
            let etiqueta_cant = if self.origenes.len() == 1 {
                "1 elemento".to_owned()
            } else {
                format!("{} elementos", self.origenes.len())
            };
            let bytes_archivos: u64 = self.origenes.iter().filter_map(|o| o.tamano).sum();
            if bytes_archivos > 0 {
                format!("{etiqueta_cant} · {}", formatear_bytes(bytes_archivos))
            } else {
                etiqueta_cant
            }
        };

        let mut btn_limpiar = button(text("Limpiar lista").size(13))
            .padding([9, 14])
            .style(estilo_boton_peligro(self.modo_tema));
        if !self.origenes.is_empty() && !self.en_curso {
            btn_limpiar = btn_limpiar.on_press(Mensaje::LimpiarOrigenes);
        }

        let acciones_origen = row![
            button(text("+ Añadir archivos").size(14))
                .padding([9, 14])
                .style(estilo_boton_secundario(self.modo_tema))
                .on_press(Mensaje::AnadirArchivos),
            button(text("+ Añadir carpeta").size(14))
                .padding([9, 14])
                .style(estilo_boton_secundario(self.modo_tema))
                .on_press(Mensaje::AnadirCarpeta),
            Space::new().width(Length::Fill),
            text(contador_origenes).size(12).color(p.texto_suave),
            btn_limpiar,
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        let lista_origenes: Element<'_, Mensaje> = if self.origenes.is_empty() {
            let (titulo_vacio, subtitulo_vacio) = if self.arrastrando_archivo {
                (
                    "Suelta aquí para añadir a la compresión",
                    "Puedes soltar archivos sueltos o carpetas completas.",
                )
            } else {
                (
                    "Aún no hay archivos seleccionados",
                    "Arrastra archivos o carpetas a esta ventana, o usa los botones de arriba.",
                )
            };
            container(
                column![
                    text(titulo_vacio)
                        .size(15)
                        .color(if self.arrastrando_archivo {
                            p.acento
                        } else {
                            p.texto
                        }),
                    text(subtitulo_vacio).size(13).color(p.texto_suave),
                ]
                .spacing(6)
                .align_x(Alignment::Center),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(24)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .style(estilo_zona_arrastre(
                self.modo_tema,
                self.arrastrando_archivo,
            ))
            .into()
        } else {
            let mut col = Column::new().spacing(6);
            for (idx, origen) in self.origenes.iter().enumerate() {
                let etiqueta = if origen.es_dir { "CARPETA" } else { "ARCHIVO" };
                let nombre = origen.ruta.file_name().map_or_else(
                    || origen.ruta.display().to_string(),
                    |n| n.to_string_lossy().into_owned(),
                );
                let ruta_padre = origen
                    .ruta
                    .parent()
                    .filter(|pad| !pad.as_os_str().is_empty())
                    .map_or_else(String::new, |pad| {
                        acortar_ruta_visual(&pad.display().to_string(), 62)
                    });
                let tamano_texto = origen.tamano.map(formatear_bytes).unwrap_or_default();

                let info_ruta = if ruta_padre.is_empty() {
                    column![text(nombre).size(13).color(p.texto)].width(Length::Fill)
                } else {
                    column![
                        text(nombre).size(13).color(p.texto),
                        text(ruta_padre).size(11).color(p.texto_suave),
                    ]
                    .spacing(1)
                    .width(Length::Fill)
                };

                let fila = container(
                    row![
                        text(etiqueta).size(11).color(p.acento).width(58),
                        info_ruta,
                        text(tamano_texto).size(12).color(p.texto_suave),
                        button(text("Quitar").size(12))
                            .padding([4, 10])
                            .style(estilo_boton_secundario(self.modo_tema))
                            .on_press(Mensaje::QuitarOrigen(idx)),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .padding([8, 12])
                .style(estilo_zona_suave(self.modo_tema));
                col = col.push(fila);
            }
            scrollable(col)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        };

        let tarjeta_origenes = container(
            column![acciones_origen, lista_origenes]
                .spacing(12)
                .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(16)
        .style(estilo_tarjeta(self.modo_tema));

        // Selector compacto de formatos
        let mut fila_formatos = Row::new().spacing(6);
        for fmt in [
            FormatoArchivo::Bhg,
            FormatoArchivo::Zip,
            FormatoArchivo::TarZst,
            FormatoArchivo::TarGz,
            FormatoArchivo::TarXz,
            FormatoArchivo::SieteZ,
        ] {
            let activo = self.formato_salida == fmt;
            let btn = button(text(format!(".{}", fmt.extension())).size(13))
                .padding([7, 11])
                .style(estilo_boton_nav(self.modo_tema, activo))
                .on_press(Mensaje::SeleccionarFormato(fmt));
            fila_formatos = fila_formatos.push(btn);
        }

        // Selector compacto de perfiles (cabe en la misma fila que los formatos)
        let mut fila_perfiles = Row::new().spacing(6);
        for (perfil, etiqueta) in [
            (PerfilCompresion::Rapido, "Rápido"),
            (PerfilCompresion::Equilibrado, "Equilibrado"),
            (PerfilCompresion::Ultra, "Ultra"),
        ] {
            let activo = self.perfil == perfil;
            let btn = button(text(etiqueta).size(13))
                .padding([7, 12])
                .style(estilo_boton_nav(self.modo_tema, activo))
                .on_press(Mensaje::SeleccionarPerfil(perfil));
            fila_perfiles = fila_perfiles.push(btn);
        }

        let descripcion_perfil = match self.perfil {
            PerfilCompresion::Rapido => "máxima velocidad",
            PerfilCompresion::Equilibrado => "recomendado",
            PerfilCompresion::Ultra => "máxima compresión",
        };

        let fila_superior_opciones = row![
            column![
                text("Formato de salida").size(12).color(p.texto_suave),
                fila_formatos,
            ]
            .spacing(6),
            Space::new().width(Length::Fill),
            column![
                text(format!("Perfil de compresión · {descripcion_perfil}"))
                    .size(12)
                    .color(p.texto_suave),
                fila_perfiles,
            ]
            .spacing(6),
        ]
        .spacing(16)
        .align_y(Alignment::End);

        let mut boton_comprimir = button(text("Comprimir ahora...").size(15))
            .padding([10, 22])
            .style(estilo_boton_primario(self.modo_tema));
        if !self.en_curso && !self.origenes.is_empty() {
            boton_comprimir = boton_comprimir.on_press(Mensaje::IniciarCompresion);
        }

        let fila_accion: Element<'_, Mensaje> = if self.formato_salida == FormatoArchivo::Bhg {
            let etiqueta_ver = if self.mostrar_contrasena_comp {
                "Ocultar"
            } else {
                "Mostrar"
            };
            column![
                text("Cifrado autenticado (opcional — Argon2id + XChaCha20-Poly1305)")
                    .size(12)
                    .color(p.texto_suave),
                row![
                    text_input(
                        "Contraseña opcional para cifrar datos y nombres...",
                        &self.contrasena_comp
                    )
                    .secure(!self.mostrar_contrasena_comp)
                    .padding(10)
                    .width(Length::Fill)
                    .style(estilo_entrada_texto(self.modo_tema))
                    .on_input(Mensaje::CambiarContrasenaComp)
                    .on_submit(Mensaje::IniciarCompresion),
                    button(text(etiqueta_ver).size(12))
                        .padding([9, 12])
                        .style(estilo_boton_secundario(self.modo_tema))
                        .on_press(Mensaje::AlternarMostrarContrasenaComp),
                    boton_comprimir,
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            ]
            .spacing(6)
            .into()
        } else {
            row![
                text("Consejo: elige .bhg para compresión paralela máxima y cifrado autenticado con ocultación de nombres.")
                    .size(12)
                    .color(p.texto_suave)
                    .width(Length::Fill),
                boton_comprimir,
            ]
            .spacing(12)
            .align_y(Alignment::Center)
            .into()
        };

        let fila_exclusiones = row![
            text("Excluir:").size(12).color(p.texto_suave),
            text_input(
                "Opcional, separado por comas (ej. target, node_modules, *.tmp)...",
                &self.exclusiones_comp
            )
            .padding([7, 10])
            .width(Length::Fill)
            .style(estilo_entrada_texto(self.modo_tema))
            .on_input(Mensaje::CambiarExclusionesComp),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        let tarjeta_opciones =
            container(column![fila_superior_opciones, fila_exclusiones, fila_accion].spacing(10))
                .width(Length::Fill)
                .padding(16)
                .style(estilo_tarjeta(self.modo_tema));

        column![titulo, tarjeta_origenes, tarjeta_opciones]
            .spacing(14)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    /// Renderiza la pantalla de exploración, verificación y extracción selectiva paginada.
    #[allow(clippy::too_many_lines)]
    fn vista_explorar(&self) -> Element<'_, Mensaje> {
        let p = self.modo_tema.paleta();

        let titulo = column![
            text("Explorar y extraer").size(24).color(p.texto),
            text("Abre cualquier .bhg, .zip, .tar.* o .7z para inspeccionarlo, verificarlo o extraer archivos o carpetas concretas.")
                .size(13)
                .color(p.texto_suave),
        ]
        .spacing(4);

        let mut btn_abrir = button(text("Abrir archivo...").size(14))
            .padding([10, 16])
            .style(estilo_boton_primario(self.modo_tema));
        if !self.en_curso {
            btn_abrir = btn_abrir.on_press(Mensaje::AbrirArchivoDialogo);
        }

        let mut btn_recargar = button(text("Recargar").size(14))
            .padding([10, 14])
            .style(estilo_boton_secundario(self.modo_tema));
        if !self.en_curso && self.archivo_abierto.is_some() {
            btn_recargar = btn_recargar.on_press(Mensaje::RecargarArchivo);
        }

        let etiqueta_ver_exp = if self.mostrar_contrasena_exp {
            "Ocultar"
        } else {
            "Mostrar"
        };
        let barra_superior = row![
            btn_abrir,
            text_input(
                "Contraseña (si el archivo está cifrado — pulsa Enter para desbloquear)...",
                &self.contrasena_exp
            )
            .secure(!self.mostrar_contrasena_exp)
            .padding(10)
            .width(Length::Fill)
            .style(estilo_entrada_texto(self.modo_tema))
            .on_input(Mensaje::CambiarContrasenaExp)
            .on_submit(Mensaje::RecargarArchivo),
            button(text(etiqueta_ver_exp).size(12))
                .padding([9, 12])
                .style(estilo_boton_secundario(self.modo_tema))
                .on_press(Mensaje::AlternarMostrarContrasenaExp),
            btn_recargar,
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        let info_archivo = if let Some(ref ruta) = self.archivo_abierto {
            if let Some(fmt) = self.formato_abierto {
                let detalle_tamano =
                    if self.tamano_disco_abierto > 0 && self.total_bytes_abierto > 0 {
                        #[allow(clippy::cast_precision_loss)]
                        let ahorro = (1.0
                            - (self.tamano_disco_abierto as f64 / self.total_bytes_abierto as f64))
                            * 100.0;
                        format!(
                            "{} → {} · {ahorro:.1}% ahorro",
                            formatear_bytes(self.tamano_disco_abierto),
                            formatear_bytes(self.total_bytes_abierto)
                        )
                    } else {
                        formatear_bytes(self.total_bytes_abierto)
                    };
                text(format!(
                    "{}  ·  .{}  ·  {} entradas  ·  {detalle_tamano}",
                    acortar_ruta_visual(&ruta.display().to_string(), 56),
                    fmt.extension(),
                    self.entradas.len(),
                ))
                .size(13)
                .color(p.acento)
            } else if self.en_curso {
                text(format!("{}  ·  Abriendo e indexando...", ruta.display()))
                    .size(13)
                    .color(p.acento)
            } else {
                text(format!(
                    "{}  ·  Archivo cifrado o bloqueado — introduce la contraseña y pulsa Enter",
                    ruta.display()
                ))
                .size(13)
                .color(p.texto_suave)
            }
        } else {
            text("Ningún archivo abierto. Arrastra un archivo comprimido aquí o pulsa 'Abrir archivo...'.")
                .size(13)
                .color(p.texto_suave)
        };

        let mut btn_sel_filtrados = button(
            text(format!(
                "Seleccionar filtrados ({})",
                self.indices_filtrados.len()
            ))
            .size(13),
        )
        .padding([9, 12])
        .style(estilo_boton_secundario(self.modo_tema));
        if !self.indices_filtrados.is_empty() {
            btn_sel_filtrados = btn_sel_filtrados.on_press(Mensaje::SeleccionarFiltrados);
        }

        let mut btn_limpiar_sel =
            button(text(format!("Limpiar selección ({})", self.seleccionadas.len())).size(13))
                .padding([9, 12])
                .style(estilo_boton_secundario(self.modo_tema));
        if !self.seleccionadas.is_empty() {
            btn_limpiar_sel = btn_limpiar_sel.on_press(Mensaje::LimpiarSeleccion);
        }

        let btn_orden_nombre = button(text("Nombre").size(12))
            .padding([8, 10])
            .style(estilo_boton_nav(
                self.modo_tema,
                self.orden_explorar == OrdenExplorar::Nombre,
            ))
            .on_press(Mensaje::CambiarOrdenExplorar(OrdenExplorar::Nombre));

        let btn_orden_tamano = button(text("Tamaño").size(12))
            .padding([8, 10])
            .style(estilo_boton_nav(
                self.modo_tema,
                self.orden_explorar == OrdenExplorar::TamanoDesc,
            ))
            .on_press(Mensaje::CambiarOrdenExplorar(OrdenExplorar::TamanoDesc));

        let barra_filtro = row![
            text_input("Buscar dentro del archivo...", &self.filtro_busqueda)
                .padding(9)
                .width(Length::Fill)
                .style(estilo_entrada_texto(self.modo_tema))
                .on_input(Mensaje::CambiarFiltro),
            text("Orden:").size(12).color(p.texto_suave),
            btn_orden_nombre,
            btn_orden_tamano,
            btn_sel_filtrados,
            btn_limpiar_sel,
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        // Paginación O(1) sobre `indices_filtrados`
        let total_filtradas = self.indices_filtrados.len();
        let total_paginas = total_filtradas.div_ceil(ENTRADAS_POR_PAGINA).max(1);
        let inicio_pag = self.pagina_actual * ENTRADAS_POR_PAGINA;
        let fin_pag = (inicio_pag + ENTRADAS_POR_PAGINA).min(total_filtradas);

        let mut col_entradas = Column::new().spacing(4);
        for &idx in &self.indices_filtrados[inicio_pag..fin_pag] {
            let entrada = &self.entradas[idx];
            let tipo = match entrada.tipo {
                TipoEntrada::Archivo => "ARCH",
                TipoEntrada::Directorio => "DIR ",
                TipoEntrada::EnlaceSimbolico => "LINK",
            };
            let ruta_clon = entrada.ruta.clone();
            let marcada = self.seleccionadas.contains(&entrada.ruta);

            let fila = button(
                row![
                    checkbox(marcada),
                    text(tipo).size(11).color(p.acento).width(42),
                    text(&entrada.ruta).size(13).width(Length::Fill),
                    text(formatear_bytes(entrada.tamano_original))
                        .size(12)
                        .color(p.texto_suave),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([6, 10])
            .style(estilo_fila_interactiva(self.modo_tema, marcada))
            .on_press(Mensaje::AlternarSeleccionEntrada(ruta_clon, !marcada));

            col_entradas = col_entradas.push(fila);
        }

        let area_tabla: Element<'_, Mensaje> = if total_filtradas == 0 {
            let texto_vacio = if self.arrastrando_archivo {
                "Suelta el archivo comprimido aquí para abrirlo."
            } else if self.archivo_abierto.is_some() {
                "Ninguna entrada coincide con el filtro actual."
            } else {
                "Arrastra un archivo comprimido aquí o pulsa «Abrir archivo...»."
            };
            container(
                text(texto_vacio)
                    .size(13)
                    .color(if self.arrastrando_archivo {
                        p.acento
                    } else {
                        p.texto_suave
                    }),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .style(estilo_zona_arrastre(
                self.modo_tema,
                self.arrastrando_archivo,
            ))
            .into()
        } else {
            scrollable(col_entradas)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        };

        // Barra de paginación + selector de política de sobrescritura
        let mut btn_ant = button(text("← Anterior").size(12))
            .padding([5, 10])
            .style(estilo_boton_secundario(self.modo_tema));
        if self.pagina_actual > 0 {
            btn_ant = btn_ant.on_press(Mensaje::PaginaAnterior);
        }
        let mut btn_sig = button(text("Siguiente →").size(12))
            .padding([5, 10])
            .style(estilo_boton_secundario(self.modo_tema));
        if self.pagina_actual + 1 < total_paginas {
            btn_sig = btn_sig.on_press(Mensaje::PaginaSiguiente);
        }

        let texto_pag = if total_filtradas == 0 {
            "0 elementos".to_owned()
        } else {
            format!(
                "Mostrando {}–{} de {} (pág. {}/{total_paginas})",
                inicio_pag + 1,
                fin_pag,
                total_filtradas,
                self.pagina_actual + 1
            )
        };

        let mut fila_sobrescritura = Row::new().spacing(6).align_y(Alignment::Center);
        fila_sobrescritura =
            fila_sobrescritura.push(text("Si existe:").size(12).color(p.texto_suave));
        for (etiqueta, pol) in [
            ("Sobrescribir", PoliticaSobrescritura::Sobrescribir),
            ("Omitir", PoliticaSobrescritura::Omitir),
            ("Error", PoliticaSobrescritura::Error),
        ] {
            let activo = self.sobrescritura_exp == pol;
            fila_sobrescritura = fila_sobrescritura.push(
                button(text(etiqueta).size(12))
                    .padding([5, 9])
                    .style(estilo_boton_nav(self.modo_tema, activo))
                    .on_press(Mensaje::SeleccionarSobrescritura(pol)),
            );
        }

        let barra_paginacion = row![
            btn_ant,
            text(texto_pag).size(12).color(p.texto_suave),
            btn_sig,
            Space::new().width(Length::Fill),
            fila_sobrescritura,
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let hay_archivo = self.archivo_abierto.is_some() && !self.en_curso;
        let mut btn_verificar = button(text("Verificar integridad").size(14))
            .padding([10, 16])
            .style(estilo_boton_secundario(self.modo_tema));
        let mut btn_extraer_sel = button(text("Extraer selección...").size(14))
            .padding([10, 16])
            .style(estilo_boton_secundario(self.modo_tema));
        let mut btn_extraer_todo = button(text("Extraer todo...").size(14))
            .padding([10, 18])
            .style(estilo_boton_primario(self.modo_tema));

        if hay_archivo {
            btn_verificar = btn_verificar.on_press(Mensaje::IniciarVerificacion);
            btn_extraer_todo = btn_extraer_todo.on_press(Mensaje::IniciarExtraccion {
                solo_seleccion: false,
            });
            if !self.seleccionadas.is_empty() {
                btn_extraer_sel = btn_extraer_sel.on_press(Mensaje::IniciarExtraccion {
                    solo_seleccion: true,
                });
            }
        }

        let barra_acciones = row![
            btn_verificar,
            Space::new().width(Length::Fill),
            btn_extraer_sel,
            btn_extraer_todo,
        ]
        .spacing(10);

        let tarjeta = container(
            column![
                barra_superior,
                info_archivo,
                barra_filtro,
                area_tabla,
                barra_paginacion,
                barra_acciones,
            ]
            .spacing(10)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(16)
        .style(estilo_tarjeta(self.modo_tema));

        column![titulo, tarjeta]
            .spacing(14)
            .height(Length::Fill)
            .into()
    }

    /// Renderiza la pantalla **Acerca de y Licencias** cumpliendo íntegramente
    /// los requisitos de MIT / Apache-2.0 (incluyendo Iced).
    fn vista_acerca_de(&self) -> Element<'_, Mensaje> {
        let p = self.modo_tema.paleta();

        let cabecera = container(
            column![
                text(format!("{NOMBRE_APLICACION} v{VERSION_APLICACION}"))
                    .size(26)
                    .color(p.acento),
                text("Desarrollado por buenhijoGames · Licencia dual MIT OR Apache-2.0")
                    .size(14)
                    .color(p.texto),
                text("Compresor y descompresor multiplataforma 100% Rust nativo con aceleración GPU (Iced), Zstandard paralelo en streaming O(1) RAM, BLAKE3 y cifrado Argon2id + XChaCha20-Poly1305.")
                    .size(13)
                    .color(p.texto_suave),
            ]
            .spacing(6),
        )
        .width(Length::Fill)
        .padding(20)
        .style(estilo_tarjeta(self.modo_tema));

        let panel_avisos = container(
            column![
                text("Avisos legales y licencias de terceros")
                    .size(16)
                    .color(p.texto),
                scrollable(
                    container(text(AVISOS_TERCEROS).size(12).color(p.texto_suave))
                        .padding(14)
                        .width(Length::Fill)
                        .style(estilo_zona_suave(self.modo_tema))
                )
                .height(Length::Fill),
            ]
            .spacing(10)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(18)
        .style(estilo_tarjeta(self.modo_tema));

        column![cabecera, panel_avisos]
            .spacing(16)
            .height(Length::Fill)
            .into()
    }

    /// Renderiza la barra inferior con telemetría en vivo (`MiB/s`, `ETA`, progreso).
    fn vista_pie_estado(&self) -> Element<'_, Mensaje> {
        let p = self.modo_tema.paleta();

        let contenido: Element<'_, Mensaje> = if self.en_curso {
            #[allow(clippy::cast_possible_truncation)]
            let porcentaje = self
                .progreso_actual
                .as_ref()
                .and_then(ProgresoOperacion::porcentaje)
                .unwrap_or(0.0) as f32;

            let transcurrido = self
                .inicio_operacion
                .map_or(Duration::ZERO, |t| t.elapsed());

            let detalle = self.progreso_actual.as_ref().map_or_else(
                || self.etiqueta_tarea.clone(),
                |prog| {
                    let etapa = match prog.etapa {
                        EtapaOperacion::Escaneando => "Escaneando",
                        EtapaOperacion::Comprimiendo => "Comprimiendo",
                        EtapaOperacion::Extrayendo => "Extrayendo",
                        EtapaOperacion::Verificando => "Verificando",
                        EtapaOperacion::Finalizando => "Finalizando",
                    };
                    let vel = formatear_velocidad(prog.bytes_procesados, transcurrido);
                    let bytes_str = prog.bytes_totales.map_or_else(
                        || formatear_bytes(prog.bytes_procesados),
                        |tot| {
                            format!(
                                "{} / {}",
                                formatear_bytes(prog.bytes_procesados),
                                formatear_bytes(tot)
                            )
                        },
                    );
                    let eta_str =
                        calcular_eta(prog.bytes_procesados, prog.bytes_totales, transcurrido)
                            .map_or_else(String::new, |eta| format!(" · ETA {eta}"));
                    let archivo = prog
                        .archivo_actual
                        .as_deref()
                        .map_or_else(String::new, |r| acortar_ruta_visual(r, 52));
                    format!("{etapa} ({porcentaje:.0}%) — {bytes_str} ({vel}{eta_str})  {archivo}")
                },
            );

            row![
                column![
                    text(detalle).size(13).color(p.texto),
                    progress_bar(0.0..=100.0, porcentaje)
                        .girth(8)
                        .style(estilo_barra_progreso(self.modo_tema)),
                ]
                .spacing(6)
                .width(Length::Fill),
                button(text("Cancelar").size(13))
                    .padding([8, 14])
                    .style(estilo_boton_peligro(self.modo_tema))
                    .on_press(Mensaje::CancelarOperacion),
            ]
            .spacing(14)
            .align_y(Alignment::Center)
            .into()
        } else if let Some((ref texto_estado, es_error)) = self.mensaje_estado {
            let color = if es_error { p.peligro } else { p.exito };
            if !es_error && self.ultima_carpeta_salida.is_some() {
                row![
                    text(texto_estado).size(13).color(color).width(Length::Fill),
                    button(text("Abrir carpeta").size(12))
                        .padding([6, 12])
                        .style(estilo_boton_secundario(self.modo_tema))
                        .on_press(Mensaje::AbrirUltimaCarpeta),
                ]
                .spacing(12)
                .align_y(Alignment::Center)
                .into()
            } else {
                text(texto_estado).size(13).color(color).into()
            }
        } else {
            text("Listo · Formatos: .bhg, .zip, .tar.zst, .tar.gz, .tar.xz, .7z")
                .size(12)
                .color(p.texto_suave)
                .into()
        };

        container(contenido)
            .width(Length::Fill)
            .padding([12, 24])
            .style(estilo_barra_lateral(self.modo_tema))
            .into()
    }
}

/// Acorta una ruta larga conservando el final (nombre de archivo y subcarpeta)
/// con elipsis `…`, operando sobre caracteres Unicode para evitar cortes UTF-8.
fn acortar_ruta_visual(ruta: &str, max_chars: usize) -> String {
    let total = ruta.chars().count();
    if total <= max_chars || max_chars <= 1 {
        return ruta.to_owned();
    }
    let inicio = total.saturating_sub(max_chars - 1);
    let cola: String = ruta.chars().skip(inicio).collect();
    format!("…{cola}")
}

/// Formatea un tamaño en bytes a una cadena legible (B, KiB, MiB, GiB, TiB).
#[allow(clippy::cast_precision_loss)]
fn formatear_bytes(bytes: u64) -> String {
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

/// Formatea la velocidad media en MiB/s.
#[allow(clippy::cast_precision_loss)]
fn formatear_velocidad(bytes: u64, duracion: Duration) -> String {
    let segs = duracion.as_secs_f64();
    if segs < 0.05 || bytes == 0 {
        return "-- MiB/s".to_owned();
    }
    let mib_s = (bytes as f64) / (1024.0 * 1024.0) / segs;
    format!("{mib_s:.1} MiB/s")
}

/// Calcula el tiempo restante estimado (ETA) formateado de forma legible.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
fn calcular_eta(procesados: u64, totales: Option<u64>, transcurrido: Duration) -> Option<String> {
    let total = totales?;
    let segs = transcurrido.as_secs_f64();
    if procesados == 0 || total <= procesados || segs < 0.2 {
        return None;
    }
    let tasa = (procesados as f64) / segs;
    let restantes_segs = ((total - procesados) as f64 / tasa).ceil() as u64;
    if restantes_segs < 60 {
        Some(format!("{restantes_segs}s"))
    } else if restantes_segs < 3600 {
        Some(format!(
            "{}m {:02}s",
            restantes_segs / 60,
            restantes_segs % 60
        ))
    } else {
        Some(format!(
            "{}h {:02}m",
            restantes_segs / 3600,
            (restantes_segs % 3600) / 60
        ))
    }
}

fn main() -> iced::Result {
    let icono_ventana = window::icon::from_rgba(ICONO_RGBA_64.to_vec(), 64, 64).ok();

    iced::application(
        AplicacionBhg::nuevo,
        AplicacionBhg::actualizar,
        AplicacionBhg::vista,
    )
    .title(AplicacionBhg::titulo)
    .theme(AplicacionBhg::tema)
    .subscription(AplicacionBhg::suscripcion)
    .window(window::Settings {
        size: iced::Size::new(1080.0, 760.0),
        min_size: Some(iced::Size::new(820.0, 600.0)),
        icon: icono_ventana,
        ..window::Settings::default()
    })
    .run()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn acortar_ruta_respeta_limite_y_utf8() {
        assert_eq!(acortar_ruta_visual("archivo.txt", 20), "archivo.txt");
        let larga = "C:/usuarios/mañuel/documentos/proyectos/compresión/informe_final.pdf";
        let corta = acortar_ruta_visual(larga, 24);
        assert!(corta.starts_with('…'));
        assert_eq!(corta.chars().count(), 24);
        assert!(corta.ends_with("informe_final.pdf"));
    }
}
