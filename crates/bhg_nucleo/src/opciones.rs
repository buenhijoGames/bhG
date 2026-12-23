//! Opciones de configuración, perfiles de compresión, formatos y límites
//! de seguridad para todas las operaciones de **bhG**.

use std::path::Path;

/// Perfil de compresión seleccionable por el usuario.
///
/// Cada perfil ajusta el equilibrio entre velocidad de procesamiento y
/// ratio de compresión final.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PerfilCompresion {
    /// Prioriza la máxima velocidad con un consumo mínimo de CPU.
    Rapido,
    /// Equilibrio óptimo entre velocidad y tamaño final (valor por defecto).
    #[default]
    Equilibrado,
    /// Prioriza la máxima reducción de tamaño posible.
    Ultra,
}

impl PerfilCompresion {
    /// Nivel recomendado de compresión para Zstandard según el perfil elegido.
    #[must_use]
    pub const fn nivel_zstd(self) -> i32 {
        match self {
            Self::Rapido => 1,
            Self::Equilibrado => 6,
            Self::Ultra => 19,
        }
    }

    /// Descripción breve legible para mostrar en CLI o GUI.
    #[must_use]
    pub const fn descripcion(self) -> &'static str {
        match self {
            Self::Rapido => "Rápido (máxima velocidad)",
            Self::Equilibrado => "Equilibrado (recomendado)",
            Self::Ultra => "Ultra (máxima compresión)",
        }
    }
}

/// Formatos de archivo soportados por **bhG** en su primera versión.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatoArchivo {
    /// Formato propio de alto rendimiento de bhG (`.bhg`).
    Bhg,
    /// Formato estándar ZIP (`.zip`).
    Zip,
    /// Archivo TAR comprimido con Gzip (`.tar.gz`).
    TarGz,
    /// Archivo TAR comprimido con Zstandard (`.tar.zst`).
    TarZst,
    /// Archivo TAR comprimido con XZ/LZMA2 (`.tar.xz`).
    TarXz,
    /// Formato estándar 7-Zip (`.7z`).
    SieteZ,
}

impl FormatoArchivo {
    /// Devuelve la extensión principal asociada al formato (sin el punto inicial).
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Bhg => "bhg",
            Self::Zip => "zip",
            Self::TarGz => "tar.gz",
            Self::TarZst => "tar.zst",
            Self::TarXz => "tar.xz",
            Self::SieteZ => "7z",
        }
    }

    /// Deduce el formato a partir de la extensión de una ruta, sin distinguir mayúsculas.
    ///
    /// Soporta extensiones compuestas como `.tar.gz`, `.tar.zst` y `.tar.xz`,
    /// así como abreviaturas habituales (`.tgz`, `.tzst`, `.txz`).
    #[must_use]
    #[allow(clippy::case_sensitive_file_extension_comparisons)]
    pub fn desde_ruta(ruta: &Path) -> Option<Self> {
        let nombre = ruta.file_name()?.to_str()?.to_ascii_lowercase();

        if nombre.ends_with(".bhg") {
            Some(Self::Bhg)
        } else if nombre.ends_with(".zip") {
            Some(Self::Zip)
        } else if nombre.ends_with(".tar.gz") || nombre.ends_with(".tgz") {
            Some(Self::TarGz)
        } else if nombre.ends_with(".tar.zst") || nombre.ends_with(".tzst") {
            Some(Self::TarZst)
        } else if nombre.ends_with(".tar.xz") || nombre.ends_with(".txz") {
            Some(Self::TarXz)
        } else if nombre.ends_with(".7z") {
            Some(Self::SieteZ)
        } else {
            None
        }
    }

    /// Indica si el formato soporta cifrado nativo de contenido en **bhG**.
    #[must_use]
    pub const fn soporta_cifrado(self) -> bool {
        matches!(self, Self::Bhg | Self::Zip | Self::SieteZ)
    }
}

/// Política a aplicar cuando un archivo a extraer ya existe en el destino.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PoliticaSobrescritura {
    /// Detiene la extracción devolviendo un error si el archivo ya existe.
    #[default]
    Error,
    /// Sobrescribe silenciosamente el archivo existente.
    Sobrescribir,
    /// Conserva el archivo existente y omite el del paquete.
    Omitir,
}

/// Política de seguridad para enlaces simbólicos contenidos en un archivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PoliticaEnlaces {
    /// Ignora los enlaces simbólicos por seguridad (valor por defecto).
    #[default]
    Ignorar,
    /// Falla inmediatamente si el archivo contiene enlaces simbólicos.
    Error,
    /// Permite crear enlaces simbólicos únicamente si apuntan dentro del destino.
    PermitirDentroDestino,
}

