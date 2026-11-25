# DolfTerm Fase 3, hito 3.2b (teclado completo, IME, emoji y pendientes) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `dolfterm.exe` envía el teclado completo a las aplicaciones de consola con el modo
`win32-input-mode` de ConPTY, admite IME (composición en línea en el cursor), dibuja emoji en
color y cierra los pendientes de las auditorías del 3.1 y del 3.2a, sin romper ningún
presupuesto.

**Architecture:**
- `dolf-term`:
  - detecta el modo 9001 que pide ConPTY con un escáner pasivo del flujo, porque el motor no lo
    conoce;
  - gana el codificador `CSI Vk;Sc;Uc;Kd;Cs;Rc _`.
- `dolf-window`:
  - entrega también las teclas soltadas, el bit de tecla extendida y el estado de control de
    Win32;
  - traduce los mensajes IME (IMM32) a eventos de composición.
- `dolf-ui` decide, en lógica pura, qué se envía en cada modo y cómo se superpone la
  composición al frame.
- `dolf-render` gana un atlas de color perezoso para los emoji: sólo existe si aparece uno.
- `dolf-app` conecta todo y activa `ExtensionPointDisable`.

**Tech Stack:** Rust 1.100.0 (edición 2024); `windows` 0.62 / `windows-sys` (sólo *features*
nuevas); `alacritty_terminal` 0.26. Crate nuevo permitido: `unicode-width`, que ya está en el
árbol vía `alacritty_terminal` (misma versión; MIT/Apache-2.0).

**Spec:** `docs/superpowers/specs/2026-11-25-fase-3-interfaz-design.md`. Este plan cubre:
- §6.1, IME, *fallback* y anchos;
- §11, `win32-input-mode`;
- §10, hito 3.2b, con las enmiendas de abajo.

Pendientes: `docs/audits/2026-fase-3-1.md` §4 (los del 3.2) y `docs/audits/2026-fase-3-2a.md` §4.

## Enmiendas a la spec (se escriben en la spec en la Task 8)

- **E1 — IME con IMM32 en lugar de TSF.**
  - Windows 11 sirve todas sus IME a través de IMM32 (capa CUAS). Implementar `ITextStoreACP`
    en Rust son miles de líneas de COM delicado, y la regla del usuario es "ligero y rápido".
  - La composición se dibuja en línea en el cursor y la ventana de candidatos se coloca junto a
    él, como pide §6.1.
  - TSF se reevalúa cuando existan campos de texto propios (3.3/3.4).
- **E2 — La búsqueda (`Ctrl+Shift+F`) pasa al 3.3.**
  - Necesita una caja de texto, que no existe hasta que el 3.3 construya el `Canvas` de la UI.
  - El motor ya tiene `Terminal::search`, desde la Fase 2.

## Global Constraints

- Sólo Windows 11 22H2+ (`MIN_WINDOWS_BUILD = 22_621`); target `x86_64-pc-windows-msvc`;
  `rust-toolchain.toml` 1.100.0; edición 2024; `[lints] workspace = true`.
- `unsafe` sólo en `dolf-platform`, `dolf-conpty`, `dolf-render`, `dolf-window` y
  `dolf-uiprobe`, cada bloque con `// SAFETY:`. `dolf-term`, `dolf-ui` y `dolf-app` sin
  `unsafe`.
- Sin `unwrap()` fuera de tests; `thiserror` en librerías, `anyhow` sólo en binarios, `tools/*` y
  `xtask`.
- **Dependencias:** sólo se admite `unicode-width`, ya presente en el árbol, y *features* de
  `windows`/`windows-sys`. `cargo deny check` en verde.
- **Logs (D24):** nunca contenido del terminal, texto tecleado, texto de composición IME,
  títulos, portapapeles, rutas del usuario ni argumentos. Sólo ids, longitudes, códigos y
  tiempos.
- **Cero trabajo en reposo:** sin timers, frames ni hilos que despierten sin evento.
- **Ningún test ni herramienta inyecta entrada global:** nada de `SendInput`, `keybd_event`,
  `mouse_event`, `SetCursorPos`, `SendKeys`, `SetForegroundWindow` ni `SetFocus` sobre ventanas
  ajenas. La entrada simulada se envía con `PostMessageW`/`SendMessageW` sólo a una HWND del
  proceso bajo prueba.
- Ningún test automático escribe ni vacía el portapapeles real.
- Código, identificadores, comentarios, textos de la UI y commits en inglés; documentación en
  español.
- **Commits sin ninguna atribución a Claude** (sin `Co-Authored-By`, sin `Claude-Session`).
- `cargo xtask ci` en verde antes de cada commit; commits convencionales.
- Los atajos de la spec §6.1 (implementados en el 3.2a) siguen teniendo prioridad en los dos
  modos de teclado.
