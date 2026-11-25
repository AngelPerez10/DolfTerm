# DolfTerm Fase 3, hito 3.2a (selección, portapapeles, scroll y ratón) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** en `dolfterm.exe` se puede seleccionar texto con el ratón, copiarlo y pegarlo con los
atajos de Windows Terminal, desplazar el historial con la rueda y el teclado, y usar el ratón en
aplicaciones TUI, sin romper ningún presupuesto de la Fase 3.

**Architecture:**
- `dolf-term` guarda la selección dentro del motor, para que siga al contenido cuando la salida
  desplaza el historial. Marca las celdas seleccionadas en `RenderFrame` y gana la codificación
  xterm de ratón y foco.
- `dolf-platform` gana el portapapeles Win32.
- `dolf-window` traduce los mensajes de ratón a eventos propios y ofrece diálogos de
  confirmación (`MessageBoxW`).
- `dolf-ui` contiene toda la lógica de decisión, segura y probada sin ventana: celda bajo el
  puntero, máquina de estados del ratón, tabla de atajos y plan de pegado.
- `dolf-app` ejecuta las acciones. Accede al portapapeles y a los diálogos a través de un
  `Host`, que en las pruebas se sustituye por archivos.

**Tech Stack:** Rust 1.100.0 (edición 2024), `windows` 0.62 / `windows-sys` (sólo features
nuevas), `alacritty_terminal` 0.26 vía `dolf-term`. Sin crates nuevos.

**Spec:** `docs/superpowers/specs/2026-11-25-fase-3-interfaz-design.md`. Este plan cubre:
- §6.1, selección, portapapeles, rueda y ratón. Las decisiones del usuario del 2026-11-25 ya
  están escritas en la spec.
- §7, pegado.
- §10, hito 3.2a.

Arquitectura: `docs/architecture/ARCHITECTURE.md`. Pendientes del hito anterior:
`docs/audits/2026-fase-3-1.md` (los del 3.2 van al plan 3.2b, salvo lo que aquí se cita).

## Global Constraints

- Sólo Windows 11 22H2+ (`MIN_WINDOWS_BUILD = 22_621`); target `x86_64-pc-windows-msvc`;
  `rust-toolchain.toml` 1.100.0; edición 2024; `[lints] workspace = true`.
- `unsafe` sólo en `dolf-platform`, `dolf-conpty`, `dolf-render`, `dolf-window` y
  `dolf-uiprobe`, cada bloque con `// SAFETY:`. `dolf-term`, `dolf-ui` y `dolf-app` sin
  `unsafe` (`forbid` donde ya lo tienen).
- Sin `unwrap()` fuera de tests; `thiserror` en librerías, `anyhow` sólo en binarios, `tools/*` y
  `xtask`.
- **Sin dependencias nuevas.** Sólo se añaden *features* de `windows`/`windows-sys`.
  `cargo deny check` en verde.
- **Logs:** nunca contenido del terminal, texto tecleado, títulos, portapapeles, texto pegado,
  rutas del usuario ni argumentos (D24). Sólo ids, longitudes, códigos y tiempos.
- **Cero trabajo en reposo:** sin timers, frames ni hilos que despierten sin evento. El
  temporizador de arrastre (Task 5) sólo existe mientras hay un botón pulsado con captura y el
  puntero está fuera del área cliente.
- **Ningún test ni herramienta inyecta entrada global** (`SendInput`, `keybd_event`,
  `SetCursorPos`, `SendKeys`, `SetForegroundWindow`). La entrada simulada se envía con
  `PostMessageW` sólo a una HWND del proceso bajo prueba, comprobada antes de cada envío.
- **Ningún test automático escribe ni vacía el portapapeles real del usuario.** El único test que
  lo modifica lleva `#[ignore]` y se ejecuta a mano con permiso.
- Código, identificadores, comentarios, textos de la UI y mensajes de commit en inglés;
  documentación en español.
- **Commits sin ninguna atribución a Claude** (sin `Co-Authored-By`, sin `Claude-Session`).
- `cargo xtask ci` en verde antes de cada commit; commits convencionales.
- **Atajos fijados por la spec §6.1:**
  - `Ctrl+C` copia sólo **con** selección; sin selección envía `^C` como siempre.
  - `Ctrl+Shift+C` y `Ctrl+Insert` copian.
  - `Ctrl+V`, `Ctrl+Shift+V` y `Shift+Insert` pegan.
  - Clic derecho: copia y quita la selección si la hay; si no, pega.
  - Copiar al seleccionar: activado.
  - Doble clic selecciona una palabra; triple clic, una línea; `Alt`+arrastrar, un bloque;
    `Shift`+clic amplía la selección.
  - Con el ratón activado por la aplicación, `Shift` fuerza la selección local.
- **Presupuestos (spec §8), sin cambios:**
  - memoria privada en reposo ≤ 60 MiB;
  - primer frame ≤ 200 ms;
  - tecla → Present p95 ≤ 20,7 ms;
  - CPU en reposo ≤ 10 ms en 10 s;
  - 0 frames en reposo;
  - latencia de UI bajo inundación p95 ≤ 50 ms;
  - crecimiento en inundación ≤ 20 MiB;
  - 0 muestras perdidas.

## Seguridad (continúa la numeración S1-S7 del 3.1)

- **S8 — Pegado** (Tasks 6 y 7):
  - todo pegado pasa por `dolf_term::encode_paste`;
  - sin *bracketed paste*, un texto con algún salto de línea (incluido uno final, que ejecutaría
    el comando) pide confirmación. El diálogo muestra una vista previa saneada (sin controles ni
    bidi) de hasta 5 líneas de 80 caracteres, y el botón por defecto es **Cancelar**;
  - un texto codificado de más de `MAX_PASTE_BYTES` = 4 MiB no se pega, y se avisa al usuario;
  - no existe ningún camino que pegue sin una acción explícita del usuario.
  - Tests: `plan_paste_*` y `multiline_paste_asks_and_cancel_sends_nothing`.
- **S9 — Portapapeles** (Tasks 3 y 7):
  - se lee sólo como respuesta a un atajo o clic de pegar; OSC 52 nunca lee (`CopyOnly`);
  - una escritura OSC 52 se aplica sólo si la ventana de DolfTerm tiene el foco; si no, se
    descarta y se registra sólo su longitud. Así un proceso en segundo plano no puede cambiar en
    silencio lo que el usuario va a pegar;
  - abrir el portapapeles ocupado se reintenta como mucho 10 veces con 5 ms de espera, nunca
    indefinidamente.
  - Tests: `osc52_store_needs_focus` y `read_text_reports_busy_when_clipboard_is_held`.
