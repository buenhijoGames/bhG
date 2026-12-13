//! Pruebas de integración de extremo a extremo para la CLI `bhg`.
//!
//! Invocan el binario real compilado para verificar todos los subcomandos
//! principales (`comprimir`, `info`, `listar`, `probar`, `extraer`, `licencia`),
//! la extracción selectiva con `--solo` y el cifrado con `--contrasena`.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static CONTADOR_CLI: AtomicU64 = AtomicU64::new(1);

fn dir_temp_cli(etiqueta: &str) -> PathBuf {
    let id = CONTADOR_CLI.fetch_add(1, Ordering::Relaxed);
    let ruta = std::env::temp_dir().join(format!(
        "bhg_cli_int_{}_{}_{}",
        std::process::id(),
        etiqueta,
        id
    ));
    let _ = fs::remove_dir_all(&ruta);
    fs::create_dir_all(&ruta).expect("crear directorio temporal CLI");
    ruta
}

fn ejecutar_bhg(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_bhg"))
        .args(args)
        .output()
        .expect("ejecutar binario bhg")
}

#[test]
fn flujo_completo_cli_comprimir_listar_info_probar_y_extraer() {
    let base = dir_temp_cli("flujo");
    let carpeta = base.join("docs_prueba");
    fs::create_dir_all(&carpeta).expect("crear carpeta");
    fs::write(carpeta.join("a.txt"), "Archivo A para CLI bhG").expect("escribir a");
    fs::write(carpeta.join("b.txt"), "Archivo B para CLI bhG").expect("escribir b");

    let paquete = base.join("respaldo.bhg");
    let salida = base.join("extraido");

    // 1. Comprimir
    let out_comp = ejecutar_bhg(&[
        "comprimir",
        carpeta.to_str().expect("utf8"),
        "-o",
        paquete.to_str().expect("utf8"),
        "--perfil",
        "rapido",
    ]);
    assert!(
        out_comp.status.success(),
        "falló comprimir: {}",
        String::from_utf8_lossy(&out_comp.stderr)
    );

    // 2. Info
    let out_info = ejecutar_bhg(&["info", paquete.to_str().expect("utf8")]);
    assert!(out_info.status.success());
    let stdout_info = String::from_utf8_lossy(&out_info.stdout);
    assert!(stdout_info.contains(".bhg"));

    // 3. Listar
    let out_listar = ejecutar_bhg(&["listar", paquete.to_str().expect("utf8")]);
    assert!(out_listar.status.success());
    let stdout_listar = String::from_utf8_lossy(&out_listar.stdout);
    assert!(stdout_listar.contains("docs_prueba/a.txt"));
    assert!(stdout_listar.contains("docs_prueba/b.txt"));

    // 4. Probar integridad
    let out_probar = ejecutar_bhg(&["probar", paquete.to_str().expect("utf8")]);
    assert!(out_probar.status.success());

    // 5. Extraer selectivamente solo a.txt
    let out_ext = ejecutar_bhg(&[
        "extraer",
        paquete.to_str().expect("utf8"),
        "-d",
        salida.to_str().expect("utf8"),
        "--solo",
        "docs_prueba/a.txt",
    ]);
    assert!(
        out_ext.status.success(),
        "falló extraer: {}",
        String::from_utf8_lossy(&out_ext.stderr)
    );
    assert_eq!(
        fs::read_to_string(salida.join("docs_prueba/a.txt")).expect("leer a.txt"),
        "Archivo A para CLI bhG"
    );
    assert!(!salida.join("docs_prueba/b.txt").exists());

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn comando_licencia_muestra_mit_apache_y_avisos_iced() {
    let out = ejecutar_bhg(&["licencia"]);
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("MIT OR Apache-2.0"));
    assert!(stdout.contains("iced"));
    assert!(stdout.contains("buenhijoGames"));
}

#[test]
fn comando_autocompletado_genera_scripts_para_shells() {
    for shell in ["powershell", "bash", "zsh", "fish"] {
        let out = ejecutar_bhg(&["autocompletado", shell]);
        assert!(out.status.success(), "falló autocompletado para {shell}");
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            stdout.contains("bhg") && stdout.contains("comprimir"),
            "salida inesperada de autocompletado para {shell}"
        );
    }
}

#[test]
fn ayuda_cli_muestra_instrucciones_y_ejemplos_en_espanol() {
    let out = ejecutar_bhg(&["--help"]);
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("EJEMPLOS DE USO:"));
    assert!(stdout.contains("FORMATOS SOPORTADOS:"));
    assert!(stdout.contains("bhg comprimir"));
    assert!(stdout.contains("bhg extraer"));
    assert!(stdout.contains("[alias: c]"));
    assert!(stdout.contains("[alias: x]"));
    assert!(stdout.contains("[alias: l]"));
    assert!(stdout.contains("[alias: t]"));
}

