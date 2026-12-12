//! Script de compilación de `bhg_cli`.
//!
//! En Windows incrusta el icono oficial `assets/icono_bhg.ico` y los metadatos
//! del producto en el ejecutable `bhg.exe`.

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icono_bhg.ico");

    #[cfg(target_os = "windows")]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/icono_bhg.ico");
        res.set("ProductName", "bhG");
        res.set("CompanyName", "buenhijoGames");
        res.set(
            "FileDescription",
            "bhG CLI — Compresor y descompresor de archivos multiplataforma",
        );
        res.set("LegalCopyright", "Copyright (c) 2026 buenhijoGames");
        if let Err(err) = res.compile() {
            println!("cargo:warning=No se pudo incrustar el icono de Windows en bhg.exe: {err}");
        }
    }
}
