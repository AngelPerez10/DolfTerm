# Hito 3.3b-1: paneles divididos — plan de implementación

> **Para agentes:** SUB-SKILL OBLIGATORIA: usar superpowers:subagent-driven-development (elegido
> por el usuario). Los pasos usan casillas (`- [ ]`).

**Objetivo:** que una pestaña de terminal contenga varios paneles con su propia shell, en un árbol
de divisiones verticales y horizontales, como en la referencia:
- dividir con atajos;
- mover el foco con `Alt+flechas`;
- arrastrar el separador para redimensionar;
- cerrar un panel sin cerrar la pestaña;
- en la barra lateral, una fila por panel con su logo y su «Working»/«Done».

**Arquitectura:**
- **`dolf-ui`:** el árbol puro (`PaneTree`), con divisiones, cierre, reparto, vecinos y
  separadores, y los atajos nuevos.
- **`dolf-render`:** `GridRenderer` dibuja varios paneles en un solo *frame*, con un único borrado
  y recorte por panel.
- **`dolf-window`:** cursores de redimensionado sobre los separadores.
- **`dolf-app`:** la pestaña de terminal pasa de una terminal a un árbol de paneles. Lo que hoy es
  «la terminal activa» pasa a ser «el panel enfocado de la pestaña activa». Lo que hoy va por
  `TabId` (arranque de la shell, agente, filas) va por `PaneId`.

**Tecnología:** Rust, D3D11 (*scissor*), Direct2D (separadores), Win32 (`IDC_SIZEWE`/`IDC_SIZENS`).

**Spec:** [`docs/superpowers/specs/2026-11-25-fase-3-interfaz-design.md`](../specs/2026-11-25-fase-3-interfaz-design.md)
§6.3 (paneles), E4. Este plan añade la enmienda **E12** (abajo).

## Enmienda E12 (decisiones de este plan; las aprueba el usuario con el plan)

**Atajos:**
- `Alt+Shift+D` divide el panel enfocado por su lado más largo.
- `Alt+Shift+-` lo divide hacia abajo y `Alt+Shift++` (`Alt+Shift+=` en teclado US) hacia la
  derecha.
- El panel nuevo abre la shell por defecto en la carpeta del panel enfocado.
- `Ctrl+Shift+W` cierra el **panel** enfocado; si es el último, cierra la pestaña (como Windows
  Terminal).

**Foco:**
- `Alt+flechas` mueve el foco al panel vecino en esa dirección, sólo si la pestaña tiene más de un
  panel. Con un solo panel la tecla llega a la shell como hoy.
- Un clic en un panel lo enfoca y además llega a ese panel (selección, ratón de la aplicación).

**Límites:**
- Como mucho **8 paneles por pestaña**.
- Una división se rechaza, sin hacer nada, si alguno de los dos paneles quedaría por debajo de
  **20 columnas × 5 filas**.
- El arrastre del separador se detiene en ese mismo mínimo.

**Aspecto:**
- Separador de 1 px en `#262626`, con una zona de arrastre de 6 DIP.
- El panel sin foco dibuja el cursor hueco, como hoy con la ventana sin foco. No hay más
  indicadores.

**Comportamiento:**
- Cuando la shell de un panel termina, el panel se cierra, su hermano ocupa el sitio y recibe el
  foco.
- La pestaña muestra el título, el logo y la campana del panel enfocado.
- La barra lateral tiene **una fila por panel**; un clic activa la pestaña y enfoca el panel.

## Restricciones globales

- Rama `main`, sólo local: sin *push* ni tags.
- Commits con `git -c user.email=111476102+AngelPerez10@users.noreply.github.com commit`, sin
  `Co-Authored-By`, `Claude-Session` ni ninguna otra atribución.