/// Límites defensivos para prevenir ataques de denegación de servicio (*Zip Bombs*)
/// y agotamiento de disco o memoria durante la extracción.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LimitesSeguridad {
    /// Tamaño máximo acumulado permitido al extraer un archivo completo (en bytes).
    /// `None` desactiva el límite.
    pub tamano_maximo_total: Option<u64>,
    /// Tamaño máximo permitido para una sola entrada individual (en bytes).
    /// `None` desactiva el límite.
    pub tamano_maximo_archivo: Option<u64>,
    /// Ratio máximo de expansión permitido (`bytes_extraidos / bytes_comprimidos`).
    /// Se evalúa solo a partir de un umbral mínimo de salida para evitar falsos positivos
    /// en archivos muy pequeños y repetitivos.
    pub ratio_maximo_expansion: Option<u64>,
    /// Profundidad máxima de subdirectorios permitida en una ruta relativa.
    pub profundidad_maxima_rutas: usize,
}

impl Default for LimitesSeguridad {
    fn default() -> Self {
        Self {
            // 1 TiB máximo total por defecto (apto para backups masivos sin perder defensa)
            tamano_maximo_total: Some(1024 * 1024 * 1024 * 1024),
            // 256 GiB máximo por archivo individual por defecto
            tamano_maximo_archivo: Some(256 * 1024 * 1024 * 1024),
            // Ratio máximo 1000:1 (protege contra bombas extremas sin bloquear logs/ceros normales)
            ratio_maximo_expansion: Some(1000),
            // Máximo 64 niveles de carpetas anidadas
            profundidad_maxima_rutas: 64,
        }
    }
}

impl LimitesSeguridad {
    /// Crea una configuración sin límites de tamaño ni ratio (usar solo con archivos de confianza).
    #[must_use]
    pub const fn sin_limites() -> Self {
        Self {
            tamano_maximo_total: None,
            tamano_maximo_archivo: None,
            ratio_maximo_expansion: None,
            profundidad_maxima_rutas: 256,
        }
    }
}

/// Parámetros de configuración para una operación de compresión.
#[derive(Debug, Clone)]
pub struct OpcionesCompresion {
    /// Perfil de velocidad frente a compresión.
    pub perfil: PerfilCompresion,
    /// Número de hilos a emplear (`None` = detección automática de núcleos).
    pub hilos: Option<usize>,
    /// Contraseña opcional para cifrar el archivo resultante.
    pub contrasena: Option<String>,
    /// Indica si deben preservarse permisos y marcas de tiempo originales.
    pub preservar_metadatos: bool,
    /// Patrones de exclusión (nombres de carpeta/archivo como `target`, `node_modules`
    /// o comodines simples como `*.tmp`, `*.log`).
    pub patrones_exclusion: Vec<String>,
}

impl Default for OpcionesCompresion {
    fn default() -> Self {
        Self {
            perfil: PerfilCompresion::Equilibrado,
            hilos: None,
            contrasena: None,
            preservar_metadatos: true,
            patrones_exclusion: Vec::new(),
        }
    }
}

/// Parámetros de configuración para una operación de extracción.
#[derive(Debug, Clone)]
pub struct OpcionesExtraccion {
    /// Política al encontrar archivos ya existentes en el destino.
    pub sobrescritura: PoliticaSobrescritura,
    /// Política de seguridad para enlaces simbólicos.
    pub enlaces: PoliticaEnlaces,
    /// Límites defensivos anti *Zip Bomb* y rutas abusivas.
    pub limites: LimitesSeguridad,
    /// Contraseña opcional para archivos cifrados.
    pub contrasena: Option<String>,
    /// Lista opcional de rutas concretas a extraer (extracción selectiva).
    /// Si es `None`, se extraen todas las entradas del archivo.
    pub filtro_entradas: Option<Vec<String>>,
}

impl Default for OpcionesExtraccion {
    fn default() -> Self {
        Self {
            sobrescritura: PoliticaSobrescritura::Error,
            enlaces: PoliticaEnlaces::Ignorar,
            limites: LimitesSeguridad::default(),
            contrasena: None,
            filtro_entradas: None,
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn deteccion_formato_por_ruta() {
        assert_eq!(
            FormatoArchivo::desde_ruta(Path::new("copia.bhg")),
            Some(FormatoArchivo::Bhg)
        );
        assert_eq!(
            FormatoArchivo::desde_ruta(Path::new("respaldo.TAR.ZST")),
            Some(FormatoArchivo::TarZst)
        );
        assert_eq!(
            FormatoArchivo::desde_ruta(Path::new("paquete.tgz")),
            Some(FormatoArchivo::TarGz)
        );
        assert_eq!(
            FormatoArchivo::desde_ruta(Path::new("datos.7z")),
            Some(FormatoArchivo::SieteZ)
        );
        assert_eq!(FormatoArchivo::desde_ruta(Path::new("documento.pdf")), None);
    }

    #[test]
    fn niveles_zstd_son_crecientes_por_perfil() {
        assert!(PerfilCompresion::Rapido.nivel_zstd() < PerfilCompresion::Equilibrado.nivel_zstd());
        assert!(PerfilCompresion::Equilibrado.nivel_zstd() < PerfilCompresion::Ultra.nivel_zstd());
    }
}
