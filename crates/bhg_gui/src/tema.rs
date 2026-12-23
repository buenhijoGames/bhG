//! Sistema de diseño visual y paletas de **bhG**.
//!
//! Define dos temas cuidados al detalle:
//! - **Oscuro elegante:** grafito profundo con acentos cian/esmeralda luminosos.
//! - **Claro porcelana:** superficie limpia con acentos esmeralda de alto contraste.

use iced::widget::{button, container, progress_bar, text_input};
use iced::{Background, Border, Color, Shadow, Theme, Vector};

/// Modo visual activo en la interfaz de **bhG**.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModoTema {
    /// Grafito profundo + cian/esmeralda (valor por defecto).
    #[default]
    Oscuro,
    /// Porcelana limpia + esmeralda.
    Claro,
}

impl ModoTema {
    /// Alterna entre modo oscuro y modo claro.
    #[must_use]
    pub const fn alternar(self) -> Self {
        match self {
            Self::Oscuro => Self::Claro,
            Self::Claro => Self::Oscuro,
        }
    }

    /// Devuelve la paleta de colores asociada al modo actual.
    #[must_use]
    pub const fn paleta(self) -> PaletaBhg {
        match self {
            Self::Oscuro => PaletaBhg {
                fondo: Color::from_rgb(0.067, 0.078, 0.098), // #111419
                barra_lateral: Color::from_rgb(0.086, 0.102, 0.133), // #161A22
                tarjeta: Color::from_rgb(0.110, 0.133, 0.176), // #1C222D
                tarjeta_suave: Color::from_rgb(0.137, 0.165, 0.216), // #232A37
                borde: Color::from_rgb(0.165, 0.200, 0.259), // #2A3342
                texto: Color::from_rgb(0.929, 0.949, 0.969), // #EDF2F7
                texto_suave: Color::from_rgb(0.580, 0.639, 0.722), // #94A3B8
                acento: Color::from_rgb(0.078, 0.722, 0.651), // #14B8A6
                acento_hover: Color::from_rgb(0.176, 0.831, 0.749), // #2DD4BF
                acento_texto: Color::from_rgb(0.031, 0.125, 0.118), // #08201E
                exito: Color::from_rgb(0.063, 0.725, 0.506), // #10B981
                peligro: Color::from_rgb(0.937, 0.267, 0.267), // #EF4444
            },
            Self::Claro => PaletaBhg {
                fondo: Color::from_rgb(0.957, 0.969, 0.980),   // #F4F7FA
                barra_lateral: Color::from_rgb(1.0, 1.0, 1.0), // #FFFFFF
                tarjeta: Color::from_rgb(1.0, 1.0, 1.0),       // #FFFFFF
                tarjeta_suave: Color::from_rgb(0.937, 0.957, 0.976), // #EFF4F9
                borde: Color::from_rgb(0.867, 0.898, 0.933),   // #DDE5EE
                texto: Color::from_rgb(0.059, 0.090, 0.165),   // #0F172A
                texto_suave: Color::from_rgb(0.278, 0.333, 0.412), // #475569
                acento: Color::from_rgb(0.051, 0.580, 0.533),  // #0D9488
                acento_hover: Color::from_rgb(0.059, 0.463, 0.431), // #0F766E
                acento_texto: Color::from_rgb(1.0, 1.0, 1.0),  // #FFFFFF
                exito: Color::from_rgb(0.020, 0.588, 0.412),   // #059669
                peligro: Color::from_rgb(0.863, 0.149, 0.149), // #DC2626
            },
        }
    }

    /// Construye el [`iced::Theme`] personalizado de **bhG**.
    #[must_use]
    pub fn a_tema_iced(self) -> Theme {
        let p = self.paleta();
        let nombre = match self {
            Self::Oscuro => "bhG Oscuro",
            Self::Claro => "bhG Claro",
        };
        Theme::custom(
            nombre.to_owned(),
            iced::theme::Palette {
                background: p.fondo,
                text: p.texto,
                primary: p.acento,
                success: p.exito,
                warning: Color::from_rgb(0.961, 0.620, 0.043),
                danger: p.peligro,
            },
        )
    }
}