- Documentación en español. Código, comentarios, cadenas de UI y commits en inglés.
- Sin dependencias nuevas. `unsafe` sólo en `dolf-render` y `dolf-window`, con `// SAFETY:`.
- **Seguridad:**
  - tests sólo con `PostMessage`/`SendMessage` a ventanas propias, sin entrada global;
  - ningún test toca el portapapeles real ni el `state.toml` real;
  - nunca se ejecuta un agente real;
  - logs sin texto de terminal, títulos ni rutas: sólo ids, recuentos y códigos;
  - la puerta de foco S20 se aplica a los clics del chrome como hoy.
- **Presupuestos:**
  - en reposo ≤ 60 MiB y 0 *presents*;
  - primer *frame* ≤ 200 ms;
  - latencia de tecla p95 ≤ 20,7 ms;
  - por pestaña ≤ 8 MiB; un panel cuesta lo mismo que una pestaña (≈ 5,5 MiB).
- **Valores de E12:** 8 paneles por pestaña, mínimo 20 × 5 celdas, separador de 1 px `#262626`,
  zona de arrastre de 6 DIP.
- Pestañas de un solo panel: se comportan exactamente como hoy. Todos los tests e2e existentes
  siguen pasando sin cambios de comportamiento.

## Foco de revisión

1. **Cerrar un panel con la selección, una composición IME o un botón del ratón en curso.** No
   hay pánico, nada queda pegado y el foco pasa al hermano. Lo prueba
   `closing_a_pane_mid_drag_cancels_cleanly` (Task 5).
2. **Una shell que termina en un panel sin foco mientras otro tiene una división pendiente de
   arrancar.** Las ids no se cruzan, y el arranque tardío de un panel ya cerrado se descarta
   (huérfano). Lo prueba `late_start_for_a_closed_pane_is_orphaned` (Task 4).
3. **Ventana pequeña o cambio de DPI con 8 paneles.** Ningún panel queda con tamaño negativo o
   cero. Los paneles que no caben se dibujan con tamaño mínimo recortado, sin pánico, y el
   `resize` de cada sesión recibe al menos 1 × 1. Lo prueba `tiny_window_layout_never_panics`
   (Task 1).
4. **La salida de un panel visible pero sin foco** se dibuja al momento, no sólo al enfocarlo.
   OSC 52 y la marca de campana sólo actúan para el panel enfocado. Lo prueba
   `unfocused_visible_pane_renders_its_output` (Task 5).
5. **`Alt+flechas` y `Alt+Shift+…` con `AltGr`** (teclados no US) no se confunden con los atajos,
   y la auto-repetición no divide varias veces. Lo prueba `altgr_and_repeat_never_split`
   (Task 1).

---

### Task 1: `dolf-ui` — árbol de paneles y atajos

**Files:**
- Create: `crates/dolf-ui/src/panes.rs`.
- Modify: `src/lib.rs`, `src/shortcuts.rs`.