#[test]
fn flujo_completo_con_atajos_cortos_c_i_l_t_x_lic_comp() {
    let base = dir_temp_cli("atajos_cortos");
    let carpeta = base.join("datos");
    fs::create_dir_all(&carpeta).expect("crear carpeta");
    fs::write(carpeta.join("nota.txt"), "Contenido con atajos cortos").expect("escribir nota");

    let paquete = base.join("corto.bhg");
    let salida = base.join("out_corto");

    // 1. bhg c
    let out_c = ejecutar_bhg(&[
        "c",
        carpeta.to_str().expect("utf8"),
        "-o",
        paquete.to_str().expect("utf8"),
        "-p",
        "r",
    ]);
    assert!(
        out_c.status.success(),
        "falló 'bhg c': {}",
        String::from_utf8_lossy(&out_c.stderr)
    );

    // 2. bhg i, bhg l, bhg t
    assert!(
        ejecutar_bhg(&["i", paquete.to_str().expect("utf8")])
            .status
            .success()
    );
    let out_l = ejecutar_bhg(&["l", paquete.to_str().expect("utf8")]);
    assert!(out_l.status.success());
    assert!(String::from_utf8_lossy(&out_l.stdout).contains("datos/nota.txt"));
    assert!(
        ejecutar_bhg(&["t", paquete.to_str().expect("utf8")])
            .status
            .success()
    );

    // 3. bhg x
    let out_x = ejecutar_bhg(&[
        "x",
        paquete.to_str().expect("utf8"),
        "-d",
        salida.to_str().expect("utf8"),
    ]);
    assert!(
        out_x.status.success(),
        "falló 'bhg x': {}",
        String::from_utf8_lossy(&out_x.stderr)
    );
    assert_eq!(
        fs::read_to_string(salida.join("datos/nota.txt")).expect("leer nota"),
        "Contenido con atajos cortos"
    );

    // 4. bhg lic y bhg comp pwsh
    assert!(ejecutar_bhg(&["lic"]).status.success());
    assert!(ejecutar_bhg(&["comp", "pwsh"]).status.success());

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn flujo_completo_con_alias_en_ingles_y_cifrado() {
    let base = dir_temp_cli("alias_ingles");
    let carpeta = base.join("english_dir");
    fs::create_dir_all(&carpeta).expect("crear carpeta");
    fs::write(carpeta.join("one.txt"), "First file").expect("escribir one");
    fs::write(carpeta.join("two.txt"), "Second file").expect("escribir two");

    let paquete = base.join("vault.bhg");
    let salida = base.join("extracted");

    // 1. bhg compress con flags y valores en inglés
    let out_comp = ejecutar_bhg(&[
        "compress",
        carpeta.to_str().expect("utf8"),
        "--output",
        paquete.to_str().expect("utf8"),
        "--profile",
        "fast",
        "--password",
        "secret123",
    ]);
    assert!(
        out_comp.status.success(),
        "falló 'bhg compress': {}",
        String::from_utf8_lossy(&out_comp.stderr)
    );

    // 2. bhg list y bhg test
    let out_list = ejecutar_bhg(&[
        "list",
        paquete.to_str().expect("utf8"),
        "--password",
        "secret123",
    ]);
    assert!(out_list.status.success());
    assert!(String::from_utf8_lossy(&out_list.stdout).contains("english_dir/one.txt"));

    let out_test = ejecutar_bhg(&[
        "test",
        paquete.to_str().expect("utf8"),
        "--password",
        "secret123",
    ]);
    assert!(out_test.status.success());

    // 3. bhg extract selectivo con --dest, --only y --overwrite
    let out_ext = ejecutar_bhg(&[
        "extract",
        paquete.to_str().expect("utf8"),
        "--dest",
        salida.to_str().expect("utf8"),
        "--password",
        "secret123",
        "--only",
        "english_dir/two.txt",
        "--overwrite",
        "replace",
    ]);
    assert!(
        out_ext.status.success(),
        "falló 'bhg extract': {}",
        String::from_utf8_lossy(&out_ext.stderr)
    );
    assert!(!salida.join("english_dir/one.txt").exists());
    assert_eq!(
        fs::read_to_string(salida.join("english_dir/two.txt")).expect("leer two"),
        "Second file"
    );

    // 4. bhg license y bhg completions
    assert!(ejecutar_bhg(&["license"]).status.success());
    assert!(ejecutar_bhg(&["completions", "bash"]).status.success());

    let _ = fs::remove_dir_all(&base);
}
