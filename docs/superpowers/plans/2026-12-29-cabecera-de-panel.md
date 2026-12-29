# Cabecera de cada panel: plan de implementación

> **Para quien lo ejecute:** usa `superpowers:executing-plans`, tarea por tarea. Los pasos llevan
> casillas (`- [x]`).

**Objetivo:** cada panel tiene su cabecera, con lo que corre en él y los botones para dividirlo,
maximizarlo y cerrarlo, y se mueve arrastrándola.

**Enfoque:** `dolf-ui::pane_header` (puro) mide, dibuja, nombra y dice qué hay bajo el ratón, y
sustituye a `project_bar`. En `dolf-app`, el rectángulo de cada hoja se parte en cabecera y
contenido en un solo sitio (`tabs/place.rs`), y `Pane::rect` pasa a ser el contenido. Lo que se ve
de una pestaña lo dice `TerminalTab::layout`, que con un panel maximizado sólo da ése.

**Tecnología:** Rust 2024, Direct2D y DirectWrite por `Canvas`, Win32. Sin dependencias nuevas.

**Spec:** [`2026-12-29-cabecera-de-panel-design.md`](../specs/2026-12-29-cabecera-de-panel-design.md)

## Reglas para todas las tareas

- Textos de la interfaz en inglés (E10); documentación y commits en español.
- Ningún archivo pasa de 500 líneas; una responsabilidad por archivo; pruebas largas en su archivo.
- Carpeta, rama y título se dibujan y nunca se registran (S17, D24): `Debug` sin ellos.
- Un clic sólo actúa con la ventana enfocada (S20): `chrome_click_accepted(self.focused)`.
- Cabecera de 32 DIP con su línea; botones de 26 × 24, separación 2, margen derecho 6, izquierdo 12;
  logo de 15; separación entre textos 8. Nada se anima.
- Mínimo de un panel: 20 × 5 celdas de contenido, sin la cabecera. Máximo: 8 paneles.
- `CARGO_TARGET_DIR` fuera del repositorio. No tocar el `dolfterm.exe` que el usuario tenga abierto.

## Lo que más probablemente falle

1. La ventana se encoge hasta que un panel mide menos que su cabecera: contenido de alto 0, sin
   desbordes ni pánicos (tarea 2).
2. La shell termina con su botón «Close» pulsado: soltar no cierra al que ocupó su sitio (tarea 3).
3. Un panel oculto escribe mientras otro está maximizado: al restaurar se ve lo último (tarea 4).
4. Carpeta con miles de nombres o rama larguísima: nada se encima y se mide pocas veces (tarea 1).
5. La ventana cambia de tamaño o de DPI con un panel maximizado: al restaurar, los demás toman el
   tamaño que les toca (tarea 4).

---

## Entrega 1: cabecera, botones y maximizar

### Tarea 1: `dolf-ui::pane_header`

**Archivos:** crear `crates/dolf-ui/src/pane_header.rs` y `pane_header/{fit,icons,names,access,project,tests}.rs`;
borrar `project_bar.rs` y `project_bar/`; modificar `lib.rs`, `access.rs`, `chrome/theme.rs`,
`chrome/sidebar/quota.rs` (nombre visible de un agente, para compartirlo).

**Produce:**

```rust
pub const PANE_HEADER_H: f32 = 32.0;                      // chrome::theme
pub enum HeaderButton { SplitRight, SplitDown, Maximize, Close }
pub enum HeaderPart { Button(HeaderButton), Free }
pub enum HeaderMode { Single, Split, Maximized }          // qué botones hay
pub enum NoSplit { NoRoom, PaneLimit }                    // por qué no se puede dividir
pub struct PaneHeader { pane: PaneId, rect: RectF, logo: LogoId, name: String,
    project: ProjectView, focused: bool, mode: HeaderMode,
    right: Option<NoSplit>, down: Option<NoSplit>, hover: Option<HeaderPart> }
impl PaneHeader { fn button_name(&self, HeaderButton) -> (&'static str, Option<&'static str>);
    fn enabled(&self, HeaderButton) -> bool }
pub fn header_button(rect: RectF, mode: HeaderMode, b: HeaderButton) -> Option<RectF>;
pub fn header_hit(rect: RectF, mode: HeaderMode, p: (f32, f32)) -> Option<HeaderPart>;
pub fn draw_pane_header(c: &mut dyn Canvas, h: &PaneHeader);
AccessTree::add_pane_header(&PaneHeader);  AccessTarget::Header(PaneId, HeaderButton)
```