**Interfaces:**
- Produces, en `panes.rs`:
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)] pub struct PaneId(pub u64);`
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum SplitDir { Right, Down }` y
    `pub enum FocusDir { Left, Right, Up, Down }`.
  - `pub struct PaneTree`:
    - `new(root: PaneId)`;
    - `leaves(&self) -> Vec<PaneId>`, en orden de lectura;
    - `len(&self) -> usize`;
    - `contains(PaneId) -> bool`.
  - Consts: `pub const MAX_PANES: usize = 8; pub const MIN_COLS: u16 = 20; pub const MIN_ROWS: u16 = 5;`.
  - `pub fn split(&mut self, target: PaneId, dir: SplitDir, new: PaneId, area: RectPx, cell: (u32, u32)) -> bool`:
    - reparto 50/50;
    - `false` sin tocar nada si `len == MAX_PANES` o si alguno quedaría por debajo del mínimo en
      `layout(area)`.
  - `pub fn auto_dir(rect: RectPx) -> SplitDir`: `Right` si `w ≥ h`, si no `Down`.
  - `pub fn remove(&mut self, pane: PaneId) -> Option<PaneId>`:
    - el hermano ocupa el sitio y se devuelve (para enfocarlo);
    - `None` si `pane` era la raíz o no existe.
  - `pub fn layout(&self, area: RectPx, sep_px: u32) -> PaneLayout`, con
    `PaneLayout { panes: Vec<(PaneId, RectPx)>, separators: Vec<Separator> }` y
    `Separator { rect: RectPx, dir: SplitDir, node: usize }`.
    - El separador de 1 px va entre las dos mitades.
    - Las mitades se redondean a píxeles enteros sin huecos.
    - Ninguna `RectPx` tiene ancho o alto negativo.
    - Sin espacio, `w`/`h` = 0 y nunca hay pánico.
  - `pub fn drag(&mut self, sep: &Separator, to_px: i32, area: RectPx, cell: (u32, u32))`:
    - mueve la proporción de ese nodo;
    - se detiene en el mínimo de 20 × 5 de los dos lados;
    - con un área menor que dos mínimos no mueve nada.
  - `pub fn neighbour(layout: &PaneLayout, from: PaneId, dir: FocusDir) -> Option<PaneId>`:
    - el panel cuyo borde opuesto toca a `from` en esa dirección y con el que comparte más
      longitud de borde;
    - en empate, el de menor coordenada (arriba o izquierda).
  - `pub fn hit(layout: &PaneLayout, p: (i32, i32), grab_px: u32) -> Option<PaneHit>`, con
    `PaneHit { Pane(PaneId), Separator(usize) }`:
    - un separador gana dentro de `grab_px` (6 DIP en píxeles) centrado en su línea.
- Produces, en `shortcuts.rs`:
  - `Command` gana `SplitAuto`, `SplitDown`, `SplitRight` y `FocusPane(FocusDir)`.
  - `pane_chord(k)`:
    - `alt && !ctrl && !alt_gr`;
    - `shift+VK_D` → `SplitAuto`, `shift+VK_OEM_MINUS` → `SplitDown`, `shift+VK_OEM_PLUS` →
      `SplitRight`;
    - sin `shift`, flechas → `FocusPane`;
    - la auto-repetición devuelve `None` pero se consume (como `tab_chord`, S19).
  - `shortcut(k, has_selection, pane_count: usize)`: `FocusPane` sólo si `pane_count > 1`. Los
    llamadores actuales pasan 1 hasta la Task 5.

- [ ] **Step 1: Tests que fallan**

```rust
#[test] fn split_then_layout_tiles_the_area() { /* área 1000×600, sep 1: Right → dos rects que suman 999 de ancho + 1 de separador, misma altura; ningún solape */ }
#[test] fn split_is_refused_below_the_minimum_or_at_eight() { /* celda 10×20: área 300×200 → Right rechazado (15 cols cada uno < 20); 8 hojas → split false y árbol igual */ }
#[test] fn remove_collapses_and_returns_the_sibling() { /* [A|[B/C]] remove B → [A|C], devuelve C; remove raíz → None */ }
#[test] fn neighbour_picks_the_largest_shared_edge() { /* A arriba a lo ancho, abajo B|C: desde A Down → B (empate: izquierda); desde C Up → A; desde B Left → None */ }
#[test] fn drag_stops_at_the_minimum() { /* drag hasta 0 px → el lado izquierdo queda en 20 columnas exactas */ }
#[test] fn hit_prefers_the_separator_grab_zone() { /* punto a 2 px del separador con grab 6 → Separator; a 4 px → Pane */ }
#[test] fn tiny_window_layout_never_panics() { /* 8 paneles en áreas 0×0, 1×1, 30×30 y DPI 1.0/2.5: sin pánico, todos los rects con w,h ≥ 0 */ }
#[test] fn pane_chords_map_and_respect_altgr_and_repeat() { /* Alt+Shift+D → SplitAuto; Alt+Shift+- → SplitDown; Alt+Shift+= → SplitRight; Alt+Left con pane_count 2 → FocusPane(Left), con 1 → None; AltGr+Shift+D → None; repetición → None (consumida) */ }
#[test] fn altgr_and_repeat_never_split() { /* AltGr+flecha y repetición de Alt+Shift+D → ningún comando */ }
```

