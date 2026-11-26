# DolfTerm Fase 3, hito 3.3a (chrome: barra de título, pestañas, sidebar, logos e icono) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `dolfterm.exe` se ve como el prototipo: barra de título propia con Snap Layouts,
pestañas con varias sesiones de terminal, sidebar con las sesiones abiertas agrupadas por
carpeta y los logos de los agentes instalados, iconos Segoe Fluent e icono propio de la
aplicación («Salto»), con el terminal dentro y sin romper ningún presupuesto.

**Architecture:**
- `dolf-render` gana una API de dibujo de UI **segura**:
  - el trait `Canvas`, implementado con Direct2D sobre el mismo *backbuffer* del swap chain;
  - la fuente Inter embebida y una caché de `IDWriteTextLayout` con claves dinámicas;
  - un atlas de logos rasterizado **en la CPU**, como el prototipo (D2D por GPU retenía 13 MiB).
- El orden del frame es el del prototipo: el grid limpia y dibuja el terminal en su rectángulo, y
  después la UI de D2D dibuja encima el chrome, que es opaco.
- `dolf-window`:
  - quita la barra de título del sistema (`WM_NCCALCSIZE`);
  - responde a `WM_NCHITTEST` con las regiones que le da la app, incluido `HTMAXBUTTON` para Snap
    Layouts;
  - gestiona los botones de la barra de título y carga el icono desde el recurso 1 del `.exe`.
- `dolf-ui` (sin `unsafe`, sin GPU) decide en lógica pura:
  - el layout del chrome y el *hit testing*;
  - el dibujo del chrome sobre `&mut dyn Canvas`, probado con un `Canvas` grabador;
  - la agrupación de la sidebar y los atajos de pestañas.
- `dolf-app`:
  - pasa de una sesión a una lista de pestañas;
  - enruta los eventos de cada sesión a su pestaña;
  - dibuja el chrome y envía el ratón al terminal o al chrome según la región.
- `xtask icons` genera el `.ico` y el `.res` del icono, versionados como los shaders. Así la
  compilación normal no necesita `rc.exe`.

**Tech Stack:**
- Rust 1.100.0 (edición 2024); `windows` 0.62, sólo con *features* nuevas.
- Sólo en `xtask`: `resvg` (Apache-2.0 OR MIT) con `tiny-skia` (BSD-3-Clause), sin *features*
  de texto, para rasterizar el icono.
- Recursos:
  - Inter (OFL) y logos de `@lobehub/icons-static-svg` 1.106.0 (MIT), copiados del prototipo;
  - `junie-color.svg`, que se descarga una vez del mismo paquete y versión;
  - Segoe Fluent Icons, la fuente del sistema de Windows 11.

**Spec:** `docs/superpowers/specs/2026-11-25-fase-3-interfaz-design.md`. Este plan cubre §6.2,
§6.3 (sin paneles divididos) y §6.6, y el icono de la aplicación de §11, con las enmiendas de
abajo.

**Referencia visual:** `C:/Users/angee/dev/DolfTerm-spike/spikes/native/src/ui.rs` (medidas y
colores) y `spikes/ref1.jpg`. El prototipo **no** tiene barra de título propia: dibuja una franja
de 44 DIP debajo de la del sistema. Aquí esa franja **es** la barra de título.

## Enmiendas a la spec (se escriben en la spec en la Task 9)

- **E3 — Cerrar pestaña con `Ctrl+Shift+W`, no `Ctrl+W`.**
  - `Ctrl+W` borra la palabra anterior en bash/readline y en PSReadLine (modo Emacs), y es el
    prefijo de ventanas de vim. Robarlo rompería la edición en la shell.
  - Windows Terminal usa `Ctrl+Shift+W` por el mismo motivo.
- **E4 — El 3.3 se parte en dos planes.**
  - **3.3a (este):** chrome, pestañas, sidebar, logos e icono.
  - **3.3b:** paneles divididos, búsqueda (`Ctrl+Shift+F`, E2), campo de texto del buscador de
    la sidebar y *tooltips*.
- **E5 — En el 3.3a, `+` y New session abren directamente una pestaña de terminal.**
  - La vista New session llega en el 3.4; entonces `+` pasa a abrirla.
- **E6 — El tiempo de cada fila de la sidebar se recalcula sólo cuando se dibuja un frame por
  otro motivo.**
  - No se añade ningún timer: hay que mantener 0 frames en reposo.
  - Un tiempo puede quedarse atrasado mientras nada cambia. El 3.4 reevalúa un timer de minuto
    que sólo corra con la ventana enfocada.

## Global Constraints

- **Plataforma y toolchain:**
  - sólo Windows 11 22H2+ (`MIN_WINDOWS_BUILD = 22_621`);
  - target `x86_64-pc-windows-msvc`;
  - `rust-toolchain.toml` 1.100.0, edición 2024, `[lints] workspace = true`.
- **`unsafe`:**
  - sólo en `dolf-platform`, `dolf-conpty`, `dolf-render`, `dolf-window` y `dolf-uiprobe`, cada
    bloque con `// SAFETY:`;
  - `dolf-term`, `dolf-ui`, `dolf-app` y `xtask` sin `unsafe`.
- Sin `unwrap()` fuera de tests; `thiserror` en librerías y `anyhow` sólo en binarios, `tools/*`
  y `xtask`.
- **Dependencias nuevas:** sólo `resvg` en `xtask` (sin *features* `text`, `system-fonts` ni
  `memmap-fonts`) y *features* nuevas de `windows`. `cargo deny check` en verde.
- **Logs (D24):** nunca contenido del terminal, texto tecleado, títulos de pestaña o sesión,
  portapapeles, rutas del usuario, nombres de carpeta ni argumentos. Sólo ids, longitudes,
  códigos y tiempos.
- **Cero trabajo en reposo:**
  - sin timers, frames ni hilos que despierten sin evento;
  - el *hover* sólo redibuja cuando cambia el elemento bajo el ratón;
  - E6: sin timer para los tiempos de la sidebar.
- **Ningún test ni herramienta inyecta entrada global:**
  - nada de `SendInput`, `keybd_event`, `mouse_event`, `SetCursorPos`, `SendKeys`,
    `SetForegroundWindow` ni `SetFocus` sobre ventanas ajenas;
  - la entrada simulada (incluida `WM_NC*`) se envía con `PostMessageW`/`SendMessageW` sólo a
    una HWND del proceso bajo prueba.
- Ningún test automático escribe ni vacía el portapapeles real.
- **Nada se ejecuta para detectar agentes:**
  - se busca su CLI en `PATH`, nunca en el directorio actual ni en rutas relativas;
  - sólo se comprueba que el archivo existe.
- **Idioma:** código, identificadores, comentarios, textos de la UI y commits en inglés;
  documentación en español.
- **Commits sin ninguna atribución a Claude** (sin `Co-Authored-By`, sin `Claude-Session`).
- `cargo xtask ci` en verde antes de cada commit; commits convencionales.
- **Atajos:**
  - los del 3.2a (copiar, pegar, desplazar) mantienen su prioridad;
  - los atajos de pestañas nunca llegan al PTY;
  - una tecla con auto-repetición nunca abre ni cierra pestañas.
- **Tope de 32 pestañas** (`MAX_TABS`). `Ctrl+Shift+T` con 32 abiertas no hace nada y lo
  registra en el log a nivel `debug`.
- **Medidas en DIP, del prototipo** (se escalan con `dpi/96`):
  - barra de título 44;
  - sidebar 280;
  - padding del terminal 10 (actual);
  - botones de la barra de título 46 × 44;
  - pestaña de 200 de ancho, que se encoge hasta 100 y corta el título con «…»;
  - botón `+` de 36 × 44;
  - iconos de la derecha de 32 × 32 con paso 36.
