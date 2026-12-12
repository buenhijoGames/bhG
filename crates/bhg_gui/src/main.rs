#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Interfaz gráfica de escritorio 100% Rust nativo (**Iced**) para **bhG**.
//!
//! Desarrollada por **buenhijoGames** bajo licencia dual `MIT OR Apache-2.0`.
//! Ofrece un diseño oscuro grafito con acentos cian/esmeralda (conmutable a tema claro),
//! arrastrar y soltar (*drag & drop*), exploración de archivos con extracción selectiva,
//! progreso en vivo con cancelación cooperativa y sección de cumplimiento de licencias.

mod tema;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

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

use crate::tema::{
    ModoTema, estilo_barra_lateral, estilo_barra_progreso, estilo_boton_nav, estilo_boton_peligro,
    estilo_boton_primario, estilo_boton_secundario, estilo_entrada_texto, estilo_tarjeta,
    estilo_zona_suave,
};

/// Texto legal completo de avisos de terceros incrustado en el binario GUI.
const AVISOS_TERCEROS: &str = include_str!("../../../AVISOS_TERCEROS.md");

/// Icono oficial de **bhG** en formato RGBA crudo (64×64 píxeles) para la ventana.
const ICONO_RGBA_64: &[u8] = include_bytes!("../../../assets/icono_bhg_64.rgba");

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
    AnadirCarpeta,
    QuitarOrigen(usize),
    LimpiarOrigenes,
    SeleccionarFormato(FormatoArchivo),
    SeleccionarPerfil(PerfilCompresion),
    CambiarContrasenaComp(String),
    IniciarCompresion,

    // Explorar y extraer
    AbrirArchivoDialogo,
    CambiarContrasenaExp(String),
    RecargarArchivo,
    CambiarFiltro(String),
    AlternarSeleccionEntrada(String, bool),
    LimpiarSeleccion,
    IniciarExtraccion { solo_seleccion: bool },
    IniciarVerificacion,

    // Operación en curso y eventos de ventana
    TickProgreso,
    CancelarOperacion,
    ArchivoArrastrado(PathBuf),
}

/// Estado global de la aplicación gráfica **bhG**.
struct AplicacionBhg {
    seccion: Seccion,
    modo_tema: ModoTema,

    // Estado de compresión
    origenes: Vec<PathBuf>,
    formato_salida: FormatoArchivo,
    perfil: PerfilCompresion,
    contrasena_comp: String,

    // Estado de exploración
    archivo_abierto: Option<PathBuf>,
    formato_abierto: Option<FormatoArchivo>,
    contrasena_exp: String,
    entradas: Vec<EntradaArchivo>,
    filtro_busqueda: String,
    seleccionadas: BTreeSet<String>,

    // Estado de trabajo en segundo plano
    en_curso: bool,
    progreso_actual: Option<ProgresoOperacion>,
    cancelacion: ControlCancelacion,
    trabajo: Arc<EstadoTrabajo>,
    mensaje_estado: Option<(String, bool)>,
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
            archivo_abierto: None,
            formato_abierto: None,
            contrasena_exp: String::new(),
            entradas: Vec::new(),
            filtro_busqueda: String::new(),
            seleccionadas: BTreeSet::new(),
            en_curso: false,
            progreso_actual: None,
            cancelacion: ControlCancelacion::nuevo(),
            trabajo: Arc::new(EstadoTrabajo::default()),
            mensaje_estado: None,
        }
    }
}