- **Presupuestos (spec §8), sin cambios:**
  - memoria privada en reposo ≤ 60 MiB, **sin emoji en pantalla**;
  - primer frame ≤ 200 ms;
  - tecla → Present p95 ≤ 20,7 ms;
  - CPU en reposo ≤ 10 ms en 10 s;
  - 0 frames en reposo;
  - latencia de UI bajo inundación p95 ≤ 50 ms;
  - crecimiento en inundación ≤ 20 MiB;
  - 0 muestras perdidas.

## Seguridad (continúa S1-S11)

- **S12 — `win32-input-mode` sólo lo activa el PTY** (Task 1):
  - el modo cambia sólo con `CSI ? 9001 h/l` en la salida de la sesión;
  - el escáner es pasivo: no modifica bytes ni retiene datos más allá de una secuencia CSI
    acotada a 64 bytes; lo que excede se abandona;
  - una aplicación dentro de la sesión puede activarlo igual que ConPTY. El efecto es sólo
    cambiar la codificación de teclas que van a esa misma sesión.
  - Test: `win32_mode_scanner_ignores_oversized_csi`.
- **S13 — Composición IME** (Tasks 2 y 6):
  - el texto de composición no se registra;
  - se acota a 256 caracteres, y se ignora lo que sobra;
  - sólo se envía al PTY el texto **confirmado** (`GCS_RESULTSTR`), nunca el provisional.
  - Test: `ime_result_is_sent_and_composition_is_not`.
- **S14 — `ExtensionPointDisable`** (Task 6). `harden_gui_process` lo activa. Bloquea:
  - las DLL de AppInit;
  - los *hooks* globales de ventana inyectados en DolfTerm;
  - las LSP de Winsock;
  - las IME heredadas (no TSF).

  Las IME de Microsoft en Windows 11 son TSF y siguen funcionando; se comprueba a mano en la
  Task 8. Test: `gui_mitigations_are_active` comprueba también este flag.
- **S15 — Manifiesto con `longPathAware`** (Task 6). Así las rutas largas de
  `starting_directory` y de la config no fallan. Test: `manifest_requests_as_invoker` busca
  también `longPathAware`.

## Review Focus

1. **Una aplicación de consola nativa (PowerShell/PSReadLine, cmd) con `win32-input-mode`
   activo.** Deben funcionar las letras, `Ctrl+C` (interrumpe), `AltGr`, las teclas muertas
   (´+e = é), Alt+numpad (Alt+0233 = é) e Intro del teclado numérico, sin caracteres duplicados
   ni perdidos. Tests:
   - Task 3: `win32_dead_key_composition_is_one_char`, `alt_numpad_result_is_sent_once`;
   - Task 6: `win32_mode_typing_reaches_the_shell`.
2. **Componer con una IME y pulsar Esc:** no se envía nada al PTY y la superposición
   desaparece. Test (Task 3): `cancelled_composition_clears_overlay`.
3. **Un emoji en pantalla y luego `cls`:** el atlas de color puede quedarse, pero la memoria no
   crece sin límite si llegan miles de emoji distintos (expulsión LRU). Test (Task 4):
   `color_atlas_evicts_when_full`.
4. **Pegar o escribir mientras ConPTY cambia de modo 9001** (al arrancar la shell): ninguna
   tecla se pierde ni se envía en los dos formatos. Test (Task 1):
   `mode_switch_split_across_chunks`.
5. **Un `WM_ENTERSIZEMOVE` falsificado sin `WM_EXITSIZEMOVE`:** el temporizador modal no queda
   vivo para siempre (CPU en reposo). Test (Task 5): `spoofed_enter_size_move_timer_is_bounded`.

---

## File Structure

```
crates/dolf-term/src/win32_input.rs  src/terminal.rs  src/lib.rs  tests/win32_input.rs   # Task 1
crates/dolf-window/src/events.rs  src/window.rs  src/ime.rs  tests/window.rs            # Task 2 (+ Task 5)
crates/dolf-ui/src/keys.rs  src/win32_keys.rs  src/composition.rs                       # Task 3
crates/dolf-render/src/atlas.rs  src/color_atlas.rs  src/grid.rs  shaders/*  tests/*      # Task 4
crates/dolf-window/src/window.rs  src/run.rs                                            # Task 5 (pendientes de ventana)
crates/dolf-app/src/app.rs  src/input.rs  dolfterm.exe.manifest  crates/dolf-platform/src/harden.rs   # Task 6
crates/dolf-ui/src/pointer.rs  crates/dolf-platform/src/clipboard.rs  tests varios       # Task 7 (pendientes 3.2a)
docs/*                                                                                   # Task 8
```