- **S10 — Host de pruebas sólo en debug** (Task 7):
  - `--test-host-dir <dir>` sólo existe con `debug_assertions`;
  - exige una ruta absoluta a un directorio existente;
  - sustituye el portapapeles y los diálogos por archivos de ese directorio, nunca los reales.
  - Tests: `test_host_dir_must_be_absolute_and_existing` y, en el mismo test de parseo, que la
    opción no exista en release (`#[cfg(not(debug_assertions))]`).
- **S11 — Mensajes de ratón ajenos** (Task 5):
  - como S5, cualquier proceso del mismo usuario e integridad puede enviar `WM_LBUTTONDOWN` o
    `WM_RBUTTONDOWN` a la ventana, y un clic derecho falsificado pegaría. UIPI sigue bloqueando a
    los procesos de menor integridad;
  - el clic derecho sólo copia o pega con la ventana enfocada: un clic real sobre una ventana
    inactiva la activa antes de la pulsación, así que sólo se rechazan los clics enviados a una
    ventana en segundo plano (no es una barrera completa: `WM_SETFOCUS` también se falsifica);
  - lo mitiga S8 sólo sin *bracketed paste*: entonces un pegado con salto de línea pregunta y uno
    sin salto no se ejecuta solo. Con *bracketed paste* activo, un clic derecho falsificado pega
    texto multilínea sin preguntar, pero la aplicación lo recibe como datos entre marcas y
    `encode_paste` quita ESC, así que no puede cerrar la marca antes de tiempo;
  - se mantiene la prohibición de `ChangeWindowMessageFilterEx` y de `DragAcceptFiles`.
  - Queda documentado en la sección de mensajes falsificables de `dolf-window`.

## Review Focus

1. **Pegar en cmd o PowerShell un texto con un salto final o varias líneas** debe preguntar,
   mostrar qué se va a ejecutar, y con Cancelar no enviar nada. Tests:
   - Task 6: `plan_paste_confirms_a_trailing_newline`;
   - Task 7: `multiline_paste_asks_and_cancel_sends_nothing`.
2. **Seleccionar mientras llega salida** (`ping -t`): la selección sigue al texto que el usuario
   marcó, no a la posición de pantalla, y nunca entra en pánico. Test (Task 1):
   `selection_follows_content_into_history`.
3. **Caracteres anchos (CJK, emoji) en la selección:** marcar media celda de un carácter ancho
   lo copia entero y una sola vez. Test (Task 1): `wide_char_is_copied_once`.
4. **Portapapeles ocupado por otro proceso, o sólo con una imagen:** pegar no hace nada, no
   cuelga la UI más de ~50 ms y no entra en pánico. Tests:
   - Task 3: `read_text_reports_busy_when_clipboard_is_held`;
   - Task 7: `paste_of_unavailable_clipboard_does_nothing`.
5. **Arrastrar fuera de la ventana y soltar fuera:** el historial se desplaza mientras dura el
   arrastre. Al soltar se libera la captura, la selección queda fijada y se copia, y el
   temporizador se detiene. Tests:
   - Task 5: `drag_timer_runs_only_while_captured_outside`;
   - Task 6: `drag_above_the_grid_scrolls_and_extends`.

---

## File Structure

```
crates/dolf-term/src/history.rs  src/terminal.rs  src/render.rs      # Task 1: selección en el motor, SELECTED
crates/dolf-term/src/mouse.rs                                       # Task 2: MouseModes, encode_mouse, encode_focus
crates/dolf-term/tests/selection.rs  tests/mouse.rs
crates/dolf-platform/src/clipboard.rs                               # Task 3
crates/dolf-render/src/grid.rs  tests/grid.rs  tests/golden/selection.png   # Task 4
crates/dolf-window/src/events.rs  src/window.rs  src/mouse.rs  src/dialog.rs  tests/window.rs   # Task 5
crates/dolf-ui/src/layout.rs  src/pointer.rs  src/shortcuts.rs  src/paste.rs  src/keys.rs     # Task 6
crates/dolf-app/src/app.rs  src/host.rs  src/main.rs  tests/app.rs  tests/common/mod.rs        # Task 7
crates/dolf-uiprobe/src/lib.rs                                      # Task 7: post_mouse, window_dpi
docs/architecture/ARCHITECTURE.md  docs/roadmap.md  README.md       # Task 8
```

---

### Task 1: `dolf-term` — selección dentro del motor y celdas seleccionadas en el frame

**Files:**
- Modify: `crates/dolf-term/src/history.rs`, `src/terminal.rs`, `src/render.rs`, `src/lib.rs`
- Test: `crates/dolf-term/tests/selection.rs` (nuevo)

**Interfaces:**
- Produces:
  - `pub enum Side { Left, Right }` (`Debug, Clone, Copy, PartialEq, Eq`), reexportado en `lib.rs`.
  - `SelectionKind::Word` (nueva variante → `SelectionType::Semantic` del motor, con sus
    separadores por defecto).
  - `Terminal::viewport_point(&self, row: u16, col: u16) -> GridPoint` — celda visible
    `(row, col)` → punto del grid teniendo en cuenta `display_offset` (fila visible `r` con
    desplazamiento `o` → `line = r − o`); `row`/`col` se acotan a la pantalla.
  - `Terminal::start_selection(&mut self, at: GridPoint, side: Side, kind: SelectionKind)` —
    sustituye la selección (`Selection::new`).
  - `Terminal::update_selection(&mut self, to: GridPoint, side: Side)` — extiende
    (`Selection::update`); sin selección no hace nada.
  - `Terminal::clear_selection(&mut self)`.
  - `Terminal::has_selection(&self) -> bool` — `true` sólo si la selección no está vacía.
  - `CellFlags::SELECTED` = `1 << 9`; `render_into` la pone en cada celda visible incluida en
    `selection.to_range(term)`, sin cambiar sus colores.
  - `set_selection`, `selection_text` y `text_in_range` se mantienen.

- [ ] **Step 1: Tests que fallan** (`tests/selection.rs`, con `Terminal::new` + `advance`)

