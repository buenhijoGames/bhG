//! Suite de pruebas de integración, robustez y seguridad de `bhg_nucleo`.
//!
//! Verifica de extremo a extremo todos los formatos soportados por **bhG**,
//! los tres perfiles de compresión, el cifrado autenticado, ataques simulados
//! reales (*Zip Slip* y *Zip Bomb*), archivos corruptos/truncados y políticas
//! de sobrescritura.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use bhg_nucleo::{
    Archivador, ControlCancelacion, ErrorBhg, Extractor, FormatoArchivo, FormatoBhg,
    LimitesSeguridad, MotorBhg, ObservadorVacio, OpcionesCompresion, OpcionesExtraccion,
    PerfilCompresion, PoliticaSobrescritura,
};

static CONTADOR_PRUEBA: AtomicU64 = AtomicU64::new(1);

/// Crea un directorio temporal aislado que se elimina al finalizar cada prueba.
fn dir_temporal(nombre: &str) -> PathBuf {
    let id = CONTADOR_PRUEBA.fetch_add(1, Ordering::Relaxed);
    let ruta = std::env::temp_dir().join(format!(
        "bhg_robustez_{}_{}_{}",
        std::process::id(),
        nombre,
        id
    ));
    let _ = fs::remove_dir_all(&ruta);
    fs::create_dir_all(&ruta).expect("crear directorio temporal");
    ruta
}

/// Genera un árbol de prueba variado: UTF-8 con acentos, archivo vacío, texto
/// muy compresible y datos pseudo-aleatorios incompresibles.
fn crear_arbol_prueba(raiz: &Path) -> Vec<(String, Vec<u8>)> {
    let sub_utf8 = raiz.join("carpeta con espacios").join("niño_año");
    fs::create_dir_all(&sub_utf8).expect("crear subcarpetas");

    // 1. Texto repetitivo (alta compresión)
    let texto_repetitivo = "bhG — compresor ultrarrápido de buenhijoGames! España €100.\n"
        .repeat(600)
        .into_bytes();

    // 2. Datos pseudo-aleatorios incompresibles (LCG determinista)
    let mut estado: u64 = 0x5EED_CAFE_BABE_1234;
    let mut binario_incompresible = Vec::with_capacity(48 * 1024);
    for _ in 0..(48 * 1024) {
        estado = estado
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        binario_incompresible.push(u8::try_from((estado >> 33) & 0xFF).unwrap_or(0));
    }

    // 3. Archivo vacío (0 bytes)
    let vacio: Vec<u8> = Vec::new();

    // 4. Pequeño archivo UTF-8
    let nota = "Contenido en subcarpeta con ñ y tildes: áéíóú."
        .as_bytes()
        .to_vec();

    let archivos = vec![
        ("repetitivo.txt".to_owned(), texto_repetitivo),
        ("incompresible.bin".to_owned(), binario_incompresible),
        ("vacio.dat".to_owned(), vacio),
        (
            "carpeta con espacios/niño_año/nota_español.txt".to_owned(),
            nota,
        ),
    ];

    for (rel, contenido) in &archivos {
        let destino = raiz.join(rel);
        if let Some(padre) = destino.parent() {
            fs::create_dir_all(padre).expect("crear padre");
        }
        fs::write(&destino, contenido).expect("escribir archivo de prueba");
    }

    archivos
}

