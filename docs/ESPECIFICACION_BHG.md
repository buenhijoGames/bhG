# Especificación técnica del formato binario `.bhg` (v1.0)

> **Proyecto:** bhG — buenhijoGames  
> **Estado:** Especificación v1.0 (base para `feat/formato-bhg-base` y `feat/formato-bhg-cifrado`)  
> **Orden de bytes (*endianness*):** Little-Endian en todos los enteros multibyte.  
> **Codificación de texto:** UTF-8 estricto, rutas relativas normalizadas con `/`.

---

## 1. Objetivos de diseño

El formato propio `.bhg` nace para combinar lo mejor de los archivadores modernos en un diseño simple, auditable y extremadamente rápido:

1. **Velocidad extrema con paralelismo nativo:** Los datos se dividen en bloques independientes que pueden comprimirse y descomprimirse en paralelo usando todos los núcleos de la CPU (`rayon`).
2. **Empaquetado inteligente de archivos pequeños:** Varios archivos pequeños pueden compartir un mismo bloque (mejorando el ratio de compresión sin perder acceso directo), mientras que los archivos grandes se reparten en varios bloques.
3. **Acceso aleatorio en $O(1)$:** El índice central al final del archivo guarda la tabla de desplazamientos de cada bloque, permitiendo listar el contenido o extraer un único archivo de un paquete de varios gigabytes sin descomprimir el resto.
4. **Compresión adaptativa:** Si un bloque ya es incompresible (por ejemplo, vídeo, JPEG o datos aleatorios) y Zstd no reduce su tamaño, se almacena sin compresión automáticamente para no perder tiempo al extraerlo.
5. **Integridad y cifrado modernos:** Verificación ultrarrápida con **BLAKE3** y cifrado autenticado opcional **Argon2id + XChaCha20-Poly1305** con ocultación completa de nombres de archivo y metadatos.
6. **Escritura en una sola pasada (*streaming*):** No requiere conocer de antemano el tamaño total comprimido.

---

## 2. Disposición general del archivo

```text
+---------------------------------------------------------------+
| 1. Cabecera Fija (32 bytes)                                   |
+---------------------------------------------------------------+
| 2. Parámetros de Cifrado (48 bytes — solo si CIFRADO = 1)     |
+---------------------------------------------------------------+
| 3. Bloque de Datos #0                                         |
|    Bloque de Datos #1                                         |
|    ...                                                        |
|    Bloque de Datos #(N-1)                                     |
+---------------------------------------------------------------+
| 4. Índice Central (comprimido con Zstd y cifrable)            |
+---------------------------------------------------------------+
| 5. Pie Fijo / Footer (64 bytes)                               |
+---------------------------------------------------------------+
```

---

## 3. Detalle binario de cada sección

### 3.1. Cabecera Fija (32 bytes)

| Desplazamiento | Tamaño | Tipo | Campo | Descripción |
| --- | --- | --- | --- | --- |
| `0` | 4 | `[u8; 4]` | `firma_magica` | Siempre `b"BHG\0"` (`0x42 0x48 0x47 0x00`). |
| `4` | 2 | `u16` | `version_mayor` | Versión mayor del formato (`1`). Incompatibilidades rompen este número. |
| `6` | 2 | `u16` | `version_menor` | Versión menor (`0`). Extensiones retrocompatibles. |
| `8` | 4 | `u32` | `banderas` | Máscara de bits de capacidades activas (ver tabla inferior). |
| `12` | 1 | `u8` | `perfil` | `0 = Rapido`, `1 = Equilibrado`, `2 = Ultra`. |
| `13` | 1 | `u8` | `algoritmo_defecto` | `0 = SinCompresion`, `1 = Zstd`. |
| `14` | 2 | `[u8; 2]` | `reservado_1` | Reservado; debe escribirse como `0`. |
| `16` | 4 | `u32` | `tamano_bloque_objetivo` | Tamaño objetivo sin comprimir de cada bloque en bytes. |
| `20` | 12 | `[u8; 12]` | `reservado_2` | Reservado para futuras versiones; debe escribirse como `0`. |