---

### Task 1: `dolf-term` — detección del modo 9001 y codificador `win32-input-mode`

**Files:**
- Create: `crates/dolf-term/src/win32_input.rs`
- Modify: `crates/dolf-term/src/terminal.rs`, `src/lib.rs`
- Test: `crates/dolf-term/tests/win32_input.rs`

**Interfaces:**
- Produces:
  - `pub struct Win32Key { pub vk: u16, pub scan: u16, pub unicode: u16, pub down: bool, pub repeat: u16, pub control: u32 }`
    (`Debug, Clone, Copy, PartialEq, Eq`). `unicode` es una unidad UTF-16 (0 si no hay).
    `control` sigue la máscara de `dwControlKeyState` de Win32.
  - Constantes de control: `RIGHT_ALT_PRESSED = 0x01`, `LEFT_ALT_PRESSED = 0x02`,
    `RIGHT_CTRL_PRESSED = 0x04`, `LEFT_CTRL_PRESSED = 0x08`, `SHIFT_PRESSED = 0x10`,
    `NUMLOCK_ON = 0x20`, `SCROLLLOCK_ON = 0x40`, `CAPSLOCK_ON = 0x80`, `ENHANCED_KEY = 0x100`.
  - `pub fn encode_win32_key(k: &Win32Key) -> Vec<u8>`: siempre los seis campos, en decimal:
    `ESC [ vk ; scan ; unicode ; down(1/0) ; control ; repeat _`.
  - `Terminal::win32_input_mode(&self) -> bool`.
- Escáner pasivo (`pub(crate) struct ModeScanner`) que ve los mismos bytes que el motor, antes
  del guardián OSC:
  - reconoce `CSI ? P1 ; P2 ; … h|l` y aplica el 9001 si aparece entre los parámetros;
  - sobrevive a cortes de bloque en cualquier byte;
  - abandona un CSI de más de 64 bytes (S12);
  - RIS (`ESC c`) apaga el modo.

- [ ] **Step 1: Tests que fallan**

```rust
#[test] fn encodes_all_six_fields() { /* vk 0x41, scan 0x1E, 'a', down, control 0, repeat 1 → b"\x1b[65;30;97;1;0;1_" */ }
#[test] fn encodes_key_up_and_ctrl_c() { /* vk 0x43, scan 0x2E, unicode 3, down=false, LEFT_CTRL, rep 1 → b"\x1b[67;46;3;0;8;1_" */ }
#[test] fn encodes_enhanced_numpad_enter() { /* vk 0x0D, scan 0x1C, 13, down, ENHANCED_KEY, 1 → b"\x1b[13;28;13;1;256;1_" */ }
#[test] fn mode_follows_decset() { /* advance "\x1b[?9001h" → true; "\x1b[?9001l" → false */ }
#[test] fn mode_in_a_parameter_list() { /* "\x1b[?1004;9001h" → true */ }
#[test] fn mode_switch_split_across_chunks() { /* "\x1b[?90" + "01h" → true; cada byte por separado → true */ }
#[test] fn win32_mode_scanner_ignores_oversized_csi() { /* "\x1b[?" + 100 dígitos + "9001h" → false, y el texto siguiente se renderiza */ }
#[test] fn reset_turns_the_mode_off() { /* on; "\x1bc" → false */ }
#[test] fn other_private_modes_do_not_toggle_it() { /* "\x1b[?900h", "\x1b[?19001h" → false */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-term --test win32_input` · Expected: FAIL.
- [ ] **Step 3: Implementar.** El escáner no altera los bytes que llegan al motor; el motor
  sigue ignorando el 9001.
- [ ] **Step 4: Verificar** — Run: `cargo test -p dolf-term` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(term): detect win32-input-mode and encode win32 key events"`

---

### Task 2: `dolf-window` — teclas soltadas, estado de control e IME (IMM32)

**Files:**
- Create: `crates/dolf-window/src/ime.rs`
- Modify: `crates/dolf-window/src/events.rs`, `src/window.rs`, `src/lib.rs`, `Cargo.toml` (feature `Win32_UI_Input_Ime`)
- Test: unitarios en `events.rs`/`ime.rs`; `crates/dolf-window/tests/window.rs`