- [ ] **Step 2: Ver que fallan.** Run: `cargo test -p dolf-ui panes shortcuts`. Expected: no compila.
- [ ] **Step 3: Implementar.** Arena `Vec<Node>` con `Node::Leaf(PaneId)` y
  `Node::Split { dir, ratio: f32, a: usize, b: usize }`, más los índices de los padres.
- [ ] **Step 4: Verificar.** Run: `cargo xtask ci`. Expected: exit 0.
- [ ] **Step 5: Commit:** `feat(ui): pane tree, split layout and pane shortcuts`

### Task 2: `dolf-render` — varios paneles en un *frame*

**Files:**
- Modify: `crates/dolf-render/src/grid.rs`, `src/lib.rs`, `tests/grid.rs`.
- Create: `tests/golden/two_panes.png`.

**Interfaces:**
- Produces:
  - `pub struct PaneDraw<'a> { pub frame: &'a RenderFrame, pub origin_px: (f32, f32), pub clip_px: RectPx, pub focused: bool }`.
  - `pub fn draw_panes(&mut self, gpu, target: &dyn RenderTarget, panes: &[PaneDraw<'_>]) -> Result<(), RenderError>`:
    - borra el destino una vez y dibuja cada panel con un *scissor* igual a su `clip_px`;
    - nada de un panel sale de su `clip_px`.
  - `draw` existente = `draw_panes` con un solo panel cuyo `clip_px` es todo el destino. Se
    mantiene la firma.
  - `RectPx` es el de `dolf-ui`, o se duplica la estructura si `dolf-render` no puede depender de
    `dolf-ui`; anotarlo.

- [ ] **Step 1: Tests que fallan**

```rust
#[test] fn golden_two_panes() { /* dos frames distintos ("left" / "right" con colores) lado a lado con un hueco de 1 px; golden two_panes.png */ }
#[test] fn pane_content_is_clipped_to_its_rect() { /* frame de 80 columnas en un clip de 20 columnas: ningún píxel distinto de negro fuera del clip */ }
#[test] fn unfocused_pane_draws_a_hollow_cursor() { /* focused=false → cursor hueco como el golden cursor_unfocused */ }
#[test] fn single_pane_draw_matches_existing_goldens() { /* todos los goldens existentes siguen pasando (no se regeneran) */ }
```

- [ ] **Step 2: Ver que fallan.** Run: `cargo test -p dolf-render --test grid pane`. Expected: FAIL.
- [ ] **Step 3: Implementar.** Generar el golden con `DOLF_UPDATE_GOLDENS=1` y **mirarlo**.
- [ ] **Step 4: Verificar.** Run: `cargo xtask ci`. Expected: exit 0, sin goldens antiguos
  cambiados.
- [ ] **Step 5: Commit:** `feat(render): draw several panes in one frame with per-pane clipping`

### Task 3: `dolf-window` — cursores de redimensionado

**Files:**
- Modify: `crates/dolf-window/src/chrome.rs` (`ChromeRegions`), `src/window.rs` (`WM_SETCURSOR`),
  `tests/window.rs`.

**Interfaces:**
- Produces:
  - `ChromeRegions` gana `resize: Vec<(RectPx, ResizeCursor)>`, con
    `pub enum ResizeCursor { WestEast, NorthSouth }`, y `drag_cursor: Option<ResizeCursor>`:
    mientras haya arrastre, ese cursor manda en toda la ventana.
  - `WM_SETCURSOR`, en `HTCLIENT`:
    - primero `drag_cursor`;
    - luego las zonas `resize` (`IDC_SIZEWE`/`IDC_SIZENS`, cargados junto a `ibeam`);
    - luego el I-beam de `text_area`;
    - luego la flecha.

- [ ] **Step 1: Tests que fallan**

