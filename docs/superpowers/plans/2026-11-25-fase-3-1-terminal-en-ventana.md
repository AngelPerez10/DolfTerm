# DolfTerm Fase 3, hito 3.1 (Terminal en ventana) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `dolfterm.exe` abre una ventana nativa de Windows 11 con una pestaña de terminal
(la shell por defecto) dibujada por GPU, con teclado, redimensionado y DPI por monitor, y
cumpliendo los presupuestos de la Fase 3 medidos por `cargo xtask bench`.

**Architecture:** cuatro crates nuevos:
- `dolf-render` (D3D11 + DXGI + DirectWrite/Direct2D; renderer del grid con atlas de glifos;
  `unsafe` COM);
- `dolf-window` (ventana Win32, bucle de mensajes y eventos crudos; `unsafe` Win32);
- `dolf-ui` (lógica segura: traducción de teclas, layout del grid, estado del panel de terminal);
- `dolf-app` (binario `dolfterm`, la composición).

`dolf-term` gana la API de lectura para el renderer (D23). Un único hilo de UI. En reposo bloquea
en `WaitMessage` y sólo dibuja cuando algo cambia.

**Tech Stack:** Rust 1.100.0 (edición 2024), `windows` 0.62 (nuevo; MIT/Apache-2.0),
`alacritty_terminal` 0.26 (vía `dolf-term`), `thiserror`, `tracing`, `anyhow` (sólo
binarios/tools), `fxc.exe` del Windows SDK (sólo en `cargo xtask shaders`).

**Spec:** `docs/superpowers/specs/2026-11-25-fase-3-interfaz-design.md` (leerlo entero; este plan
cubre su hito **3.1**) y `docs/architecture/ARCHITECTURE.md`. Referencia de implementación
(prototipo desechable, **no copiar sin revisar**: no tiene tests ni manejo de errores serio):
`C:/Users/angee/dev/DolfTerm-spike/spikes/native/` (`src/gfx.rs` atlas + instancing, `src/main.rs`
bucle y medición, `REPORT.md`).

## Global Constraints

- Sólo Windows 11 22H2+ (`MIN_WINDOWS_BUILD = 22_621`); target `x86_64-pc-windows-msvc`;
  `rust-toolchain.toml` 1.100.0; edición 2024; `[lints] workspace = true` en cada crate nuevo.
- `unsafe` sólo en `dolf-platform`, `dolf-conpty`, `dolf-render` y `dolf-window` (con
  `#![allow(unsafe_code)]` a nivel de crate y el comentario `// unsafe is permitted in this crate
  only; see ARCHITECTURE.md section 9.`); cada bloque con `// SAFETY:`. `dolf-ui` y `dolf-app`
  llevan `#![forbid(unsafe_code)]`.
- Sin `unwrap()` fuera de tests; `thiserror` en librerías, `anyhow` sólo en binarios, `tools/*`
  y `xtask`.
- Dependencias nuevas permitidas: sólo `windows` 0.62 (añadida a `[workspace.dependencies]` sin
  features; cada crate declara las suyas). Ninguna otra sin justificarla en el informe de la tarea.
  `cargo deny check` en verde.
- Logs: nunca contenido del terminal, texto tecleado, títulos, portapapeles, rutas del usuario ni
  argumentos (D24). Sólo ids, tamaños, códigos HRESULT/Win32 y tiempos.
- Cero trabajo en reposo: sin timers, sin frames y sin hilos que despierten sin evento.
- **Ningún test ni herramienta inyecta entrada global** (`SendInput`, `keybd_event`,
  `SetCursorPos`, `SendKeys`): la entrada simulada se envía con `PostMessageW` **sólo a una HWND
  propiedad del proceso bajo prueba**, comprobada antes de cada envío.
- Código, identificadores, comentarios y mensajes de commit en inglés; documentación en español.
- **Commits sin ninguna atribución a Claude** (sin `Co-Authored-By`, sin `Claude-Session`).
- `cargo xtask ci` en verde antes de cada commit; commits convencionales.
- Valores fijados por la spec: fondo `#000000`; fuente del terminal **Cascadia Mono 14 DIP** con
  respaldo **Consolas**; antialiasing en escala de grises por defecto; cursor de bloque **sin
  parpadeo**; color del cursor `#ededed` con el carácter debajo en negro; margen interior del
  terminal **10 DIP**; ventana inicial **1280×800 DIP** de área cliente.
- Presupuestos (spec §8): memoria privada en reposo con 1 pestaña ≤ 60 MiB; arranque → primer
  frame ≤ 200 ms; tecla → Present p95 ≤ 20.7 ms (1 frame a 60 Hz + 4 ms); CPU en reposo 10 s
  ≤ 10 ms; frames en reposo = 0.

## Seguridad (revisión del plan, 2026-11-25)

Estas reglas son vinculantes; cada una indica la tarea que la implementa y cómo se prueba.

- **S1 — Manifiesto embebido** (Task 8). `dolfterm.exe` lleva un manifiesto con:
  - `requestedExecutionLevel level="asInvoker" uiAccess="false"`;
  - `supportedOS` de Windows 10/11;
  - `dpiAwareness PerMonitorV2`.

  Se embebe sólo con el enlazador (`/MANIFEST:EMBED /MANIFESTINPUT:<archivo>` mediante
  `cargo:rustc-link-arg-bins` en el `build.rs` de `dolf-app`), sin `rc.exe` ni dependencias
  nuevas. Test: `manifest_requests_as_invoker` busca `asInvoker` y `PerMonitorV2` en los bytes del
  binario.
- **S2 — Mitigaciones del proceso GUI** (Task 8). Nueva función
  `dolf_platform::harden_gui_process()`, llamada justo después de `harden_process()`, que activa
  con `SetProcessMitigationPolicy`:
  - `ProcessImageLoadPolicy`: `NoRemoteImages`, `NoLowMandatoryLabelImages` y
    `PreferSystem32Images`;
  - `ProcessStrictHandleCheckPolicy`.

  Test: `gui_mitigations_are_active`, que lo comprueba con `GetProcessMitigationPolicy`. **No** se
  activan ACG (código dinámico; algunos drivers de GPU lo necesitan) ni
  `ExtensionPointDisable`, que puede romper IMEs; esta última se evalúa en el hito 3.2 con los
  tests de IME. La prueba manual de Task 8 confirma que la GPU real arranca con las mitigaciones
  activas.
- **S3 — Nada de variables de entorno para modos de prueba** (Tasks 8 y 9). Las variables se
  heredarían a la shell y a todo lo que el usuario lance desde ella. La redirección de config y
  la medición son **argumentos de línea de comandos**, visibles y no heredables: `dolfterm
  --config <archivo.toml>` y `dolfterm --metrics-dir <dir>` (sustituyen a `DOLFTERM_CONFIG_DIR` y
  `DOLFTERM_METRICS` en el resto del plan).
  - `--metrics-dir` exige una ruta absoluta a un directorio existente.
  - Los archivos `ready` y `metrics.json` se crean con `create_new`: no sobrescriben ni siguen
    archivos existentes.
  - Sin el argumento, el mensaje `"DolfTerm.MetricsMark"` se ignora.

  Tests: `metrics_dir_must_be_absolute_and_existing` y `metrics_files_are_never_overwritten`.
