# Estudio en profundidad: diagnóstico de bloqueos y arquitectura v0.2 de **bhG**

> **Motivo del estudio:** Prueba real con un paquete de **28,06 GiB** (`paquete.bhg`) donde la aplicación se queda bloqueada ("pillada") en operaciones pesadas.  
> **Alcance:** Auditoría completa línea por línea de `bhg_nucleo`, `bhg_gui` y `bhg_cli`.

---

## 1. Diagnóstico raíz: ¿por qué se queda pillado **bhG**?

La auditoría ha identificado **8 cuellos de botella y defectos arquitectónicos** que pasan desapercibidos en pruebas pequeñas (MB), pero que colapsan la aplicación con archivos reales de varios GiB o decenas de miles de entradas:

### 1.1. [CRÍTICO] Explosión de memoria RAM en `FormatoBhg::extraer` y `FormatoBhg::verificar` ($O(\text{tamaño total})$ en RAM)
- **Ubicación:** `crates/bhg_nucleo/src/formato_bhg/mod.rs` (líneas 438–455 y 553–591).
- **Causa exacta:** Antes de escribir un solo archivo a disco, `extraer` y `verificar` descomprimen **todos los bloques necesarios** y los guardan en `cache_bloques: BTreeMap<u64, Vec<u8>>`.
- **Efecto con 28,06 GiB:** Intenta alojar **28,06 GiB de RAM** de golpe (~7.183 bloques de 4 MiB). El sistema operativo agota la RAM física, entra en paginación extrema a disco (*swap thrashing*) y congela la aplicación y el escritorio. Además, durante toda esa fase **no se emite ningún evento de progreso**, dejando la barra clavada en `"Preparando operación..."` (0%).
- **Solución v0.2:** **Motor de extracción y verificación en *streaming* con memoria acotada $O(1)$ (máximo 32–64 MiB de RAM constante, aunque el archivo pese 500 GiB)**. Los bloques se leen y descomprimen por ventanas deslizantes, se escriben inmediatamente en los archivos abiertos en curso, se liberan al instante y actualizan el progreso bloque a bloque.

### 1.2. [CRÍTICO] Bloqueo del hilo principal de la GUI (`No responde`) al abrir archivos y diálogos
- **Ubicación:** `crates/bhg_gui/src/main.rs` (`cargar_archivo_explorar`, líneas 533–558, y diálogos `rfd::FileDialog` síncronos).
- **Causa exacta:**
  1. `MotorBhg::listar()` se ejecuta de forma **síncrona en el hilo de renderizado de Iced**. En formatos secuenciales (`.tar.gz`, `.tar.zst`, `.tar.xz`) o `.7z` grandes, o en `.bhg` cifrados (`Argon2id` de 64 MiB) / con cientos de miles de entradas, el bucle de eventos de Windows queda congelado y marca la ventana como **"No responde"**.
  2. `rfd::FileDialog` síncrono bloquea el *event loop* `winit` de Iced mientras la ventana de selección de archivos está abierta.
  3. En `vista_explorar()`, en **cada fotograma de renderizado** se vuelve a recorrer `self.entradas` completo para sumar bytes y filtrar cadenas.
- **Solución v0.2:**
  - Mover `listar` (apertura e indexación) a una tarea asíncrona en hilo de fondo con estado visual `"Abriendo e indexando archivo..."` y botón **Cancelar**.
  - Migrar todos los selectores a `rfd::AsyncFileDialog` mediante `iced::Task::perform`.
  - Cachear las estadísticas y la lista filtrada en el estado (recalculando solo al cambiar el texto de búsqueda) con **paginación virtualizada** (para navegar fluidamente incluso con 500.000 archivos, eliminando el corte silencioso `.take(300)`).

### 1.3. [GRAVE] Congelación aparente de la barra de progreso dentro de archivos grandes
- **Ubicación:** `formato_bhg/mod.rs` (línea 307), `formato_zip.rs`, `formato_tar.rs` y `formato_7z.rs`.
- **Causa exacta:** `observador.actualizar(...)` solo se llama **cuando termina un archivo completo**, nunca dentro del bucle de lectura/escritura de bloques de un archivo grande.
- **Efecto:** Si comprimes o extraes un único archivo grande (por ejemplo un vídeo, `.iso` o backup de 10–28 GiB), la barra permanece inmóvil en 0% durante minutos enteros, sin mostrar bytes avanzando, ni velocidad (`MiB/s`), ni tiempo restante (`ETA`).
- **Solución v0.2:** Crear un envoltorio común `FlujoConProgresoYCancelacion` que notifique avance con *throttling* temporal (cada ~50 ms) **dentro de cualquier archivo** en los 6 formatos, calculando velocidad instantánea/media (`MiB/s`) y `ETA` en vivo para la GUI y la CLI.

### 1.4. [GRAVE] Cancelación lenta en archivos grandes y archivos corruptos huérfanos en disco
- **Ubicación:** `formato_tar.rs`, `formato_7z.rs`, `formato_bhg/mod.rs` y `bhg_gui`.
- **Causa exacta:**
  1. `tar::Builder::append_path_with_name` y `sevenz_rust2::push_archive_entry` leen un archivo de principio a fin sin comprobar `cancelacion.esta_cancelado()` entre fragmentos. Al pulsar **Cancelar** sobre un archivo de 20 GiB, tarda minutos en detenerse.
  2. Cuando una compresión falla o se cancela, el archivo de salida parcial (potencialmente de varios GiB y corrupto) no se borra del disco.
- **Solución v0.2:**
  - Usar `LectorCancelable` en todos los formatos para abortar en **< 50 ms** tras pulsar **Cancelar**.
  - Guardián RAII (`GuardiaArchivoTemporal`) en compresión que elimina automáticamente el archivo destino incompleto si la operación se cancela o devuelve error.