```rust
#[test] fn separator_zone_shows_the_resize_cursor() { /* regiones con resize WestEast en (100..106, 50..400): WM_SETCURSOR con el ratón dentro (punto en coordenadas propias, SendMessage a la ventana propia) → el cursor devuelto es IDC_SIZEWE */ }
#[test] fn drag_cursor_wins_everywhere() { /* drag_cursor=NorthSouth → fuera de la zona también IDC_SIZENS */ }
#[test] fn text_area_still_gets_the_ibeam() { /* sin zonas → I-beam como antes */ }
```

- [ ] **Step 2: Ver que fallan.** Run: `cargo test -p dolf-window cursor`. Expected: FAIL.
- [ ] **Step 3: Implementar.** Si el cursor actual no se puede leer en el test sin entrada
  global, se prueba la función pura que elige el cursor y un test de integración comprueba que
  `WM_SETCURSOR` devuelve TRUE en la zona.
- [ ] **Step 4: Verificar.** Run: `cargo xtask ci`. Expected: exit 0.
- [ ] **Step 5: Commit:** `feat(window): resize cursors for pane separators`

### Task 4: `dolf-app` — la pestaña pasa a ser un árbol de paneles (sin funciones nuevas)

**Files:**
- Modify:
  - `crates/dolf-app/src/tabs.rs`:
    - `TerminalTab` → `Pane`, con `id: PaneId`, título, `changed_at` y campana propios;
    - `TabContent::Terminal(TerminalTabs { tree: PaneTree, panes: Vec<Pane>, focused: PaneId })`.
  - `app.rs`, `input.rs`, `chrome.rs`, `views.rs`, `agents.rs`/`procs.rs`.

**Interfaces:**
- Consumes: `PaneTree` y `PaneId` (Task 1).
- Produces:
  - `Tabs`:
    - `focused_pane()` / `focused_pane_mut()` sustituyen a `active_terminal(_mut)`;
    - `by_session(SessionId) -> Option<(TabId, PaneId)>`;
    - `pane_mut(TabId, PaneId)`;
    - `close(TabId) -> Vec<SessionId>`, todas las hojas;
    - `panes_mut()` recorre todos los paneles de todas las pestañas.
  - **Claves por panel:** el arranque de la shell (`Shared::started`), `ProcWorker` y
    `on_agent_results` van con clave `PaneId`.
  - **Pestaña:** el título, el logo y la campana de la pestaña son los del panel enfocado.
  - **Barra lateral:**
    - `SessionRow` gana `pane: PaneId`;
    - `Action::Activate` pasa a `Activate { tab: usize, pane: Option<PaneId> }`;
    - con un panel por pestaña nada cambia para el usuario.
  - Un `Exited` de una pestaña de un solo panel la cierra como hoy.

- [ ] **Step 1: Tests que fallan**

```rust
#[test] fn by_session_finds_the_pane() { /* pestaña con un panel arrancado → by_session(id) == (tab, pane) */ }
#[test] fn close_returns_every_leaf_session() { /* árbol de 3 hojas con sesión → close devuelve 3 SessionId */ }
#[test] fn late_start_for_a_closed_pane_is_orphaned() { /* resultado de arranque para un PaneId que ya no existe → se cierra esa sesión, sin pánico, las demás intactas */ }
#[test] fn rows_carry_their_pane() { /* session_rows: una fila por panel con su PaneId */ }
```

Y **todos** los tests unitarios y e2e existentes de `dolf-app` pasan sin cambiar su
comportamiento esperado: sólo se adaptan nombres.

- [ ] **Step 2: Ver que fallan.** Run: `cargo test -p dolf-app --bin dolfterm`. Expected: no compila.
- [ ] **Step 3: Implementar.** Es una refactorización: ningún atajo ni dibujo nuevo todavía.
- [ ] **Step 4: Verificar.**
  - `cargo xtask ci` → exit 0.
  - El e2e completo de `dolf-app` dos veces seguidas en verde.