- **S4 — `ui_probe` fuera del binario de producción** (Task 8). **Enmienda (Task 9, decisión
  del controlador):** en lugar de una feature de `dolf-platform`, `ui_probe` vive en el crate
  propio `crates/dolf-uiprobe` (sólo pruebas y medición, `unsafe` permitido), que sólo usan
  `dolf-uibench` y las dev-dependencies de `dolf-app`; así `dolfterm.exe` no puede enlazarlo ni
  por unificación de *features* del workspace. Test: un test sobre `cargo tree` comprueba que
  `dolf-uiprobe` no está en las dependencias normales de `dolf-app`. *(Texto original: feature
  `ui-probe` de `dolf-platform`, comprobada con `cargo tree -e features -p dolf-app --edges
  normal`.)*
  - La comprobación de dueño de la HWND tiene una carrera teórica (la HWND se destruye y se
    reutiliza entre la comprobación y el envío). Es aceptable en una herramienta de pruebas y
    queda anotada en la doc del módulo.
- **S5 — Mensajes de otras ventanas.** Los procesos del mismo usuario y con el mismo nivel de
  integridad pueden enviar `WM_CHAR` a cualquier ventana; es una propiedad de Win32 que comparten
  todos los terminales. El plan prohíbe **ampliar** esa superficie:
  - nunca `ChangeWindowMessageFilterEx`, de modo que UIPI sigue bloqueando los procesos de menor
    integridad;
  - nunca `DragAcceptFiles` en 3.1;
  - `WM_COPYDATA` y los mensajes desconocidos van a `DefWindowProcW`.

  Test (Task 6): `copydata_is_ignored` comprueba que ningún evento llega a la app.
- **S6 — Rutas en comandos de prueba** (Task 9). El archivo temporal de la inundación se escribe
  en un directorio sin espacios creado por la herramienta, y la ruta va entre comillas en el
  comando `type "<ruta>"`.
- **S7 — Pánico en el hilo de UI** (Task 8). `main` captura el pánico con `catch_unwind` y cierra
  todas las sesiones con `SessionManager::close_all`, que ya está acotado; ningún hijo queda
  huérfano. El log sólo registra la longitud del mensaje (D24). Test:
  `panic_in_ui_closes_sessions`, con un `--test-panic-after-ms` que sólo existe con
  `debug_assertions`.

## Review Focus

1. **Minimizar la ventana** (área cliente 0×0) → la sesión conserva su tamaño de grid, no se
   llama a `ResizeBuffers` con 0 y no se dibuja hasta restaurar. Tests: Task 7
   `zero_client_size_keeps_grid`, Task 8 `minimize_and_restore_keeps_session`.
2. **Mover la ventana a un monitor con otro DPI** → métricas de celda, atlas y grid se recalculan
   y el texto no queda borroso ni desalineado. Tests: Task 5
   `set_font_rebuilds_metrics_at_new_size`, Task 7 `dpi_change_recomputes_grid`.
3. **La shell termina sola** (`exit`) → la app se cierra en ≤ 5 s sin colgarse. Test: Task 8
   `app_exits_when_shell_exits`.
4. **Inundación de salida** (`type` de un archivo grande) → la UI sigue respondiendo (latencia de
   tecla p95 ≤ 50 ms durante la inundación) y la memoria no crece más de 20 MiB. Test: Task 9
   escenario `flood`.
5. **Glifos que Cascadia Mono no tiene (CJK, emoji) y caracteres anchos** → se dibujan con el
   *fallback* de DirectWrite ocupando dos celdas, sin pánicos. Test: Task 5 golden
   `fallback_and_wide_glyphs`.

---

## File Structure

```
crates/dolf-term/src/render.rs            # Task 1: RenderFrame, RenderCell, CellFlags, Rgb, CursorShape
crates/dolf-term/tests/render.rs
crates/dolf-render/                       # Tasks 2-5
  Cargo.toml
  shaders/grid.hlsl                       # fuente HLSL
  shaders/grid_vs.cso, grid_ps.cso        # blobs versionados (cargo xtask shaders)
  src/lib.rs        src/error.rs          # RenderError
  src/gpu.rs                              # Gpu, GpuPreference, device-lost
  src/target.rs                           # RenderTarget, Surface (swap chain), Offscreen
  src/text.rs                             # TextSystem, FontSpec, CellMetrics
  src/atlas.rs                            # GlyphAtlas (LRU)
  src/grid.rs                             # GridRenderer
  src/testing.rs                          # feature "test-support": PNG vía WIC, comparación
  tests/gpu.rs  tests/atlas.rs  tests/grid.rs  tests/golden/*.png
crates/dolf-window/                       # Task 6
  src/lib.rs  src/window.rs  src/events.rs  src/run.rs  src/waker.rs
  tests/window.rs
crates/dolf-ui/                           # Task 7
  src/lib.rs  src/keys.rs  src/layout.rs  src/pane.rs
crates/dolf-app/                          # Tasks 8-9 (binario dolfterm)
  src/main.rs  src/app.rs  src/shell.rs  src/metrics.rs
  tests/app.rs  tests/common/mod.rs
crates/dolf-platform/src/ui_probe.rs      # Task 9: helpers FFI para la herramienta de medición
tools/dolf-uibench/src/main.rs            # Task 9
xtask/src/main.rs  xtask/src/shaders.rs   # Tasks 2, 9
benches/budgets.toml                      # Task 9
docs/architecture/ARCHITECTURE.md  docs/roadmap.md  README.md   # Task 10
```

---

### Task 1: `dolf-term` — API de lectura para el renderer (cierra D23)

**Files:**
- Create: `crates/dolf-term/src/render.rs`; Modify: `crates/dolf-term/src/lib.rs`,
  `src/terminal.rs` (accesor interno al motor)
- Test: `crates/dolf-term/tests/render.rs`

**Interfaces:**
- Produces (re-exportados en `dolf_term`):
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)] pub struct Rgb { pub r: u8, pub g: u8, pub b: u8 }`
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)] pub struct CellFlags(u16)` con
    constantes `BOLD, ITALIC, UNDERLINE, STRIKEOUT, DIM, INVERSE, HIDDEN, WIDE, WIDE_SPACER` y
    `fn contains(self, f: CellFlags) -> bool`, `BitOr`.
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct RenderCell { pub ch: char, pub fg: Rgb, pub bg: Rgb, pub flags: CellFlags }`
    — colores ya resueltos (paleta + OSC 4/10/11) y **con `INVERSE` ya aplicado** (fg/bg
    intercambiados); `WIDE_SPACER` con `ch = ' '`; tabulador visual como `' '`.
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum CursorShape { Block, Underline, Beam }`
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct RenderCursor { pub row: u16, pub col: u16, pub shape: CursorShape }`
  - `#[derive(Debug, Clone, Default)] pub struct RenderFrame { pub cols: u16, pub rows: u16, pub cells: Vec<RenderCell>, pub cursor: Option<RenderCursor> }`
    con `fn row(&self, r: u16) -> &[RenderCell]` (fila `r` de longitud `cols`).
  - `impl Terminal { pub fn render_into(&self, out: &mut RenderFrame) }` — reutiliza la
    capacidad de `out.cells`; `cursor` es `None` si DECTCEM lo oculta o si la vista está
    desplazada al historial (`display_offset > 0`).