```rust
#[test] fn drag_selects_from_anchor_to_point() { /* "hello world"; start (0,0) Left, update (0,4) Right → selection_text "hello"; has_selection */ }
#[test] fn click_without_crossing_half_a_cell_selects_nothing() { /* start (0,3) Left, update (0,3) Left → !has_selection, selection_text None */ }
#[test] fn word_selection_expands_to_the_word() { /* "foo bar-baz qux"; start (0,6) Word, update misma celda → "bar-baz" */ }
#[test] fn line_selection_copies_the_line_without_newline() { /* dos líneas; Line en fila 1 → texto de la fila 1, sin '\n' final */ }
#[test] fn block_selection_copies_a_rectangle() { /* "abcd\r\nefgh"; Block (0,1)→(1,2) → "bc\nfg" */ }
#[test] fn copied_lines_carry_no_trailing_blanks() { /* "ab   \r\ncd"; Simple (0,0)→(1,79) → "ab\ncd" (si el motor ya recorta, el test lo fija) */ }
#[test] fn selection_follows_content_into_history() { /* 24 filas; "MARK" en fila 0; seleccionar MARK; advance 30 líneas; selection_text sigue siendo "MARK" */ }
#[test] fn viewport_point_accounts_for_scrollback_offset() { /* 50 líneas de salida; scroll(Lines(10)); viewport_point(0,0).line == -10 */ }
#[test] fn wide_char_is_copied_once() { /* "a漢b"; start (0,2) Left (spacer del ancho), update (0,2) Right → "漢" */ }
#[test] fn render_marks_selected_cells_only() { /* "hello"; seleccionar (0,1)→(0,3) → celdas 1..=3 con SELECTED, 0 y 4 sin; fg/bg iguales a un frame sin selección */ }
#[test] fn render_marks_selection_at_the_scrolled_position() { /* seleccionar una línea del historial, scroll hasta verla → la fila visible correcta lleva SELECTED */ }
#[test] fn clear_selection_removes_it() { /* start+update; clear → !has_selection; render sin SELECTED */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-term --test selection` · Expected: FAIL (no compilan).
- [ ] **Step 3: Implementar** en `history.rs` (pegamento con el motor: `Side` → `index::Side`,
  `Word` → `Semantic`) y `terminal.rs`. Para `render_into`, calcular una sola vez
  `term.selection.as_ref().and_then(|s| s.to_range(term))` y probar `contains(Point)` por celda.
- [ ] **Step 4: Verificar** — Run: `cargo test -p dolf-term` · Expected: PASS (incluidos los tests anteriores).
- [ ] **Step 5: Commit** — `git commit -m "feat(term): keep the selection in the engine and mark selected cells"`

---

### Task 2: `dolf-term` — modos y codificación de ratón y de foco

**Files:**
- Create: `crates/dolf-term/src/mouse.rs`
- Modify: `crates/dolf-term/src/terminal.rs`, `src/lib.rs`
- Test: `crates/dolf-term/tests/mouse.rs` (nuevo)

**Interfaces:**
- Produces (todos `Debug, Clone, Copy, PartialEq, Eq`, reexportados en `lib.rs`):
  - `pub enum MouseTracking { Off, Click, Drag, Motion }` — modos 1000 / 1002 / 1003 (`MOUSE_REPORT_CLICK`, `MOUSE_DRAG`, `MOUSE_MOTION`).
  - `pub enum MouseEncoding { Default, Utf8, Sgr }` — por defecto / 1005 / 1006.
  - `pub struct MouseModes { pub tracking: MouseTracking, pub encoding: MouseEncoding, pub alternate_scroll: bool, pub alt_screen: bool, pub focus_events: bool }` (`Default` = todo apagado).
  - `pub enum MouseButton { Left, Middle, Right, WheelUp, WheelDown, None }` (`None` = movimiento sin botón).
  - `pub enum MouseEventKind { Press, Release, Motion }`.
  - `pub struct MouseReport { pub button: MouseButton, pub kind: MouseEventKind, pub col: u16, pub row: u16, pub mods: Modifiers }` — `col`/`row` de pantalla, base 0.
  - `pub fn encode_mouse(r: &MouseReport, modes: MouseModes) -> Option<Vec<u8>>`.
  - `pub fn encode_focus(focused: bool, modes: MouseModes) -> Option<&'static [u8]>`.
  - `Terminal::mouse_modes(&self) -> MouseModes`.
- Reglas xterm:
  - código de botón: izquierdo 0, central 1, derecho 2, soltar 3 (sólo en las codificaciones
    por defecto y UTF-8), rueda arriba 64, rueda abajo 65; +32 en movimiento; modificadores
    Shift +4, Alt +8, Ctrl +16;
  - `Click` informa de pulsar, soltar y rueda; `Drag` añade el movimiento con un botón pulsado;
    `Motion`, todo movimiento;
  - la rueda nunca envía "soltar";
  - en la codificación por defecto, un valor (32 + coordenada + 1) mayor que 255 devuelve
    `None`; en UTF-8 el límite es 2015.

- [ ] **Step 1: Tests que fallan** (`tests/mouse.rs`; los modos se activan con `advance` de las secuencias DECSET reales)

```rust
#[test] fn modes_follow_decset() { /* advance "\x1b[?1002h\x1b[?1006h\x1b[?1004h" → tracking Drag, encoding Sgr, focus_events; "\x1b[?1002l" → Off */ }
#[test] fn sgr_press_and_release() { /* Left Press (0,0) → b"\x1b[<0;1;1M"; Release → b"\x1b[<0;1;1m" */ }
#[test] fn sgr_right_press_with_ctrl() { /* Right Press col 9 row 4 ctrl → b"\x1b[<18;10;5M" */ }
#[test] fn sgr_wheel_up() { /* WheelUp Press (2,3) → b"\x1b[<64;3;4M"; WheelUp Release → None */ }
#[test] fn default_encoding_press_and_release() { /* Left Press (0,0) → [0x1b,b'[',b'M',32,33,33]; Release → [..,35,33,33] */ }
#[test] fn default_encoding_limit() { /* col 222 → Some (255); col 223 → None */ }
#[test] fn utf8_encoding_beyond_223() { /* Utf8, Left Press col 300 row 0 → b"\x1b[M" + [32] + "\u{014D}" en UTF-8 + [33] */ }
#[test] fn drag_reports_motion_only_with_a_button() { /* Drag: Motion Left → b"\x1b[<32;..M"; Motion None → None */ }
#[test] fn motion_mode_reports_bare_motion() { /* Motion: Motion None (4,1) → b"\x1b[<35;5;2M" */ }
#[test] fn click_mode_ignores_motion() { /* Click: Motion Left → None */ }
#[test] fn tracking_off_reports_nothing() { /* Off → None para todo */ }
#[test] fn focus_reports_only_when_enabled() { /* focus_events: true→b"\x1b[I", false→b"\x1b[O"; apagado → None */ }
#[test] fn alt_screen_and_alternate_scroll_modes() { /* "\x1b[?1049h" → alt_screen; "\x1b[?1007h" → alternate_scroll (comprobar el valor por defecto del motor y fijarlo en el test) */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-term --test mouse` · Expected: FAIL.
- [ ] **Step 3: Implementar** `mouse.rs` (sin estado; `TermMode` sólo se lee en `terminal.rs`).
- [ ] **Step 4: Verificar** — Run: `cargo test -p dolf-term` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(term): add mouse and focus reporting encoders"`