- [ ] **Step 5: Commit:** `refactor(app): terminal tabs hold a pane tree`

### Task 5: `dolf-app` — dividir, enfocar, dibujar, cerrar

**Files:**
- Modify: `app.rs` (`relayout`, `render`, `frame`, `on_session_event`, `run_tab_command`,
  `on_test_command`), `tabs.rs`, `input.rs`, `tests/app.rs`.

**Interfaces:**
- Consumes: Tasks 1, 2 y 4.
- **`relayout`:**
  - `tree.layout(pane_area_px, 1)`;
  - cada panel recibe su `GridSize` con `grid_for(rect, cell, padding)`, con un mínimo de 1 × 1;
  - `Session::resize` sólo si cambió.
- **Dibujo:**
  - `frame` dibuja con `draw_panes` todos los paneles de la pestaña activa, cada uno con su
    origen y recorte;
  - `focused` = ventana con foco y panel enfocado;
  - los separadores se dibujan en la capa de UI (Direct2D) en `#262626`.
- **Eventos de sesión:**
  - visible = panel de la pestaña activa: su `Output` se dibuja al momento;
  - enfocado = panel enfocado de la pestaña activa: sólo él atiende OSC 52 y la marca de campana
    no se pone.
- **Comandos:**
  - `SplitAuto`/`SplitDown`/`SplitRight`: `tree.split` con un `PaneId` nuevo y, si se acepta,
    arranque de la shell en la carpeta del panel enfocado (`spawn_starter` con clave `PaneId`);
  - `FocusPane(d)`: `neighbour`;
  - `CloseTab` cierra el panel enfocado (E12).
- **Foco:**
  - al cambiar de panel enfocado, informe de foco 1004 de salida al viejo y de entrada al nuevo;
  - se cancela la composición IME y el puntero del viejo;
  - `agent.on_activate` en el nuevo.
- **Salida:** `Exited` de un panel → `tree.remove`. Si devuelve hermano, se enfoca; si era la
  raíz, se cierra la pestaña como hoy.
- **Teclado:** `shortcut(k, sel, pane_count)` con el número real de paneles.
- **Comandos de prueba** (sólo en depuración y con `--test-host-dir`): `wParam` 6 = `SplitRight`,
  7 = `SplitDown`, 8 = `FocusPane(Left)`, 9 = `FocusPane(Right)`, 10 = `FocusPane(Up)`,
  11 = `FocusPane(Down)`.

- [ ] **Step 1: Tests que fallan** (e2e con `launch_with_test_host` y `post_test_command`)

```rust
#[test] fn split_right_starts_a_second_shell_side_by_side() { /* 6 → 2 cmd.exe; "title izq" en el panel 1 (antes de dividir), "title der" tras dividir → el título de la pestaña es "der"; 8 → título "izq" */ }
#[test] fn closing_a_pane_keeps_the_tab_and_focuses_the_sibling() { /* 6; CloseTab (2) → 1 cmd.exe, la ventana sigue, el título es el del panel que queda */ }
#[test] fn exit_in_one_pane_collapses_it() { /* 6; "exit\r" en el panel enfocado → 1 cmd.exe, la ventana sigue */ }
#[test] fn unfocused_visible_pane_renders_its_output() { /* 6; en el panel derecho "ping -n 3 127.0.0.1 > nul & echo FIN"; 8 (foco a la izquierda); capture_client tras 4 s: la mitad derecha contiene píxeles de texto nuevos respecto a una captura previa */ }
#[test] fn eight_panes_is_the_limit() { /* 7 divisiones válidas → 8 cmd.exe; la 8.ª se ignora */ }
#[test] fn closing_a_pane_mid_drag_cancels_cleanly() { /* unidad: botón pulsado en el panel enfocado, cerrar el panel → sin pánico, el puntero del hermano libre */ }
#[test] fn single_pane_alt_arrows_reach_the_shell() { /* unidad: shortcut con pane_count 1 → None para Alt+Left */ }
```

