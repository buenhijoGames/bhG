//! Punto de entrada de la interfaz de línea de comandos (`bhg`).
//!
//! Este binario ofrece acceso rápido desde terminal a todas las capacidades
//! de [`bhg_nucleo`].

use bhg_nucleo::{FormatoArchivo, NOMBRE_APLICACION, PerfilCompresion, VERSION_APLICACION};

fn main() {
    let perfil = PerfilCompresion::default();
    let formato = FormatoArchivo::Bhg;

    println!(
        "{NOMBRE_APLICACION} v{VERSION_APLICACION} — CLI inicializada (formato por defecto: .{}, perfil: {perfil:?})",
        formato.extension()
    );
}