/// Conjunto de colores semánticos utilizados en toda la interfaz.
#[derive(Debug, Clone, Copy)]
pub struct PaletaBhg {
    /// Color de fondo principal de la ventana.
    pub fondo: Color,
    /// Color de la barra lateral de navegación.
    pub barra_lateral: Color,
    /// Superficie elevada para tarjetas principales.
    pub tarjeta: Color,
    /// Superficie secundaria para filas y zonas destacadas.
    pub tarjeta_suave: Color,
    /// Color de bordes sutiles.
    pub borde: Color,
    /// Color de texto principal.
    pub texto: Color,
    /// Color de texto secundario o descriptivo.
    pub texto_suave: Color,
    /// Color de acento cian/esmeralda.
    pub acento: Color,
    /// Color de acento al pasar el cursor.
    pub acento_hover: Color,
    /// Color del texto sobre botones primarios con acento.
    pub acento_texto: Color,
    /// Color para estados completados / íntegros.
    pub exito: Color,
    /// Color para errores o cancelaciones.
    pub peligro: Color,
}

/// Estilo de la barra lateral de navegación.
pub fn estilo_barra_lateral(modo: ModoTema) -> impl Fn(&Theme) -> container::Style {
    let p = modo.paleta();
    move |_| container::Style {
        background: Some(Background::Color(p.barra_lateral)),
        border: Border {
            color: p.borde,
            width: 1.0,
            radius: 0.0.into(),
        },
        text_color: Some(p.texto),
        ..container::Style::default()
    }
}

/// Estilo de tarjeta elevada con esquinas redondeadas y sombra suave.
pub fn estilo_tarjeta(modo: ModoTema) -> impl Fn(&Theme) -> container::Style {
    let p = modo.paleta();
    move |_| container::Style {
        background: Some(Background::Color(p.tarjeta)),
        border: Border {
            color: p.borde,
            width: 1.0,
            radius: 14.0.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(
                0.0,
                0.0,
                0.0,
                if matches!(modo, ModoTema::Oscuro) {
                    0.28
                } else {
                    0.06
                },
            ),
            offset: Vector::new(0.0, 4.0),
            blur_radius: 14.0,
        },
        text_color: Some(p.texto),
        ..container::Style::default()
    }
}

/// Estilo de fila pulsable en tablas (permite marcar haciendo clic en toda la fila).
pub fn estilo_fila_interactiva(
    modo: ModoTema,
    marcada: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    let p = modo.paleta();
    move |_, estado| {
        let fondo = if marcada {
            Color::from_rgba(p.acento.r, p.acento.g, p.acento.b, 0.14)
        } else if matches!(estado, button::Status::Hovered) {
            p.borde
        } else {
            p.tarjeta_suave
        };
        let color_borde = if marcada { p.acento } else { p.borde };
        button::Style {
            background: Some(Background::Color(fondo)),
            text_color: p.texto,
            border: Border {
                color: color_borde,
                width: 1.0,
                radius: 8.0.into(),
            },
            ..button::Style::default()
        }
    }
}

/// Estilo de zona suave con resaltado opcional cuando se arrastra un archivo sobre la ventana.
pub fn estilo_zona_arrastre(modo: ModoTema, activo: bool) -> impl Fn(&Theme) -> container::Style {
    let p = modo.paleta();
    move |_| container::Style {
        background: Some(Background::Color(if activo {
            Color::from_rgba(p.acento.r, p.acento.g, p.acento.b, 0.10)
        } else {
            p.tarjeta_suave
        })),
        border: Border {
            color: if activo { p.acento } else { p.borde },
            width: if activo { 2.0 } else { 1.0 },
            radius: 10.0.into(),
        },
        text_color: Some(p.texto),
        ..container::Style::default()
    }
}

/// Estilo de zona suave (por ejemplo, área de soltar archivos o fila destacada).
pub fn estilo_zona_suave(modo: ModoTema) -> impl Fn(&Theme) -> container::Style {
    let p = modo.paleta();
    move |_| container::Style {
        background: Some(Background::Color(p.tarjeta_suave)),
        border: Border {
            color: p.borde,
            width: 1.0,
            radius: 10.0.into(),
        },
        text_color: Some(p.texto),
        ..container::Style::default()
    }
}

/// Botón primario con acento cian/esmeralda.
pub fn estilo_boton_primario(modo: ModoTema) -> impl Fn(&Theme, button::Status) -> button::Style {
    let p = modo.paleta();
    move |_, estado| {
        let fondo = match estado {
            button::Status::Hovered => p.acento_hover,
            button::Status::Pressed | button::Status::Active => p.acento,
            button::Status::Disabled => p.borde,
        };
        button::Style {
            background: Some(Background::Color(fondo)),
            text_color: if matches!(estado, button::Status::Disabled) {
                p.texto_suave
            } else {
                p.acento_texto
            },
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 10.0.into(),
            },
            ..button::Style::default()
        }
    }
}