---

### Task 3: `dolf-platform` — portapapeles de Windows

**Files:**
- Create: `crates/dolf-platform/src/clipboard.rs` (tests unitarios dentro)
- Modify: `crates/dolf-platform/src/lib.rs`, `crates/dolf-platform/Cargo.toml` (features `Win32_System_DataExchange`, `Win32_System_Ole`; `Win32_System_Memory` ya está)

**Interfaces:**
- Produces:
  - `pub enum ClipboardError` (`thiserror`, `Debug, PartialEq, Eq`):
    - `Busy`: otro proceso lo tiene abierto tras los reintentos;
    - `TooLarge { units: usize }`;
    - `Win32 { call: &'static str, code: u32 }`.
  - `pub const OPEN_ATTEMPTS: u32 = 10;` · `pub const OPEN_RETRY: Duration = Duration::from_millis(5);`
  - `pub fn read_text(max_bytes: usize) -> Result<Option<String>, ClipboardError>` — `CF_UNICODETEXT`.
    - Sin ese formato (por ejemplo, sólo una imagen) devuelve `Ok(None)`.
    - Comprueba `GlobalSize` **antes** de copiar: más de `max_bytes / 2` unidades UTF-16 devuelve
      `TooLarge`.
    - Corta en el primer NUL y decodifica con `String::from_utf16_lossy`.
    - Abre con `OpenClipboard(None)`.
  - `pub fn write_text(owner_hwnd: isize, text: &str) -> Result<(), ClipboardError>`:
    - `OpenClipboard(owner)`, `EmptyClipboard`, y `SetClipboardData(CF_UNICODETEXT, GlobalAlloc(GMEM_MOVEABLE))`;
    - si `SetClipboardData` falla, la memoria se libera;
    - `owner_hwnd` es obligatorio: con NULL, `SetClipboardData` falla.
  - `pub(crate) fn to_clipboard_utf16(text: &str) -> Vec<u16>` (lógica pura): pasa cada `\n` que
    no siga a `\r` a `\r\n` y añade el NUL final.
- Logs: sólo longitudes y códigos.

- [ ] **Step 1: Tests que fallan**

```rust
#[test] fn lf_becomes_crlf_and_crlf_is_kept() { /* "a\nb\r\nc" → "a\r\nb\r\nc\0" en UTF-16 */ }
#[test] fn utf16_round_trip_of_non_bmp() { /* "😀é" → pares sustitutos correctos + NUL */ }
#[test] fn read_text_reports_busy_when_clipboard_is_held() {
    /* otro hilo hace OpenClipboard(None) y lo mantiene ~200 ms (NO vacía ni escribe: el contenido
       del usuario no cambia); read_text(1 MiB) → Err(Busy) en < 200 ms; luego cierra */
}
#[test] #[ignore = "overwrites the user's clipboard; run by hand"]
fn write_then_read_round_trip() { /* ventana message-only como owner; write "dolf\nterm" → read == "dolf\r\nterm"; read_text(4) → TooLarge */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-platform clipboard` · Expected: FAIL.
- [ ] **Step 3: Implementar.** Las llamadas Win32 van en un bloque `unsafe` por función, con un
  guardia RAII que llama a `CloseClipboard`, y `GlobalLock`/`GlobalUnlock` emparejados.
- [ ] **Step 4: Verificar** — Run: `cargo test -p dolf-platform` · Expected: PASS (el test `#[ignore]` no se ejecuta).
- [ ] **Step 5: Commit** — `git commit -m "feat(platform): add bounded clipboard text read and write"`

---

### Task 4: `dolf-render` — resaltado de la selección

**Files:**
- Modify: `crates/dolf-render/src/grid.rs`
- Test: `crates/dolf-render/tests/grid.rs`, nuevo golden `tests/golden/selection.png`

**Interfaces:**
- Consumes: `CellFlags::SELECTED` (Task 1).
- Produces:
  - `pub const SELECTION_BG: Rgb = Rgb { r: 0x26, g: 0x4F, b: 0x78 }`, junto al color del
    cursor;
  - una celda con `SELECTED` se dibuja con fondo `SELECTION_BG` y su color de texto, incluidos los
    dos huecos de un carácter ancho;
  - el cursor se sigue dibujando encima.

- [ ] **Step 1: Tests que fallan** (WARP, como los goldens del 3.1)

```rust
#[test] fn selection_highlight() { /* frame 10x2 "hello"/"漢字", celdas 1..=3 de la fila 0 y el ancho de la fila 1 con SELECTED → golden selection.png */ }
#[test] fn selected_cell_uses_selection_background() { /* píxel del centro del fondo de una celda SELECTED ≈ SELECTION_BG (tolerancia de los goldens); una no seleccionada ≈ #000000 */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-render --test grid selection` · Expected: FAIL.
- [ ] **Step 3: Implementar** (en la construcción de instancias; sin cambios de shader si el fondo
  ya va por instancia; si hace falta tocar el shader, regenerar con `cargo xtask shaders`).
- [ ] **Step 4: Verificar** — Run: `cargo test -p dolf-render` y `cargo xtask shaders --check` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(render): highlight selected cells"`

---

### Task 5: `dolf-window` — eventos de ratón, captura, cursor y diálogos

**Files:**
- Create: `crates/dolf-window/src/mouse.rs` (lógica pura: `ClickCounter`, `DragTimer`), `src/dialog.rs`
- Modify: `crates/dolf-window/src/events.rs`, `src/window.rs`, `src/lib.rs`, `Cargo.toml` (features que falten)
- Test: unitarios en `mouse.rs` y `events.rs`; `crates/dolf-window/tests/window.rs`