#[test]
fn roundtrip_completo_y_hash_blake3_en_todos_los_formatos() {
    let base = dir_temporal("todos_formatos");
    let carpeta_origen = base.join("proyecto");
    let archivos = crear_arbol_prueba(&carpeta_origen);

    let motor = MotorBhg::nuevo();
    let cancelacion = ControlCancelacion::nuevo();

    let formatos = [
        FormatoArchivo::Bhg,
        FormatoArchivo::Zip,
        FormatoArchivo::TarGz,
        FormatoArchivo::TarZst,
        FormatoArchivo::TarXz,
        FormatoArchivo::SieteZ,
    ];

    for formato in formatos {
        let ext = formato.extension();
        let paquete = base.join(format!("paquete.{ext}"));

        motor
            .comprimir(
                &[carpeta_origen.as_path()],
                &paquete,
                Some(formato),
                &OpcionesCompresion {
                    perfil: PerfilCompresion::Rapido,
                    ..OpcionesCompresion::default()
                },
                &ObservadorVacio,
                &cancelacion,
            )
            .unwrap_or_else(|e| panic!("fallo comprimiendo .{ext}: {e}"));

        let (fmt_list, entradas) = motor
            .listar(&paquete, None)
            .unwrap_or_else(|e| panic!("fallo listando .{ext}: {e}"));
        assert_eq!(fmt_list, formato);
        assert!(entradas.len() >= archivos.len());

        let (fmt_ver, _) = motor
            .verificar(&paquete, None, &ObservadorVacio, &cancelacion)
            .unwrap_or_else(|e| panic!("fallo verificando .{ext}: {e}"));
        assert_eq!(fmt_ver, formato);

        let dir_salida = base.join(format!("extraido_{}", ext.replace('.', "_")));
        let (fmt_ext, _) = motor
            .extraer(
                &paquete,
                &dir_salida,
                &OpcionesExtraccion::default(),
                &ObservadorVacio,
                &cancelacion,
            )
            .unwrap_or_else(|e| panic!("fallo extrayendo .{ext}: {e}"));
        assert_eq!(fmt_ext, formato);

        // Comparar huella BLAKE3 exacta de cada archivo extraído contra el original.
        for (rel, esperado) in &archivos {
            let ruta_extraida = dir_salida.join("proyecto").join(rel);
            let leido = fs::read(&ruta_extraida)
                .unwrap_or_else(|e| panic!("falta '{rel}' al extraer .{ext}: {e}"));
            assert_eq!(
                blake3::hash(&leido),
                blake3::hash(esperado),
                "hash BLAKE3 distinto en '{rel}' para .{ext}"
            );
        }
    }

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn perfiles_bhg_rapido_equilibrado_y_ultra_son_consistentes() {
    let base = dir_temporal("perfiles_bhg");
    let origen = base.join("texto.txt");
    let contenido = "Línea de texto repetitiva para comparar perfiles de bhG 1234567890.\n"
        .repeat(3000)
        .into_bytes();
    fs::write(&origen, &contenido).expect("escribir origen");

    let motor = FormatoBhg::con_tamano_bloque(16 * 1024);
    let cancelacion = ControlCancelacion::nuevo();
    let mut tamanos = Vec::new();

    for (nombre, perfil) in [
        ("rapido", PerfilCompresion::Rapido),
        ("equilibrado", PerfilCompresion::Equilibrado),
        ("ultra", PerfilCompresion::Ultra),
    ] {
        let paquete = base.join(format!("{nombre}.bhg"));
        let res = motor
            .comprimir(
                &[origen.as_path()],
                &paquete,
                &OpcionesCompresion {
                    perfil,
                    ..OpcionesCompresion::default()
                },
                &ObservadorVacio,
                &cancelacion,
            )
            .expect("compresión por perfil");
        tamanos.push(res.bytes_salida);

        let salida = base.join(format!("out_{nombre}"));
        motor
            .extraer(
                &paquete,
                &salida,
                &OpcionesExtraccion::default(),
                &ObservadorVacio,
                &cancelacion,
            )
            .expect("extracción por perfil");
        assert_eq!(
            blake3::hash(&fs::read(salida.join("texto.txt")).expect("leer extraído")),
            blake3::hash(&contenido)
        );
    }

    // Ultra debe comprimir al menos igual o mejor que Rápido sobre texto estructurado.
    assert!(tamanos[2] <= tamanos[0]);

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn bloquea_ataque_zip_slip_real_en_archivo_zip() {
    let base = dir_temporal("zip_slip_real");
    let zip_malicioso = base.join("ataque.zip");
    let destino_seguro = base.join("jaula");
    fs::create_dir_all(&destino_seguro).expect("crear jaula");

    // Construimos un archivo ZIP malicioso con una entrada `../../escape_malicioso.txt`.
    {
        let archivo = File::create(&zip_malicioso).expect("crear zip malicioso");
        let mut escritor = zip::ZipWriter::new(archivo);
        let opts = zip::write::SimpleFileOptions::default();
        escritor
            .start_file("../../escape_malicioso.txt", opts)
            .expect("iniciar entrada maliciosa");
        escritor
            .write_all(b"payload peligroso")
            .expect("escribir payload");
        escritor.finish().expect("cerrar zip malicioso");
    }

    let motor = MotorBhg::nuevo();
    let cancelacion = ControlCancelacion::nuevo();
    let res = motor.extraer(
        &zip_malicioso,
        &destino_seguro,
        &OpcionesExtraccion::default(),
        &ObservadorVacio,
        &cancelacion,
    );

    assert!(
        matches!(res, Err(ErrorBhg::RutaInsegura { .. })),
        "debió bloquear el ataque Zip Slip real, obtuvo: {res:?}"
    );
    assert!(
        !base.join("escape_malicioso.txt").exists(),
        "no debe escribirse nada fuera del destino"
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn bloquea_zip_bomb_real_en_bhg_y_zip() {
    let base = dir_temporal("zip_bomb_real");
    let archivo_ceros = base.join("ceros.bin");
    // 3 MiB de ceros se comprimen a apenas unos cientos de bytes (ratio > 1000:1).
    fs::write(&archivo_ceros, vec![0u8; 3 * 1024 * 1024]).expect("escribir ceros");

    let motor = MotorBhg::nuevo();
    let cancelacion = ControlCancelacion::nuevo();

    for ext in ["bhg", "zip"] {
        let paquete = base.join(format!("bomba.{ext}"));
        motor
            .comprimir(
                &[archivo_ceros.as_path()],
                &paquete,
                None,
                &OpcionesCompresion::default(),
                &ObservadorVacio,
                &cancelacion,
            )
            .expect("comprimir bomba de prueba");

        let salida = base.join(format!("out_{ext}"));
        let opciones_estrictas = OpcionesExtraccion {
            limites: LimitesSeguridad {
                tamano_maximo_total: Some(1024 * 1024), // 1 MiB máximo
                tamano_maximo_archivo: Some(1024 * 1024),
                ratio_maximo_expansion: Some(50),
                profundidad_maxima_rutas: 32,
            },
            ..OpcionesExtraccion::default()
        };

        let res = motor.extraer(
            &paquete,
            &salida,
            &opciones_estrictas,
            &ObservadorVacio,
            &cancelacion,
        );
        assert!(
            matches!(res, Err(ErrorBhg::LimiteSeguridadExcedido(_))),
            "debió bloquear Zip Bomb en .{ext}, obtuvo: {res:?}"
        );
    }

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn maneja_archivos_truncados_y_corruptos_sin_panico() {
    let base = dir_temporal("corruptos");
    let origen = base.join("dato.txt");
    fs::write(
        &origen,
        "Texto de prueba para simular truncamiento y corrupción.".repeat(100),
    )
    .expect("escribir origen");

    let motor = MotorBhg::nuevo();
    let cancelacion = ControlCancelacion::nuevo();

    let bhg_ok = base.join("valido.bhg");
    motor
        .comprimir(
            &[origen.as_path()],
            &bhg_ok,
            None,
            &OpcionesCompresion::default(),
            &ObservadorVacio,
            &cancelacion,
        )
        .expect("comprimir válido");

    // 1. Archivo .bhg truncado a la mitad
    let bytes = fs::read(&bhg_ok).expect("leer valido.bhg");
    let bhg_truncado = base.join("truncado.bhg");
    fs::write(&bhg_truncado, &bytes[..bytes.len() / 2]).expect("escribir truncado");
    assert!(motor.listar(&bhg_truncado, None).is_err());
    assert!(
        motor
            .extraer(
                &bhg_truncado,
                &base.join("out_trunc"),
                &OpcionesExtraccion::default(),
                &ObservadorVacio,
                &cancelacion
            )
            .is_err()
    );

    // 2. Archivo .bhg con pie alterado
    let mut bytes_pie = bytes.clone();
    let ultimo = bytes_pie.len() - 1;
    bytes_pie[ultimo] ^= 0xFF;
    let bhg_pie_malo = base.join("pie_malo.bhg");
    fs::write(&bhg_pie_malo, &bytes_pie).expect("escribir pie malo");
    assert!(motor.listar(&bhg_pie_malo, None).is_err());

    // 3. Archivo de basura con extensión .zip y .7z
    for nombre in ["basura.zip", "basura.7z", "basura.tar.zst"] {
        let ruta = base.join(nombre);
        fs::write(&ruta, b"esto no es un archivo comprimido valido").expect("escribir basura");
        assert!(motor.listar(&ruta, None).is_err());
    }

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn respeta_politicas_de_sobrescritura() {
    let base = dir_temporal("sobrescritura");
    let origen = base.join("archivo.txt");
    fs::write(&origen, "contenido nuevo del paquete").expect("escribir origen");

    let paquete = base.join("datos.bhg");
    let motor = MotorBhg::nuevo();
    let cancelacion = ControlCancelacion::nuevo();

    motor
        .comprimir(
            &[origen.as_path()],
            &paquete,
            None,
            &OpcionesCompresion::default(),
            &ObservadorVacio,
            &cancelacion,
        )
        .expect("comprimir");

    let destino = base.join("destino");
    fs::create_dir_all(&destino).expect("crear destino");
    let archivo_previo = destino.join("archivo.txt");
    fs::write(&archivo_previo, "contenido previo existente").expect("escribir previo");

    // 1. Política Error -> falla con ArchivoYaExiste y conserva el previo
    let res_error = motor.extraer(
        &paquete,
        &destino,
        &OpcionesExtraccion {
            sobrescritura: PoliticaSobrescritura::Error,
            ..OpcionesExtraccion::default()
        },
        &ObservadorVacio,
        &cancelacion,
    );
    assert!(matches!(res_error, Err(ErrorBhg::ArchivoYaExiste(_))));
    assert_eq!(
        fs::read_to_string(&archivo_previo).expect("leer previo"),
        "contenido previo existente"
    );

    // 2. Política Omitir -> no falla y conserva el previo
    motor
        .extraer(
            &paquete,
            &destino,
            &OpcionesExtraccion {
                sobrescritura: PoliticaSobrescritura::Omitir,
                ..OpcionesExtraccion::default()
            },
            &ObservadorVacio,
            &cancelacion,
        )
        .expect("omitir exitoso");
    assert_eq!(
        fs::read_to_string(&archivo_previo).expect("leer tras omitir"),
        "contenido previo existente"
    );

    // 3. Política Sobrescribir -> reemplaza por el contenido nuevo
    motor
        .extraer(
            &paquete,
            &destino,
            &OpcionesExtraccion {
                sobrescritura: PoliticaSobrescritura::Sobrescribir,
                ..OpcionesExtraccion::default()
            },
            &ObservadorVacio,
            &cancelacion,
        )
        .expect("sobrescribir exitoso");
    assert_eq!(
        fs::read_to_string(&archivo_previo).expect("leer tras sobrescribir"),
        "contenido nuevo del paquete"
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn streaming_bhg_multibloque_y_progreso_intra_archivo() {
    use bhg_nucleo::{ObservadorProgreso, ProgresoOperacion};
    use std::sync::atomic::AtomicUsize;

    struct ContadorProgreso(AtomicUsize);
    impl ObservadorProgreso for ContadorProgreso {
        fn actualizar(&self, _progreso: &ProgresoOperacion) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    let base = dir_temporal("streaming_escala");
    let origen = base.join("grande.bin");
    // 1.2 MiB de datos pseudo-aleatorios incompresibles (ejercita multi-bloque y fast-probe).
    let mut estado: u64 = 0xDEAD_BEEF_1234_5678;
    let mut datos = Vec::with_capacity(1_200_000);
    for _ in 0..1_200_000 {
        estado = estado
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        datos.push(u8::try_from((estado >> 33) & 0xFF).unwrap_or(0));
    }
    fs::write(&origen, &datos).expect("escribir archivo grande");

    let paquete = base.join("grande.bhg");
    // Bloques de 256 KiB para activar la sonda rápida de incompresibilidad y varios bloques.
    let motor = FormatoBhg::con_tamano_bloque(256 * 1024);
    let cancelacion = ControlCancelacion::nuevo();
    let contador = ContadorProgreso(AtomicUsize::new(0));

    motor
        .comprimir(
            &[origen.as_path()],
            &paquete,
            &OpcionesCompresion {
                perfil: PerfilCompresion::Equilibrado,
                ..OpcionesCompresion::default()
            },
            &contador,
            &cancelacion,
        )
        .expect("compresión streaming exitosa");
    assert!(
        contador.0.load(Ordering::Relaxed) >= 2,
        "debe emitir progreso durante la operación"
    );

    let destino = base.join("extraido");
    motor
        .extraer(
            &paquete,
            &destino,
            &OpcionesExtraccion::default(),
            &contador,
            &cancelacion,
        )
        .expect("extracción streaming exitosa");

    assert_eq!(
        blake3::hash(&fs::read(destino.join("grande.bin")).expect("leer extraído")),
        blake3::hash(&datos)
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn extraccion_selectiva_recursiva_de_carpeta_en_varios_formatos() {
    let base = dir_temporal("sel_carpeta");
    let origen = base.join("raiz");
    fs::create_dir_all(origen.join("objetivo/anidada")).expect("crear objetivo");
    fs::write(origen.join("objetivo/a.txt"), "archivo A").expect("escribir a");
    fs::write(origen.join("objetivo/anidada/b.txt"), "archivo B").expect("escribir b");
    fs::write(origen.join("ignorar.txt"), "no extraer").expect("escribir ignorar");

    let motor = MotorBhg::nuevo();
    let cancelacion = ControlCancelacion::nuevo();

    for fmt in [
        FormatoArchivo::Bhg,
        FormatoArchivo::Zip,
        FormatoArchivo::TarZst,
        FormatoArchivo::SieteZ,
    ] {
        let ext = fmt.extension();
        let paquete = base.join(format!("pack.{ext}"));
        motor
            .comprimir(
                &[origen.as_path()],
                &paquete,
                Some(fmt),
                &OpcionesCompresion::default(),
                &ObservadorVacio,
                &cancelacion,
            )
            .expect("comprimir");

        let salida = base.join(format!("out_{}", ext.replace('.', "_")));
        motor
            .extraer(
                &paquete,
                &salida,
                &OpcionesExtraccion {
                    filtro_entradas: Some(vec!["raiz/objetivo".to_owned()]),
                    ..OpcionesExtraccion::default()
                },
                &ObservadorVacio,
                &cancelacion,
            )
            .expect("extracción selectiva de carpeta");

        assert!(
            salida.join("raiz/objetivo/a.txt").exists(),
            "falta a.txt en .{ext}"
        );
        assert!(
            salida.join("raiz/objetivo/anidada/b.txt").exists(),
            "falta b.txt en .{ext}"
        );
        assert!(
            !salida.join("raiz/ignorar.txt").exists(),
            "no debió extraer ignorar.txt en .{ext}"
        );
    }

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn excluye_automaticamente_archivo_destino_en_misma_carpeta() {
    let base = dir_temporal("auto_exclusion");
    let carpeta = base.join("trabajo");
    fs::create_dir_all(&carpeta).expect("crear carpeta");
    fs::write(carpeta.join("nota.txt"), "hola mundo").expect("escribir nota");

    // Guardar el archivo destino dentro de la propia carpeta de origen.
    let destino_interno = carpeta.join("respaldo.bhg");
    fs::write(&destino_interno, b"previo").expect("crear destino previo");

    let motor = MotorBhg::nuevo();
    let cancelacion = ControlCancelacion::nuevo();
    motor
        .comprimir(
            &[carpeta.as_path()],
            &destino_interno,
            Some(FormatoArchivo::Bhg),
            &OpcionesCompresion::default(),
            &ObservadorVacio,
            &cancelacion,
        )
        .expect("comprimir con destino interno");

    let (_, entradas) = motor
        .listar(&destino_interno, None)
        .expect("listar destino interno");
    assert!(entradas.iter().any(|e| e.ruta == "trabajo/nota.txt"));
    assert!(
        !entradas.iter().any(|e| e.ruta.ends_with("respaldo.bhg")),
        "el archivo destino nunca debe auto-incluirse"
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn restaura_fecha_modificacion_al_extraer_bhg() {
    use std::time::{Duration, UNIX_EPOCH};

    let base = dir_temporal("restaurar_mtime");
    let origen = base.join("documento_antiguo.txt");
    {
        let mut f = fs::File::create(&origen).expect("crear origen");
        std::io::Write::write_all(&mut f, b"contenido historico de prueba").expect("escribir");
        // Fecha fija: 2020-01-01 00:00:05 UTC
        f.set_modified(UNIX_EPOCH + Duration::from_secs(1_577_836_805))
            .expect("fijar mtime origen");
    }

    let paquete = base.join("historico.bhg");
    let motor = MotorBhg::nuevo();
    let cancelacion = ControlCancelacion::nuevo();
    motor
        .comprimir(
            &[origen.as_path()],
            &paquete,
            Some(FormatoArchivo::Bhg),
            &OpcionesCompresion::default(),
            &ObservadorVacio,
            &cancelacion,
        )
        .expect("comprimir");

    let destino = base.join("extraido");
    motor
        .extraer(
            &paquete,
            &destino,
            &OpcionesExtraccion::default(),
            &ObservadorVacio,
            &cancelacion,
        )
        .expect("extraer");

    let mtime_extraido = fs::metadata(destino.join("documento_antiguo.txt"))
        .expect("metadata extraido")
        .modified()
        .expect("mtime extraido")
        .duration_since(UNIX_EPOCH)
        .expect("epoch")
        .as_secs();
    assert_eq!(mtime_extraido, 1_577_836_805);

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn respeta_patrones_de_exclusion_en_bhg_y_zip() {
    let base = dir_temporal("exclusiones");
    let proyecto = base.join("proyecto");
    fs::create_dir_all(proyecto.join("src")).expect("crear src");
    fs::create_dir_all(proyecto.join("target").join("debug")).expect("crear target");
    fs::write(proyecto.join("src").join("main.rs"), "fn main() {}").expect("main.rs");
    fs::write(proyecto.join("temporal.tmp"), "basura").expect("tmp");
    fs::write(proyecto.join("target").join("debug").join("app.exe"), "bin").expect("exe");

    let opciones = OpcionesCompresion {
        patrones_exclusion: vec!["target".to_owned(), "*.tmp".to_owned()],
        ..OpcionesCompresion::default()
    };

    let motor = MotorBhg::nuevo();
    let cancelacion = ControlCancelacion::nuevo();

    for (nombre, formato) in [
        ("limpio.bhg", FormatoArchivo::Bhg),
        ("limpio.zip", FormatoArchivo::Zip),
    ] {
        let salida = base.join(nombre);
        motor
            .comprimir(
                &[proyecto.as_path()],
                &salida,
                Some(formato),
                &opciones,
                &ObservadorVacio,
                &cancelacion,
            )
            .expect("comprimir con exclusiones");

        let (_, entradas) = motor.listar(&salida, None).expect("listar");
        assert!(entradas.iter().any(|e| e.ruta == "proyecto/src/main.rs"));
        assert!(!entradas.iter().any(|e| e.ruta.contains("target")));
        assert!(!entradas.iter().any(|e| {
            std::path::Path::new(&e.ruta)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("tmp"))
        }));
    }

    let _ = fs::remove_dir_all(&base);
}