/// Botón secundario con borde sutil y estado deshabilitado claramente diferenciado.
pub fn estilo_boton_secundario(modo: ModoTema) -> impl Fn(&Theme, button::Status) -> button::Style {
    let p = modo.paleta();
    move |_, estado| {
        let deshabilitado = matches!(estado, button::Status::Disabled);
        let fondo = match estado {
            button::Status::Hovered => p.borde,
            button::Status::Pressed | button::Status::Active => p.tarjeta_suave,
            button::Status::Disabled => Color::TRANSPARENT,
        };
        button::Style {
            background: Some(Background::Color(fondo)),
            text_color: if deshabilitado {
                Color::from_rgba(p.texto_suave.r, p.texto_suave.g, p.texto_suave.b, 0.48)
            } else {
                p.texto
            },
            border: Border {
                color: if deshabilitado {
                    Color::from_rgba(p.borde.r, p.borde.g, p.borde.b, 0.55)
                } else {
                    p.borde
                },
                width: 1.0,
                radius: 10.0.into(),
            },
            ..button::Style::default()
        }
    }
}

/// Botón de navegación lateral con estado activo resaltado.
pub fn estilo_boton_nav(
    modo: ModoTema,
    activo: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    let p = modo.paleta();
    move |_, estado| {
        let fondo = if activo {
            Color::from_rgba(p.acento.r, p.acento.g, p.acento.b, 0.16)
        } else if matches!(estado, button::Status::Hovered) {
            p.tarjeta_suave
        } else {
            Color::TRANSPARENT
        };
        button::Style {
            background: Some(Background::Color(fondo)),
            text_color: if activo { p.acento } else { p.texto },
            border: Border {
                color: if activo { p.acento } else { Color::TRANSPARENT },
                width: if activo { 1.0 } else { 0.0 },
                radius: 10.0.into(),
            },
            ..button::Style::default()
        }
    }
}

/// Botón de peligro (cancelar operación / limpiar) con estado deshabilitado atenuado.
pub fn estilo_boton_peligro(modo: ModoTema) -> impl Fn(&Theme, button::Status) -> button::Style {
    let p = modo.paleta();
    move |_, estado| {
        if matches!(estado, button::Status::Disabled) {
            return button::Style {
                background: Some(Background::Color(Color::TRANSPARENT)),
                text_color: Color::from_rgba(
                    p.texto_suave.r,
                    p.texto_suave.g,
                    p.texto_suave.b,
                    0.48,
                ),
                border: Border {
                    color: Color::from_rgba(p.borde.r, p.borde.g, p.borde.b, 0.55),
                    width: 1.0,
                    radius: 10.0.into(),
                },
                ..button::Style::default()
            };
        }
        let alpha = if matches!(estado, button::Status::Hovered) {
            0.25
        } else {
            0.14
        };
        button::Style {
            background: Some(Background::Color(Color::from_rgba(
                p.peligro.r,
                p.peligro.g,
                p.peligro.b,
                alpha,
            ))),
            text_color: p.peligro,
            border: Border {
                color: p.peligro,
                width: 1.0,
                radius: 10.0.into(),
            },
            ..button::Style::default()
        }
    }
}

/// Estilo de caja de texto moderna.
pub fn estilo_entrada_texto(
    modo: ModoTema,
) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    let p = modo.paleta();
    move |_, estado| {
        let color_borde = match estado {
            text_input::Status::Focused { .. } => p.acento,
            _ => p.borde,
        };
        text_input::Style {
            background: Background::Color(p.tarjeta_suave),
            border: Border {
                color: color_borde,
                width: 1.0,
                radius: 10.0.into(),
            },
            icon: p.texto_suave,
            placeholder: p.texto_suave,
            value: p.texto,
            selection: Color::from_rgba(p.acento.r, p.acento.g, p.acento.b, 0.35),
        }
    }
}

/// Estilo de barra de progreso con relleno cian/esmeralda.
pub fn estilo_barra_progreso(modo: ModoTema) -> impl Fn(&Theme) -> progress_bar::Style {
    let p = modo.paleta();
    move |_| progress_bar::Style {
        background: Background::Color(p.tarjeta_suave),
        bar: Background::Color(p.acento),
        border: Border {
            color: p.borde,
            width: 1.0,
            radius: 8.0.into(),
        },
    }
}