- [ ] **Step 1: Tests que fallan** (`tests/render.rs`)

```rust
fn term(cols: u16, rows: u16) -> Terminal { Terminal::new(GridSize::new(cols, rows), &TerminalConfig::default()) }
fn frame(t: &Terminal) -> RenderFrame { let mut f = RenderFrame::default(); t.render_into(&mut f); f }

#[test] fn frame_has_grid_dimensions() {
    let f = frame(&term(10, 3)); assert_eq!((f.cols, f.rows, f.cells.len()), (10, 3, 30));
}
#[test] fn sgr_colors_are_resolved() {
    let mut t = term(10, 2);
    t.advance(b"\x1b[31mA\x1b[38;2;1;2;3mB\x1b[48;5;21mC\x1b[0mD");
    let f = frame(&t); let r = f.row(0);
    assert_eq!(r[0].fg, Rgb { r: 0xcd, g: 0, b: 0 });
    assert_eq!(r[1].fg, Rgb { r: 1, g: 2, b: 3 });
    assert_eq!(r[2].bg, Rgb { r: 0, g: 0, b: 0xff });
    assert_eq!(r[3].fg, Rgb { r: 0xe5, g: 0xe5, b: 0xe5 }); assert_eq!(r[3].bg, Rgb::default());
}
#[test] fn inverse_is_applied() {
    let mut t = term(5, 1); t.advance(b"\x1b[7mX");
    let c = frame(&t).row(0)[0];
    assert!(c.flags.contains(CellFlags::INVERSE));
    assert_eq!((c.fg, c.bg), (Rgb::default(), Rgb { r: 0xe5, g: 0xe5, b: 0xe5 }));
}
#[test] fn bold_and_underline_flags() {
    let mut t = term(5, 1); t.advance(b"\x1b[1;4mX");
    let c = frame(&t).row(0)[0];
    assert!(c.flags.contains(CellFlags::BOLD) && c.flags.contains(CellFlags::UNDERLINE));
}
#[test] fn wide_char_uses_two_cells() {
    let mut t = term(6, 1); t.advance("日x".as_bytes());
    let r = frame(&t).row(0).to_vec();
    assert_eq!(r[0].ch, '日'); assert!(r[0].flags.contains(CellFlags::WIDE));
    assert!(r[1].flags.contains(CellFlags::WIDE_SPACER)); assert_eq!(r[1].ch, ' ');
    assert_eq!(r[2].ch, 'x');
}
#[test] fn osc4_palette_override_is_reflected() {
    let mut t = term(5, 1); t.advance(b"\x1b]4;1;rgb:10/20/30\x07\x1b[31mR");
    assert_eq!(frame(&t).row(0)[0].fg, Rgb { r: 0x10, g: 0x20, b: 0x30 });
}
#[test] fn cursor_position_and_visibility() {
    let mut t = term(10, 3); t.advance(b"ab\r\ncd");
    assert_eq!(frame(&t).cursor, Some(RenderCursor { row: 1, col: 2, shape: CursorShape::Block }));
    t.advance(b"\x1b[?25l"); assert_eq!(frame(&t).cursor, None);
}
#[test] fn cursor_shape_follows_decscusr() {
    let mut t = term(5, 1); t.advance(b"\x1b[6 q");
    assert_eq!(frame(&t).cursor.map(|c| c.shape), Some(CursorShape::Beam));
}
#[test] fn cursor_hidden_while_scrolled_into_history() {
    let mut t = term(5, 2); t.advance(b"1\r\n2\r\n3\r\n4"); t.scroll(Scroll::Lines(1));
    assert_eq!(frame(&t).cursor, None);
}
#[test] fn render_into_reuses_allocation() {
    let t = term(80, 24); let mut f = RenderFrame::default(); t.render_into(&mut f);
    let cap = f.cells.capacity(); t.render_into(&mut f); assert_eq!(f.cells.capacity(), cap);
}
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-term --test render` · Expected: FAIL (tipos no definidos).
- [ ] **Step 3: Implementar `render.rs`** — Resolver colores con `term.colors()` y
  `palette::default_color` (índices 256 = fg, 257 = bg, 258 = cursor); `Named` → índice. El
  prototipo (`DolfTerm-spike/crates/dolf-term/src/render.rs`) es la base; añadir `CursorShape`
  desde el estilo de cursor del motor y `WIDE_SPACER`.
- [ ] **Step 4: Verificar** — Run: `cargo test -p dolf-term` · Expected: PASS (todos, incluidos los anteriores).
- [ ] **Step 5: Commit** — `git commit -m "feat(term): add render_into read API for the renderer"`

---

### Task 2: `dolf-render` — esqueleto del crate y pipeline de shaders

**Files:**
- Create: `crates/dolf-render/{Cargo.toml, src/lib.rs, src/error.rs, shaders/grid.hlsl, shaders/grid_vs.cso, shaders/grid_ps.cso}`, `xtask/src/shaders.rs`
- Modify: `Cargo.toml` (workspace dep `windows = "0.62"`), `xtask/src/main.rs`

**Interfaces:**
- Produces: `pub(crate) static GRID_VS: &[u8] = include_bytes!("../shaders/grid_vs.cso");` y
  `GRID_PS` (consumidos en Task 5). `#[derive(Debug, thiserror::Error)] pub enum RenderError {
  #[error("GPU device lost")] DeviceLost, #[error("graphics call failed: 0x{0:08x}")] Hresult(u32),
  #[error("font not available")] FontUnavailable }`.
- `cargo xtask shaders` compila `grid.hlsl` con `fxc /T vs_5_0 /E vs_main /O3 /Qstrip_debug
  /Qstrip_reflect` y `/T ps_5_0 /E ps_main` a los `.cso`. `cargo xtask shaders --check` compila en
  un directorio temporal y falla si los bytes difieren de los versionados.
- `fxc.exe` se localiza en `HKLM\SOFTWARE\Microsoft\Windows Kits\Installed Roots\KitsRoot10` →
  `bin\<versión más alta>\x64\fxc.exe`, o con la variable `DOLF_FXC`. Si no se encuentra: error
  claro "Windows SDK fxc.exe not found; set DOLF_FXC".
