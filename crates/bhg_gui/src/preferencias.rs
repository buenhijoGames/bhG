//! Persistencia ligera de preferencias de usuario para la interfaz gráfica de **bhG**.
//!
//! Guarda y lee un archivo INI sencillo (`preferencias.ini`) dentro de la carpeta
//! de configuración estándar del usuario sin dependencias externas.

use std::fs;
use std::path::{Path, PathBuf};

use bhg_nucleo::{FormatoArchivo, PerfilCompresion};

use crate::tema::ModoTema;

/// Preferencias guardadas entre sesiones de la GUI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreferenciasGui {
    /// Tema visual activo (oscuro o claro).
    pub modo_tema: ModoTema,
    /// Último formato de salida seleccionado en *Comprimir*.
    pub formato_salida: FormatoArchivo,
    /// Último perfil de compresión seleccionado.
    pub perfil: PerfilCompresion,
}

impl Default for PreferenciasGui {
    fn default() -> Self {
        Self {
            modo_tema: ModoTema::Oscuro,
            formato_salida: FormatoArchivo::Bhg,
            perfil: PerfilCompresion::Equilibrado,
        }
    }
}

impl PreferenciasGui {
    /// Carga las preferencias del usuario desde la ubicación estándar del SO,
    /// devolviendo valores por defecto si no existe o no puede leerse.
    #[must_use]
    pub fn cargar() -> Self {
        let Some(ruta) = ruta_archivo_preferencias() else {
            return Self::default();
        };
        let Ok(contenido) = fs::read_to_string(ruta) else {
            return Self::default();
        };
        Self::desde_texto(&contenido)
    }

    /// Guarda las preferencias en la ubicación estándar del usuario (ignora errores no críticos).
    pub fn guardar(self) {
        let Some(ruta) = ruta_archivo_preferencias() else {
            return;
        };
        if let Some(padre) = ruta.parent() {
            let _ = fs::create_dir_all(padre);
        }
        let _ = fs::write(ruta, self.a_texto());
    }

    /// Serializa las preferencias a texto plano INI legible.
    #[must_use]
    pub fn a_texto(self) -> String {
        let tema = match self.modo_tema {
            ModoTema::Oscuro => "oscuro",
            ModoTema::Claro => "claro",
        };
        let perfil = match self.perfil {
            PerfilCompresion::Rapido => "rapido",
            PerfilCompresion::Equilibrado => "equilibrado",
            PerfilCompresion::Ultra => "ultra",
        };
        format!(
            "# Preferencias de bhG\ntema={tema}\nformato={}\nperfil={perfil}\n",
            self.formato_salida.extension()
        )
    }

    /// Parsea preferencias desde un texto INI, manteniendo valores por defecto ante claves faltantes.
    #[must_use]
    pub fn desde_texto(texto: &str) -> Self {
        let mut prefs = Self::default();
        for linea in texto.lines() {
            let limpia = linea.trim();
            if limpia.is_empty() || limpia.starts_with('#') {
                continue;
            }
            let Some((clave, valor)) = limpia.split_once('=') else {
                continue;
            };
            match clave.trim() {
                "tema" => match valor.trim() {
                    "claro" => prefs.modo_tema = ModoTema::Claro,
                    "oscuro" => prefs.modo_tema = ModoTema::Oscuro,
                    _ => {}
                },
                "formato" => match valor.trim() {
                    "bhg" => prefs.formato_salida = FormatoArchivo::Bhg,
                    "zip" => prefs.formato_salida = FormatoArchivo::Zip,
                    "tar.zst" => prefs.formato_salida = FormatoArchivo::TarZst,
                    "tar.gz" => prefs.formato_salida = FormatoArchivo::TarGz,
                    "tar.xz" => prefs.formato_salida = FormatoArchivo::TarXz,
                    "7z" => prefs.formato_salida = FormatoArchivo::SieteZ,
                    _ => {}
                },
                "perfil" => match valor.trim() {
                    "rapido" => prefs.perfil = PerfilCompresion::Rapido,
                    "equilibrado" => prefs.perfil = PerfilCompresion::Equilibrado,
                    "ultra" => prefs.perfil = PerfilCompresion::Ultra,
                    _ => {}
                },
                _ => {}
            }
        }
        prefs
    }
}

/// Calcula la ruta estándar de `preferencias.ini` según el sistema operativo.
fn ruta_archivo_preferencias() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA")
            .map(|base| PathBuf::from(base).join("bhG").join("preferencias.ini"))
    }
    #[cfg(not(windows))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
            return Some(PathBuf::from(xdg).join("bhg").join("preferencias.ini"));
        }
        std::env::var_os("HOME").map(|home| {
            PathBuf::from(home)
                .join(".config")
                .join("bhg")
                .join("preferencias.ini")
        })
    }
}

/// Abre una carpeta existente en el explorador de archivos nativo del sistema operativo.
pub fn abrir_carpeta_en_sistema(carpeta: &Path) {
    if !carpeta.exists() {
        return;
    }
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer").arg(carpeta).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(carpeta).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(carpeta).spawn();
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn roundtrip_preferencias_ini() {
        let original = PreferenciasGui {
            modo_tema: ModoTema::Claro,
            formato_salida: FormatoArchivo::TarZst,
            perfil: PerfilCompresion::Ultra,
        };
        let texto = original.a_texto();
        let restauradas = PreferenciasGui::desde_texto(&texto);
        assert_eq!(restauradas, original);
    }

    #[test]
    fn preferencias_invalidas_caen_a_defecto() {
        let prefs = PreferenciasGui::desde_texto("tema=invalido\nformato=rar\nperfil=turbo\n");
        assert_eq!(prefs, PreferenciasGui::default());
    }
}