**Bits de `banderas` (`u32`):**
- `0x0000_0001` (`CIFRADO`): Los bloques de datos están cifrados con XChaCha20-Poly1305.
- `0x0000_0002` (`INDICE_CIFRADO`): El índice central también está cifrado (oculta rutas, tamaños y estructura). Requiere `CIFRADO = 1`.
- `0x0000_0004` (`METADATOS_UNIX`): Las entradas conservan permisos POSIX (`mode`).

---

### 3.2. Parámetros de Cifrado (48 bytes, opcional)

Presente **únicamente** cuando `(banderas & 0x0001) != 0`.

| Desplazamiento | Tamaño | Tipo | Campo | Descripción |
| --- | --- | --- | --- | --- |
| `0` | 1 | `u8` | `algoritmo_kdf` | `1 = Argon2id`. |
| `1` | 1 | `u8` | `algoritmo_aead` | `1 = XChaCha20-Poly1305`. |
| `2` | 2 | `[u8; 2]` | `reservado` | Ceros (`0`). |
| `4` | 4 | `u32` | `argon2_memoria_kib` | Memoria en KiB (por defecto `65536` = 64 MiB). |
| `8` | 4 | `u32` | `argon2_iteraciones` | Número de iteraciones (por defecto `3`). |
| `12` | 4 | `u32` | `argon2_paralelismo` | Carriles de paralelismo (por defecto `4`). |
| `16` | 32 | `[u8; 32]` | `sal_kdf` | Sal aleatoria criptográfica (CSPRNG) única por archivo. |

**Reglas criptográficas obligatorias:**
- La clave maestra de 32 bytes se deriva con `Argon2id(contraseña, sal_kdf, parámetros)` y se borra de memoria al terminar (`zeroize`).
- Cada bloque y el índice utilizan un **nonce aleatorio único de 24 bytes** (XChaCha20 permite nonces aleatorios de 192 bits con probabilidad de colisión despreciable).
- Los **Datos Asociados Autenticados (AAD)** de cada bloque incluyen: `cabecera_32_bytes || id_bloque (u64) || tamano_original (u32) || algoritmo_bloque (u8)`. Esto impide reordenar, truncar o trasplantar bloques entre archivos sin que falle la autenticación.
- Para el índice central, el AAD incluye `cabecera_32_bytes || b"INDICE_BHG_V1" || total_bloques (u64)`.

---

### 3.3. Bloques de Datos (`0..N`)

Cada bloque contiene una cabecera local de **76 bytes** seguida inmediatamente por su carga útil:

| Desplazamiento | Tamaño | Tipo | Campo | Descripción |
| --- | --- | --- | --- | --- |
| `0` | 8 | `u64` | `id_bloque` | Identificador secuencial (`0, 1, 2, ...`). |
| `8` | 4 | `u32` | `tamano_original` | Bytes de datos sin comprimir contenidos en el bloque. |
| `12` | 4 | `u32` | `tamano_almacenado` | Bytes exactos de `carga_util` que siguen a esta cabecera. |
| `16` | 1 | `u8` | `algoritmo_bloque` | `0 = SinCompresion` (datos incompresibles), `1 = Zstd`. |
| `17` | 3 | `[u8; 3]` | `reservado` | Ceros (`0`). |
| `20` | 24 | `[u8; 24]` | `nonce_aead` | Nonce de XChaCha20-Poly1305 (`0` si `CIFRADO = 0`). |
| `44` | 32 | `[u8; 32]` | `hash_blake3` | Huella BLAKE3 del bloque sin comprimir si `CIFRADO = 0`; ceros si `CIFRADO = 1` (para no filtrar contenido idéntico en texto plano; la integridad del bloque cifrado queda cubierta por la etiqueta Poly1305 de 16 bytes al final de `carga_util`). |
| `76` | `tamano_almacenado` | `[u8]` | `carga_util` | Datos comprimidos (y cifrados + tag de 16 bytes si `CIFRADO = 1`). |

*(Nota: la cabecera local ocupa exactamente `8 + 4 + 4 + 1 + 3 + 24 + 32 = 76` bytes).*

---

### 3.4. Índice Central

El índice se serializa en memoria, se comprime con **Zstd** (nivel 6) y, si `INDICE_CIFRADO = 1`, se cifra con **XChaCha20-Poly1305**.

Contenido del índice sin comprimir:

1. **`tabla_bloques`:**
   - `cantidad_bloques: u64`
   - Repetido `cantidad_bloques` veces:
     - `desplazamiento_archivo: u64` (offset absoluto desde el byte 0 del `.bhg` donde empieza el bloque `i`).
2. **`entradas`:**
   - `cantidad_entradas: u64`
   - Repetido `cantidad_entradas` veces:
     - `ruta_len: u16`
     - `ruta_utf8: [u8; ruta_len]` (siempre relativa, validada contra *Zip Slip*)
     - `tipo: u8` (`0 = Archivo`, `1 = Directorio`, `2 = EnlaceSimbolico`)
     - `tamano_original: u64`
     - `permisos_unix: u32` (`0` si no aplica)
     - `modificado_unix_seg: i64` (segundos desde época Unix; `0` si no se preserva)
     - `hash_blake3_archivo: [u8; 32]` (huella BLAKE3 completa del archivo original)
     - `objetivo_enlace_len: u16`
     - `objetivo_enlace_utf8: [u8; objetivo_enlace_len]` (vacío salvo en enlaces simbólicos)
     - `cantidad_segmentos: u32`
     - Repetido `cantidad_segmentos` veces (`SegmentoBloque`):
       - `id_bloque: u64`
       - `desplazamiento_en_bloque: u32`
       - `longitud: u32`
3. **`hash_blake3_indice: [u8; 32]`:** Huella BLAKE3 de todos los bytes anteriores del índice (verificación extra cuando no está cifrado).

---

### 3.5. Pie Fijo / Footer (64 bytes)

Situado exactamente en los últimos 64 bytes del archivo `.bhg` para lectura directa con `SeekFrom::End(-64)`.

| Desplazamiento | Tamaño | Tipo | Campo | Descripción |
| --- | --- | --- | --- | --- |
| `0` | 8 | `u64` | `offset_indice` | Desplazamiento absoluto del inicio del índice central. |
| `8` | 8 | `u64` | `tamano_indice_almacenado` | Bytes ocupados por el índice comprimido/cifrado en el archivo. |
| `16` | 8 | `u64` | `tamano_indice_original` | Bytes del índice sin comprimir (para preasignar memoria con límite seguro). |
| `24` | 8 | `u64` | `total_bloques` | Número total de bloques escritos (`N`). |
| `32` | 24 | `[u8; 24]` | `nonce_indice` | Nonce AEAD del índice (`0` si `INDICE_CIFRADO = 0`). |
| `56` | 4 | `u32` | `version_pie` | Siempre `1`. |
| `60` | 4 | `[u8; 4]` | `firma_cierre` | Siempre `b"!BHG"` (`0x21 0x42 0x48 0x47`). |

---

## 4. Perfiles de compresión por defecto

| Perfil | Nivel Zstd | Tamaño de bloque objetivo | Uso recomendado |
| --- | :---: | :---: | --- |
| **Rápido** (`0`) | `1` | 2 MiB | Copias locales masivas, velocidad cercana al límite del SSD. |
| **Equilibrado** (`1`) | `6` | 2 MiB | Uso diario: excelente ratio y gran velocidad multihilo. |
| **Ultra** (`2`) | `19` | 2 MiB | Distribución, archivado a largo plazo y mínimo tamaño posible. |

> El tamaño de bloque se guarda en la cabecera de cada archivo y cada bloque declara su propio tamaño original, por lo que los lectores aceptan archivos creados con cualquier tamaño de bloque (incluidos los antiguos de 4 y 8 MiB).

---

## 5. Reglas de seguridad y robustez en lectura

1. **Validación previa del tamaño del índice:** Antes de reservar memoria para descomprimir el índice, se comprueba que `tamano_indice_original` no supere un umbral seguro (por defecto 512 MiB) para evitar ataques de agotamiento de RAM.
2. **Validación de todas las rutas:** Cada `ruta_utf8` del índice pasa obligatoriamente por `bhg_nucleo::seguridad::validar_ruta_entrada`.
3. **Control anti Zip Bomb:** Cada bloque extraído se contabiliza en `ControladorLimites` antes de escribirse a disco.
4. **Verificación de integridad:** Cada archivo extraído valida su `hash_blake3_archivo` completo; cualquier discrepancia devuelve `ErrorBhg::IntegridadInvalida`.