- El shader (contrato con Task 5): un `StructuredBuffer` de celdas de 16 bytes
  `{ uint glyph_xy; uint fg_rgba; uint bg_rgba; uint pos_flags }` (posición en el atlas, colores,
  fila/columna y flags de subrayado/tachado/cursor/ancho) y un *constant buffer*
  `{ float2 cell_px; float2 origin_px; float2 viewport_px; float2 atlas_px; float underline_y; float underline_h; float strike_y; float pad; }`;
  un quad por celda (`SV_VertexID` + `SV_InstanceID`); el pixel shader hace
  `lerp(bg, fg, atlas.rgb)` por canal y dibuja subrayado/tachado. Los campos exactos de bits los
  decide el implementador y los documenta en `grid.hlsl`.

- [ ] **Step 1: Test que falla** — en `xtask`: `#[test] fn locates_fxc_from_override()`
  (con `DOLF_FXC` apuntando a un archivo temporal, `find_fxc()` devuelve esa ruta) y
  `#[test] fn missing_fxc_is_a_clear_error()` (override a ruta inexistente → error que contiene
  `"fxc.exe not found"`).
- [ ] **Step 2: Verificar que falla** — Run: `cargo test -p xtask` · Expected: FAIL.
- [ ] **Step 3: Implementar** `xtask/src/shaders.rs` (`find_fxc() -> anyhow::Result<PathBuf>`,
  `compile(check: bool)`), escribir `grid.hlsl`, ejecutar `cargo xtask shaders` para generar los
  `.cso`, crear el crate con `lib.rs` (`#![allow(unsafe_code)]` + comentario), `error.rs` y los
  `include_bytes!`. Añadir `["cargo", "xtask", "shaders", "--check"]`… como paso de `ci` (llamada
  interna a la función, no a un subproceso de cargo).
- [ ] **Step 4: Verificar** — Run: `cargo test -p xtask` y `cargo xtask ci` · Expected: PASS; `cargo deny check` en verde con `windows`.
- [ ] **Step 5: Commit** — `git commit -m "feat(render): add dolf-render crate and versioned grid shaders"`

---

### Task 3: `dolf-render` — dispositivo GPU, destinos de render y pérdida de dispositivo

**Files:**
- Create: `crates/dolf-render/src/gpu.rs`, `src/target.rs`, `src/testing.rs`; Test: `crates/dolf-render/tests/gpu.rs`

**Interfaces:**
- Produces:
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum GpuPreference { Hardware, Warp }`
  - `pub struct Gpu` (`Debug`): `Gpu::new(pref: GpuPreference) -> Result<Gpu, RenderError>` (D3D11
    con `BGRA_SUPPORT`; `Hardware` cae a WARP si falla y lo registra con `tracing::warn!`),
    `fn is_warp(&self) -> bool`, `fn check_device(&self) -> Result<(), RenderError>`
    (`GetDeviceRemovedReason` → `DeviceLost`).
  - `pub trait RenderTarget { fn size_px(&self) -> (u32, u32); }` + accesores internos
    `pub(crate)` a la RTV.
  - `pub struct Offscreen`: `Offscreen::new(gpu: &Gpu, width: u32, height: u32) -> Result<Offscreen, RenderError>`,
    `fn clear(&self, gpu: &Gpu, rgb: dolf_term::Rgb)`, `fn read_rgba(&self, gpu: &Gpu) -> Result<Vec<u8>, RenderError>`.
  - `pub struct Surface`: `Surface::for_window(gpu: &Gpu, hwnd: isize, width: u32, height: u32) -> Result<Surface, RenderError>`
    (flip-model `FLIP_DISCARD`, 2 búferes, `SCALING_NONE`, `FRAME_LATENCY_WAITABLE_OBJECT`,
    `SetMaximumFrameLatency(1)`), `fn resize(&mut self, gpu: &Gpu, width: u32, height: u32) -> Result<(), RenderError>`
    (**`width == 0 || height == 0` → no-op `Ok`**), `fn waitable(&self) -> isize`,
    `fn present(&mut self) -> Result<(), RenderError>` (`Present(1, 0)`;
    `DXGI_ERROR_DEVICE_REMOVED/RESET` → `DeviceLost`).
  - Feature `test-support`: `testing::{write_png(path, w, h, &rgba), read_png(path) -> (u32, u32, Vec<u8>), images_match(a, b, tolerance: u8, max_bad_pixels: usize) -> bool}` vía WIC;
    `Gpu::simulate_device_lost(&self)` sólo con `test-support` (marca el `Gpu` como perdido).

- [ ] **Step 1: Tests que fallan** (`tests/gpu.rs`, con `features = ["test-support"]` en dev)

```rust
#[test] fn warp_device_is_created() { let g = Gpu::new(GpuPreference::Warp).unwrap(); assert!(g.is_warp()); }
#[test] fn offscreen_clear_reads_back() {
    let g = Gpu::new(GpuPreference::Warp).unwrap();
    let o = Offscreen::new(&g, 4, 2).unwrap(); o.clear(&g, Rgb { r: 10, g: 20, b: 30 });
    let px = o.read_rgba(&g).unwrap(); assert_eq!(px.len(), 4 * 2 * 4); assert_eq!(&px[..4], &[10, 20, 30, 255]);
}
#[test] fn png_round_trip() { /* write_png + read_png en tempdir devuelven los mismos bytes */ }
#[test] fn simulated_device_loss_is_reported() {
    let g = Gpu::new(GpuPreference::Warp).unwrap(); g.simulate_device_lost();
    assert!(matches!(g.check_device(), Err(RenderError::DeviceLost)));
}
#[test] fn surface_resize_to_zero_is_a_no_op() { /* ventana oculta creada en el test con CreateWindowExW (clase propia), Surface 64x64, resize(0,0) → Ok, size_px() sigue (64,64) */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-render --features test-support --test gpu` · Expected: FAIL.
- [ ] **Step 3: Implementar** `gpu.rs`, `target.rs`, `testing.rs`.
- [ ] **Step 4: Verificar** — Run: `cargo test -p dolf-render --features test-support` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(render): add GPU device, swap-chain surface and offscreen targets"`

---

### Task 4: `dolf-render` — sistema de texto y atlas de glifos

**Files:**
- Create: `crates/dolf-render/src/text.rs`, `src/atlas.rs`; Test: `crates/dolf-render/tests/atlas.rs`

**Interfaces:**
- Produces:
  - `#[derive(Debug, Clone, PartialEq)] pub struct FontSpec { pub family: String, pub fallback: String, pub size_px: f32 }`
    y `impl FontSpec { pub fn terminal(dpi: u32) -> FontSpec }` (Cascadia Mono, Consolas,
    `14.0 * dpi / 96`).
  - `#[derive(Debug, Clone, Copy, PartialEq)] pub struct CellMetrics { pub width_px: f32, pub height_px: f32, pub baseline_px: f32, pub underline_y_px: f32, pub underline_h_px: f32, pub strike_y_px: f32 }`
    — ancho y alto **redondeados a píxel entero** (celdas alineadas a píxel).
  - `pub struct TextSystem`: `TextSystem::new() -> Result<TextSystem, RenderError>`,
    `fn cell_metrics(&self, font: &FontSpec) -> Result<CellMetrics, RenderError>` (si `family`
    no existe usa `fallback`; si ninguno → `FontUnavailable`).
  - `pub(crate) struct GlyphAtlas`: `fn get_or_insert(&mut self, key: GlyphKey) -> Result<AtlasSlot, RenderError>`
    con `GlyphKey { ch: char, bold: bool, italic: bool, wide: bool }`; rasteriza con
    DirectWrite/Direct2D (que aplica el *fallback* de fuentes del sistema); slot de 1 celda o de
    2 si `wide`. Lleno → **expulsa por LRU** (contador de uso por frame), nunca vacía entero;
    `fn begin_frame(&mut self)`; `fn len(&self) -> usize`; `fn capacity(&self) -> usize`.
    Para tests, `GlyphAtlas::with_capacity_cells(text, gpu, font, cells)` (`pub` con
    `test-support`).