### 1.5. [GRAVE] Compresión lenta en datos ya comprimidos (multimedia, juegos, instaladores) y ausencia de *pipeline* I/O ↔ CPU
- **Ubicación:** `formato_bhg/mod.rs` (`comprimir` y `comprimir_un_bloque`).
- **Causa exacta:**
  1. En archivos multimedia/binarios ya comprimidos (como el caso real de 28,06 GiB con solo 0,6% de ahorro), Zstd intenta comprimir los 4–8 MiB completos de cada bloque (especialmente dramático en perfil `Ultra`, nivel 19, a ~4 MiB/s → **~2 horas para 28 GiB**) solo para descartar el resultado al final.
  2. La arquitectura actual es *stop-and-wait*: lee 8 bloques del SSD (CPU parada) → comprime 8 bloques en Rayon (SSD parado) → escribe 8 bloques al SSD (CPU parada).
  3. Por cada `read()` de 256 KiB se inserta un `SegmentoBloque` distinto en el índice central aunque pertenezca al mismo bloque y sea contiguo, multiplicando ×16 el tamaño del índice.
  4. Cuando `opciones.hilos` está definido, `volcar_lote_bloques` crea y destruye un `rayon::ThreadPool` nuevo en cada lote de 32 MiB (~900 pools de hilos en 28 GiB).
- **Solución v0.2:**
  - **Sonda ultrarrápida de incompresibilidad (*fast-probe*):** en perfiles `Equilibrado` y `Ultra`, evaluar una muestra representativa del bloque con compresión rápida / entropía; si el bloque es claramente incompresible (vídeo, JPEG, datos cifrados), pasar directamente a `AlgoritmoBloque::SinCompresion` sin malgastar segundos de Zstd nivel 6/19.
  - **Pipeline asíncrono de 3 etapas con canales acotados (`sync_channel`) y reciclaje de búferes:** Hilo Lector ↔ Pool Rayon único ↔ Hilo Escritor trabajando simultáneamente al 100%, con memoria máxima fija.
  - **Fusión automática de `SegmentoBloque` contiguos** dentro del mismo `id_bloque` (índice central 16× más compacto).

### 1.6. [IMPORTANTE] Auto-inclusión recursiva si el destino está dentro de la carpeta origen
- **Ubicación:** Escaneo de directorios en todos los formatos.
- **Causa exacta:** Si el usuario guarda `carpeta/paquete.bhg` dentro de `carpeta/`, o re-ejecuta sobre una carpeta que contiene la salida, el archivo destino puede incluirse dentro de sí mismo.
- **Solución v0.2:** Módulo unificado `escaneo.rs` con progreso durante el escaneo y exclusión automática por ruta canónica del archivo `destino`.

### 1.7. [IMPORTANTE] Límite por defecto de 16 GiB por archivo / 64 GiB total bloquea backups legítimos
- **Ubicación:** `crates/bhg_nucleo/src/opciones.rs` (`LimitesSeguridad::default()`).
- **Causa exacta:** Un único archivo `> 16 GiB` dentro del paquete dispara `ErrorBhg::LimiteSeguridadExcedido` al extraer, sin opción en la GUI para permitir archivos masivos legítimos.
- **Solución v0.2:** Ajustar límites por defecto a escala real de escritorio (`256 GiB` por archivo / `1 TiB` total manteniendo control de ratio anti-*Zip Bomb*), y añadir selector en GUI/CLI para backups sin límite de tamaño.

### 1.8. [IMPORTANTE] Mejoras funcionales clave en la GUI (`bhg-gui`)
- **Extracción selectiva de carpetas:** marcar una carpeta `DIR` en **Explorar** debe extraer recursivamente todos sus hijos (`carpeta/...`), no solo el directorio vacío.
- **Selector de política de sobrescritura** en **Explorar** (`Preguntar/Error`, `Omitir existentes`, `Sobrescribir`).
- **Panel de telemetría en vivo:** mostrar velocidad actual (`MiB/s`), `ETA`, contador de archivos (`procesados / totales`), bytes (`procesados / totales`) y etapa exacta.

---

## 2. Plan de ejecución estructurado por ramas (Fase 7)

1. **`fix/nucleo-streaming-bhg`**
   - Reescribir `FormatoBhg::extraer` y `FormatoBhg::verificar` en **streaming por ventana acotada** ($O(1)$ RAM, ~32–64 MiB máximo).
   - Fusionar `SegmentoBloque` contiguos, reutilizar un único `ThreadPool`, añadir sonda rápida anti-bloques-incompresibles y *pipeline* Lector → Compresor → Escritor.
2. **`feat/nucleo-progreso-y-cancelacion-instantanea`**
   - Crear `escaneo.rs` unificado (con exclusión automática del archivo destino y progreso de escaneo).
   - Crear `FlujoConProgresoYCancelacion` intra-archivo (< 50 ms de respuesta al cancelar) y limpieza automática de archivos destino incompletos en los 6 formatos.
   - Actualizar `LimitesSeguridad` para soportar backups multi-decenas de GiB sin falsos positivos.
3. **`feat/gui-asincrona-y-telemetria`**
   - `listar` asíncrono en segundo plano + `rfd::AsyncFileDialog` (cero congelaciones `"No responde"`).
   - Paginación/virtualización de miles de entradas en **Explorar**, extracción recursiva al marcar carpetas, selector de sobrescritura y barra de progreso con velocidad `MiB/s` y `ETA` en tiempo real.
4. **`test/escala-y-streaming`**
   - Pruebas automatizadas verificando extracción multi-bloque con memoria estrictamente acotada, cancelación a mitad de archivo grande con limpieza de archivo parcial y extracción selectiva de carpetas completas.