**Interfaces:**
- Produces:
  - `KeyInput` gana tres campos:
    - `pub extended: bool`: bit 24 del lParam;
    - `pub control: u32`: máscara `dwControlKeyState`, calculada con
      `GetKeyState(VK_LMENU/VK_RMENU/VK_LCONTROL/VK_RCONTROL/VK_SHIFT/VK_NUMLOCK/VK_SCROLL/VK_CAPITAL)`
      más `ENHANCED_KEY` si es extendida. Con AltGr quedan `RIGHT_ALT | LEFT_CTRL`, como Windows;
    - `pub unicode: Option<char>`: el carácter que produce la tecla con el estado actual, sin
      consumir la tecla muerta (igual que `base_char`, pero con todos los modificadores);
      `None` si no hay.

    Se mantienen los campos existentes.
  - Nuevas variantes de `WindowEvent`:
    - `KeyUp(KeyInput)`, para `WM_KEYUP`/`WM_SYSKEYUP` (sin `repeat`);
    - `ImeComposition { text: String, cursor: usize }` (`cursor` en caracteres);
    - `ImeCommit(String)`;
    - `ImeEnd`.
  - **IMM32:**
    - `WM_IME_STARTCOMPOSITION` se consume, sin ventana de composición del sistema.
    - `WM_IME_COMPOSITION`:
      - con `GCS_COMPSTR` encola `ImeComposition`, con el texto acotado a
        `MAX_COMPOSITION_CHARS = 256` (S13);
      - con `GCS_RESULTSTR` encola `ImeCommit`;
      - en los dos casos se devuelve 0 sin `DefWindowProcW`, así no se generan
        `WM_IME_CHAR`/`WM_CHAR` duplicados.
    - `WM_IME_ENDCOMPOSITION` encola `ImeEnd`.
  - `Window::set_ime_area(&self, x: i32, y: i32, line_height: i32)`: `ImmSetCompositionWindow`
    con `CFS_POINT` e `ImmSetCandidateWindow` con `CFS_EXCLUDE`, en píxeles cliente físicos.
  - El texto de composición nunca se registra en logs.

- [ ] **Step 1: Tests que fallan**

```rust
#[test] fn key_up_is_delivered() { /* WM_KEYUP vk 'A' → KeyUp{vk 0x41} */ }
#[test] fn extended_bit_is_exposed() { /* WM_KEYDOWN VK_RETURN con bit 24 → extended=true y control & 0x100 */ }
#[test] fn composition_text_is_bounded() { /* lógica pura de ime.rs: 300 chars → 256 */ }
#[test] fn ime_start_composition_is_consumed() { /* SendMessageW(WM_IME_STARTCOMPOSITION) a la propia ventana → no llama DefWindowProc (devuelve 0) y no hay evento de texto */ }
#[test] fn set_ime_area_does_not_fail_without_ime() { /* llamada en ventana real sin IME activa: no pánico */ }
```

Ningún test puede activar una IME real (haría falta entrada global). La lectura de
`ImmGetCompositionStringW` se aísla en una función que recibe los bytes, y se prueba con datos
fabricados: `composition_from_utf16_units`.

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-window` · Expected: FAIL.
- [ ] **Step 3: Implementar.** Actualizar la doc de mensajes falsificables con los mensajes IME:
  un `WM_IME_COMPOSITION` falsificado sólo puede leer el contexto IME de la propia ventana.
- [ ] **Step 4: Verificar** — Run: `cargo test -p dolf-window` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(window): deliver key-ups, control state and IME composition"`

---

### Task 3: `dolf-ui` — enrutado de teclas en modo win32 y superposición de la composición

**Files:**
- Create: `crates/dolf-ui/src/win32_keys.rs`, `src/composition.rs`
- Modify: `crates/dolf-ui/src/lib.rs`, `Cargo.toml` (`unicode-width`)
- Test: unitarios en cada módulo

**Interfaces:**
- Consumes:
  - de `dolf-term`: `Win32Key`, `RenderFrame`, `RenderCell`, `CellFlags`;
  - de `dolf-window` (Task 2): `KeyInput` con `extended`, `control`, `unicode`, y `KeyUp`.