- [ ] **Step 1: Tests que fallan**

```rust
#[test] fn cascadia_metrics_are_sane() {
    let ts = TextSystem::new().unwrap(); let m = ts.cell_metrics(&FontSpec::terminal(96)).unwrap();
    assert!(m.width_px >= 7.0 && m.width_px <= 10.0); assert!(m.height_px >= 15.0 && m.height_px <= 22.0);
    assert_eq!(m.width_px.fract(), 0.0); assert_eq!(m.height_px.fract(), 0.0);
}
#[test] fn metrics_scale_with_dpi() { /* 192 dpi → width ≈ 2 × width a 96 dpi (±1 px) */ }
#[test] fn unknown_family_uses_fallback() { /* family "NoSuchFont-xyz", fallback "Consolas" → Ok */ }
#[test] fn same_glyph_reuses_its_slot() { /* get_or_insert('a') dos veces → mismo slot, len()==1 */ }
#[test] fn full_atlas_evicts_least_recently_used() {
    // capacidad 4 celdas: insertar a,b,c,d (frame 1); begin_frame; usar b,c,d; insertar e
    // → 'a' expulsada, b/c/d siguen (mismo slot), len()==4
}
#[test] fn wide_glyph_takes_two_cells() { /* '日' con wide=true → slot de ancho 2 celdas */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-render --features test-support --test atlas` · Expected: FAIL.
- [ ] **Step 3: Implementar** `text.rs` (DirectWrite: factoría, colección del sistema, métricas de
  diseño → píxeles) y `atlas.rs` (textura BGRA; rasterizar cada glifo una vez con D2D
  `DrawText` sobre blanco/negro en escala de grises; empaquetado en rejilla de celdas).
- [ ] **Step 4: Verificar** — Run: `cargo test -p dolf-render --features test-support` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(render): add DirectWrite text system and LRU glyph atlas"`

---

### Task 5: `dolf-render` — renderer del grid (tests de imagen con WARP)

**Files:**
- Create: `crates/dolf-render/src/grid.rs`; Test: `crates/dolf-render/tests/grid.rs`, `tests/golden/*.png`

**Interfaces:**
- Consumes: `RenderFrame` (Task 1), `Gpu`/`RenderTarget` (Task 3), `TextSystem`/`GlyphAtlas`/`FontSpec`/`CellMetrics` (Task 4), `GRID_VS/PS` (Task 2).
- Produces:
  - `pub struct GridRenderer`: `GridRenderer::new(gpu: &Gpu, text: &TextSystem, font: FontSpec) -> Result<GridRenderer, RenderError>`,
    `fn metrics(&self) -> CellMetrics`, `fn set_font(&mut self, gpu: &Gpu, text: &TextSystem, font: FontSpec) -> Result<(), RenderError>`
    (recalcula métricas y reconstruye el atlas),
    `fn draw(&mut self, gpu: &Gpu, target: &dyn RenderTarget, frame: &RenderFrame, origin_px: (f32, f32), focused: bool) -> Result<(), RenderError>`
    — limpia a `#000000`, una sola llamada `DrawInstanced` para todas las celdas; cursor de
    bloque `#ededed` con el carácter en negro si `focused`, contorno de bloque de 1 px si no;
    `Underline`/`Beam` como barras; subida del `StructuredBuffer` con `Map(WRITE_DISCARD)`.
- Golden tests: `DOLF_UPDATE_GOLDENS=1` regenera los PNG; si no, compara con
  `images_match(.., tolerance = 8, max_bad_pixels = 0.5 % de los píxeles)`. Todas en WARP, fuente
  `FontSpec::terminal(96)`.

- [ ] **Step 1: Tests que fallan** (`tests/grid.rs`; cada golden construye un `Terminal`, le da
  bytes, `render_into`, dibuja en un `Offscreen` y compara)

```rust
#[test] fn golden_plain_text() { /* "PS C:\\> echo hola" en 40x3 */ }
#[test] fn golden_colors_and_inverse() { /* "\x1b[31mred \x1b[42mgreen-bg \x1b[7minverse\x1b[0m" */ }
#[test] fn golden_bold_underline_strike() { /* "\x1b[1mB\x1b[0m \x1b[4mU\x1b[0m \x1b[9mS" */ }
#[test] fn golden_cursor_focused_and_unfocused() { /* mismo frame con focused=true y false */ }
#[test] fn fallback_and_wide_glyphs() { /* "日本語 😀 x" en 20x1: no pánico, golden coincide; 'x' en la columna 10 (corregido: 日本語 ocupa 6 columnas + espacio + 😀 (2) + espacio; el "9" del plan era un error) */ }
#[test] fn set_font_rebuilds_metrics_at_new_size() {
    // metrics() a 96 dpi vs tras set_font(FontSpec::terminal(144)) → width ≈ 1.5× (±1 px)
}
#[test] fn renderer_recovers_after_device_lost() {
    // draw OK; gpu.simulate_device_lost(); draw → Err(DeviceLost); crear Gpu+GridRenderer nuevos → draw OK y golden_plain_text coincide
}
#[test] fn empty_frame_draws_black() { /* RenderFrame::default() → todos los píxeles #000000 */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-render --features test-support --test grid` · Expected: FAIL.
- [ ] **Step 3: Implementar `grid.rs`**; generar los golden una vez con `DOLF_UPDATE_GOLDENS=1`,
  **revisarlos visualmente** (adjuntar en el informe la ruta de cada PNG) y versionarlos.
- [ ] **Step 4: Verificar** — Run: `cargo test -p dolf-render --features test-support` (sin la variable) · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(render): add instanced glyph-atlas grid renderer with golden tests"`

---

### Task 6: `dolf-window` — ventana Win32, eventos y bucle sin trabajo en reposo

**Files:**
- Create: `crates/dolf-window/{Cargo.toml, src/lib.rs, src/window.rs, src/events.rs, src/run.rs, src/waker.rs}`; Test: `crates/dolf-window/tests/window.rs`