- [x] Pruebas primero, en `pane_header/tests.rs`:
  - `everything_shows_when_there_is_room`: nombre, carpeta entera, rama, `±3 +42 −7`, en ese orden y
    con `TEXT`, `TEXT_SECONDARY`, `LABEL` y los tres colores de cambios;
  - `what_does_not_fit_goes_in_order`: al estrechar, desaparecen cambios, logo del lenguaje, rama,
    carpeta y nombre; la carpeta pasa a su último nombre antes de que caiga nada;
  - `nothing_overlaps_at_any_width`: de 0 a 1200 DIP, con textos cortos y larguísimos;
  - `only_the_focused_pane_shows_its_buttons`, `one_pane_only_splits`,
    `a_maximized_pane_restores_and_closes`;
  - `the_hit_is_where_the_button_is_drawn` y `the_rest_of_the_header_is_free`;
  - `a_button_that_can_not_split_says_why`: «No room» y «8 panes at most», apagado;
  - `the_shortcut_is_of_the_focused_pane`;
  - `a_folder_with_thousands_of_names_is_measured_a_few_times` (≤ 8 medidas por cabecera);
  - `every_button_is_there_for_assistive_technology`, también en un panel sin foco;
  - `it_never_says_the_folder_nor_the_branch_in_a_log`.
- [x] Contraste ≥ 4,5 de `SESSION_META`, `TEXT_SECONDARY`, `LABEL`, `ICON` y los tres colores de
  cambios sobre `TAB_ACTIVE` y `SURFACE_1`, en la prueba de `theme.rs`.
- [x] Implementar. `cargo test -p dolf-ui` en verde.

### Tarea 2: cabecera y contenido de cada panel

**Archivos:** crear `crates/dolf-app/src/app/tabs/place.rs` y `app/header.rs` (el modelo de cada
cabecera); modificar `tabs/{tab,pane,split,launch}.rs`, `startup.rs`, `chrome.rs`, `frame.rs`,
`access.rs`, `project.rs`, `app.rs`, y en `dolf-ui` `chrome/layout.rs` (fuera `project_bar` y
`terminal`: los paneles van en `pane`).

**Produce:**

```rust
// tabs/place.rs
pub(crate) fn split_header(leaf: RectPx, dpi: u32) -> (RectPx, RectPx);  // cabecera, contenido
pub(crate) fn leaf_grid(leaf: RectPx, cell: CellMetrics, dpi: u32) -> Option<GridSize>;
// Pane gana `header: RectPx`
TerminalTab::split(&mut self, target: PaneId, new, dir, area, cell, dpi) -> Result<(), NoSplit>;
TerminalTab::can_split(&self, target, dir, area, cell, dpi) -> Option<NoSplit>;
TerminalTab::place(&mut self, area: RectPx, dpi: u32);
Terminal::pane_headers(&self) -> Vec<PaneHeader>;
```

- [x] Pruebas: `the_header_and_the_content_share_the_leaf` (a 96, 120, 144, 168 y 192 ppp, y con hojas
  de 0, 1 y 20 px de alto); ajustar las de `tabs/tests/panes.rs`, `input/tests.rs`,
  `chrome/tests.rs` y `layout/tests.rs` al alto de la cabecera.
- [x] Implementar; las cabeceras visibles van en `regions.over_text`.
- [x] Ajustar las pruebas de extremo a extremo (`tests/common/pointer.rs`, `panes.rs`, `project.rs`,
  `access/read.rs`). `cargo test -p dolf-app` en verde.

### Tarea 3: el ratón, los globos y las acciones

**Archivos:** crear `app/input/header.rs`; modificar `input/pointer.rs`, `tooltip.rs`, `access.rs`,
`tabs/split.rs`, `events.rs`.

**Produce:** `Under::Header(PaneId)`; `HeaderPointer { at, hover, pressed }`;
`Terminal::run_header_button(&mut self, &Window, PaneId, HeaderButton) -> Control`;
`TipTarget::Header(PaneId, HeaderButton)`; `Terminal::split_pane(&mut self, &Window, Option<PaneId>,
Option<SplitDir>)`.

- [x] Pruebas puras en `input/tests.rs`: `a_press_on_a_header_is_not_of_the_pane`.
- [x] De extremo a extremo, en `tests/app/panes/header.rs`: `the_header_splits_its_own_pane` (el que no
  tiene el foco), `the_header_closes_its_pane_and_the_focus_stays`,
  `a_press_whose_pane_ended_does_nothing`, `a_header_click_needs_the_window_focused`,
  `a_click_on_a_header_reaches_no_application`.
- [x] Implementar: el botón actúa al soltar sobre él; la parte libre enfoca al pulsar; la rueda y los
  demás botones no hacen nada; tras cada `relayout` se vuelve a buscar qué hay bajo el ratón.

### Tarea 4: maximizar

**Archivos:** modificar `tabs/tab.rs`, `tabs/list.rs`, `tabs/split.rs`, `frame.rs`, `wake.rs`,
`input/{pointer,separator}.rs`, `test_host.rs`, `views/keys.rs`, `input/typing.rs`,
`input/keyboard.rs`; `dolf-ui/src/shortcuts.rs`.

