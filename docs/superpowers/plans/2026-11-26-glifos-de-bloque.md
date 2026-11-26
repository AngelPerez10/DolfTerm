# Glifos de bloque y de recuadro dibujados a mano: plan de implementación

> **Para agentes:** SUB-SKILL OBLIGATORIA: usar superpowers:subagent-driven-development (elegido
> por el usuario). Los pasos usan casillas (`- [ ]`).

**Objetivo:** que los caracteres U+2500–U+259F (recuadro y bloques) llenen su celda con la forma
exacta, sin rayas entre filas ni columnas, para que la mascota de Claude Code y el marco de su
caja se vean como en Windows Terminal.

**Arquitectura:**
- **Rasterizador nuevo.** Un módulo puro de `dolf-render`, `boxdraw.rs`, calcula la cobertura
  (0-255 por píxel) de cada carácter para un tamaño de celda en píxeles enteros. No usa la GPU,
  así que se prueba píxel a píxel.
- **Atlas.** `GlyphAtlas::flush` sube esa cobertura a la baldosa del atlas en vez de pedirle el
  carácter a DirectWrite.
- **Clasificador de color.** Nunca manda estos caracteres al atlas de color.

**Tecnología:** Rust, D3D11 (`UpdateSubresource` sobre la textura del atlas), Direct2D para el
resto de glifos (sin cambios).

**Spec:** [`docs/superpowers/specs/2026-11-26-glifos-de-bloque-design.md`](../specs/2026-11-26-glifos-de-bloque-design.md)

## Restricciones globales

- Rama `main`, sólo local: sin *push* ni tags.
- Commits con `git -c user.email=111476102+AngelPerez10@users.noreply.github.com commit`, sin
  `Co-Authored-By`, `Claude-Session` ni ninguna otra atribución.
- Documentación en español. Código, comentarios y mensajes de commit en inglés.
- Sin dependencias nuevas.
- Cada bloque `unsafe` lleva su `// SAFETY:`.
- Ningún test toca el portapapeles real ni el `state.toml` real.
- Los tests usan sólo `PostMessage`/`SendMessage` a ventanas propias. Nada de entrada global.
- **Presupuestos (sin cambios):**
  - en reposo ≤ 60 MiB y 0 *presents*;
  - primer *frame* ≤ 200 ms;
  - latencia de tecla p95 ≤ 20,7 ms.
- **Sólo cambian U+2500–U+259F:**
  - ningún otro carácter cambia de aspecto;
  - los *goldens* existentes no se regeneran, salvo que contengan alguno de estos caracteres (y
    entonces se explica por qué).
- **Rectas** (bloques, cuadrantes, líneas rectas, discontinuas, dobles): cobertura 0 o 255, a
  píxeles enteros.
- **Curvas y diagonales** (`╭ ╮ ╯ ╰ ╱ ╲ ╳`): antialias por supermuestreo, terminando en el centro
  exacto del borde.
- **Sombreados:** `░` = 64, `▒` = 128 y `▓` = 191 en todos los píxeles.

## Foco de revisión

1. **Métricas de celda fraccionarias** (p. ej. 8,4 × 18,7 px). La cobertura debe llenar
   exactamente los píxeles que el *shader* lee de la baldosa. Si el rasterizador usa un ancho y
   el *shader* otro, queda una raya de 1 px. Lo prueba
   `box_glyph_fills_the_slot_the_shader_samples` (Task 3).
2. **Celdas diminutas** (fuente de 6 pt al 100 %, celda de 4 × 8 px o menos, incluso 1 × 1): no
   hay pánico, las líneas miden al menos 1 px y nada sale de la celda. Lo prueba
   `tiny_and_degenerate_cells_never_panic` (Task 1).
3. **Negrita, cursiva y ancho doble.** El mismo carácter dibuja la misma forma en cualquier
   estilo. Si llega marcado como ancho (`wide`), la forma ocupa las dos celdas sin hueco en
   medio. Lo prueba `styles_and_wide_keys_draw_the_same_shape` (Task 3).
4. **Fallo de `flush`, pérdida de dispositivo o expulsión del atlas.** El glifo sigue pendiente y
   se vuelve a subir. Una baldosa reutilizada no conserva la forma anterior. Lo prueba
   `evicted_box_glyph_slot_is_redrawn` (Task 3).
5. **Vídeo inverso, selección y atenuado.** Un `█` en inverso o seleccionado sigue sin rayas
   respecto a la celda vecina (el color sale del *shader*, sin cambios). Lo prueba el golden de
   la Task 3, que incluye una fila en inverso.

---

### Task 1: `boxdraw` — bloques, cuadrantes y sombreados (U+2580–U+259F)