- Produces:
  - `pub struct Win32KeyTranslator`, con `Default` y estos métodos, que devuelven
    `Vec<Win32Key>`:
    - `on_key_down(&mut self, k: &KeyInput)`: un evento con `unicode` = `k.unicode` como unidad
      UTF-16 (0 si `None` o fuera del BMP) y `repeat` 1. Si la tecla produce texto que llegará
      por `WM_CHAR` (letra normal, tecla muerta), el carácter se toma de `WM_CHAR` y la
      pulsación se envía con `unicode` 0.
    - `on_key_up(&mut self, k: &KeyInput)`: el evento con `down: false`.
    - `on_text(&mut self, ch: char)`: el texto que llega por `WM_CHAR` sin pulsación propia
      (composición de tecla muerta, Alt+numpad, IME confirmada). Por cada unidad UTF-16 se
      emite un par pulsar/soltar con `vk` 0, `scan` 0 y `control` 0. Los pares sustitutos van
      como dos pares, uno por unidad.
    - `consumed(&mut self)`: igual que `KeyTranslator::consumed` (el atajo se comió la tecla y su
      `WM_CHAR` de control se descarta, también tras un reinicio por pérdida de foco).
    - `reset(&mut self)`.
  - Ninguna unidad sale dos veces: si una pulsación ya llevaba `unicode`, su `WM_CHAR` se descarta.
  - `pub struct Composition { pub text: String, pub cursor: usize }`.
  - `pub fn overlay_composition(frame: &mut RenderFrame, comp: &Composition, at: (u16, u16))`.
    Pinta el texto desde la celda del cursor `at` hacia la derecha:
    - con `CellFlags::UNDERLINE`;
    - los anchos los da `unicode-width`, y un ancho 2 ocupa la celda y su `WIDE_SPACER`;
    - lo que no cabe en la fila se corta, sin pasar a la siguiente;
    - el cursor del frame se mueve a la posición `cursor` de la composición.

- [ ] **Step 1: Tests que fallan**

```rust
// win32_keys.rs
#[test] fn letter_is_one_down_and_one_up() { /* down 'A' (unicode 'a') → 1 evento con 'a'; WM_CHAR 'a' → nada; up → 1 evento down=false */ }
#[test] fn ctrl_c_carries_its_control_char() { /* down 'C' ctrl (unicode '\u{3}') → unicode 3, control LEFT_CTRL; WM_CHAR 0x03 → nada */ }
#[test] fn win32_dead_key_composition_is_one_char() { /* down VK_OEM_7 (muerta, unicode None) → evento unicode 0; down 'E' (unicode None) + WM_CHAR 'é' → exactamente un par con 'é' */ }
#[test] fn alt_numpad_result_is_sent_once() { /* teclas numpad con Alt → eventos con unicode 0; WM_CHAR 'é' tras soltar Alt → un par con 'é' */ }
#[test] fn surrogate_pair_is_two_units() { /* on_text('😀') → 4 eventos (2 unidades × pulsar/soltar) */ }
#[test] fn consumed_shortcut_char_is_dropped() { /* consumed(); reset(); on_text('\u{16}') → [] */ }
// composition.rs
#[test] fn composition_is_underlined_at_the_cursor() { /* frame 10x2, cursor (1,2), "ab" → celdas (1,2),(1,3) 'a','b' con UNDERLINE */ }
#[test] fn wide_composition_uses_two_cells() { /* "漢" → celda WIDE + WIDE_SPACER */ }
#[test] fn composition_is_cut_at_row_end() { /* cursor col 8 en 10 cols, "abcd" → sólo 'a','b' */ }
#[test] fn cancelled_composition_clears_overlay() { /* lógica: Composition vacía → frame igual al original */ }
#[test] fn ime_result_is_sent_and_composition_is_not() { /* tabla: ImeComposition no produce Win32Key ni KeyEvent; ImeCommit("日本") produce texto (on_text por char) */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-ui` · Expected: FAIL.
- [ ] **Step 3: Implementar.**
- [ ] **Step 4: Verificar** — Run: `cargo test -p dolf-ui` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(ui): add win32 key translation and IME composition overlay"`

---

### Task 4: `dolf-render` — emoji en color y glifos anchos con atlas de una columna

**Files:**
- Create: `crates/dolf-render/src/color_atlas.rs`
- Modify: `crates/dolf-render/src/atlas.rs`, `src/grid.rs`, `src/text.rs`, `shaders/grid.hlsl` (+ `.cso` con `cargo xtask shaders`)
- Test: `crates/dolf-render/tests/atlas.rs`, `tests/grid.rs`, goldens nuevos

**Interfaces:**
- Produces:
  - `ColorAtlas` (`pub(crate)`):
    - textura RGBA8 premultiplicada, creada **sólo** cuando aparece el primer glifo de color;
    - expulsión LRU como `GlyphAtlas`, con capacidad
      `COLOR_ATLAS_CELLS: usize = 256` celdas dobles.
  - **Detección de glifos de color:**
    - `IDWriteFactory4::TranslateColorGlyphRun` sobre el glifo resuelto por el *fallback*
      (Segoe UI Emoji);
    - formatos aceptados: COLR/CPAL y bitmaps (`DWRITE_GLYPH_IMAGE_FORMATS_COLR | PNG | …`),
      según lo que admita D2D (`ID2D1DeviceContext4::DrawColorBitmapGlyphRun` /
      `DrawGlyphRun` por capa);
    - se rasteriza en la CPU/WARP como el atlas actual. La spec del 3.1 dice que el SVG en GPU
      perdía memoria: no se usa el camino SVG.
  - **Grid:**
    - la instancia gana un bit de color;
    - el *pixel shader* muestrea el atlas de color e ignora el color de texto de la celda;
    - un glifo de color ocupa siempre dos celdas si su celda es `WIDE`.
  - Glifo ancho con un atlas de una sola columna: el atlas crece a dos columnas en lugar de
    fallar (pendiente del 3.1).
  - Test del *fallback* con una familia a la que de verdad le falte el glifo: usar un carácter
    que Cascadia Mono no tiene (`漢`) en lugar de `0` (pendiente del 3.1).