**Interfaces:**
- Produces:
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)] pub struct KeyMods { pub shift: bool, pub ctrl: bool, pub alt: bool, pub alt_gr: bool }`
    (`alt_gr` = Alt derecha, que Windows reporta como Ctrl+Alt; en ese caso `ctrl` y `alt` son
    `false`).
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct KeyInput { pub vk: u16, pub scan: u16, pub mods: KeyMods, pub repeat: bool, pub base_char: Option<char> }`
    — `base_char`: carácter de la tecla con sólo Shift aplicado (`ToUnicodeEx` sin alterar el
    estado de teclas muertas), para Ctrl/Alt+letra.
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum WindowEvent { Key(KeyInput), Text(char), Resized { width_px: u32, height_px: u32 }, Minimized, DpiChanged { dpi: u32 }, Focus(bool), CloseRequested, Wake, Marker(u32) }`
    — `Text` viene de `WM_CHAR`/`WM_SYSCHAR` con pares sustitutos UTF-16 combinados; `Marker`
    sólo para el mensaje registrado `"DolfTerm.MetricsMark"` (wParam).
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum Control { Idle, Redraw, Exit }`
  - `pub trait App { fn event(&mut self, window: &Window, event: WindowEvent) -> Control; fn frame(&mut self, window: &Window) -> Control; fn frame_waitable(&self) -> Option<isize>; }`
  - `pub struct Window`: `Window::create(opts: &WindowOptions) -> Result<Window, WindowError>`
    (`WindowOptions { pub title: String, pub client_dip: (u32, u32), pub visible: bool }`),
    `fn hwnd(&self) -> isize`, `fn dpi(&self) -> u32`, `fn client_size_px(&self) -> (u32, u32)`,
    `fn waker(&self) -> Waker`, `fn close(&self)`.
  - `#[derive(Debug, Clone)] pub struct Waker` (`Send + Sync`): `fn wake(&self)` (`PostMessageW`
    de `WM_APP`; si la ventana ya no existe, no hace nada).
  - `pub fn run(window: &Window, app: &mut impl App) -> Result<(), WindowError>` — bucle:
    `WaitMessage` en reposo; si alguna llamada devolvió `Redraw`, espera con
    `MsgWaitForMultipleObjectsEx(waitable, QS_ALLINPUT)` y llama a `app.frame`; `Exit` termina.
    Varios `Wake` pendientes se entregan como **uno** por vuelta del bucle.
  - DPI: `SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2)` en `Window::create` (idempotente);
    `WM_DPICHANGED` aplica el rectángulo sugerido y emite `DpiChanged`; `WM_SIZE` con
    `SIZE_MINIMIZED` emite `Minimized` (no `Resized`).
  - `DWMWA_USE_IMMERSIVE_DARK_MODE = TRUE`, brocha de clase negra, `WM_ERASEBKGND` → 1.
  - `WM_SYSKEYDOWN`: se emite `Key`, pero **Alt+F4** y **Alt+Space** siguen yendo a
    `DefWindowProcW` (cerrar y menú de sistema funcionan).
  - `WM_CLOSE` → `CloseRequested` (la ventana **no** se destruye hasta `Control::Exit`).

- [ ] **Step 1: Tests que fallan** (`tests/window.rs`; ventana con `visible: false`; una `App` de
  prueba que registra eventos; los mensajes se envían con `PostMessageW` a `window.hwnd()`)

```rust
#[test] fn posted_char_becomes_text() { /* WM_CHAR 'ñ' → Text('ñ') */ }
#[test] fn surrogate_pair_becomes_one_char() { /* WM_CHAR 0xD83D + 0xDE00 → Text('😀') */ }
#[test] fn keydown_reports_vk_scan_and_mods() { /* WM_KEYDOWN VK_LEFT con lParam scan 0x4B → Key{vk:0x25, scan:0x4B, ..} */ }
#[test] fn wakes_from_another_thread_coalesce() { /* 100 × waker.wake() desde un hilo antes de bombear → 1..=2 Wake */ }
#[test] fn close_request_does_not_destroy_until_exit() { /* WM_CLOSE → CloseRequested; IsWindow sigue true; app devuelve Exit → run termina */ }
#[test] fn idle_loop_does_not_spin() { /* run con app que devuelve Idle; tras 300 ms sin mensajes, frame() llamado 0 veces y CPU del hilo < 20 ms */ }
#[test] fn alt_f4_still_closes() { /* WM_SYSKEYDOWN VK_F4 con bit de Alt → CloseRequested llega */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-window` · Expected: FAIL.
- [ ] **Step 3: Implementar.**
- [ ] **Step 4: Verificar** — Run: `cargo test -p dolf-window` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(window): add Win32 window, raw input events and idle-free run loop"`

---

### Task 7: `dolf-ui` — traducción de teclas, layout del grid y estado del panel

**Files:**
- Create: `crates/dolf-ui/{Cargo.toml, src/lib.rs, src/keys.rs, src/layout.rs, src/pane.rs}` (tests unitarios en cada módulo)

**Interfaces:**
- Consumes: `KeyInput`, `KeyMods` (Task 6); `dolf_term::{KeyEvent, Key, Modifiers, GridSize, RenderFrame, MAX_COLS, MAX_ROWS}`; `dolf_render::CellMetrics` (Task 4).
- Produces:
  - `pub struct KeyTranslator` (`Debug`, `Default`): `fn on_key(&mut self, k: &KeyInput) -> Option<KeyEvent>`,
    `fn on_text(&mut self, ch: char) -> Option<KeyEvent>`. Reglas:
    - teclas especiales (flechas, Home/End, PgUp/PgDn, Insert/Delete, F1-F24, Enter, Tab,
      Backspace, Escape) → `Key` correspondiente desde `on_key`; su `WM_CHAR` posterior se
      descarta;
    - Ctrl o Alt (sin AltGr) + tecla con `base_char` → `Key::Char(base_char)` con esos
      modificadores; el `WM_CHAR` siguiente se descarta;
    - resto (texto normal, Shift, AltGr, teclas muertas) → `on_key` devuelve `None` y `on_text`
      emite `Key::Char(ch)` sin Ctrl/Alt;
    - `vk`/`scan` se copian al `KeyEvent`.
  - `pub fn grid_for(client_px: (u32, u32), cell: CellMetrics, padding_px: f32) -> Option<GridSize>`
    — `None` si el área es 0 en cualquier eje; si no, `floor((dim − 2·padding) / celda)` acotado
    a `1..=MAX`.
  - `pub fn padding_px(dpi: u32) -> f32` = `10.0 * dpi / 96`.
  - `pub struct TerminalPane` (`Debug`): `TerminalPane::new(grid: GridSize)`,
    `fn grid(&self) -> GridSize`, `fn on_layout(&mut self, client_px: (u32, u32), cell: CellMetrics, dpi: u32) -> Option<GridSize>`
    (devuelve `Some(nuevo)` sólo si cambió), `fn mark_dirty(&mut self)`,
    `fn take_dirty(&mut self) -> bool`, `fn frame_mut(&mut self) -> &mut RenderFrame`,
    `fn frame(&self) -> &RenderFrame`.

- [ ] **Step 1: Tests que fallan** (unitarios, sin GPU ni sesiones)