**Files:**
- Create: `crates/dolf-render/src/boxdraw.rs` (módulo `pub(crate)`, declarado en `lib.rs`).

**Interfaces:**
- Produces:
  - `pub(crate) fn is_box_glyph(ch: char) -> bool`:
    - `true` exactamente para `'\u{2500}'..='\u{259F}'`;
    - desde esta task, aunque hasta la Task 2 los de recuadro devuelvan `None` en `coverage`.
  - `pub(crate) fn coverage(ch: char, width: u32, height: u32) -> Option<Vec<u8>>`:
    - cobertura fila a fila, `width * height` bytes;
    - `None` si `!is_box_glyph(ch)`, si `width == 0` o `height == 0`, o si es un carácter de
      recuadro aún sin forma.
  - **Reparto de píxeles** (para todas las tasks):
    - la mitad de una dimensión `n` es `n / 2` (división entera): `▀` cubre las filas
      `0..h/2` y `▄` las filas `h/2..h`;
    - `k` octavos es `(n * k + 4) / 8` (redondeo), con un mínimo de 1 px si `k > 0` y `n > 0`;
    - `▁..▇` crecen desde abajo y `▏..▉` desde la izquierda;
    - `▔` es el octavo superior y `▕` el octavo derecho;
    - los cuadrantes parten la celda en `w/2` y `h/2`.

- [ ] **Step 1: Tests que fallan** (en `boxdraw.rs`, `#[cfg(test)]`)

```rust
#[test] fn full_block_covers_every_pixel() { /* '█' a 9×19 y 8×17 → todos 255 */ }
#[test] fn upper_and_lower_halves_tile_without_overlap() { /* '▀'+'▄' a 9×19 (alto impar): suma por píxel == 255 en todos, ninguno 510 ni 0; '▀' cubre exactamente las filas 0..9 */ }
#[test] fn left_and_right_halves_tile_without_overlap() { /* '▌'+'▐' a 9×19 */ }
#[test] fn eighths_grow_from_their_edges() { /* '▁' a 8×16 → 2 filas de abajo; '▇' → 14; '▏' → 1 columna izquierda; '▉' → 7; '▔' 2 filas de arriba; '▕' 1 columna derecha */ }
#[test] fn quadrants_match_their_names() { /* '▖' sólo el cuadrante inferior izquierdo; '▟' todos menos el superior izquierdo; '▚' superior izquierdo + inferior derecho; a 9×19 con cortes en x=4, y=9 */ }
#[test] fn shades_are_uniform() { /* '░' todos 64, '▒' 128, '▓' 191 */ }
#[test] fn claude_mascot_rows_tile() { /* para cada fila de la mascota ("▐▛███▜▌", "▝▜█████▛▘", "▘▘ ▝▝"), poniendo las coberturas de sus celdas una al lado de otra: en la columna frontera entre dos celdas llenas no hay ningún píxel a 0 */ }
#[test] fn tiny_and_degenerate_cells_never_panic() { /* para todo ch en 0x2580..=0x259F y (w,h) en (1,1),(1,2),(2,1),(3,5),(4,8): Some con len w*h; (0,5) y (5,0) → None */ }
#[test] fn non_box_chars_are_none() { /* 'a', '\u{24FF}', '\u{25A0}' → None; is_box_glyph('\u{2500}') && is_box_glyph('\u{259F}') */ }
```

- [ ] **Step 2: Ver que fallan.** Run: `cargo test -p dolf-render boxdraw`. Expected: no compila
  (`boxdraw` no existe).
- [ ] **Step 3: Implementar** `is_box_glyph` y `coverage` para U+2580–U+259F con los repartos
  de arriba. Una tabla de rectángulos en fracciones de celda por carácter, resuelta a píxeles
  con esos repartos, basta.
- [ ] **Step 4: Verificar.** Run: `cargo test -p dolf-render boxdraw` y `cargo xtask ci`.
  Expected: PASS y exit 0. Que no queden avisos de código muerto: si `coverage` aún no tiene
  llamador fuera de los tests, se marca `#[cfg_attr(not(test), allow(dead_code))]` con un
  comentario que lo retira en la Task 3.
- [ ] **Step 5: Commit:** `feat(render): rasterise block elements by hand`

### Task 2: `boxdraw` — recuadro (U+2500–U+257F)

**Files:**
- Modify: `crates/dolf-render/src/boxdraw.rs`.