impl AplicacionBhg {
    /// Inicializa la aplicación con estado por defecto.
    fn nuevo() -> (Self, Task<Mensaje>) {
        (Self::default(), Task::none())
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

    /// Suscripciones activas (arrastrar y soltar archivos + refresco de progreso si hay tarea).
    fn suscripcion(&self) -> Subscription<Mensaje> {
        let eventos_ventana = iced::event::listen_with(|evento, _, _| match evento {
            Event::Window(window::Event::FileDropped(ruta)) => {
                Some(Mensaje::ArchivoArrastrado(ruta))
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

    /// Procesa todos los mensajes de usuario y eventos del sistema.
    #[allow(clippy::too_many_lines)]
    fn actualizar(&mut self, mensaje: Mensaje) -> Task<Mensaje> {
        match mensaje {
            Mensaje::CambiarSeccion(sec) => {
                self.seccion = sec;
            }
            Mensaje::AlternarTema => {
                self.modo_tema = self.modo_tema.alternar();
            }
            Mensaje::AnadirArchivos => {
                if let Some(archivos) = rfd::FileDialog::new()
                    .set_title("Seleccionar archivos para comprimir")
                    .pick_files()
                {
                    for ruta in archivos {
                        if !self.origenes.contains(&ruta) {
                            self.origenes.push(ruta);
                        }
                    }
                }
            }
            Mensaje::AnadirCarpeta => {
                if let Some(carpeta) = rfd::FileDialog::new()
                    .set_title("Seleccionar carpeta para comprimir")
                    .pick_folder()
                    && !self.origenes.contains(&carpeta)
                {
                    self.origenes.push(carpeta);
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
            }
            Mensaje::SeleccionarPerfil(perfil) => {
                self.perfil = perfil;
            }
            Mensaje::CambiarContrasenaComp(texto) => {
                self.contrasena_comp = texto;
            }
            Mensaje::IniciarCompresion => {
                if self.en_curso || self.origenes.is_empty() {
                    return Task::none();
                }

                let ext = self.formato_salida.extension();
                let nombre_sugerido = format!("paquete.{ext}");
                let Some(mut destino) = rfd::FileDialog::new()
                    .set_title("Guardar archivo comprimido")
                    .set_file_name(&nombre_sugerido)
                    .add_filter(format!("Archivo .{ext}"), &[ext])
                    .save_file()
                else {
                    return Task::none();
                };

                // Si el usuario no escribió extensión, añadir automáticamente la del formato elegido.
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

                let origenes = self.origenes.clone();
                let formato = self.formato_salida;
                let opciones = OpcionesCompresion {
                    perfil: self.perfil,
                    hilos: None,
                    contrasena: (!self.contrasena_comp.is_empty()
                        && formato == FormatoArchivo::Bhg)
                        .then(|| self.contrasena_comp.clone()),
                    preservar_metadatos: true,
                };

                self.iniciar_tarea_fondo(move |observador, cancelacion| {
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
                });
            }

            Mensaje::AbrirArchivoDialogo => {
                if let Some(ruta) = rfd::FileDialog::new()
                    .set_title("Abrir archivo comprimido")
                    .add_filter(
                        "Archivos soportados por bhG",
                        &["bhg", "zip", "7z", "gz", "zst", "xz", "tgz", "tzst", "txz"],
                    )
                    .pick_file()
                {
                    self.cargar_archivo_explorar(ruta);
                }
            }
            Mensaje::CambiarContrasenaExp(texto) => {
                self.contrasena_exp = texto;
            }
            Mensaje::RecargarArchivo => {
                if let Some(ruta) = self.archivo_abierto.clone() {
                    self.cargar_archivo_explorar(ruta);
                }
            }
            Mensaje::CambiarFiltro(texto) => {
                self.filtro_busqueda = texto;
            }
            Mensaje::AlternarSeleccionEntrada(ruta, marcado) => {
                if marcado {
                    self.seleccionadas.insert(ruta);
                } else {
                    self.seleccionadas.remove(&ruta);
                }
            }
            Mensaje::LimpiarSeleccion => {
                self.seleccionadas.clear();
            }
            Mensaje::IniciarExtraccion { solo_seleccion } => {
                if self.en_curso {
                    return Task::none();
                }
                let Some(origen) = self.archivo_abierto.clone() else {
                    return Task::none();
                };
                let Some(destino) = rfd::FileDialog::new()
                    .set_title("Seleccionar carpeta de destino")
                    .pick_folder()
                else {
                    return Task::none();
                };

                let filtro_entradas = if solo_seleccion && !self.seleccionadas.is_empty() {
                    Some(self.seleccionadas.iter().cloned().collect())
                } else {
                    None
                };

                let opciones = OpcionesExtraccion {
                    sobrescritura: PoliticaSobrescritura::Sobrescribir,
                    contrasena: (!self.contrasena_exp.is_empty())
                        .then(|| self.contrasena_exp.clone()),
                    filtro_entradas,
                    ..OpcionesExtraccion::default()
                };

                self.iniciar_tarea_fondo(move |observador, cancelacion| {
                    match MotorBhg::nuevo().extraer(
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
                    }
                });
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

                self.iniciar_tarea_fondo(move |observador, cancelacion| {
                    match MotorBhg::nuevo().verificar(
                        &origen,
                        contrasena.as_deref(),
                        &observador,
                        &cancelacion,
                    ) {
                        Ok((formato, resumen)) => {
                            ResultadoTrabajo::VerificacionOk { formato, resumen }
                        }
                        Err(e) => ResultadoTrabajo::Error(e.to_string()),
                    }
                });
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
                    self.progreso_actual = None;
                    self.procesar_resultado(resultado);
                }
            }
            Mensaje::CancelarOperacion => {
                if self.en_curso {
                    self.cancelacion.cancelar();
                    self.mensaje_estado =
                        Some(("Cancelando operación de forma segura...".to_owned(), false));
                }
            }
            Mensaje::ArchivoArrastrado(ruta) => match self.seccion {
                Seccion::Comprimir => {
                    if !self.origenes.contains(&ruta) {
                        self.origenes.push(ruta);
                    }
                }
                Seccion::Explorar | Seccion::AcercaDe => {
                    self.seccion = Seccion::Explorar;
                    self.cargar_archivo_explorar(ruta);
                }
            },
        }

        Task::none()
    }

    /// Lanza una operación pesada en un hilo independiente del SO sin congelar la GUI.
    fn iniciar_tarea_fondo<F>(&mut self, tarea: F)
    where
        F: FnOnce(ObservadorGui, ControlCancelacion) -> ResultadoTrabajo + Send + 'static,
    {
        self.en_curso = true;
        self.progreso_actual = None;
        self.mensaje_estado = None;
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

    /// Procesa el resultado de una tarea finalizada y actualiza el banner de estado.
    fn procesar_resultado(&mut self, resultado: ResultadoTrabajo) {
        match resultado {
            ResultadoTrabajo::CompresionOk { destino, resumen } => {
                let msg = format!(
                    "Comprimido en {} — {} → {} (ahorro {:.1}%) en {:.2} s",
                    destino.display(),
                    formatear_bytes(resumen.bytes_entrada),
                    formatear_bytes(resumen.bytes_salida),
                    resumen.porcentaje_ahorro(),
                    resumen.duracion.as_secs_f64()
                );
                self.mensaje_estado = Some((msg, false));
            }
            ResultadoTrabajo::ExtraccionOk {
                destino,
                formato,
                resumen,
            } => {
                let msg = format!(
                    "Extraído (.{}) en {} — {} entradas ({}) en {:.2} s",
                    formato.extension(),
                    destino.display(),
                    resumen.entradas_procesadas,
                    formatear_bytes(resumen.bytes_salida),
                    resumen.duracion.as_secs_f64()
                );
                self.mensaje_estado = Some((msg, false));
            }
            ResultadoTrabajo::VerificacionOk { formato, resumen } => {
                let msg = format!(
                    "Integridad verificada sin errores (.{}) — {} entradas ({}) en {:.2} s",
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

    /// Abre e inspecciona un archivo comprimido para la vista de exploración.
    fn cargar_archivo_explorar(&mut self, ruta: PathBuf) {
        self.seleccionadas.clear();
        let clave = (!self.contrasena_exp.is_empty()).then_some(self.contrasena_exp.as_str());
        let resultado = MotorBhg::nuevo().listar(&ruta, clave);
        self.archivo_abierto = Some(ruta);

        match resultado {
            Ok((formato, entradas)) => {
                self.formato_abierto = Some(formato);
                self.entradas = entradas;
                self.mensaje_estado = Some((
                    format!(
                        "Archivo cargado (.{}): {} entradas",
                        formato.extension(),
                        self.entradas.len()
                    ),
                    false,
                ));
            }
            Err(err) => {
                self.formato_abierto = None;
                self.entradas.clear();
                self.mensaje_estado = Some((err.to_string(), true));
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
        .width(235)
        .height(Length::Fill)
        .padding(20)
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
            button(text("Limpiar lista").size(13))
                .padding([9, 14])
                .style(estilo_boton_peligro(self.modo_tema))
                .on_press(Mensaje::LimpiarOrigenes),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        let lista_origenes: Element<'_, Mensaje> = if self.origenes.is_empty() {
            container(
                text("Aún no hay archivos seleccionados. Arrastra elementos a esta ventana.")
                    .size(13)
                    .color(p.texto_suave),
            )
            .width(Length::Fill)
            .padding(26)
            .center_x(Length::Fill)
            .style(estilo_zona_suave(self.modo_tema))
            .into()
        } else {
            let mut col = Column::new().spacing(6);
            for (idx, ruta) in self.origenes.iter().enumerate() {
                let etiqueta = if ruta.is_dir() { "CARPETA" } else { "ARCHIVO" };
                let fila = container(
                    row![
                        text(etiqueta).size(11).color(p.acento),
                        text(ruta.display().to_string())
                            .size(13)
                            .width(Length::Fill),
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
            scrollable(col).height(130).into()
        };

        let tarjeta_origenes = container(column![acciones_origen, lista_origenes].spacing(10))
            .width(Length::Fill)
            .padding(16)
            .style(estilo_tarjeta(self.modo_tema));

        // Selector de formatos
        let mut fila_formatos = Row::new().spacing(8);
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
                .padding([8, 12])
                .style(estilo_boton_nav(self.modo_tema, activo))
                .on_press(Mensaje::SeleccionarFormato(fmt));
            fila_formatos = fila_formatos.push(btn);
        }

        // Selector de perfiles
        let mut fila_perfiles = Row::new().spacing(8);
        for perfil in [
            PerfilCompresion::Rapido,
            PerfilCompresion::Equilibrado,
            PerfilCompresion::Ultra,
        ] {
            let activo = self.perfil == perfil;
            let btn = button(text(perfil.descripcion()).size(13))
                .padding([8, 12])
                .style(estilo_boton_nav(self.modo_tema, activo))
                .on_press(Mensaje::SeleccionarPerfil(perfil));
            fila_perfiles = fila_perfiles.push(btn);
        }

        let bloque_clave: Element<'_, Mensaje> = if self.formato_salida == FormatoArchivo::Bhg {
            column![
                text("Cifrado autenticado (opcional — Argon2id + XChaCha20-Poly1305)")
                    .size(13)
                    .color(p.texto_suave),
                text_input(
                    "Contraseña opcional para cifrar datos y nombres...",
                    &self.contrasena_comp
                )
                .secure(true)
                .padding(10)
                .style(estilo_entrada_texto(self.modo_tema))
                .on_input(Mensaje::CambiarContrasenaComp),
            ]
            .spacing(6)
            .into()
        } else {
            text("Consejo: elige .bhg para compresión paralela máxima y cifrado autenticado con ocultación de nombres.")
                .size(12)
                .color(p.texto_suave)
                .into()
        };

        let mut boton_comprimir = button(text("Comprimir ahora...").size(15))
            .padding([12, 22])
            .style(estilo_boton_primario(self.modo_tema));
        if !self.en_curso && !self.origenes.is_empty() {
            boton_comprimir = boton_comprimir.on_press(Mensaje::IniciarCompresion);
        }

        let tarjeta_opciones = container(
            column![
                text("Formato de salida").size(13).color(p.texto_suave),
                fila_formatos,
                text("Perfil de compresión").size(13).color(p.texto_suave),
                fila_perfiles,
                bloque_clave,
                Space::new().height(4),
                row![Space::new().width(Length::Fill), boton_comprimir],
            ]
            .spacing(9),
        )
        .width(Length::Fill)
        .padding(16)
        .style(estilo_tarjeta(self.modo_tema));

        scrollable(
            column![titulo, tarjeta_origenes, tarjeta_opciones]
                .spacing(14)
                .width(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    /// Renderiza la pantalla de exploración, verificación y extracción selectiva.
    #[allow(clippy::too_many_lines)]
    fn vista_explorar(&self) -> Element<'_, Mensaje> {
        let p = self.modo_tema.paleta();

        let titulo = column![
            text("Explorar y extraer").size(24).color(p.texto),
            text("Abre cualquier .bhg, .zip, .tar.* o .7z para inspeccionarlo, verificarlo o extraer archivos concretos.")
                .size(13)
                .color(p.texto_suave),
        ]
        .spacing(4);

        let barra_superior = row![
            button(text("Abrir archivo...").size(14))
                .padding([10, 16])
                .style(estilo_boton_primario(self.modo_tema))
                .on_press(Mensaje::AbrirArchivoDialogo),
            text_input(
                "Contraseña (si el archivo está cifrado)...",
                &self.contrasena_exp
            )
            .secure(true)
            .padding(10)
            .width(Length::Fill)
            .style(estilo_entrada_texto(self.modo_tema))
            .on_input(Mensaje::CambiarContrasenaExp),
            button(text("Recargar").size(14))
                .padding([10, 14])
                .style(estilo_boton_secundario(self.modo_tema))
                .on_press(Mensaje::RecargarArchivo),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        let info_archivo = if let Some(ref ruta) = self.archivo_abierto {
            let fmt_str = self
                .formato_abierto
                .map_or("desconocido", FormatoArchivo::extension);
            let total_bytes: u64 = self.entradas.iter().map(|e| e.tamano_original).sum();
            text(format!(
                "{}  ·  Formato: .{fmt_str}  ·  {} entradas  ·  {}",
                ruta.display(),
                self.entradas.len(),
                formatear_bytes(total_bytes)
            ))
            .size(13)
            .color(p.acento)
        } else {
            text("Ningún archivo abierto. Arrastra un archivo comprimido aquí o pulsa 'Abrir archivo...'.")
                .size(13)
                .color(p.texto_suave)
        };

        let filtro_lower = self.filtro_busqueda.to_ascii_lowercase();
        let entradas_filtradas: Vec<&EntradaArchivo> = self
            .entradas
            .iter()
            .filter(|e| {
                filtro_lower.is_empty() || e.ruta.to_ascii_lowercase().contains(&filtro_lower)
            })
            .collect();

        let barra_filtro = row![
            text_input("Buscar dentro del archivo...", &self.filtro_busqueda)
                .padding(9)
                .width(Length::Fill)
                .style(estilo_entrada_texto(self.modo_tema))
                .on_input(Mensaje::CambiarFiltro),
            button(text(format!("Limpiar selección ({})", self.seleccionadas.len())).size(13))
                .padding([9, 12])
                .style(estilo_boton_secundario(self.modo_tema))
                .on_press(Mensaje::LimpiarSeleccion),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        let mut col_entradas = Column::new().spacing(4);
        for entrada in entradas_filtradas.iter().take(300) {
            let tipo = match entrada.tipo {
                TipoEntrada::Archivo => "ARCH",
                TipoEntrada::Directorio => "DIR ",
                TipoEntrada::EnlaceSimbolico => "LINK",
            };
            let ruta_clon = entrada.ruta.clone();
            let marcada = self.seleccionadas.contains(&entrada.ruta);

            let fila = container(
                row![
                    checkbox(marcada).on_toggle(move |v| Mensaje::AlternarSeleccionEntrada(
                        ruta_clon.clone(),
                        v
                    )),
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
            .style(estilo_zona_suave(self.modo_tema));

            col_entradas = col_entradas.push(fila);
        }

        let area_tabla: Element<'_, Mensaje> = if self.entradas.is_empty() {
            container(text("Sin entradas visibles.").size(13).color(p.texto_suave))
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .style(estilo_zona_suave(self.modo_tema))
                .into()
        } else {
            scrollable(col_entradas)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        };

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
                barra_acciones,
            ]
            .spacing(12)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(18)
        .style(estilo_tarjeta(self.modo_tema));

        column![titulo, tarjeta]
            .spacing(16)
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
                text("Compresor y descompresor multiplataforma 100% Rust nativo con aceleración GPU (Iced), Zstandard paralelo, BLAKE3 y cifrado Argon2id + XChaCha20-Poly1305.")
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

    /// Renderiza la barra inferior de progreso en vivo o resultado de la última operación.
    fn vista_pie_estado(&self) -> Element<'_, Mensaje> {
        let p = self.modo_tema.paleta();

        let contenido: Element<'_, Mensaje> = if self.en_curso {
            #[allow(clippy::cast_possible_truncation)]
            let porcentaje = self
                .progreso_actual
                .as_ref()
                .and_then(ProgresoOperacion::porcentaje)
                .unwrap_or(0.0) as f32;

            let detalle = self.progreso_actual.as_ref().map_or_else(
                || "Preparando operación...".to_owned(),
                |prog| {
                    let etapa = match prog.etapa {
                        EtapaOperacion::Escaneando => "Escaneando",
                        EtapaOperacion::Comprimiendo => "Comprimiendo",
                        EtapaOperacion::Extrayendo => "Extrayendo",
                        EtapaOperacion::Verificando => "Verificando",
                        EtapaOperacion::Finalizando => "Finalizando",
                    };
                    let archivo = prog.archivo_actual.as_deref().unwrap_or("");
                    format!(
                        "{etapa} ({porcentaje:.0}%) — {} {archivo}",
                        formatear_bytes(prog.bytes_procesados)
                    )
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
            text(texto_estado).size(13).color(color).into()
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

/// Formatea un tamaño en bytes a una cadena legible (B, KiB, MiB, GiB).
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