```rust
// keys.rs
#[test] fn plain_text_comes_from_wm_char() { /* on_key('A' sin mods) → None; on_text('a') → Char('a') */ }
#[test] fn ctrl_c_comes_from_keydown_and_swallows_char() { /* on_key(vk 'C', ctrl, base 'c') → Char('c')+ctrl; on_text('\u{3}') → None */ }
#[test] fn alt_gr_text_is_not_ctrl_alt() { /* on_key(vk 'Q', alt_gr, base 'q') → None; on_text('@') → Char('@') sin ctrl/alt */ }
#[test] fn arrows_and_function_keys_map() { /* VK_UP → Up; VK_F5 → F(5); su WM_CHAR se descarta */ }
#[test] fn enter_tab_backspace_escape_map() { /* VK_RETURN→Enter, VK_TAB→Tab, VK_BACK→Backspace, VK_ESCAPE→Escape */ }
#[test] fn dead_key_composition_passes_through() { /* on_key(dead) → None; on_text('é') → Char('é') */ }
// layout.rs
#[test] fn grid_fits_client_minus_padding() { /* 1600x1000 px, celda 10x20, padding 12.5 → 157x48 */ }
#[test] fn zero_client_size_keeps_grid() { /* grid_for((0,0)) == None; TerminalPane::on_layout((0,0)) → None y grid() no cambia */ }
#[test] fn grid_is_clamped_to_limits() { /* cliente enorme → cols ≤ MAX_COLS, rows ≤ MAX_ROWS; cliente diminuto → 1x1 */ }
#[test] fn dpi_change_recomputes_grid() { /* mismo cliente, celda 2× a 192 dpi → on_layout devuelve Some(grid aprox. a la mitad) */ }
// pane.rs
#[test] fn layout_reports_only_changes() { /* mismo tamaño dos veces → Some y luego None */ }
#[test] fn dirty_flag_is_taken_once() { /* mark_dirty; take_dirty true; take_dirty false */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-ui` · Expected: FAIL.
- [ ] **Step 3: Implementar.**
- [ ] **Step 4: Verificar** — Run: `cargo test -p dolf-ui` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(ui): add key translation, grid layout and terminal pane state"`

---

### Task 8: `dolf-app` — el binario `dolfterm`

**Files:**
- Create: `crates/dolf-app/{Cargo.toml, src/main.rs, src/app.rs, src/shell.rs}`; Test: `crates/dolf-app/tests/app.rs`, `tests/common/mod.rs`
- Modify: `crates/dolf-platform/src/lib.rs` + `src/ui_probe.rs` (helpers FFI de prueba, ver abajo)

**Interfaces:**
- Consumes: todo lo anterior; `dolf_session::{Session, SessionSpec, SessionEvent}`, `dolf_platform::{harden_process, check_supported_os, discover_shells, default_shell, paths}`, `dolf_config::load_or_default`, `dolf_diag::init`.
- Produces:
  - Binario `dolfterm` (`[[bin]] name = "dolfterm"`, subsistema Windows:
    `#![windows_subsystem = "windows"]`).
  - `shell::resolve(config: &Config) -> Result<(PathBuf, Vec<OsString>), ShellError>`: misma
    política que `dolf-probe` (`discover_shells` + `default_shell(config.default_shell)`);
    se extrae a esta función y `dolf-probe` pasa a usarla **sólo si no crea una dependencia
    circular** (si no, se duplica la llamada de 3 líneas y se anota).
  - `dolf_platform::ui_probe` (para tests y Task 9; `unsafe` permitido ahí):
    `find_window_of_process(pid: u32, timeout: Duration) -> Option<isize>` (`EnumWindows` +
    `GetWindowThreadProcessId`, ventana visible de nivel superior),
    `post_char(hwnd: isize, owner_pid: u32, ch: char) -> Result<(), PlatformError>`,
    `post_key(hwnd: isize, owner_pid: u32, vk: u16) -> Result<(), PlatformError>`,
    `post_close(hwnd: isize, owner_pid: u32)`,
    `post_registered(hwnd: isize, owner_pid: u32, name: &str, wparam: usize)`.
    **Cada función verifica que `hwnd` pertenece a `owner_pid` antes de enviar** y si no,
    devuelve error sin enviar.
- Comportamiento (`app.rs`, implementa `dolf_window::App`):
  - Arranque: `harden_process`; `check_supported_os` (si falla: `MessageBoxW` con el motivo y
    salida 1); `dolf_diag::init`; config; `Window::create` (1280×800 DIP, visible); en paralelo,
    un hilo hace `Session::spawn` con el grid calculado de las métricas y avisa por `Waker`,
    mientras el hilo de UI crea `Gpu`, `TextSystem`, `Surface` y `GridRenderer`. El primer
    frame se dibuja aunque la sesión aún no exista (grid vacío).
  - Un hilo reenviador mueve los `SessionEvent` del `mpsc` a una cola `Mutex<VecDeque>` y
    llama a `waker.wake()`.
  - `Output` → `with_terminal(|t| t.render_into(pane.frame_mut()))` (acusa el evento) y
    `Redraw`; `TitleChanged` → `SetWindowTextW` con el título saneado; `Exited` → `Exit`.
  - `Key`/`Text` → `KeyTranslator` → `session.send_key`; `InputBackpressure` se ignora
    (se registra con `debug!`, sin contenido).
  - `Resized` → `surface.resize` + `pane.on_layout` → si cambia, `session.resize`; `Redraw`.
    `Minimized` → nada. `DpiChanged` → `set_font(FontSpec::terminal(dpi))` + relayout.
  - `Focus(b)` → cursor relleno o contorno; `Redraw`.
  - `CloseRequested` → `session.begin_close()` y cierre acotado en un hilo; cuando llega
    `Exited` (o tras `CLOSE_LIMIT`) → `Exit`.
  - `frame()` → `draw` + `present`; `DeviceLost` → recrear `Gpu`, `Surface` y `GridRenderer` y
    redibujar (las sesiones siguen); si la recreación falla 3 veces seguidas → mensaje y salida
    ordenada.

- [ ] **Step 1: Tests que fallan** (`tests/app.rs`; lanzan `env!("CARGO_BIN_EXE_dolfterm")` con
  `--config <tempdir>/config.toml` cuya config fija `default_shell = "Command Prompt"`;
  la entrada se envía sólo con `ui_probe`)