**Interfaces:**
- Consumes: `coverage` y los repartos de la Task 1.
- Produces: `coverage` devuelve `Some` para todo U+2500–U+257F.
- **Grosores y posición:**
  - fina `t = max(1, (w + 4) / 8)`;
  - gruesa `T = max(t + 1, 2 * t)`;
  - la línea horizontal ocupa las filas `(h - t) / 2 .. +t`, y la gruesa `(h - T) / 2 .. +T`;
  - la vertical, las columnas `(w - t) / 2 .. +t` (ídem gruesa);
  - todas las celdas usan la misma fórmula, así que los brazos de celdas vecinas coinciden.
- **Brazos:**
  - cada carácter de líneas rectas es un conjunto de brazos (izquierda, derecha, arriba, abajo),
    cada uno ninguno, fino o grueso;
  - un brazo va del borde de la celda hasta el centro y solapa la línea perpendicular, de modo
    que `┼` es una cruz sin hueco.
- **Dobles** (U+2550–U+256C): dos líneas finas separadas por un hueco de `t` px, centradas.
  Los empalmes se recortan para que un `╔` se vea como esquina doble.
- **Discontinuas:**
  - U+2504–U+250B: 3 y 4 trazos;
  - U+254C–U+254F: 2 trazos;
  - los trazos están repartidos con huecos iguales a píxeles enteros y empiezan y acaban dentro
    de la celda.
- **Redondeadas** (`╭ ╮ ╯ ╰`, U+256D–U+2570): arco de cuarto de círculo de grosor `t`, con
  supermuestreo 4×4. Sus extremos son las posiciones exactas de las líneas finas vecinas.
- **Diagonales** (`╱ ╲ ╳`, U+2571–U+2573): de esquina a esquina, con grosor `t` y supermuestreo
  4×4.
- **Medias líneas** (U+2574–U+257F): un solo brazo, o fino y grueso combinados según su nombre
  Unicode.

- [ ] **Step 1: Tests que fallan**

```rust
#[test] fn horizontal_line_spans_the_width_centered() { /* '─' a 9×19: filas cubiertas == [(19-1)/2] (t=1), todas las columnas 255 */ }
#[test] fn vertical_line_spans_the_height_centered() { /* '│' a 9×19: columna 4 llena de arriba abajo */ }
#[test] fn heavy_lines_are_thicker() { /* '━' a 16×32: t=2, T=4 → 4 filas */ }
#[test] fn cross_has_no_gap() { /* '┼': fila central y columna central llenas */ }
#[test] fn rounded_corner_meets_its_neighbours() { /* '╭' a 9×19: en el borde derecho, la cobertura está en las mismas filas que '─'; en el borde inferior, en las mismas columnas que '│'; la esquina superior izquierda vale 0 */ }
#[test] fn claude_input_box_tiles() { /* "╭──╮" encima de "│  │" encima de "╰──╯": en cada frontera de celda entre piezas que se conectan, la cobertura continúa (>= 128 en los píxeles de la línea) */ }
#[test] fn double_lines_have_two_strokes() { /* '═' a 9×19: dos bandas de 1 fila separadas por 1 fila vacía */ }
#[test] fn dashes_have_gaps_inside_the_cell() { /* '┄' a 12×24: 3 tramos y huecos, primera y última columna dentro de la celda */ }
#[test] fn every_box_char_has_a_shape() { /* para todo ch en 0x2500..=0x257F: coverage(ch, 9, 19) es Some y tiene al menos un píxel > 0 */ }
#[test] fn box_chars_survive_tiny_cells() { /* (1,1),(2,3),(4,8) para todo U+2500..=U+257F: Some, len w*h, sin pánico */ }
```

- [ ] **Step 2: Ver que fallan.** Run: `cargo test -p dolf-render boxdraw`. Expected: FAIL (los
  de recuadro dan `None`).
- [ ] **Step 3: Implementar** con los grosores, brazos y formas de arriba.
- [ ] **Step 4: Verificar.** Run: `cargo test -p dolf-render boxdraw` y `cargo xtask ci`.
  Expected: PASS y exit 0.
- [ ] **Step 5: Commit:** `feat(render): rasterise box-drawing characters by hand`

### Task 3: atlas, golden, captura, bench y documentación

**Files:**
- Modify:
  - `crates/dolf-render/src/atlas.rs`: en `rasterise_pending` o en `flush`;
  - `crates/dolf-render/src/grid.rs`: `glyph_slot`, sin clasificar como color;
  - `crates/dolf-render/tests/grid.rs`: golden nuevo;
  - `crates/dolf-app/tests/app.rs`: captura e2e;
  - `docs/architecture/ARCHITECTURE.md`: decisión D67 y una línea en la sección del atlas;
  - `docs/roadmap.md`.