**Interfaces:**
- Produces:
  - `pub enum MouseButton { Left, Middle, Right }`.
  - `pub struct MouseButtons { pub left: bool, pub middle: bool, pub right: bool }` (`Default`).
  - Nuevas variantes de `WindowEvent`. `x`/`y` están en píxeles físicos del área cliente y pueden
    salir de ella con captura:
    - `MouseDown { button: MouseButton, x: i32, y: i32, mods: KeyMods, clicks: u8 }`, con
      `clicks` en `1..=3`;
    - `MouseUp { button: MouseButton, x: i32, y: i32, mods: KeyMods }`;
    - `MouseMove { x: i32, y: i32, mods: KeyMods, buttons: MouseButtons }`;
    - `Wheel { x: i32, y: i32, mods: KeyMods, delta: i16 }`: unidades `WHEEL_DELTA`, positivo
      hacia arriba, coordenadas ya pasadas a cliente con `ScreenToClient`;
    - `MouseCancel`: se perdió la captura con botones pulsados (`WM_CAPTURECHANGED`, foco).
  - `KeyMods` del ratón:
    - `shift`/`ctrl` salen de `MK_SHIFT`/`MK_CONTROL` del wParam;
    - `alt` sale de `GetKeyState(VK_MENU)`;
    - `alt_gr` siempre `false`.
  - `EventQueue::push`: un `MouseMove` seguido de otro se sustituye por el último, como
    `Resized`.
  - `Window::confirm(&self, title: &str, body: &str) -> bool`:
    - `MessageBoxW` con la ventana como dueña, `MB_OKCANCEL | MB_ICONWARNING | MB_DEFBUTTON2`;
    - `true` sólo con `IDOK`;
    - se llama desde `App::event`; con la guarda de entrega puesta, los mensajes del bucle modal
      se encolan y se entregan después.
  - `Window::notify(&self, title: &str, body: &str)`: `MB_OK | MB_ICONINFORMATION`.
  - `pub enum WheelLines { Lines(u32), Page }` · `pub fn wheel_scroll_lines() -> WheelLines`:
    lee `SPI_GETWHEELSCROLLLINES` en cada llamada; `WHEEL_PAGESCROLL` da `Page`, y un fallo da
    `Lines(3)`.
  - `WM_SETCURSOR` con `HTCLIENT` pone `IDC_IBEAM`; el resto va a `DefWindowProcW`.
- Lógica pura (`pub(crate)`):
  - `ClickCounter::on_down(button, x, y, now_ms, rules: ClickRules) -> u8`. `ClickRules` lleva
    `time_ms` = `GetDoubleClickTime` y `dx`/`dy` = `SM_CXDOUBLECLK`/`SM_CYDOUBLECLK`.
    - Mismo botón, dentro del tiempo y del rectángulo centrado (±dx/2, ±dy/2): cuenta + 1.
    - Tras 3 vuelve a 1.
    - Otro botón o fuera de las reglas: 1.
    - La clase de ventana **no** lleva `CS_DBLCLKS`, para que cada pulsación llegue como
      `WM_*BUTTONDOWN`.
  - `DragTimer::update(captured: bool, inside: bool) -> TimerChange { Start, Stop, Keep }`, con
    periodo `DRAG_TIMER_MS: u32 = 50`. Cada `WM_TIMER` encola un `MouseMove` con la última
    posición y los botones.
  - `SetCapture` con la primera pulsación y `ReleaseCapture` cuando no queda ningún botón.

- [ ] **Step 1: Tests que fallan**

```rust
// mouse.rs
#[test] fn clicks_count_up_to_three_then_wrap() { /* t=0,100,200,300 mismo punto, time 500 → 1,2,3,1 */ }
#[test] fn slow_or_far_click_resets() { /* t=0, t=600 (time 500) → 1,1; t=0 y t=100 a 10 px con dx=4 → 1,1 */ }
#[test] fn other_button_resets() { /* Left t=0, Right t=50 → 1,1 */ }
#[test] fn drag_timer_runs_only_while_captured_outside() { /* (cap,out)→Start; repetir→Keep; (cap,in)→Stop; (!cap,out)→Stop; (!cap,out) otra vez→Keep */ }
// events.rs
#[test] fn consecutive_moves_coalesce() { /* push Move a, Move b → un solo evento b; Move, Down, Move → tres */ }
// tests/window.rs (ventana real, PostMessageW a la propia HWND)
#[test] fn mouse_messages_become_events() { /* WM_LBUTTONDOWN (10,20) MK_SHIFT → MouseDown Left x10 y20 shift clicks1; WM_LBUTTONUP → MouseUp */ }
#[test] fn repeated_down_counts_clicks() { /* tres WM_LBUTTONDOWN/UP seguidos en el mismo punto → clicks 1,2,3 */ }
#[test] fn wheel_coordinates_are_client_relative() { /* WM_MOUSEWHEEL con coordenadas de pantalla = origen del cliente + (5,7), delta 120 → Wheel x5 y7 delta 120 */ }
#[test] fn ibeam_cursor_over_client() { /* SendMessageW(WM_SETCURSOR, hwnd, HTCLIENT) devuelve TRUE */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-window` · Expected: FAIL.
- [ ] **Step 3: Implementar.** Añadir los mensajes de ratón a la sección de mensajes
  falsificables de la doc del crate (S11). `confirm`/`notify` no se prueban automáticamente,
  porque bloquean; se verifican a mano en Task 8.
- [ ] **Step 4: Verificar** — Run: `cargo test -p dolf-window` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(window): add mouse events, click counting, drag timer and dialogs"`

---

### Task 6: `dolf-ui` — celda bajo el puntero, máquina del ratón, atajos y plan de pegado

**Files:**
- Create: `crates/dolf-ui/src/pointer.rs`, `src/shortcuts.rs`, `src/paste.rs`
- Modify: `crates/dolf-ui/src/layout.rs`, `src/keys.rs`, `src/lib.rs`
- Test: unitarios en cada módulo

**Interfaces:**
- Consumes:
  - de `dolf-term`: `Side`, `SelectionKind`, `Scroll`, `Key`, `MouseModes`, `MouseTracking`,
    `MouseReport`, `MouseButton as TermButton`, `MouseEventKind`, `encode_paste`, `InputModes`,
    `GridSize`;
  - de `dolf-window`: `MouseButton`, `MouseButtons`, `KeyMods`, `KeyInput`, `WheelLines`;
  - de `dolf-render`: `CellMetrics`.