- **Colores (del prototipo):**

  | Elemento | Color |
  |---|---|
  | Fondo | `#000000` |
  | Superficies | `#0d0d0d`, `#141414`, `#1f1f1f` |
  | Hairline | `#1a1a1a` |
  | Texto | `#ededed` |
  | Texto secundario | `#8a8a8a` |
  | Iconos y pestaña inactiva | `#9a9a9a` |
  | Pestaña activa | `#0f0f0f` |
  | *Hover* de pestaña | `#0a0a0a` |
  | *Hover* de botón de la barra | `#1a1a1a` |
  | *Hover* de cerrar | `#c42b1c` con glifo blanco |
  | Acento | `#4c9ffe` |

- **Fuentes:**
  - UI: Inter embebida (respaldo «Segoe UI Variable Text»);
  - glifos de la barra: «Segoe Fluent Icons» (respaldo «Segoe MDL2 Assets").
- **Presupuestos (spec §8):**
  - memoria privada en reposo con una pestaña ≤ 60 MiB, **con el chrome**;
  - memoria por pestaña adicional ≤ 8 MiB (métrica nueva en la Task 9);
  - primer frame ≤ 200 ms;
  - tecla → Present p95 ≤ 20,7 ms;
  - CPU en reposo ≤ 10 ms en 10 s;
  - 0 frames en reposo;
  - latencia de UI bajo inundación p95 ≤ 50 ms;
  - crecimiento en inundación ≤ 20 MiB;
  - 0 muestras perdidas.

## Seguridad (continúa S1-S15)

- **S16 — Regiones de la barra de título** (Task 3):
  - `WM_NCHITTEST` sólo devuelve códigos de las regiones que fijó la app y de los bordes de
    redimensionado;
  - un `WM_NCLBUTTONUP` falsificado sobre un botón sin un `WM_NCLBUTTONDOWN` previo sobre ese
    mismo botón no hace nada;
  - cerrar sigue pasando por `CloseRequested`, igual que un `WM_CLOSE`.
  - Test: `forged_caption_button_up_without_down_is_ignored`.
- **S17 — Texto de pestañas y sidebar** (Tasks 5 y 6):
  - los títulos ya llegan saneados por `dolf-term` (sin controles, sin bidi, ≤ 256 caracteres);
  - la UI los recorta con «…» al ancho disponible y nunca los registra;
  - el nombre de carpeta de un grupo se muestra pero no se registra.
  - Test: `tab_title_is_trimmed_to_its_width`.
- **S18 — Detección de agentes** (Task 6):
  - `dolf_platform::command::is_on_path` sólo mira directorios absolutos de `PATH`, nunca el
    actual ni `.`;
  - nunca abre ni ejecuta el archivo;
  - acepta `.exe`, `.com`, `.cmd`, `.bat` y `.ps1`, porque los CLI de npm se instalan como
    *shims*.
  - Test: `is_on_path_ignores_relative_and_dot_entries`.
- **S19 — Pestañas** (Task 7):
  - como mucho 32;
  - la auto-repetición no abre ni cierra pestañas;
  - cada pestaña lanza su shell con la misma resolución segura de siempre (`shell::resolve`);
  - al cerrar una pestaña, su sesión se cierra con el límite de tiempo existente
    (`CLOSE_LIMIT`) en un hilo aparte, sin bloquear la UI.
  - Test: `repeated_tab_shortcut_is_ignored`.

## Review Focus

1. **Maximizar en un monitor y arrastrar la ventana a otro con otro DPI.**
   - No se pierde contenido bajo los bordes al maximizar: hay que aplicar el *inset* del marco.
   - La barra de título, las pestañas y el grid se re-escalan.
   - Tests (Task 3): `maximized_client_insets_by_frame`, `dpi_change_rescales_regions`.
2. **Cerrar la pestaña activa cuando su shell termina (`exit`) mientras hay otras.**
   - La app sigue abierta y se activa la pestaña vecina.
   - Sólo la última pestaña cierra la ventana.
   - Test (Task 7): `exit_in_one_tab_keeps_the_others`.
3. **Mucha salida en una pestaña de fondo** (por ejemplo `dir /s` en la pestaña 2 mientras se
   mira la 1).
   - La sesión de fondo no se queda bloqueada por la coalescencia de eventos.
   - Al volver a ella se ve su estado actual.
   - Test (Task 7): `background_tab_output_is_acknowledged`.
4. **Pasar el ratón sobre maximizar.**
   - Aparece Snap Layouts (`HTMAXBUTTON`).
   - Un clic maximiza; un doble clic en la zona libre de la barra maximiza o restaura.
   - Arrastrar desde una pestaña **no** mueve la ventana.
   - Tests (Task 3): `max_button_hit_test_is_htmaxbutton`, `tab_region_is_client`.
5. **Seleccionar texto en el terminal arrastrando hasta la barra de título o la sidebar.**
   - La selección sigue al ratón: la captura es del terminal.
   - El chrome no recibe el arrastre.
   - Test (Task 8): `drag_from_pane_into_chrome_keeps_selecting`.

---

## File Structure

```
crates/dolf-render/src/ui/{mod,canvas,text,fonts}.rs  assets/fonts/*  tests/ui.rs  tests/golden/ui_*.png   # Task 1
crates/dolf-render/src/ui/logos.rs  assets/logos/*  tests/logos.rs                                         # Task 2
crates/dolf-window/src/{chrome,window,events}.rs  tests/window.rs                                          # Task 3
xtask/src/icons.rs  assets/icon/dolfterm.svg  crates/dolf-app/res/{dolfterm.ico,dolfterm.res}  build.rs   # Task 4
crates/dolf-ui/src/chrome/{mod,theme,layout,titlebar,draw,recorder}.rs  src/layout.rs                      # Task 5
crates/dolf-ui/src/chrome/sidebar.rs  crates/dolf-platform/src/command.rs                                  # Task 6
crates/dolf-app/src/{app,tabs,input}.rs  src/shortcuts.rs(dolf-ui)  tests/app.rs  tests/common/mod.rs      # Task 7
crates/dolf-app/src/{app,chrome}.rs  tests/app.rs                                                          # Task 8
tools/dolf-uibench/*  benches/budgets.toml  docs/*                                                         # Task 9
```

---

### Task 1: `dolf-render` — `Canvas` de UI con Direct2D, Inter y caché de texto

**Files:**
- Create:
  - `crates/dolf-render/src/ui/mod.rs`, `src/ui/canvas.rs`, `src/ui/text.rs`, `src/ui/fonts.rs`;
  - `crates/dolf-render/assets/fonts/InterVariable.ttf` y `Inter-LICENSE.txt`, copiados de
    `DolfTerm-spike/spikes/native/assets/`;
  - `crates/dolf-render/tests/ui.rs`.
- Modify: `crates/dolf-render/src/lib.rs` (exportaciones), `src/target.rs` (acceso del
  `UiRenderer` al *backbuffer*, dentro del crate), `Cargo.toml` (*feature*
  `Win32_Graphics_Direct2D_Common` si falta).

**Interfaces:**
- Produces (en `dolf_render`, todo seguro):
  - Tipos geométricos y de color:
    - `#[derive(Debug, Clone, Copy, PartialEq)] pub struct RectF { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }`,
      con `contains((f32, f32)) -> bool` y `inset(f32) -> RectF`. Siempre en DIP.
    - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct Color(pub u32)`, en `0xRRGGBB`
      opaco.
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)] pub enum TextStyle`, del prototipo, en
    tamaño DIP / peso:

    | Variante | Tamaño / peso | Extra |
    |---|---|---|
    | `Title` | 15/600 | |
    | `Body` | 13/400 | |
    | `BodySemi` | 13/600 | |
    | `BodyMed` | 14/600 | |
    | `Small` | 12/400 | |
    | `Label` | 11.5/500 | +0,6 de espaciado |
    | `Tiny` | 11/400 | |
    | `Glyph` | 10 | Segoe Fluent Icons |
    | `GlyphLarge` | 16 | Segoe Fluent Icons |

  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum Align { Start, Center, End }`.
  - `pub trait Canvas`, con todo en DIP:
    - `fn fill_rect(&mut self, r: RectF, c: Color);`
    - `fn fill_round_rect(&mut self, r: RectF, radius: f32, c: Color);`
    - `fn stroke_round_rect(&mut self, r: RectF, radius: f32, width: f32, c: Color);`
    - `fn line(&mut self, from: (f32, f32), to: (f32, f32), width: f32, c: Color);`
    - `fn text(&mut self, r: RectF, s: &str, style: TextStyle, c: Color, align: Align) -> f32;`
      dibuja en una línea, centrado en vertical, y corta con «…» si no cabe. Devuelve el ancho
      dibujado.
    - `fn measure(&mut self, s: &str, style: TextStyle) -> f32;`
    - `fn logo(&mut self, id: LogoId, r: RectF);`. En esta tarea sólo dibuja
      `LogoId::Terminal`; los logos de archivo llegan en la Task 2.
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)] pub enum LogoId { Claude, OpenAi, Gemini, Antigravity, Grok, Copilot, Opencode, Junie, Terminal }`.
    `Terminal` no es un archivo: es el glifo de terminal del prototipo (`ui.rs:547-549`),
    dibujado con primitivas en el color del texto.
    - `fn scale(&self) -> f32;` (`dpi/96`), para alinear las líneas finas al píxel.
  - `pub struct UiRenderer`:
    - `UiRenderer::new(gpu: &Gpu, text: &TextSystem) -> Result<UiRenderer, RenderError>`;
    - `draw(&mut self, gpu: &Gpu, target: &dyn RenderTarget, dpi: u32, f: impl FnOnce(&mut dyn Canvas)) -> Result<(), RenderError>`.
      Usa `BeginDraw`/`EndDraw` sobre el *backbuffer*, **sin limpiar**: dibuja encima de lo que
      pintó el grid. `D2DERR_RECREATE_TARGET` → `RenderError::DeviceLost`.
    - `set_dpi(dpi)`.
- Detalles internos:
  - Un único `ID2D1DeviceContext` creado del `ID2D1Device` del `Gpu`, con antialiasing de
    texto en escala de grises. El bitmap destino se crea del *backbuffer* (`CreateBitmapFromDxgiSurface`,
    `TARGET | CANNOT_DRAW`), se cachea por tamaño y se suelta antes de `Surface::resize`.
  - Caché de layouts: clave `(TextStyle, String, ancho_max_dip_redondeado)`, LRU de 512
    entradas. Ninguna cadena se registra.
  - Inter se carga con `CreateInMemoryFontFileLoader` → `CreateFontSetBuilder` → colección
    privada, como en `ui.rs:262-284` del prototipo. Cifras tabulares (`tnum`) en todo layout.
  - Un solo `ID2D1SolidColorBrush`, al que se cambia el color en cada llamada.

- [ ] **Step 1: Tests que fallan** (`tests/ui.rs`, WARP, golden con la tolerancia de `tests/grid.rs`)

```rust
#[test] fn ui_primitives_match_golden() { /* Offscreen 320x120 a 96 dpi, clear negro; fill_rect, fill_round_rect r8, stroke_round_rect, line 1px, text Body "DolfTerm", glifo E922 en Glyph → golden ui_primitives.png */ }
#[test] fn ui_scales_with_dpi() { /* lo mismo a 144 dpi en 480x180 → golden ui_primitives_144.png */ }
#[test] fn long_text_is_trimmed_with_ellipsis() { /* text en ancho 60 de "a very long tab title here" devuelve ≤ 60 y measure("…")>0; golden ui_trim.png */ }
#[test] fn ui_draws_over_the_grid_without_clearing() { /* GridRenderer::draw y luego UiRenderer::draw que sólo pinta un rect en una esquina: el resto conserva los píxeles del grid */ }
#[test] fn text_cache_is_bounded() { /* 2000 cadenas distintas → cache_len() ≤ 512 (accesor #[cfg(feature="test-support")]) */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-render --test ui` · Expected: FAIL (no existe `UiRenderer`).
- [ ] **Step 3: Implementar** según las Interfaces. Las imágenes golden se generan con `DOLF_UPDATE_GOLDENS=1` y se revisan a ojo antes de versionarlas.
- [ ] **Step 4: Verificar** — Run: `cargo test -p dolf-render` · Expected: PASS, golden incluidos.
- [ ] **Step 5: Commit** — `git commit -m "feat(render): add a safe Direct2D UI canvas with Inter and a text layout cache"`

---

### Task 2: `dolf-render` — atlas de logos en la CPU

**Files:**
- Create:
  - `crates/dolf-render/src/ui/logos.rs`;
  - `crates/dolf-render/assets/logos/`:
    - copiados de `DolfTerm-spike/spikes/native/assets/icons/`: `claude-color.svg`,
      `openai.svg`, `gemini-color.svg`, `antigravity-color.svg`, `antigravity-128.png`,
      `grok.svg`, `githubcopilot.svg`, `opencode.svg` y `NOTICE.txt`;
    - `junie-color.svg`, descargado de
      `https://unpkg.com/@lobehub/icons-static-svg@1.106.0/icons/junie-color.svg`. Hay que
      comprobar que es un SVG sin `<script>`, `<foreignObject>` ni referencias externas, y
      anotar su SHA-256 en `NOTICE.txt`;
  - `crates/dolf-render/tests/logos.rs`.
- Modify: `src/ui/canvas.rs` (implementa `Canvas::logo`), `Cargo.toml` (*features*
  `Win32_Graphics_Imaging`, `Win32_UI_Shell` para `SHCreateMemStream`, si faltan).

**Interfaces:**
- Consumes: `LogoId` y `Canvas` (Task 1).
- Produces:
  - `Canvas::logo(id, r)` dibuja el logo ajustado al cuadrado de `r`, alineado al píxel.
- Pipeline, el del prototipo (`ui.rs:42-155`):
  - cada logo se rasteriza la primera vez que se usa a un tamaño en píxeles. Usa un
    `ID2D1Factory` `SINGLE_THREADED` y un *render target* WIC **software**
    (`D2D1_RENDER_TARGET_TYPE_SOFTWARE`) con `DrawSvgDocument`;
  - el SVG se preprocesa igual (`currentColor` → color del texto, `<mask>` → `<clipPath>`);
  - Antigravity usa el PNG con WIC y `HighQualityCubic`;
  - los píxeles se suben a un único `ID2D1Bitmap1` atlas con celdas de 48 px y 16 por fila. El
    atlas se rehace al cambiar de DPI.
  - Ningún SVG pasa por el dispositivo D2D de GPU, porque deja 13 MiB residentes.

- [ ] **Step 1: Tests que fallan** (`tests/logos.rs`, WARP)

```rust
#[test] fn every_logo_renders_non_empty() { /* para cada LogoId en 16 y 24 DIP: algún píxel distinto del fondo dentro del cuadrado y ninguno fuera */ }
#[test] fn logos_match_golden() { /* fila con los 9 logos a 16 DIP sobre negro → golden logos_row.png */ }
#[test] fn logo_atlas_survives_dpi_change() { /* dibujar a 96, set_dpi(144), dibujar: sin error y tamaño en px escalado */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-render --test logos` · Expected: FAIL.
- [ ] **Step 3: Implementar.** Ningún `unsafe` sin `// SAFETY:`.
- [ ] **Step 4: Verificar** — Run: `cargo test -p dolf-render` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(render): rasterise agent logos on the CPU into a UI atlas"`

---

### Task 3: `dolf-window` — barra de título propia, Snap Layouts e icono

**Files:**
- Create: `crates/dolf-window/src/chrome.rs` (cálculos puros de NC y regiones).
- Modify: `src/window.rs` (wndproc), `src/events.rs`, `src/lib.rs`, `tests/window.rs`.

**Interfaces:**
- Produces:
  - `WindowOptions` gana `custom_frame: bool` e `icon_resource: Option<u16>`. Con `Some(1)`,
    usa `LoadIconWithScaleDown` del módulo actual para `ICON_BIG` (`SM_CXICON`) e
    `ICON_SMALL` (`SM_CXSMICON`) a su DPI, y los vuelve a cargar en `WM_DPICHANGED`. Si el
    recurso no existe, sigue sin icono y lo registra a nivel `debug`.
  - En píxeles físicos de cliente:
    - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct RectPx { pub x: i32, pub y: i32, pub w: i32, pub h: i32 }`;
    - `#[derive(Debug, Clone, Default, PartialEq, Eq)] pub struct ChromeRegions { pub caption_h: i32, pub minimize: RectPx, pub maximize: RectPx, pub close: RectPx, pub interactive: Vec<RectPx>, pub text_area: Option<RectPx> }`.
  - `Window::set_chrome_regions(&self, regions: ChromeRegions)`: la app la llama en cada
    layout.
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum CaptionButton { Minimize, Maximize, Close }`.
  - Eventos nuevos:
    - `WindowEvent::CaptionHover(Option<CaptionButton>)`, que sólo se emite al cambiar;
    - `WindowEvent::CaptionPressed(Option<CaptionButton>)`;
    - `WindowEvent::Maximized(bool)`.
  - `Window::is_maximized() -> bool`.
- Comportamiento con `custom_frame`:
  - **`WM_NCCALCSIZE` (`wParam` TRUE):**
    - sin maximizar, se quitan del cliente sólo los bordes izquierdo, derecho e inferior (grosor
      `SM_CXFRAME + SM_CXPADDEDBORDER` a su DPI); el borde superior queda en 0;
    - maximizada, se quita el grosor en los cuatro lados (`maximized_client_insets_by_frame`).
    - Función pura: `fn client_insets(maximized: bool, frame: i32) -> (i32, i32, i32, i32)`.
  - **`WM_NCHITTEST`**, función pura
    `fn hit_test(p: (i32,i32), client: (i32,i32), r: &ChromeRegions, frame: i32, maximized: bool) -> u32`:
    1. sin maximizar, los `frame` píxeles superiores → `HTTOP`, y sus esquinas → `HTTOPLEFT` o
       `HTTOPRIGHT`;
    2. `minimize` → `HTMINBUTTON`, `maximize` → `HTMAXBUTTON` y `close` → `HTCLOSE`;
    3. dentro de `interactive` → `HTCLIENT`;
    4. `y < caption_h` → `HTCAPTION`;
    5. en otro caso, `HTCLIENT`.

    Los bordes laterales e inferior los resuelve `DefWindowProcW`, porque están fuera del
    cliente.
  - **Botones:**
    - `WM_NCMOUSEMOVE` sobre un botón emite `CaptionHover(Some(b))`;
    - `WM_NCMOUSELEAVE` (con `TrackMouseEvent(TME_NONCLIENT | TME_LEAVE)`) emite
      `CaptionHover(None)`;
    - `WM_NCLBUTTONDOWN` sobre un botón lo recuerda y emite `CaptionPressed(Some(b))`; **no**
      llama a `DefWindowProcW`, que dibujaría botones clásicos;
    - `WM_NCLBUTTONUP` sobre el **mismo** botón ejecuta la acción: minimizar `SW_MINIMIZE`,
      maximizar con alternancia `SW_MAXIMIZE`/`SW_RESTORE`, cerrar con `CloseRequested`. En
      otro caso no hace nada (S16).
    - Los demás códigos NC van a `DefWindowProcW`: arrastre, doble clic que maximiza y clic
      derecho con el menú del sistema.
  - **`WM_SETCURSOR`:** el I-beam sólo con `HTCLIENT` y el punto dentro de `text_area`. Si no,
    la flecha (o la que dé `DefWindowProcW` en los bordes).
  - **`WM_GETMINMAXINFO`:** mínimo de 640 × 400 DIP a su DPI.
  - **`WM_SIZE`:** emite `Maximized(bool)` cuando cambia el estado.
  - **DWM:** se mantienen el modo oscuro inmersivo y el color de *caption* negro
    (`DWMWA_CAPTION_COLOR` = 0).

- [ ] **Step 1: Tests que fallan** (unitarios en `chrome.rs` y de integración en `tests/window.rs`
  con una ventana oculta propia, `SendMessageW`)

```rust
// chrome.rs
#[test] fn restored_client_keeps_top_edge() { /* client_insets(false, 8) == (8, 0, 8, 8) (izq, arriba, der, abajo) */ }
#[test] fn maximized_client_insets_by_frame() { /* client_insets(true, 8) == (8, 8, 8, 8) */ }
#[test] fn max_button_hit_test_is_htmaxbutton() { /* punto en r.maximize → HTMAXBUTTON; en minimize → HTMINBUTTON; en close → HTCLOSE */ }
#[test] fn tab_region_is_client() { /* punto en un rect de interactive con y < caption_h → HTCLIENT */ }
#[test] fn free_caption_is_htcaption() { /* y < caption_h fuera de todo rect → HTCAPTION */ }
#[test] fn top_edge_resizes_only_when_restored() { /* y=2 → HTTOP sin maximizar; con maximized → no HTTOP */ }
// tests/window.rs
#[test] fn nchittest_uses_the_regions() { /* set_chrome_regions y luego SendMessageW(WM_NCHITTEST, pantalla→cliente) devuelve HTMAXBUTTON en el centro de maximize */ }
#[test] fn caption_minimize_click_minimizes() { /* WM_NCLBUTTONDOWN y WM_NCLBUTTONUP con HTMINBUTTON → IsIconic y evento Minimized */ }
#[test] fn forged_caption_button_up_without_down_is_ignored() { /* sólo WM_NCLBUTTONUP HTCLOSE → no llega CloseRequested antes del marcador */ }
#[test] fn caption_close_click_requests_close() { /* down+up HTCLOSE → CloseRequested */ }
#[test] fn caption_hover_events_only_on_change() { /* dos WM_NCMOUSEMOVE sobre maximize → un solo CaptionHover(Some(Maximize)) */ }
#[test] fn dpi_change_rescales_regions() { /* WM_DPICHANGED a 144: el grosor del marco y el mínimo de WM_GETMINMAXINFO se recalculan */ }
#[test] fn missing_icon_resource_is_not_fatal() { /* icon_resource Some(1) en el binario de test, que no tiene recurso → la ventana se crea y WM_GETICON == 0 */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-window` · Expected: FAIL.
- [ ] **Step 3: Implementar.** Las funciones puras (`client_insets`, `hit_test`) en
  `chrome.rs`, y la wndproc sólo las llama. Sin `custom_frame`, el comportamiento actual no
  cambia: todos los tests existentes siguen igual.
- [ ] **Step 4: Verificar** — Run: `cargo test -p dolf-window` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(window): custom title bar with Snap Layouts hit testing and caption buttons"`

---

### Task 4: icono de la aplicación («Salto») — `.ico` y `.res` versionados

**Files:**
- Create:
  - `assets/icon/dolfterm.svg`, copiado de `.superpowers/icon-d-salto.svg`;
  - `xtask/src/icons.rs`;
  - `crates/dolf-app/res/dolfterm.ico` y `crates/dolf-app/res/dolfterm.res`, generados y
    versionados.
- Modify:
  - `xtask/src/main.rs`: subcomando `icons [--check]` y `ci` llama a `icons --check`;
  - `xtask/Cargo.toml`: `resvg` con `default-features = false`;
  - `crates/dolf-app/build.rs`: `cargo:rustc-link-arg-bins=<ruta absoluta>/res/dolfterm.res`,
    sólo con MSVC, y `rerun-if-changed`;
  - `crates/dolf-app/src/app.rs`: `icon_resource: Some(1)`. `custom_frame` sigue en `false`
    hasta la Task 8;
  - `crates/dolf-uiprobe`: `window_icon(hwnd) -> bool`, con `WM_GETICON` y
    `GetClassLongPtrW(GCLP_HICON)`, tras `assert_owned`.

**Interfaces:**
- Produces:
  - `cargo xtask icons` rasteriza el SVG con `resvg` a 16, 20, 24, 32, 40, 48, 64 y 256 px;
  - escribe un `.ico` con entradas PNG;
  - escribe a mano un `.res` de Win32: la cabecera nula de 32 bytes, un `RT_ICON` (tipo 3)
    por tamaño con ids 1..=8 y un `RT_GROUP_ICON` (tipo 14) con id 1 y entradas `GRPICONDIRENTRY`
    que apuntan a esos ids, todo alineado a 4 bytes. Sin `rc.exe`.
  - El resultado es determinista: mismos bytes en cada ejecución. `--check` regenera en memoria
    y falla si difiere de lo versionado.
  - `pub fn write_res(icons: &[(u16, Vec<u8>)]) -> Vec<u8>` y
    `pub fn write_ico(icons: &[(u32, Vec<u8>)]) -> Vec<u8>` en `icons.rs`, con tests unitarios.

- [ ] **Step 1: Tests que fallan**

```rust
// xtask/src/icons.rs
#[test] fn ico_header_lists_every_size() { /* write_ico con 2 PNG: reserved 0, type 1, count 2; anchos 16 y 0 (=256) */ }
#[test] fn res_has_group_and_icons_aligned() { /* write_res: primera cabecera nula de 32 bytes; cada recurso empieza alineado a 4; un tipo 14 con id 1 cuyo directorio referencia ids 1..=n */ }
#[test] fn icons_are_deterministic() { /* dos rasterizaciones del SVG dan bytes idénticos */ }
// crates/dolf-app/tests/app.rs
#[test] fn exe_window_has_the_app_icon() { /* lanzar con test host; uiprobe::window_icon(hwnd) == true */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p xtask icons` · Expected: FAIL.
- [ ] **Step 3: Implementar** y generar con `cargo xtask icons`. Revisar a ojo el `.ico` a 16 y
  256 px antes de versionarlo. Comprobar `cargo deny check`.
- [ ] **Step 4: Verificar** — Run: `cargo xtask ci` · Expected: exit 0, incluido `icons --check`.
- [ ] **Step 5: Commit** — `git commit -m "feat(app): embed the DolfTerm app icon from a generated resource"`

---

### Task 5: `dolf-ui` — layout del chrome, barra de título y pestañas

**Files:**
- Create: `crates/dolf-ui/src/chrome/mod.rs`, `theme.rs`, `layout.rs`, `titlebar.rs`, `draw.rs`,
  `recorder.rs` (el `Canvas` grabador, `pub` con la *feature* `test-support` y en
  `#[cfg(test)]`).
- Modify: `crates/dolf-ui/src/layout.rs` (`grid_for` y `cell_at` con origen), `src/lib.rs`, y las
  llamadas en `dolf-app` (`input.rs::hit`, `app.rs::relayout`, `place_ime`), que siguen
  pasando el origen actual `(pad, pad)` hasta la Task 8.

**Interfaces:**
- Consumes: `Canvas`, `RectF`, `Color`, `TextStyle`, `Align` y `LogoId` (Tasks 1-2);
  `ChromeRegions`, `RectPx` y `CaptionButton` (Task 3).
- Produces:
  - `theme.rs`: `pub const` con todos los colores y medidas de Global Constraints:
    `TITLE_BAR_H = 44.0`, `SIDEBAR_W = 280.0`, `CAPTION_BTN_W = 46.0`, `TAB_MAX_W = 200.0`,
    `TAB_MIN_W = 100.0`, `PLUS_W = 36.0`, `RIGHT_ICON = 32.0`, `RIGHT_ICON_STRIDE = 36.0`.
  - Glifos de Segoe Fluent Icons:

    | Constante | Código |
    |---|---|
    | `GLYPH_MINIMIZE` | `'\u{E921}'` |
    | `GLYPH_MAXIMIZE` | `'\u{E922}'` |
    | `GLYPH_RESTORE` | `'\u{E923}'` |
    | `GLYPH_CLOSE` | `'\u{E8BB}'` |
    | `GLYPH_ADD` | `'\u{E710}'` |
    | `GLYPH_SIDEBAR` | `'\u{E700}'` |
    | `GLYPH_CHART` | `'\u{E9D2}'` |
    | `GLYPH_PULSE` | `'\u{E95E}'` |
    | `GLYPH_GLOBE` | `'\u{E774}'` |

  - Vista de una pestaña:
    `pub struct TabView { pub title: String, pub logo: LogoId, pub bell: bool }`. En el 3.3a,
    `logo` siempre es `LogoId::Terminal`.
  - Estado del chrome:
    `pub struct ChromeState { pub tabs: Vec<TabView>, pub active: usize, pub sidebar_open: bool, pub maximized: bool, pub focused: bool, pub hover: Option<ChromeHit>, pub pressed: Option<ChromeHit>, pub sidebar: SidebarView }`.
    `SidebarView` es de la Task 6; aquí basta `Default`.
  - Elementos que se pueden tocar:
    `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum ChromeHit { SidebarToggle, Tab(usize), TabClose(usize), NewTab, Usage, Activity, Globe, Caption(CaptionButton), NewSession, Folder, SessionRow(usize) }`.
  - Layout:
    `pub struct ChromeLayout { pub client: RectF, pub title_bar: RectF, pub sidebar: Option<RectF>, pub pane: RectF, pub tabs: Vec<RectF>, pub tab_close: Vec<RectF>, pub new_tab: RectF, pub right_icons: [RectF; 3], pub caption: [RectF; 3], pub sidebar_toggle: RectF }`.
    - Se construye con
      `ChromeLayout::compute(client_dip: (f32, f32), tab_count: usize, sidebar_open: bool) -> ChromeLayout`.
    - Las pestañas empiezan en `SIDEBAR_W + 1` con la sidebar abierta, o tras el botón de
      sidebar (x = 52) con ella cerrada.
    - Ancho de pestaña: `clamp((espacio_libre) / n, TAB_MIN_W, TAB_MAX_W)`, donde el espacio
      libre llega hasta `+`, los iconos de la derecha y los botones de la barra. Las que no
      caben a `TAB_MIN_W` no se dibujan; la activa siempre es visible: si quedaría fuera, ocupa
      el último hueco.
    - `pane` es todo lo que hay bajo la barra y a la derecha de la sidebar.
  - `ChromeLayout::hit(&self, state: &ChromeState, p: (f32, f32)) -> Option<ChromeHit>`. La
    `×` de una pestaña sólo se puede tocar si la pestaña está activa o bajo el ratón.
  - `ChromeLayout::regions(&self, scale: f32) -> ChromeRegions`. `interactive` incluye las
    pestañas, `+`, el botón de sidebar, los iconos de la derecha y **toda** la sidebar;
    `text_area` es `pane`.
  - `pub fn draw_title_bar(c: &mut dyn Canvas, l: &ChromeLayout, s: &ChromeState)`:
    - fondo, hairline inferior `#1a1a1a` y separador vertical en `SIDEBAR_W`;
    - botón de sidebar y, con ella abierta, la etiqueta «DolfTerm» (`BodySemi`, `#cfcfcf`, x 52);
    - pestañas:
      - logo a 16 DIP en x+14;
      - título `Body` desde x+38, recortado (S17);
      - activa con relleno `#0f0f0f` y texto `#ededed`; inactiva en `#9a9a9a`; *hover* `#0a0a0a`;
      - `×` (`GLYPH_CLOSE` a 10 DIP) en un cuadrado de 24 a la derecha, sólo en la activa o la
        del *hover*;
      - un punto `#4c9ffe` de 6 DIP antes del título si `bell`;
      - separador vertical tras cada pestaña;
    - `+` con `GLYPH_ADD`;
    - los tres iconos de la derecha en `#9a9a9a`. En el 3.3a se dibujan **deshabilitados** a
      45 % de opacidad (`#454545`) y no reaccionan: la spec §11 los deja sin comportamiento;
    - botones de la barra:
      - glifos a 10 DIP;
      - *hover* `#1a1a1a`; el de cerrar `#c42b1c` con glifo blanco;
      - `GLYPH_RESTORE` si `maximized`;
      - con la ventana sin foco, glifos en `#5a5a5a`.
  - `crates/dolf-ui/src/layout.rs`:
    - `grid_for(area_px: (u32, u32), cell, padding_px)` pasa a recibir el **tamaño del panel**,
      no del cliente;
    - `cell_at(pos_px, cell, origin_px: (f32, f32), grid)` recibe el origen en vez del padding.
  - `pub fn tab_label(title: &str, fallback: &str) -> &str`: un título vacío muestra el
    *fallback*, que es el nombre del ejecutable de la shell, por ejemplo `cmd`.

- [ ] **Step 1: Tests que fallan** (unitarios, con el grabador; sin GPU)

```rust
#[test] fn layout_with_sidebar_places_pane_right_of_it() { /* compute((1280.,800.),1,true): pane == RectF{x:281,y:44,w:999,h:756} */ }
#[test] fn layout_without_sidebar_uses_full_width() { /* sidebar_open=false: pane.x == 0, sidebar None */ }
#[test] fn tabs_shrink_then_hide_but_keep_active_visible() { /* 1280 de ancho: 3 pestañas → 200 c/u; 12 → ≥ 100 c/u; 40 → las visibles son ≥ 100 y la activa (índice 39) está entre ellas */ }
#[test] fn caption_buttons_are_right_aligned() { /* caption[2] (close).x + 46 == client.w */ }
#[test] fn hit_maps_every_element() { /* centro de cada rect → su ChromeHit; centro del pane → None */ }
#[test] fn tab_close_only_on_active_or_hovered() { /* hit en la × de una pestaña inactiva sin hover → Tab(i), no TabClose(i) */ }
#[test] fn regions_mark_tabs_interactive_and_free_caption_not() { /* regions(1.0): los rects de las pestañas están en interactive; un punto entre el último icono y los botones no */ }
#[test] fn regions_scale_to_pixels() { /* regions(1.5).caption_h == 66 */ }
#[test] fn tab_title_is_trimmed_to_its_width() { /* grabador: la op text de la pestaña tiene r.w ≤ ancho de la pestaña − 38 − 24 */ }
#[test] fn maximized_draws_restore_glyph() { /* grabador: el glifo E923 aparece y E922 no */ }
#[test] fn disabled_right_icons_have_no_hover() { /* hit en Usage devuelve Some(Usage), pero draw con hover=Usage no dibuja fondo de hover */ }
#[test] fn cell_at_uses_the_pane_origin() { /* origen (291., 54.): el píxel (291,54) → fila 0, col 0; (290,54) → col 0 con Side::Left (sujeción) */ }
#[test] fn empty_title_shows_the_shell_name() { /* tab_label("", "cmd") == "cmd" */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-ui chrome` · Expected: FAIL.
- [ ] **Step 3: Implementar.** Actualizar las llamadas de `dolf-app` al nuevo `grid_for` y
  `cell_at` sin cambiar el comportamiento: el área es el cliente entero y el origen,
  `(pad, pad)`.
- [ ] **Step 4: Verificar** — Run: `cargo xtask ci` · Expected: exit 0.
- [ ] **Step 5: Commit** — `git commit -m "feat(ui): chrome layout, hit testing and title bar drawing"`

---

### Task 6: `dolf-ui` — sidebar, y detección de agentes en `dolf-platform`

**Files:**
- Create: `crates/dolf-ui/src/chrome/sidebar.rs`.
- Modify: `crates/dolf-platform/src/command.rs` (`is_on_path`), `crates/dolf-ui/src/chrome/mod.rs`.

**Interfaces:**
- Consumes: `Canvas`, `LogoId`, `ChromeLayout`, `ChromeState` y `ChromeHit` (Task 5).
- Produces:
  - `pub fn is_on_path(name: &OsStr, view: &dyn SystemView) -> bool` en
    `dolf_platform::command` (S18):
    - mismas reglas de nombre que `resolve_unvalidated`: nada de separadores, unidad ni NUL;
    - recorre sólo las entradas absolutas de `PATH` y prueba `name` con `.exe`, `.com`, `.cmd`,
      `.bat` y `.ps1`;
    - sólo consulta la existencia con `SystemView`; nunca abre el archivo.
  - Tabla de agentes:
    `pub const AGENTS: [(&str, LogoId); 8] = [("claude", Claude), ("codex", OpenAi), ("gemini", Gemini), ("antigravity", Antigravity), ("grok", Grok), ("copilot", Copilot), ("opencode", Opencode), ("junie", Junie)]`.
  - Fila de sesión:
    `pub struct SessionRow { pub tab: usize, pub title: String, pub logo: LogoId, pub group: String, pub age: Duration }`.
    `group` es el último componente de la carpeta de lanzamiento de la pestaña.
  - `#[derive(Default)] pub struct SidebarView { pub rows: Vec<SessionRow>, pub agents: Vec<LogoId> }`.
  - `pub fn group_rows(rows: &[SessionRow]) -> Vec<(String, Vec<usize>)>`: los grupos salen en
    el orden de su primera pestaña y, dentro de cada grupo, por orden de pestaña.
  - `pub fn relative_age(d: Duration) -> String`:

    | Edad | Resultado |
    |---|---|
    | < 60 s | `"now"` |
    | < 60 min | `"{m}m"` |
    | < 24 h | `"{h}h"` |
    | más | `"{d}d"` |

  - `pub fn draw_sidebar(c: &mut dyn Canvas, l: &ChromeLayout, s: &ChromeState)`, con las
    medidas del prototipo (`ui.rs:584-647`; x 10, ancho interior 260, y desde 56):
    - botón New session de 214 × 38, r8, `#141414`, sombra 0,35, texto `Body` y atajo
      «Ctrl+Shift+T» en `Small` `#8a8a8a`;
    - botón de carpeta de 38 × 38, **deshabilitado** hasta el 3.4;
    - caja «Search agents» de 36 de alto con el chip «/». Se dibuja **deshabilitada**: el
      campo de texto llega en el 3.3b (E4);
    - segmentado All/Waiting/Working: All seleccionado; Waiting y Working deshabilitados
      (Fase 4) y sin contadores inventados;
    - lista:
      - por grupo, una cabecera `Label` en `#8a8a8a` con el nombre de carpeta;
      - filas de 44 de alto con logo de 16, título `Body` recortado y edad `Small` a la
        derecha;
      - la fila de la pestaña activa con relleno `#0f0f0f` y la del *hover* con `#0a0a0a`;
      - sin filas, el estado vacío «No agents running» del prototipo;
    - pie: hairline en `h − 84`, los logos de `agents` a 16 DIP con paso 33 y, en `h − 22`,
      «Archived» deshabilitado y sin contador.
  - `ChromeLayout::compute` gana los rects de la sidebar (`new_session`, `folder`, filas) y
    `hit` devuelve `NewSession`, `Folder` y `SessionRow(i)`. `Folder` existe, pero no hace nada
    hasta el 3.4.

- [ ] **Step 1: Tests que fallan**

```rust
// dolf-platform command.rs (FakeSystem)
#[test] fn is_on_path_finds_cmd_shims() { /* PATH=C:\npm; existe C:\npm\codex.cmd → is_on_path("codex") */ }
#[test] fn is_on_path_ignores_relative_and_dot_entries() { /* PATH=".;rel;C:\bin"; codex.exe sólo en "." y en "rel" → false */ }
#[test] fn is_on_path_rejects_names_with_separators() { /* "..\\codex", "C:codex", "a/b" → false */ }
// dolf-ui sidebar.rs
#[test] fn rows_group_by_folder_in_tab_order() { /* pestañas [dev, DolfTerm, dev] → [("dev",[0,2]),("DolfTerm",[1])] */ }
#[test] fn relative_age_buckets() { /* 59s "now"; 61s "1m"; 3600s "1h"; 90000s "1d" */ }
#[test] fn empty_sidebar_shows_no_agents_running() { /* grabador: texto "No agents running" presente */ }
#[test] fn active_row_is_highlighted() { /* grabador: fill_rect #0f0f0f en el rect de la fila de la pestaña activa */ }
#[test] fn session_row_hit_returns_its_tab() { /* hit en la 2.ª fila del grupo "dev" → SessionRow(2) */ }
#[test] fn disabled_controls_do_not_hover() { /* hover = Folder: sin relleno de hover */ }
#[test] fn sidebar_never_invents_counts() { /* grabador: ningún texto numérico junto a Waiting, Working ni Archived */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-platform is_on_path` y `cargo test -p dolf-ui sidebar` · Expected: FAIL.
- [ ] **Step 3: Implementar.**
- [ ] **Step 4: Verificar** — Run: `cargo xtask ci` · Expected: exit 0.
- [ ] **Step 5: Commit** — `git commit -m "feat(ui): sidebar with sessions grouped by folder and detected agents"`

---

### Task 7: `dolf-app` — varias pestañas de terminal

**Files:**
- Create: `crates/dolf-app/src/tabs.rs`.
- Modify:
  - `crates/dolf-app/src/app.rs` (`Terminal` pasa a ser la ventana con `tabs`) y `src/input.rs`;
  - `crates/dolf-uiprobe/src/lib.rs` (`post_test_command`);
  - `crates/dolf-ui/src/shortcuts.rs`: nuevos `Command` `NewTab`, `CloseTab`, `NextTab` y
    `PrevTab`;
  - `crates/dolf-app/tests/app.rs`, `tests/common/mod.rs`.

**Interfaces:**
- Consumes: `SessionManager` (varias sesiones, un solo canal de eventos) y `shell::resolve`.
- Produces:
  - `tabs.rs`, con
    `pub(crate) struct Tab { pub id: TabId, pub session: Option<SessionId>, pub pane: TerminalPane, pub keyboard: input::Keyboard, pub pointer: PointerController, pub composition: Option<Composition>, pub pending_keys: Vec<KeyEvent>, pub title: String, pub shell_name: String, pub folder: String, pub changed_at: Instant, pub bell: bool, pub dirty: bool }`
    y `pub(crate) struct TabId(u64)`.
  - `pub(crate) struct Tabs`:
    - `new_tab(&mut self, grid: GridSize) -> TabId` (respeta `MAX_TABS = 32`);
    - `close(&mut self, id) -> Option<SessionId>`;
    - `active()` y `active_mut()`;
    - `activate(index)`;
    - `next()` y `prev()`, cíclicos;
    - `by_session(SessionId) -> Option<&mut Tab>`;
    - `len()`.
  - Lanzamiento: cada pestaña se lanza en un hilo `dolf-start` que deja
    `(TabId, Result<SessionId, StartError>)` en una cola `Shared.started: Mutex<VecDeque<…>>`
    y despierta la UI. El `SessionManager` se crea una vez y lo comparten las pestañas.
  - Atajos, en `shortcut(&KeyInput, has_selection)`. Con `repeat == true` devuelven `None`, y
    la tecla se consume igual: no llega al PTY.

    | Atajo | Orden |
    |---|---|
    | `Ctrl+Shift+T` | `NewTab` |
    | `Ctrl+Shift+W` | `CloseTab` (E3) |
    | `Ctrl+Tab` | `NextTab` |
    | `Ctrl+Shift+Tab` | `PrevTab` |

  - Eventos de sesión, enrutados por id a su pestaña:
    - `Output`: si la pestaña está activa, `render` y redibujar. Si no, se **reconoce** con
      `with_terminal(|_| ())` y se marca `dirty`; al activarla se hace `render`;
    - `TitleChanged` y `TitleReset`: actualizan `title` y `changed_at`. Sólo la activa cambia
      el título de la ventana: `"{title} — DolfTerm"`, o `"DolfTerm"` si el título está vacío;
    - `Bell`: `bell = true` si la pestaña no está activa; activarla lo limpia;
    - `Exited`: cierra esa pestaña. Si era la última, `Control::Exit`.
  - Cerrar una pestaña:
    - `begin_close` y el cierre de la sesión en el hilo cerrador existente;
    - activa la pestaña de la derecha, o la de la izquierda si era la última.
  - **Gancho de test, sólo en compilaciones de depuración y sólo con `--test-host-dir`** (como
    S10):
    - el mensaje registrado `"DolfTerm.TestCommand"` ejecuta un `Command` de pestañas:
      `wParam` 1 = `NewTab`, 2 = `CloseTab`, 3 = `NextTab`, 4 = `PrevTab`;
    - en *release* el mensaje no se registra, y sin `--test-host-dir` se ignora;
    - hace falta porque los modificadores se leen con `GetKeyState`, y un `Ctrl+Shift+T`
      posteado desde otro proceso no los lleva;
    - `dolf-uiprobe` gana `post_test_command(hwnd, owner_pid, cmd: u32)`, con la misma
      comprobación de dueño que el resto.
  - `folder`: el último componente de la carpeta de lanzamiento (`starting_directory` o el
    perfil). No se registra nunca (S17).
  - Al cambiar de pestaña:
    - se cancela el puntero de la saliente (`PointerController::cancel`) y se limpia su
      composición;
    - se redimensiona la entrante si el tamaño del panel cambió mientras estaba de fondo.

- [ ] **Step 1: Tests que fallan**

```rust
// dolf-ui shortcuts.rs
#[test] fn tab_shortcuts_map_to_commands() { /* Ctrl+Shift+T → NewTab; Ctrl+Shift+W → CloseTab; Ctrl+Tab → NextTab; Ctrl+Shift+Tab → PrevTab */ }
#[test] fn ctrl_w_alone_is_not_a_shortcut() { /* Ctrl+W → None (llega a la shell) */ }
#[test] fn repeated_tab_shortcut_is_ignored() { /* Ctrl+Shift+T con repeat=true → None */ }
// dolf-app tabs.rs
#[test] fn closing_active_tab_activates_right_neighbour() { /* [a,b,c] activa b; close(b) → activa c; close(c) → activa a */ }
#[test] fn tabs_are_capped_at_32() { /* el 33.º new_tab no añade */ }
#[test] fn next_and_prev_wrap() { /* 3 pestañas: next desde la 2 → 0; prev desde la 0 → 2 */ }
// dolf-app tests/app.rs (e2e, sólo PostMessage a la HWND propia; las órdenes de pestaña, con
// ui_probe::post_test_command y launch_with_test_host)
#[test] fn new_tab_command_starts_a_second_shell() { /* NewTab → wait_child cuenta 2 cmd.exe */ }
#[test] fn test_command_is_ignored_without_test_host() { /* Dolfterm::launch sin --test-host-dir; NewTab → sigue habiendo 1 cmd.exe tras 2 s */ }
#[test] fn exit_in_one_tab_keeps_the_others() { /* 2 pestañas; "exit" en la activa → la ventana sigue y queda 1 cmd.exe; "exit" en la otra → la app sale con código 0 */ }
#[test] fn window_title_follows_the_active_tab() { /* "title uno" en la 1; NewTab y "title dos"; NextTab → el título de la ventana contiene "uno" */ }
#[test] fn background_tab_output_is_acknowledged() { /* pestaña 1: "for /l %i in (1,1,3000) do @echo %i" y NewTab enseguida; tras 3 s, PrevTab y "title fin" → el título cambia (la sesión 1 no se bloqueó) */ }
#[test] fn close_tab_command_closes_only_the_active() { /* 2 pestañas; CloseTab → 1 cmd.exe y la ventana sigue */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-ui shortcuts` y `cargo test -p dolf-app` · Expected: FAIL.
- [ ] **Step 3: Implementar.**
  - Todo el cableado de entrada existente pasa a actuar sobre `tabs.active_mut()`.
  - El chrome aún no se dibuja: el terminal sigue ocupando todo el cliente.
  - Los tests e2e existentes siguen en verde sin cambios.
- [ ] **Step 4: Verificar** — Run: `cargo xtask ci` · Expected: exit 0.
- [ ] **Step 5: Commit** — `git commit -m "feat(app): multiple terminal tabs with per-session event routing"`

---

### Task 8: `dolf-app` — dibujar el chrome y enrutar el ratón

**Files:**
- Create: `crates/dolf-app/src/chrome.rs` (estado del chrome de la ventana).
- Modify: `crates/dolf-app/src/app.rs`, `src/input.rs`, `tests/app.rs`, `tests/common/mod.rs`
  (`first_cell` calcula el origen con `dolf_ui::chrome::ChromeLayout` y el DPI de la ventana).

**Interfaces:**
- Consumes: `UiRenderer` (Task 1), `ChromeRegions` y los eventos `Caption*` y `Maximized`
  (Task 3), `ChromeLayout`, `draw_title_bar` y `draw_sidebar` (Tasks 5-6), `Tabs` (Task 7) e
  `is_on_path` (Task 6).
- Produces:
  - **Ventana:** `custom_frame: true` e `icon_resource: Some(1)`.
  - **Layout:** en cada `relayout`:
    1. `ChromeLayout::compute(client_dip, tabs.len(), sidebar_open)`;
    2. `window.set_chrome_regions(layout.regions(scale))`;
    3. el grid de **todas** las pestañas se calcula con `grid_for(pane_px, …)`, y el origen del
       terminal es `pane.xy + pad`.
  - **Frame:**
    1. `GridRenderer::draw(…, origin = pane + pad)`;
    2. `UiRenderer::draw(…, |c| { draw_title_bar(c, …); if sidebar_open { draw_sidebar(c, …) } })`;
    3. `present`.

    En una pérdida de dispositivo se recrea también `UiRenderer`.
  - **Ratón:**
    - un `MouseDown` dentro de `pane` va al `PointerController` de la pestaña activa, que es
      dueño de la captura hasta el `MouseUp`;
    - un `MouseMove` con un arrastre de terminal activo sigue yendo al terminal aunque salga
      del `pane` (Review Focus 5);
    - fuera del `pane` y sin arrastre, va al chrome: `hit` → `hover`/`pressed`. Se redibuja sólo
      si cambia;
    - el clic se resuelve al soltar sobre el mismo elemento que se pulsó;
    - acciones:

      | Elemento | Acción |
      |---|---|
      | `Tab(i)` | activar |
      | `TabClose(i)`, clic central en `Tab(i)` | cerrar |
      | `NewTab`, `NewSession` | nueva pestaña (E5) |
      | `SidebarToggle` | abrir o cerrar la sidebar y `relayout` |
      | `SessionRow(i)` | activar esa pestaña |
      | `Usage`, `Activity`, `Globe`, `Folder` | nada (deshabilitados) |

    - la rueda sólo va al terminal si el puntero está en `pane`.
  - **Caption:** `CaptionHover`, `CaptionPressed` y `Maximized` actualizan `ChromeState` y
    redibujan.
  - **Agentes:** un hilo `dolf-agents` al arrancar evalúa `is_on_path` sobre `AGENTS`, entrega
    la lista por la cola de eventos de la UI y termina. No registra nombres ni rutas, sólo el
    número encontrado.
  - **Sidebar:** `SidebarView.rows` se reconstruye desde `tabs` en cada frame, con
    `age = now − changed_at` (E6).
  - **IME:** `place_ime` usa el origen del `pane`.

- [ ] **Step 1: Tests que fallan** (e2e con `PostMessage` a la HWND propia y capturas del
  cliente)

```rust
#[test] fn chrome_is_drawn_around_the_terminal() { /* captura estable: el píxel (SIDEBAR_W·escala+1, 10) es fondo de barra y el texto del prompt aparece dentro del pane (cambia tras escribir "echo x") */ }
#[test] fn clicking_plus_opens_a_tab() { /* post_mouse LButtonDown/Up en el centro de new_tab (cliente) → 2 cmd.exe */ }
#[test] fn clicking_a_tab_activates_it() { /* 2 pestañas con títulos "uno" y "dos"; clic en la pestaña 0 → título de ventana con "uno" */ }
#[test] fn clicking_tab_close_closes_it() { /* 2 pestañas; clic en tab_close de la activa → 1 cmd.exe */ }
#[test] fn sidebar_toggle_moves_the_pane() { /* clic en sidebar_toggle → first_cell con sidebar cerrada recibe el clic de selección (triple clic copia la línea, test host) */ }
#[test] fn drag_from_pane_into_chrome_keeps_selecting() { /* down en la celda (0,0), move a la barra de título, up → el portapapeles del test host tiene texto no vacío (copiar al seleccionar) */ }
#[test] fn caption_buttons_hit_test_through_the_app() { /* SendMessage WM_NCHITTEST en el centro del botón maximizar (coordenadas de pantalla) → HTMAXBUTTON */ }
#[test] fn hover_does_not_redraw_when_unchanged() { /* con --metrics-dir: 20 MouseMove dentro de la misma pestaña → presents ≤ 1 */ }
```

  Los tests e2e existentes que usan `first_cell` y capturas pasan a calcular el origen del
  `pane`. Ninguno se borra.
- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-app` · Expected: FAIL.
- [ ] **Step 3: Implementar.**
- [ ] **Step 4: Verificar** — Run: `cargo xtask ci` · Expected: exit 0.
- [ ] **Step 5: Revisión visual:** captura de la app con dos pestañas y la sidebar abierta,
  comparada a ojo con `ref1.jpg`, y guardada en el informe.
- [ ] **Step 6: Commit** — `git commit -m "feat(app): draw the window chrome and route the mouse between chrome and terminal"`

---

### Task 9: presupuestos, documentación y cierre del 3.3a

**Files:**
- Modify:
  - `tools/dolf-uibench/src/main.rs`: métrica `gui_per_tab_private_mib`. Abre una segunda
    pestaña con `Ctrl+Shift+T` (PostMessage a la HWND propia), espera un tiempo fijo y calcula
    memoria privada con 2 pestañas − con 1 pestaña;
  - `benches/budgets.toml`: `gui_per_tab_private_mib = { max = 8 }`;
  - `docs/superpowers/specs/2026-11-25-fase-3-interfaz-design.md`: E3-E6 y §10 con el 3.3
    partido;
  - `docs/architecture/ARCHITECTURE.md`: `Canvas` y `UiRenderer`, barra de título y NC, icono
    y `xtask icons`, pestañas y enrutado, S16-S19 en §9, decisiones nuevas y valores medidos;
  - `README.md`: pestañas, atajos y sidebar;
  - `docs/roadmap.md`: 3.3a completado; siguiente, 3.3b.

- [ ] **Step 1: Medir** — Run: `cargo xtask bench` · Expected: exit 0, todos los presupuestos en verde, incluido `gui_per_tab_private_mib ≤ 8`.
- [ ] **Step 2: Documentar** lo de arriba.
- [ ] **Step 3: Lista de pruebas manuales para el usuario** (en el informe):
  - Snap Layouts al pasar sobre maximizar; arrastrar la ventana por la barra libre; doble clic
    maximiza; clic derecho en la barra abre el menú del sistema; `Alt+Space`;
  - minimizar, maximizar y cerrar con los botones; redimensionar por los cuatro bordes y
    esquinas, incluido el superior;
  - maximizar en un monitor y mover a otro con otro DPI;
  - `Ctrl+Shift+T`, `Ctrl+Shift+W`, `Ctrl+Tab`; `Ctrl+W` sigue borrando la palabra en la shell;
  - el icono «Salto» en la barra de tareas, en `Alt+Tab`, en el Explorador sobre `dolfterm.exe`
    y en Inicio si se ancla;
  - los logos de los agentes instalados en el pie de la sidebar;
  - copiar y pegar, IME y emoji siguen como en el 3.2.
- [ ] **Step 4: Commit** — `git commit -m "docs: record milestone 3.3a"`