- [ ] **Step 1: Tests que fallan**

```rust
#[test] fn color_atlas_is_not_created_without_emoji() { /* frame ASCII → ColorAtlas inexistente (contador interno 0) */ }
#[test] fn emoji_is_drawn_in_colour() { /* "😀" en celda ancha → golden emoji.png; píxel central con saturación > 0 (no gris) */ }
#[test] fn color_atlas_evicts_when_full() { /* COLOR_ATLAS_CELLS + 10 emoji distintos → len() ≤ capacidad, sin error */ }
#[test] fn wide_glyph_in_single_column_atlas() { /* with_capacity_cells(1) + "漢" → Ok y slot de dos celdas */ }
#[test] fn fallback_glyph_comes_from_another_family() { /* "漢" con Cascadia Mono → píxeles no vacíos (golden fallback actualizado si cambia) */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-render` · Expected: FAIL.
- [ ] **Step 3: Implementar.** Mirar los goldens nuevos con la herramienta de lectura de
  imágenes antes de fijarlos.
- [ ] **Step 4: Verificar** — Run: `cargo test -p dolf-render` y `cargo xtask shaders --check` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(render): draw colour emoji from a lazy colour atlas"`

---

### Task 5: `dolf-window` — pendientes de la ventana

**Files:**
- Modify: `crates/dolf-window/src/window.rs`, `src/run.rs`, `src/mouse.rs`, `src/events.rs`
- Test: `crates/dolf-window/tests/window.rs`, unitarios

**Interfaces:**
- **Temporizador modal acotado.** Un `WM_ENTERSIZEMOVE` falsificado deja de mantener vivo el
  temporizador de 16 ms. El temporizador se para si en 2 s no ha llegado ningún
  `WM_SIZING`/`WM_MOVING`/`WM_SIZE`/`WM_WINDOWPOSCHANGED`, o si `GetCapture()` no es la ventana.
  Constante `MODAL_IDLE_LIMIT_MS: u32 = 2_000`.
- **`CREATING`** se restaura en lugar de limpiarse cuando las creaciones están anidadas.
- **`Window::create` llamado dentro de un mensaje enviado desde otro hilo:** documentar que
  falla y por qué. Si es trivial, devolver un error claro.
- **Ratón falsificado** (pendientes del 3.2a):
  - un `WM_MOUSEMOVE` real cuyos `MK_*` no incluyen un botón que la ventana cree pulsado cancela
    esa pulsación (`MouseCancel`) y para el temporizador de arrastre;
  - una pulsación nueva con un botón "fantasma" pendiente vuelve a tomar la captura.
- Documentar en el tipo `MouseMove` que se descartan los movimientos consecutivos idénticos.

- [ ] **Step 1: Tests que fallan**