- Produces:
  - `layout.rs`:
    - `pub struct CellHit { pub row: i32, pub col: u16, pub side: Side }`.
      - `row` puede ser < 0 o ≥ `rows` (puntero fuera del grid con captura).
      - `col` se acota a `0..cols`.
      - `side` es `Right` si el punto está en la mitad derecha de la celda.
    - `pub fn cell_at(pos_px: (i32, i32), cell: CellMetrics, padding_px: f32, grid: GridSize) -> CellHit`.
  - `pointer.rs`:
    - `pub struct PointerContext { pub modes: MouseModes, pub has_selection: bool, pub rows: u16 }`.
    - `pub enum PointerAction`:
      - `StartSelection { row: u16, col: u16, side: Side, kind: SelectionKind }`;
      - `ExtendSelection { row: u16, col: u16, side: Side }`;
      - `FinishSelection`, `ClearSelection` y `CopyOrPaste`;
      - `Report(MouseReport)`, `Scroll(Scroll)` y `Keys { key: Key, count: u16 }`.
    - `pub struct PointerController`, con `new(wheel: WheelLines)` y estos métodos, que devuelven
      `Vec<PointerAction>`:
      - `on_down(&mut self, b: MouseButton, at: CellHit, mods: KeyMods, clicks: u8, ctx: &PointerContext)`;
      - `on_move(&mut self, at: CellHit, mods: KeyMods, buttons: MouseButtons, ctx: &PointerContext)`;
      - `on_up(&mut self, b: MouseButton, at: CellHit, mods: KeyMods, ctx: &PointerContext)`;
      - `on_wheel(&mut self, delta: i16, at: CellHit, mods: KeyMods, ctx: &PointerContext)`;
      - `set_wheel(&mut self, wheel: WheelLines)` y `cancel(&mut self)`.
  - `shortcuts.rs`:
    - `pub enum Command { Copy, Paste, Scroll(Scroll) }`;
    - `pub fn shortcut(k: &KeyInput, has_selection: bool) -> Option<Command>`.
  - `paste.rs`:
    - `pub const MAX_PASTE_BYTES: usize = 4 * 1024 * 1024;`
    - `pub const PREVIEW_LINES: usize = 5;` · `pub const PREVIEW_CHARS: usize = 80;`
    - `pub enum PastePlan { Nothing, Send, Confirm { lines: usize, preview: String }, TooLarge { bytes: usize } }`;
    - `pub fn plan_paste(text: &str, bracketed: bool) -> PastePlan`.
  - `keys.rs`: `KeyTranslator::consumed(&mut self)`. Un atajo se comió la tecla, así que el
    siguiente `WM_CHAR` se descarta **sólo si es un carácter de control** (como `ControlOnly`). Así
    `Shift+Insert`, que no genera carácter, no se traga la letra siguiente.
- Reglas del controlador. La selección es **local** si `tracking == Off` o se pulsa `Shift`; si
  no, se informa a la aplicación.
  - **Izquierdo, local:**
    - `clicks == 1` con `Shift` y selección existente → `ExtendSelection`;
    - `clicks == 1` en otro caso → `ClearSelection` (si había) + `StartSelection` de tipo
      `Simple`, o `Block` con Alt;
    - `clicks == 2` → `Word`; `clicks == 3` → `Line`.
    - Arrastrar → `ExtendSelection` con la fila acotada a `0..rows`. Por encima del grid
      (`row < 0`) emite antes `Scroll(Lines(min(-row, 5)))`; por debajo,
      `Scroll(Lines(-min(row - rows + 1, 5)))`.
    - Soltar → `FinishSelection` si había un arrastre o un clic múltiple.
  - **Derecho, local:** `CopyOrPaste` al pulsar; soltarlo no hace nada. **Central, local:** nada.
  - **Con informe a la aplicación:** pulsar, soltar y mover → `Report`, con la fila acotada y el
    botón pulsado (o `None`); `encode_mouse` filtra según el modo de seguimiento.
  - **Rueda:** acumula `delta`; cada 120 es una muesca, y el resto se guarda.
    - Con informe → un `Report` `WheelUp`/`WheelDown` por muesca.
    - Local con `alt_screen && alternate_scroll` → `Keys { Up/Down, count: muescas × líneas }`.
    - Local en otro caso → `Scroll(Lines(±muescas × líneas))`, o `PageUp`/`PageDown` con `Page`.
    - Ctrl+rueda se ignora (el zoom llegará después).
  - `cancel` olvida el arrastre y el acumulador.
- Tabla de atajos (modificadores exactos; con AltGr nunca hay atajo):

  | Tecla | Resultado |
  |---|---|
  | `Ctrl+C` | `Copy` con selección; sin selección, `None` (llega `^C`) |
  | `Ctrl+Shift+C`, `Ctrl+Insert` | `Copy` |
  | `Ctrl+V`, `Ctrl+Shift+V`, `Shift+Insert` | `Paste` |
  | `Shift+PageUp` / `Shift+PageDown` | `Scroll(PageUp)` / `Scroll(PageDown)` |
  | `Ctrl+Shift+Up` / `Ctrl+Shift+Down` | `Scroll(Lines(1))` / `Scroll(Lines(-1))` |
  | `Ctrl+Shift+Home` / `Ctrl+Shift+End` | `Scroll(Top)` / `Scroll(Bottom)` |

- Reglas de `plan_paste`:
  - se codifica con `encode_paste(text, InputModes::default())`;
  - vacío → `Nothing`;
  - más de `MAX_PASTE_BYTES` → `TooLarge`;
  - sin *bracketed paste* y con algún `\r` en el resultado → `Confirm`. `lines` cuenta los
    segmentos separados por `\r`, sin contar uno final vacío;
  - el resto → `Send`.
  - La vista previa son las primeras `PREVIEW_LINES` líneas del texto **ya saneado**, cada una
    cortada a `PREVIEW_CHARS` caracteres con `…`, unidas por `\n`, más una línea `…` si hay más.

- [ ] **Step 1: Tests que fallan**