- Create: `crates/dolf-render/tests/golden/box_drawing.png` y `box_drawing_144.png` (generados
  con `DOLF_UPDATE_GOLDENS=1` y revisados a ojo).

**Interfaces:**
- Consumes: `boxdraw::{is_box_glyph, coverage}`.
- **En `flush`:**
  - los `GlyphKey` con `is_box_glyph(key.ch)` no se dibujan con `DrawText`;
  - su baldosa entera, `width_cells * cell_w` × `cell_h` px en el rectángulo de píxeles que lee
    el *shader*, se rellena con `coverage(ch, width_cells * cell_w, cell_h)` como BGRA (r = g =
    b = cobertura, a = 255);
  - se sube con `UpdateSubresource` en el contexto inmediato, después del `EndDraw` de
    Direct2D, para que el orden quede claro;
  - el resto del ciclo no cambia: si algo falla, los pendientes siguen pendientes;
  - `cell_w`/`cell_h` son los mismos píxeles enteros con que se trocea la textura
    (`whole_px`). Si hoy `rasterise_pending` usa las métricas fraccionarias para el
    rectángulo de `DrawText`, no se toca para los demás glifos, pero los de recuadro usan los
    enteros.
- **En `glyph_slot`:** si `is_box_glyph(key.ch)`, se salta el clasificador y va al atlas de
  escala de grises.

- [ ] **Step 1: Tests que fallan**

```rust
// crates/dolf-render/tests/grid.rs (WARP)
#[test] fn golden_box_drawing() { /* frame con la mascota de Claude Code (3 filas), la caja "╭──╮/│ab│/╰──╯", "░▒▓█", una fila de "█▀▄▌▐" en vídeo inverso (ESC[7m); golden box_drawing.png a 96 DPI y box_drawing_144.png a 144 DPI */ }
#[test] fn full_blocks_leave_no_seam() { /* 4×3 celdas de '█' en blanco sobre negro: todos los píxeles del rectángulo de esas celdas son blancos (tolerancia 8), a 96, 120 y 144 DPI */ }
#[test] fn box_glyph_fills_the_slot_the_shader_samples() { /* con FontSpec de tamaño que dé métricas fraccionarias (comprobar con cell_metrics que width_px o height_px no es entero): '█' en una fila de 5 celdas → fila de píxeles sin huecos entre celdas */ }
#[test] fn styles_and_wide_keys_draw_the_same_shape() { /* '█' normal, en negrita (ESC[1m) y en cursiva (ESC[3m): mismas celdas llenas */ }
// crates/dolf-render/tests/atlas.rs
#[test] fn evicted_box_glyph_slot_is_redrawn() { /* atlas de 2 celdas: insertar 'a', flush; insertar '█' expulsando 'a', flush; read_rgba → la baldosa es toda 255 */ }
// crates/dolf-app/tests/app.rs (e2e, host de pruebas, sólo mensajes a la ventana propia)
#[test] fn claude_mascot_renders_without_seams() { /* escribir con `type` un archivo temporal UTF-8 con la mascota en cmd (chcp 65001 en el mismo comando); capture_client; en la zona de esas celdas, las filas de la mascota no tienen líneas horizontales a color de fondo entre celdas llenas. Guardar la captura en el informe */ }
```

- [ ] **Step 2: Ver que fallan.** Run: `cargo test -p dolf-render --test grid box` y
  `cargo test -p dolf-render --test atlas evicted_box`. Expected: FAIL (rayas o falta el golden).
- [ ] **Step 3: Implementar** el desvío en `flush` y en `glyph_slot`. Quitar el
  `allow(dead_code)` de la Task 1.
- [ ] **Step 4: Generar los goldens** con `DOLF_UPDATE_GOLDENS=1`, mirarlos (sin rayas, esquinas
  empalmadas), y comprobar que ningún golden antiguo cambió (`git status` sólo con los dos
  nuevos).
- [ ] **Step 5: Verificar.**
  - `cargo xtask ci` → exit 0.
  - `cargo xtask bench` (dos ejecuciones) → presupuestos en verde y memoria en reposo igual que
    en el 3.4 (~55,5 MiB). Si una ejecución falla dentro de `dolf-uibench` por la inestabilidad
    conocida, se repite y se anota.
- [ ] **Step 6: Documentar.**
  - D67 en ARCHITECTURE: «U+2500–U+259F se rasterizan a mano en el atlas…», con el porqué
    (rayas entre filas, como Windows Terminal, kitty y WezTerm) y los grosores.
  - Una línea en el roadmap (antes del 3.3b).
- [ ] **Step 7: Commit:** `feat(render): draw block and box glyphs that tile without seams`, y
  luego `docs: record hand-drawn box glyphs (D67)`.