```rust
#[test] fn spoofed_enter_size_move_timer_is_bounded() { /* SendMessageW(WM_ENTERSIZEMOVE) sin salida; tras 2,5 s el temporizador modal ya no existe (KillTimer devuelve FALSE o contador interno) */ }
#[test] fn nested_creation_restores_creating() { /* crear una ventana dentro del WM_CREATE de otra → ambas válidas */ }
#[test] fn real_move_without_the_button_cancels_the_press() { /* WM_LBUTTONDOWN; WM_MOUSEMOVE sin MK_LBUTTON → MouseCancel */ }
#[test] fn spoofed_drag_timer_tick_is_ignored() { /* WM_TIMER con el id del arrastre sin pulsación → ningún evento */ }
#[test] fn wheel_negative_delta_and_coordinates() { /* delta -120 y punto de pantalla negativo → Wheel con delta -120 y coordenadas con signo */ }
#[test] fn ibeam_cursor_is_set() { /* tras WM_SETCURSOR/HTCLIENT, GetCursor() == LoadCursorW(IDC_IBEAM) */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-window` · Expected: FAIL.
- [ ] **Step 3: Implementar.**
- [ ] **Step 4: Verificar** — Run: `cargo test -p dolf-window` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "fix(window): bound the modal timer and heal spoofed mouse state"`

---

### Task 6: `dolf-app` — conectar teclado win32, IME, mitigaciones y manifiesto

**Files:**
- Create: `crates/dolf-app/src/input.rs`: el cableado de entrada que hoy está en `app.rs`
  (teclas, ratón, pegado, copia, foco), sin cambiar su comportamiento.
- Modify: `crates/dolf-app/src/app.rs`, `dolfterm.exe.manifest`,
  `crates/dolf-platform/src/harden.rs`
- Test: `crates/dolf-app/tests/app.rs`, unitarios

**Interfaces:**
- Consumes: Tasks 1-3; `Terminal::win32_input_mode`, `encode_win32_key`.
- **Comportamiento:**
  - **Teclas.** Los atajos van primero, como en el 3.2a. Después:
    - con `win32_input_mode()`, `Win32KeyTranslator` y `encode_win32_key` → `Session::write`;
    - si no, el `KeyTranslator` de siempre.

    La decisión se toma **por evento**, con el modo actual. Al cambiar de modo se llama a
    `reset()` en los dos traductores.
  - **`KeyUp`:** sólo se envía en modo win32.
  - **IME:**
    - `ImeComposition` → `Composition`, superpuesta con `overlay_composition` tras cada
      `render_into`. Se llama a `Window::set_ime_area` con la posición en píxeles del cursor
      (padding + celda × columna/fila) y la altura de celda;
    - `ImeCommit(text)` → el texto va al PTY por el camino de texto del modo activo, y se quita
      la superposición;
    - `ImeEnd` → se quita la superposición. La composición nunca se registra (S13).
  - **Tecla extendida.** Fuera del modo win32, Intro del teclado numérico sigue enviando `\r`;
    en modo win32 lleva `ENHANCED_KEY` (pendiente del 3.1 cerrado).
  - **`harden_gui_process`** activa además `ProcessExtensionPointDisablePolicy` (S14).
  - **Manifiesto:** `<longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>` (S15).
- Tests de interfaz:
  - Ctrl+C sólo interrumpe; no se puede probar sin foco real.
  - Posted keys no llevan Ctrl, como en el 3.2a. Las e2e usan letras y Enter.

- [ ] **Step 1: Tests que fallan**

```rust
// tests/app.rs (cmd con ConPTY, que pide 9001 al arrancar)
#[test] fn win32_mode_typing_reaches_the_shell() { /* esperar arranque; teclear "title DOLFW32" + Enter con post_key/post_char → título "DOLFW32", sin letras duplicadas (título exacto) */ }
#[test] fn gui_mitigations_are_active() { /* ampliado: ExtensionPointDisable activo */ }
#[test] fn manifest_requests_as_invoker() { /* ampliado: contiene "longPathAware" */ }
// unitarios
#[test] fn keyboard_mode_is_chosen_per_event() { /* función pura: (win32_mode, evento) → Encoded::Win32(..) | Encoded::Vt(..) */ }
#[test] fn ime_commit_goes_through_the_text_path() { /* ImeCommit("é") en modo VT → bytes "é"; en modo win32 → un par pulsar/soltar */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-app` · Expected: FAIL.
- [ ] **Step 3: Implementar.** Mover primero el cableado a `input.rs` en un commit aparte, sin
  cambios de comportamiento y con los tests en verde. Después añadir lo nuevo.
- [ ] **Step 4: Verificar** — Run: `cargo test -p dolf-app` y `cargo xtask ci` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(app): wire win32-input-mode, IME composition and new mitigations"`

---

### Task 7: Pendientes del 3.2a (ratón, portapapeles, tests)

**Files:**
- Modify: `crates/dolf-ui/src/pointer.rs`, `src/shortcuts.rs`, `crates/dolf-term/src/mouse.rs`,
  `crates/dolf-platform/src/clipboard.rs`, `Cargo.toml` de `dolf-platform`,
  `crates/dolf-app/tests/app.rs`, `crates/dolf-render/tests/grid.rs`, `crates/dolf-app/src/main.rs`

**Interfaces / reglas:**
- `PointerController`:
  - **Informes de movimiento:** sólo cuando cambia la celda o el botón. Se guarda el último
    `(row, col, button)` informado.
  - **Umbral de arrastre:** una pulsación local no empieza a seleccionar hasta que el puntero
    se aleja más de ¼ de celda del punto inicial, en x o en y.
    - `on_down` recibe la posición en píxeles además de la celda:
      `CellHit` gana `px: (i32, i32)` y `cell_px: (f32, f32)`.
    - Mientras no se pase el umbral, no hay `ExtendSelection` ni `FinishSelection`.
  - **Rueda:** si el signo de `delta` cambia, el acumulador se pone a 0 antes de sumar.