```rust
// layout.rs
#[test] fn cell_at_maps_pixels_to_cells() { /* celda 10x20, padding 10: (15,15)→row0 col0 Left; (24,15)→col1 Left; (29,15)→col1 Right */ }
#[test] fn cell_at_outside_the_grid() { /* y = -30 → row < 0; x enorme → col = cols-1 */ }
// pointer.rs
#[test] fn left_drag_selects_locally() { /* Off: down(1 clic) → [StartSelection Simple]; move → [ExtendSelection]; up → [FinishSelection] */ }
#[test] fn click_clears_an_existing_selection() { /* has_selection: down → [ClearSelection, StartSelection ..] */ }
#[test] fn double_and_triple_click_kinds() { /* clicks 2 → Word, 3 → Line */ }
#[test] fn alt_drag_is_block() { /* alt → Block */ }
#[test] fn shift_click_extends() { /* has_selection + shift → [ExtendSelection] */ }
#[test] fn drag_above_the_grid_scrolls_and_extends() { /* move row -3 → [Scroll(Lines(3)), ExtendSelection row 0]; row -40 → Lines(5) */ }
#[test] fn right_click_is_copy_or_paste() { /* local → [CopyOrPaste]; up → [] */ }
#[test] fn mouse_mode_reports_and_shift_overrides() { /* Drag+Sgr: down → [Report Left Press]; con shift → selección local */ }
#[test] fn wheel_scrolls_history_by_notches() { /* Lines(3): delta 120 → Scroll(Lines(3)); -240 → Lines(-6); dos de 60 → nada y luego Lines(3) */ }
#[test] fn wheel_in_alt_screen_sends_arrows() { /* alt_screen+alternate_scroll, Off → Keys{Up, 3} */ }
#[test] fn wheel_with_mouse_mode_reports() { /* Click: 120 → [Report WheelUp Press] */ }
#[test] fn wheel_page_setting_pages() { /* Page: 120 → Scroll(PageUp) */ }
#[test] fn cancel_forgets_the_drag() { /* down, cancel, move → [] */ }
// shortcuts.rs
#[test] fn ctrl_c_copies_only_with_selection() { /* con → Copy; sin → None */ }
#[test] fn copy_and_paste_chords() { /* Ctrl+Shift+C, Ctrl+Insert → Copy; Ctrl+V, Ctrl+Shift+V, Shift+Insert → Paste */ }
#[test] fn scroll_chords() { /* toda la tabla de scroll */ }
#[test] fn alt_gr_is_never_a_shortcut() { /* AltGr+C, AltGr+V → None */ }
#[test] fn plain_keys_are_not_shortcuts() { /* 'c' sin mods, Ctrl+X → None */ }
// keys.rs
#[test] fn consumed_key_swallows_only_its_control_char() { /* consumed(); on_text('\u{16}') → None; consumed(); on_text('a') → Some('a') */ }
// paste.rs
#[test] fn plan_paste_single_line_sends() { /* "dir" → Send */ }
#[test] fn plan_paste_confirms_a_trailing_newline() { /* "dir\n" → Confirm { lines: 1, preview: "dir" } */ }
#[test] fn plan_paste_counts_lines() { /* "a\r\nb\nc" → Confirm { lines: 3 } */ }
#[test] fn plan_paste_bracketed_sends() { /* "a\nb", bracketed → Send */ }
#[test] fn plan_paste_empty_after_sanitizing() { /* "\u{1b}\u{7}" → Nothing */ }
#[test] fn plan_paste_too_large() { /* "x" * (MAX_PASTE_BYTES + 1) → TooLarge */ }
#[test] fn preview_is_sanitized_and_truncated() { /* 7 líneas, una de 100 chars con "\u{202E}" → 5 líneas, la larga con 80 chars + "…", sin U+202E, línea final "…" */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-ui` · Expected: FAIL.
- [ ] **Step 3: Implementar.**
- [ ] **Step 4: Verificar** — Run: `cargo test -p dolf-ui` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(ui): add pointer, shortcut and paste-planning logic"`

---

### Task 7: `dolf-app` — conectar selección, portapapeles, scroll y ratón

**Files:**
- Create: `crates/dolf-app/src/host.rs`
- Modify: `crates/dolf-app/src/app.rs`, `src/main.rs` (opción `--test-host-dir`), `crates/dolf-uiprobe/src/lib.rs`
- Test: `crates/dolf-app/tests/app.rs`, `tests/common/mod.rs`; unitarios en `host.rs` y `main.rs`

**Interfaces:**
- Consumes: todo lo producido por las Tasks 1-6; `dolf_platform::clipboard` (Task 3).
- Produces:
  - `host.rs`:
    - `pub(crate) enum ClipboardRead { Text(String), Empty, TooLarge, Unavailable }`.
    - `pub(crate) trait Host` con:
      - `fn read_clipboard(&mut self) -> ClipboardRead`;
      - `fn write_clipboard(&mut self, window: &Window, text: &str) -> bool`;
      - `fn confirm(&mut self, window: &Window, title: &str, body: &str) -> bool`;
      - `fn notify(&mut self, window: &Window, title: &str, body: &str)`.
    - `RealHost`: `dolf_platform::clipboard` con `MAX_PASTE_BYTES` y la HWND como dueña, más
      `Window::confirm`/`notify`.
    - `TestHost`, sólo con `#[cfg(debug_assertions)]`. Usa archivos del directorio:
      - lee `clipboard.txt` (UTF-8; si falta, `Empty`) y lo sobrescribe al copiar;
      - `confirm` responde según `confirm-answer` (`yes`/`no`; si falta, `no`);
      - cada diálogo añade una línea a `dialogs.log`: `confirm <lines>` o `notify`.
  - `pub(crate) fn osc52_accepted(focused: bool) -> bool` (S9).
  - `dolf-uiprobe`:
    - `pub fn post_mouse(hwnd: isize, owner_pid: u32, msg: u32, wparam: usize, x: i32, y: i32) -> Result<(), PlatformError>`;
      rechaza cualquier `msg` que no sea `WM_MOUSEMOVE`, `WM_[LRM]BUTTON{DOWN,UP}` o
      `WM_MOUSEWHEEL`, y comprueba el dueño como `post_key`;
    - `pub fn window_dpi(hwnd: isize) -> u32`.