```rust
#[test] fn ui_probe_refuses_foreign_window() { /* hwnd del escritorio/otro pid → post_char devuelve Err y no envía */ }
#[test] fn app_opens_a_window_with_a_shell() { /* lanzar; find_window_of_process ≤ 5 s → Some; post_close → sale con código 0 en ≤ 6 s */ }
#[test] fn app_exits_when_shell_exits() { /* post_char de "exit\r" → el proceso termina en ≤ 5 s */ }
#[test] fn minimize_and_restore_keeps_session() { /* ui_probe::post_syscommand(SC_MINIMIZE), 500 ms, post_syscommand(SC_RESTORE); el proceso sigue vivo; después "exit\r" cierra la app en ≤ 5 s (la sesión sobrevivió) */ }
#[test] fn shell_resolution_follows_config() { /* unit: shell::resolve con default_shell "Command Prompt" → cmd.exe */ }
```
  (Añadir a `ui_probe` `post_syscommand(hwnd, owner_pid, cmd: usize)` para el test de minimizar.)
  `--config` se resuelve en `dolf-app` (no en `paths::config_file()`), con su propia prueba;
  los tests nunca tocan la config real del usuario.

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-app` · Expected: FAIL.
- [ ] **Step 3: Implementar.**
- [ ] **Step 4: Verificar** — Run: `cargo test -p dolf-app` y `cargo xtask ci` · Expected: PASS.
- [ ] **Step 5: Prueba manual** — `cargo run --release -p dolf-app`: escribir comandos en cmd y
  PowerShell, redimensionar, minimizar/restaurar, cerrar con la X y con `exit`. Anotar el
  resultado en el informe (sin capturas con entrada global).
- [ ] **Step 6: Commit** — `git commit -m "feat(app): add dolfterm window app with a GPU-rendered terminal"`

---

### Task 9: Medición de presupuestos de la GUI (`dolf-uibench` + `cargo xtask bench`)

**Files:**
- Create: `crates/dolf-app/src/metrics.rs`, `tools/dolf-uibench/{Cargo.toml, src/main.rs}`
- Modify: `crates/dolf-app/src/app.rs`, `xtask/src/main.rs`, `benches/budgets.toml`

**Interfaces:**
- Contrato de métricas en `dolfterm` (sólo con `--metrics-dir <dir>` (S3); sin el argumento
  no hay coste):
  - escribe `<dir>/ready` (con `create_new`) cuando un `Present` muestra la primera salida de la shell;
  - por cada `Key`/`Text` enviado a la sesión, latencia = QPC en el manejador → QPC tras el
    primer `Present` cuyo frame incluye salida llegada después de esa tecla (sin salida en 1 s →
    se descarta);
  - cuenta `Present`s; `Marker(0)` y `Marker(1)` marcan inicio y fin de la ventana de reposo;
  - en `CloseRequested` escribe `<dir>/metrics.json`:
    `{ "first_frame_ms": f64, "key_latency_ms": [f64], "presents": u64, "idle_presents": u64 }`
    con `first_frame_ms` = creación del proceso (`GetProcessTimes`) → tras el primer `Present`.
- `dolf-uibench` (`anyhow`, sin `unsafe`; usa `dolf_platform::ui_probe` y lectura de memoria/CPU
  de **otro** proceso — añadir `dolf_platform::metrics::process_metrics(pid) -> Result<ProcessMetrics, PlatformError>`
  con `cpu_time: Duration` si aún no existe): lanza `target/release/dolfterm.exe` con
  `--metrics-dir` y `--config` temporales (`Command Prompt`), espera `ready` (≤ 30 s) y:
  1. espera 5 s, `Marker(0)`, mide memoria privada y CPU, espera 10 s, mide de nuevo, `Marker(1)`;
  2. envía 200 caracteres `x` con `post_char` cada 40 ms y luego Escape;
  3. escenario `flood`: escribe `type <archivo temporal de 8 MiB>\r`, y mientras inunda envía 50
     sondas de mensaje registrado (`DolfTerm.MetricsMark`) con `PostMessage`, anotando el QPC al
     enviarlas (latencia = entrega en `dolfterm` − envío; ver enmienda de los presupuestos);
     registra la memoria máxima. Antes de esa inundación, una primera satura el scrollback;
  4. `post_close`, espera salida ≤ 6 s, lee `metrics.json`;
  imprime en stdout un objeto JSON con las métricas de abajo (mismo formato que `dolf-bench`).
- `cargo xtask bench` compila `dolf-app` en release, ejecuta `dolf-uibench` y fusiona su JSON en
  el informe de presupuestos.
- `benches/budgets.toml` (nuevas claves):
  `gui_idle_private_mib = { max = 60.0 }`, `gui_first_frame_ms = { max = 200.0 }`,
  `gui_key_latency_p95_ms = { max = 20.7 }`, `gui_idle_cpu_ms_10s = { max = 10.0 }`,
  `gui_idle_presents = { max = 0.0 }`, `gui_flood_ui_latency_p95_ms = { max = 50.0 }`
  (**enmienda**: sustituye a `gui_flood_key_latency_p95_ms`; sondas de mensaje registrado con
  QPC, post → entrega), `gui_key_samples_missing = { max = 0.0 }` (**nueva**),
  `gui_flood_private_growth_mib = { max = 20.0 }` (medida en una segunda inundación con el
  scrollback saturado). Claves informativas sin límite: `gui_first_launch_after_build_ms` y
  `gui_flood_peak_private_mib`. `gui_first_frame_ms` es la mediana de 3 lanzamientos tras uno de
  calentamiento descartado.

- [ ] **Step 1: Tests que fallan** — en `dolf-app` (unitarios de `metrics.rs`):
  `latency_is_recorded_after_output_and_present` (secuencia sintética key → output → present →
  1 muestra), `key_without_output_is_dropped_after_one_second`,
  `idle_presents_count_between_markers`, `metrics_json_has_expected_fields`; en `dolf-uibench`:
  `p95_of_known_samples` (función de percentil) y `refuses_to_post_when_window_not_owned`
  (usa `ui_probe` con un pid ajeno → error).
- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-app -p dolf-uibench` · Expected: FAIL.
- [ ] **Step 3: Implementar.**
- [ ] **Step 4: Verificar** — Run: `cargo test --workspace` y `cargo xtask bench` · Expected:
  PASS y todas las claves `gui_*` en OK. Si alguna falla, **no se relaja el presupuesto**: se
  informa con números y se para (decisión del controlador).
- [ ] **Step 5: Commit** — `git commit -m "feat(bench): measure GUI budgets with dolf-uibench"`

---

### Task 10: Documentación y cierre del hito 3.1

**Files:**
- Modify: `docs/architecture/ARCHITECTURE.md` (§3.1 crates nuevos, §4.8 decisión tomada con los
  números del prototipo, §6 presupuestos de Fase 3 medidos, §9 lista de crates con `unsafe`, §12
  D25 "UI nativa D3D11 + DirectWrite + Direct2D; GPUI descartado" y D26 "integración de shell
  automática y desactivable" y D27 "meta de 40 MiB retirada: base dominada por el driver"),
  `docs/roadmap.md` (Fase 3: hito 3.1 completado), `README.md` (cómo ejecutar
  `cargo run --release -p dolf-app`; nota sobre Smart App Control y firma en Fase 6).

- [ ] **Step 1:** `cargo xtask ci` y `cargo xtask bench` en verde; pegar el informe de
  presupuestos en el informe de la tarea.
- [ ] **Step 2:** Actualizar los documentos con los valores **medidos** (nunca inventados).
- [ ] **Step 3: Commit** — `git commit -m "docs: record phase 3.1 decisions and measurements"`
