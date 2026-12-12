//! Punto de entrada de la interfaz gráfica de escritorio (`bhg-gui`).
//!
//! Esta aplicación ofrecerá una experiencia visual cuidada, moderna y 100% nativa
//! en Rust sobre el motor [`bhg_nucleo`].

use bhg_nucleo::{NOMBRE_APLICACION, VERSION_APLICACION};

fn main() {
    println!(
        "{NOMBRE_APLICACION} v{VERSION_APLICACION} — Interfaz gráfica pendiente de seleccionar framework (Iced / Slint)."
    );
}