- Comportamiento en `app.rs` (fija los mensajes del diálogo; textos de la UI en inglés):
  - **Teclas:**
    - primero `shortcut(&key, has_selection)`; si devuelve algo, se llama a
      `KeyTranslator::consumed()` y se ejecuta el comando;
    - si no, se usa la traducción de siempre;
    - toda tecla enviada al PTY quita la selección y, si la vista está desplazada, vuelve abajo
      (`Scroll::Bottom`).
  - **`Copy`:** `selection_text` → `host.write_clipboard`. Una copia explícita (atajo o clic
    derecho) quita la selección; la de copiar al seleccionar (`FinishSelection`) la deja.
  - **`Paste`**, desde un atajo o desde `CopyOrPaste` sin selección:
    - se lee el portapapeles y se aplica `plan_paste(texto, bracketed_paste)`;
    - `Send` → `Session::paste`, vuelta abajo y selección quitada;
    - `Confirm` → `host.confirm("Paste", body)`, y si es `true`, igual que `Send`. El cuerpo es
      `"Paste this line? It ends with a line break, so it runs as soon as it is pasted.\n\n{preview}"`
      si `lines == 1`, y si no
      `"Paste {lines} lines? Each one runs as a command as soon as it is pasted.\n\n{preview}"`;
    - `TooLarge` → `host.notify("Paste", "The clipboard text is too large to paste (limit 4 MiB).")`;
    - `Empty`, `Unavailable` y `Nothing` → nada; un `debug!` sin contenido.
  - **Ratón:**
    - `cell_at` con las métricas, `padding_px(dpi)` y el grid, y después `PointerController`;
    - las acciones de selección usan `viewport_point` y `start_selection`/`update_selection`;
    - `Report` → `encode_mouse` + `Session::write`; `Scroll` → `Terminal::scroll`;
      `Keys` → `send_key` repetido;
    - tras cualquier cambio visible, `render_into` + `redraw()`;
    - `MouseCancel` y la pérdida de foco llaman a `PointerController::cancel`.
  - **Foco:** `encode_focus` → `Session::write`.
  - **Rueda:** antes de cada `Wheel` se llama a `PointerController::set_wheel(wheel_scroll_lines())`.
    `SystemParametersInfoW` es barato, y así un cambio del ajuste de Windows se aplica sin
    reiniciar.
  - **OSC 52 (`ClipboardStore`):** `take_clipboard`. Si `osc52_accepted(focused)`, se escribe en
    el portapapeles; si no, se descarta con `debug!(len)`.
- Opción `--test-host-dir <dir>` sólo con `debug_assertions` (S10), parseada como `--metrics-dir`.

- [ ] **Step 1: Tests que fallan**

```rust
// main.rs
#[test] fn test_host_dir_must_be_absolute_and_existing() { /* relativa → Err; inexistente → Err; tempdir → Ok */ }
// host.rs
#[test] fn osc52_store_needs_focus() { /* osc52_accepted(true) && !osc52_accepted(false) */ }
#[test] fn test_host_answers_from_files() { /* sin confirm-answer → false; "yes" → true; dialogs.log con "confirm 2" */ }
// tests/app.rs (cmd, --test-host-dir; coordenadas con window_dpi + padding; ningún foco robado)
#[test] fn triple_click_copies_the_line() { /* teclear "cls&echo DOLFMARK" + Enter; reintentar hasta 5 s: triple clic en la fila 0 → clipboard.txt == "DOLFMARK" */ }
#[test] fn right_click_pastes_a_single_line() { /* clipboard.txt "title DOLFPASTE"; clic derecho sin selección; Enter → título "DOLFPASTE" */ }
#[test] fn multiline_paste_asks_and_cancel_sends_nothing() { /* "title DOLFA\r\ntitle DOLFB\r\n", sin answer → clic derecho → dialogs.log "confirm 2"; 1 s después el título no es DOLFB; escribir "yes" → clic derecho → título DOLFB */ }
#[test] fn paste_of_unavailable_clipboard_does_nothing() { /* sin clipboard.txt → clic derecho → sin diálogo, la app sigue viva y responde (title X funciona) */ }
#[test] fn wheel_scrolls_the_history_and_typing_snaps_back() { /* "for /l %i in (1,1,200) do @echo %i" + Enter; captura A; WM_MOUSEWHEEL +120 → captura B ≠ A (bounded wait); teclear una letra → la captura vuelve a mostrar la pantalla viva (≠ B) */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-app` · Expected: FAIL.
- [ ] **Step 3: Implementar.** `ui_probe` sigue fuera de las dependencias normales (S4; el test
  `cargo tree` existente lo vigila).
- [ ] **Step 4: Verificar** — Run: `cargo test -p dolf-app` y `cargo xtask ci` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(app): wire selection, clipboard, scrolling and mouse reporting"`

---

### Task 8: Documentación, medición y cierre del hito 3.2a

**Files:**
- Modify: `docs/architecture/ARCHITECTURE.md`, `docs/roadmap.md`, `README.md`

- [ ] **Step 1: Medir** — Run: `cargo xtask bench` · Expected: exit 0, todos los presupuestos
  en verde. En particular, `gui_idle_presents = 0`: el ratón no añade trabajo en reposo.
- [ ] **Step 2: Documentar.**
  - **ARCHITECTURE:**
    - API de selección y de ratón de `dolf-term`, `dolf_platform::clipboard`, eventos de ratón
      de `dolf-window` y lógica de `dolf-ui`;
    - reglas S8-S11 en §9;
    - decisiones nuevas (D32 en adelante):
      - selección en el motor;
      - `MessageBoxW` como diálogo provisional hasta que el 3.3 tenga diálogos propios;
      - OSC 52 sólo con foco;
      - 4 MiB como límite de pegado;
      - copiar al seleccionar;
      - el 3.2 se divide en 3.2a y 3.2b;
    - valores medidos.
  - **README:** tabla de atajos y comportamiento del ratón.
  - **Roadmap:** 3.2a completado; el siguiente es el 3.2b.
- [ ] **Step 3: Lista de pruebas manuales para el usuario** (en el informe; no las hace un agente):
  - seleccionar con arrastre, doble clic y triple clic, y pegar en el Bloc de notas;
  - `Ctrl+C` sin selección interrumpe `ping -t`;
  - pegar varias líneas en PowerShell (aparece el diálogo; Cancelar no envía nada);
  - rueda en el historial y en `vim`/`less` dentro de WSL, si está instalado;
  - ratón en una TUI;
  - ejecutar a mano `write_then_read_round_trip` (sobrescribe el portapapeles).
- [ ] **Step 4: Commit** — `git commit -m "docs: record milestone 3.2a"`