- `encode_mouse` devuelve `None` para `Press`/`Release` con `MouseButton::None`.
- **Portapapeles:**
  - un `GlobalSize` 0 → `Ok(None)`;
  - `ClipboardGuard` pasa a `!Send` (`PhantomData<*const ()>`);
  - la *feature* `Win32_UI_WindowsAndMessaging` sólo en dev-dependencies, si el código normal no
    la usa;
  - documentar que `TooLarge` cuenta la capacidad del bloque.
- **Tests débiles a reforzar:**
  - el triple clic e2e usa `echo DOLF MARK` y espera `"DOLF MARK"`;
  - el test de AltGr pone también `ctrl`, y se añade `Ctrl+Alt+C → None`;
  - el color de la selección se toma de `SELECTION_BG`;
  - modificadores del ratón al soltar, al mover y con la rueda; botón central; `WheelDown`;
    liberación SGR con botón; límite UTF-8 1982/1983;
  - rueda: varias muescas en pantalla alterna, `Page` en pantalla alterna, y que `cancel`
    reinicie el acumulador;
  - el límite exacto de 4 MiB: `Send`;
  - el caso `LEADING_WIDE_CHAR_SPACER`.
- **Tests intermitentes:**
  - `minimize_and_restore_keeps_session` espera una captura no vacía tras restaurar, con un
    límite de tiempo;
  - `bell_title_and_clipboard_events_are_coalesced_under_flood` (dolf-session) recibe el arreglo
    que haga falta, tras reproducirlo y diagnosticarlo.

- [ ] **Step 1: Tests que fallan**

```rust
#[test] fn motion_is_reported_once_per_cell() { /* Motion: dos moves en la misma celda → 1 Report */ }
#[test] fn jitter_below_a_quarter_cell_does_not_select() { /* down en (100,100) px, move a (101,100) con celda 10x20 → []; up → [] */ }
#[test] fn wheel_reversal_is_not_absorbed() { /* +60 y luego -120 → Scroll negativo inmediato */ }
#[test] fn press_with_no_button_is_not_encoded() { /* encode_mouse(Press, None) → None */ }
#[test] fn empty_global_block_is_no_text() { /* helper puro: tamaño 0 → None */ }
// + los tests reforzados de la lista
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-ui -p dolf-term -p dolf-platform` · Expected: FAIL.
- [ ] **Step 3: Implementar.** Para cada test intermitente, primero reproducir y diagnosticar
  (systematic-debugging); el arreglo va con su causa en el informe.
- [ ] **Step 4: Verificar** — Run: `cargo xtask ci` tres veces seguidas · Expected: PASS las tres.
- [ ] **Step 5: Commit** — `git commit -m "fix: close the milestone 3.2a backlog"`

---

### Task 8: Documentación, medición y cierre del hito 3.2b

**Files:**
- Modify: `docs/superpowers/specs/2026-11-25-fase-3-interfaz-design.md` (enmiendas E1 y E2;
  §10), `docs/architecture/ARCHITECTURE.md`, `docs/roadmap.md`, `README.md`
- Create: nada (la auditoría la escribe el controlador al final).

- [ ] **Step 1: Medir** — Run: `cargo xtask bench` · Expected: exit 0, todos los presupuestos en verde. La memoria en reposo no sube: sin emoji no existe el atlas de color.
- [ ] **Step 2: Documentar.**
  - **Spec:** E1, E2 y el 3.3, que gana la búsqueda.
  - **ARCHITECTURE:**
    - `win32-input-mode`, IME (IMM32) y el atlas de color;
    - reglas S12-S15 en §9;
    - decisiones nuevas (D40 en adelante);
    - valores medidos.
  - **README:** teclado completo, IME y emoji.
  - **Roadmap:** 3.2b completado; el siguiente es el 3.3, con la búsqueda incluida.
- [ ] **Step 3: Lista de pruebas manuales para el usuario** (en el informe):
  - en PowerShell y cmd: ´+e, Alt+0233, `AltGr`+Q (@) e Intro del teclado numérico;
  - `Ctrl+C` interrumpe `ping -t`;
  - si el usuario tiene una IME (japonés o chino de Microsoft): composición en el cursor,
    candidatos al lado, Esc cancela sin enviar nada;
  - `echo 😀🎉` se ve en color;
  - pegado y selección siguen como en el 3.2a.
- [ ] **Step 4: Commit** — `git commit -m "docs: record milestone 3.2b"`