- [ ] **Step 2: Ver que fallan.** Run: `cargo test -p dolf-app`. Expected: FAIL.
- [ ] **Step 3: Implementar.**
- [ ] **Step 4: Verificar.** Run: `cargo xtask ci` (los e2e nuevos, varias veces). Expected:
  exit 0.
- [ ] **Step 5: Commit:** `feat(app): split, focus and close terminal panes`

### Task 6: `dolf-app` — ratón entre paneles, arrastre del separador, barra lateral; captura, bench y documentación

**Files:**
- Modify:
  - `input.rs` (`on_pointer`, `hit` por panel, rueda al panel bajo el ratón, clic que enfoca);
  - `chrome.rs` (filas por panel, `Activate { tab, pane }` enfoca el panel);
  - `app.rs` (arrastre del separador, `ChromeRegions.resize` y `drag_cursor`);
  - `tests/app.rs`;
  - `docs/architecture/ARCHITECTURE.md` (§ paneles, D75+);
  - spec §6.3 + E12;
  - `docs/roadmap.md`.

**Interfaces:**
- **Pulsación:**
  - en un separador (`hit` → `Separator`), un arrastre propiedad de la app: `drag` en cada
    movimiento y `relayout`; termina al soltar o con `MouseCancel`;
  - en un panel: lo enfoca y sigue como hoy, con el `hit` de celdas del origen y la rejilla de
    ese panel;
  - el botón pertenece a ese panel hasta soltarlo.
- **Rueda:** al panel bajo el ratón, sin cambiar el foco.
- **Barra lateral:** una fila por panel. `Activate { tab, pane: Some(p) }` activa la pestaña y
  enfoca `p`.
- **Ventana:** `ChromeRegions.resize` con los separadores de la pestaña activa; `drag_cursor`
  mientras se arrastra.

- [ ] **Step 1: Tests que fallan**

```rust
#[test] fn click_focuses_the_pane_under_the_pointer() { /* 6; foco en la derecha; chrome_click (post owner-checked) en el centro del panel izquierdo con la ventana con foco → título del izquierdo */ }
#[test] fn dragging_the_separator_resizes_both_panes() { /* 6; down en el separador, move +200 px, up (mensajes a la ventana propia) → el panel izquierdo tiene más columnas (comando de prueba 5 vuelca filas; añadir cols por fila en el volcado de depuración) */ }
#[test] fn sidebar_has_one_row_per_pane_and_click_focuses_it() { /* 6 → 2 filas; clic en la 1.ª → foco al panel 1 */ }
#[test] fn wheel_scrolls_the_pane_under_the_pointer() { /* unidad: rueda sobre el panel sin foco → su scroll cambia y el foco no */ }
```

- [ ] **Step 2: Ver que fallan.** Run: `cargo test -p dolf-app`. Expected: FAIL.
- [ ] **Step 3: Implementar.**
- [ ] **Step 4: Verificar.**
  - `cargo xtask ci` → exit 0.
  - `cargo xtask bench` dos veces → presupuestos en verde. Se anota la memoria de un segundo
    panel medida a mano con el comando de prueba 6 en depuración, como dato, sin presupuesto
    nuevo.
- [ ] **Step 5: Captura.** `capture_client` con tres paneles (derecha y abajo) y el separador,
  guardada en la carpeta del plan y descrita en el informe.
- [ ] **Step 6: Documentar.**
  - E12 en la spec;
  - ARCHITECTURE: árbol de paneles, `draw_panes`, claves `PaneId`, D75+;
  - roadmap;
  - pruebas manuales para el usuario:
    - las tres divisiones;
    - `Alt+flechas`;
    - arrastrar el separador;
    - cerrar con `Ctrl+Shift+W` y con `exit`;
    - una fila por panel en la barra lateral;
    - Claude en un panel muestra su logo en su fila.
- [ ] **Step 7: Commits:** `feat(app): pointer, separator drag and sidebar rows for panes` y
  `docs: record split panes (3.3b-1)`.