**Produce:** `Command::ToggleMaximize` (`Alt+Shift+Enter`, sólo con más de un panel);
`TerminalTab { maximized: bool }`, siempre del panel con foco; `TerminalTab::layout(area) -> PaneLayout`
y `TerminalTab::visible() -> Vec<PaneId>`; orden de prueba 19.

- [x] Pruebas puras: `a_maximized_pane_is_all_there_is` (sin separadores), `the_others_keep_their_place`
  (también si cambia el área), `it_ends_when_the_focus_goes_or_one_pane_is_left`,
  `a_refused_split_keeps_it`; y el atajo en `shortcuts.rs`.
- [x] De extremo a extremo: `a_hidden_pane_keeps_its_size_and_shows_what_it_wrote`,
  `a_shell_that_ends_behind_a_maximized_pane_leaves_nothing`.
- [x] Implementar.

### Tarea 5: el proyecto de todos los paneles visibles

**Archivos:** modificar `app/project.rs`, `project/{readings,schedule}.rs` y sus pruebas.

**Produce:** `Schedule::leave(&mut self, seen: &[&Path], wanted: &[&Path])` y
`Schedule::poll(&mut self, wanted: &[&Path], now)`, con `wanted` en orden de preferencia.

- [x] Pruebas: `every_visible_pane_is_read_the_focused_one_first`,
  `a_folder_that_rests_does_not_hold_up_another`, `two_folders_that_change_all_the_time_rest_both`,
  `a_reading_of_a_visible_pane_is_not_stopped`; se cambian las que decían lo contrario.
- [x] Implementar: descanso por carpeta (se olvidan los vencidos); con una lectura en marcha no se
  apunta ninguna otra.

### Tarea 6: cierre de la entrega 1

- [x] E17, D120, §4.14, §4.22, tabla de atajos y captura de paneles del README.
- [x] A ojo, al 100 % y al 125 %, con 1, 3 y 8 paneles.
- [x] El cierre va junto con el de la entrega 2.

## Entrega 2: mover arrastrando

### Tarea 7: `PaneTree` intercambia y mueve hojas

**Archivos:** crear `crates/dolf-ui/src/panes/moves.rs` y `panes/tests/moves.rs`.

**Produce:** `PaneTree::swap(&mut self, a: PaneId, b: PaneId) -> bool` y
`PaneTree::move_beside(&mut self, pane: PaneId, target: PaneId, side: FocusDir) -> bool`.

- [x] Pruebas: intercambiar conserva las medidas; mover a cada lado deja `pane` ahí a la mitad; con 8
  paneles; consigo mismo o con uno que no existe no cambia nada; las proporciones de los demás
  cortes se conservan.

### Tarea 8: arrastrar un panel

**Archivos:** crear `app/input/pane_drag.rs` y `tests/app/panes/moving.rs`; modificar `input/header.rs`,
`input/pointer.rs`, `events.rs`, `frame.rs`, `header.rs`, `input/typing.rs`.

**Produce:** `PaneDrag { tab, pane, from, moving, drop }`; `Drop::{Beside(PaneId, FocusDir), Swap(PaneId)}`;
`drop_at(layout, pane, p) -> Option<Drop>` (cuarto exterior o centro);
`TerminalTab::dropped(&self, pane, Drop, area, cell, dpi) -> Option<PaneTree>`.

- [x] Pruebas puras: zonas de cada lado y del centro; donde no cabe, nada; un destino que deja todo
  igual, nada.
- [x] De extremo a extremo: `dragging_a_header_moves_the_pane`, `dropping_on_the_centre_swaps`,
  `less_than_four_dips_is_a_click`, `escape_cancels_and_reaches_no_shell`,
  `a_drag_ends_with_its_pane`.
- [x] Implementar, con los seis puntos en lugar del logo.

### Tarea 9: ordenar las pestañas y cambiar la tipografía

Añadida durante la ejecución, a petición del usuario (E18, E19, D121, D122).

**Archivos:** crear `app/input/tab_drag.rs`, `tests/app/tabs/moving.rs` y
`dolf-render/src/embedded.rs`; modificar `tabs/list.rs`, `chrome/titlebar.rs`, `chrome/layout.rs`,
`dolf-render/src/{text,atlas}.rs`, `ui/{fonts,mod}.rs` y `xtask/src/notices.rs`.

- [x] Pruebas: `Tabs::move_tab`, `ChromeLayout::slot_near`, arrastrar una pestaña y devolverla con Esc.
- [x] Geist y JetBrains Mono embebidas, con su licencia en los avisos. Imágenes de referencia nuevas.

### Tarea 10: cierre de la entrega 2

- [x] Completar E17, D120, D121, §4.14 y README. A ojo otra vez. `review-change`, `cargo xtask ci`,
  `bench`, commit y `main`. Borrar la carpeta de compilación.
