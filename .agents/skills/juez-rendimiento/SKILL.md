---
name: juez-rendimiento
description: >-
  Ejecuta y guía ciclos de optimización del motor de compresión de bhG usando
  el juez objetivo de rendimiento, ratio de compresión e integridad BLAKE3
  (`juez_bhg`) frente a `benchmarks/linea_base.tsv`. Usar cuando el usuario
  pida pasar el juez, medir rendimiento, comparar una mejora, detectar
  regresiones o realizar rondas iterativas de optimización del motor.
---

# Juez de rendimiento e integridad de bhG

Esta skill define el protocolo obligatorio para evaluar y mejorar el motor de compresión de **bhG** (`bhg_nucleo`) con datos objetivos y sin regresiones.

---

## 1. Cuándo usar esta skill

- El usuario pide «pasar el juez», «medir rendimiento», «comprobar regresiones» o «actualizar la línea base».
- Se va a optimizar cualquier parte de `crates/bhg_nucleo` (niveles de Zstd, tamaño de bloque, compresión adaptativa, paralelismo, cifrado, archivos pequeños, I/O).
- Se realizan varias rondas iterativas de mejora guiadas por métricas.

---

## 2. Comando principal (siempre en `--release`)

Nunca medir rendimiento en modo debug. Ejecutar siempre:

```powershell
cargo run --release -p bhg_nucleo --example juez_bhg
```

### Opciones útiles
- `--repeticiones <N>`: número de pasadas por escenario para calcular la mediana (por defecto `3`; usar `5` si se busca máxima precisión).
- `--tolerancia-vel <PCT>`: caída máxima permitida en velocidad por escenario (por defecto `15.0`%).
- `--tolerancia-tam <PCT>`: aumento máximo permitido en tamaño comprimido (por defecto `0.5`%).
- `--sin-fallo`: imprime el veredicto pero devuelve código `0` (solo para exploración).
- `--actualizar-base`: sobreescribe `benchmarks/linea_base.tsv` con los resultados actuales (**solo tras confirmar una mejora real y aprobar todas las pruebas**).

---

## 3. Reglas de veredicto e interpretación

El juez evalúa **9 escenarios** sobre **4 corpus deterministas** (`mixto`, `incompresible`, `pequenos`, `texto`), verificando la **integridad bit a bit con BLAKE3** tras extraer cada escenario:

1. **Integridad BLAKE3 (veto absoluto):** Cualquier fallo invalida el cambio de inmediato.
2. **Tamaño comprimido (`Δ TAM`):** Es 100% determinista. Negativo es mejor. Un aumento `> +0.5%` marca `REGRESIÓN` salvo decisión explícita y justificada del usuario.
3. **Velocidad (`Δ COMP` y `Δ EXTR` en `MiB/s`):** Positivo es mejor. En Windows puede haber pequeñas variaciones puntuales de disco; fijarse tanto en escenarios individuales como en el **Índice global** (`100.00` = línea base; `>= 102.00` = mejora clara; `< 97.00` = regresión global).

---

## 4. Protocolo para un ciclo de mejora guiado por el juez

1. **Rama dedicada:** Crear una rama `perf/<nombre-mejora>` desde `main` limpio.
2. **Hipótesis concreta:** Formular una mejora medible (p. ej., reutilizar contexto Zstd por hilo, ajustar tamaño de bloque por perfil, agrupar archivos pequeños o mejorar detección de datos incompresibles).
3. **Implementar y validar calidad:**
   - Mantener 100% código y documentación en español, `unsafe_code = "forbid"` y sin warnings.
   - Ejecutar:
     ```powershell
     cargo fmt --all
     cargo test --workspace
     cargo clippy --workspace --all-targets -- -D warnings
     ```
4. **Pasar el juez:**
   ```powershell
   cargo run --release -p bhg_nucleo --example juez_bhg -- --repeticiones 5
   ```
5. **Decisión objetiva:**
   - **Si gana** (integridad 100% OK, índice global mejorado y sin regresiones injustificadas):
     1. Actualizar la línea base:
        ```powershell
        cargo run --release -p bhg_nucleo --example juez_bhg -- --actualizar-base --repeticiones 5
        ```
     2. Hacer commit de la mejora + `benchmarks/linea_base.tsv`.
     3. Integrar en `main` con `git merge --no-ff` y borrar la rama `perf/<nombre-mejora>`.
   - **Si pierde o no aporta mejora real:** descartar el cambio o iterar la hipótesis antes de integrar en `main`. Nunca actualizar `benchmarks/linea_base.tsv` con una regresión.
