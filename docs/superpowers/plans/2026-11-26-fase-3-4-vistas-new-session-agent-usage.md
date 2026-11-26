# DolfTerm Fase 3, hito 3.4 (vistas New session y Agent usage) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Las pestañas pueden ser también dos vistas del prototipo:
- **New session:** carpeta y rama, Open terminal, prompt, selector de agente.
- **Agent usage:** KPI, tokens por día, mapa de calor, modelos y agentes. Muestra un estado vacío
  honesto en la app real y datos de ejemplo sólo con una opción de desarrollo.

**Architecture:**
- **`dolf-app`:** una pestaña pasa a tener un tipo (`TabKind`): terminal, New session o Agent
  usage.
  - Sólo las de terminal tienen sesión, panel y teclado.
  - Las vistas se dibujan con Direct2D en el rectángulo del panel, encima del grid. El grid se
    limpia a negro y no dibuja celdas cuando la pestaña activa es una vista.
- **`dolf-ui`:** gana la lógica pura de las dos vistas: layout, *hit testing*, dibujo sobre
  `&mut dyn Canvas` y el modelo de datos de uso con sus agregados. Todo se prueba con el
  `Canvas` grabador.
- **`dolf-platform` y `dolf-config`:**
  - carpeta de datos `%LOCALAPPDATA%\DolfTerm`;
  - escritura atómica;
  - lectura acotada de la rama git (sólo `HEAD`, sin procesos);
  - `state.toml` validado.
- **`dolf-window`:** gana el selector nativo de carpeta (`IFileOpenDialog`).

**Tech Stack:**
- Rust 1.100.0 (edición 2024); `windows` 0.62, sólo con *features* nuevas.
- `serde`/`toml` ya están en el árbol y se usan en `dolf-config`.
- Sin dependencias nuevas: `gix` llega en el 3.5.

**Spec:** `docs/superpowers/specs/2026-11-25-fase-3-interfaz-design.md` §6.3 (pestañas de vista
e icono de Agent usage), §6.4, §6.5 y §11 (elementos sin comportamiento). Este plan incluye las
enmiendas de abajo.

**Referencia visual:**
- La captura original de Agent usage se borró con el spike. Las medidas y colores salen de
  esta sección y de la descripción que se dejó de `spikes/native/src/ui.rs` (resumida en
  Global Constraints).
- La estructura de la vista sigue la spec §6.5.

## Enmiendas a la spec (se escriben en la spec en la Task 10)

- **E7 — El 3.4 va antes que el 3.3b** (decisión del usuario, 2026-11-26).
- **E8 — En el 3.4 el campo de prompt no es editable.**
  - El campo de texto llega en el 3.3b. Hasta entonces se dibuja con su *placeholder* y la nota
    «Agents arrive in Phase 4».
  - En New session, Intro equivale a Open terminal y Esc cierra la vista.
- **E9 — `+`, `Ctrl+Shift+T` y New session abren ahora la vista New session.** Termina E5.
  - Al arrancar la app sigue abriéndose una pestaña de terminal (spec §6.3).
- **E10 — Textos de la interfaz en inglés,** como el resto de la UI. El estado vacío de Agent
  usage dice «No agent data yet».
- **E11 — La rama de New session se lee de `.git/HEAD` sin `gix`.** `gix` llega con la
  cabecera de proyecto del 3.5.

## Global Constraints

- **Plataforma y toolchain:**
  - sólo Windows 11 22H2+;
  - `x86_64-pc-windows-msvc`;
  - `rust-toolchain.toml` 1.100.0, edición 2024, `[lints] workspace = true`.
- **`unsafe`:**
  - sólo en `dolf-platform`, `dolf-conpty`, `dolf-render`, `dolf-window` y `dolf-uiprobe`, cada
    bloque con `// SAFETY:`;
  - `dolf-term`, `dolf-config`, `dolf-ui`, `dolf-app` y `xtask` sin `unsafe`.
- Sin `unwrap()` fuera de tests; `thiserror` en librerías y `anyhow` en binarios, `tools/*` y
  `xtask`.
- **Dependencias:** ninguna nueva. Sólo *features* nuevas de `windows`/`windows-sys`.
  `cargo deny check` en verde.
- **Logs (D24):** nunca contenido del terminal, títulos, rutas, nombres de carpeta, ramas,
  nombres de agente elegidos ni el contenido de `state.toml`. Sólo ids, longitudes, códigos y
  recuentos.
- **Cero trabajo en reposo:**
  - sin timers;
  - el *hover* sólo redibuja al cambiar;
  - el *tooltip* de MODELS aparece con el *hover*, sin retardo temporizado.
- **Entrada simulada en los tests:** ningún test inyecta entrada global. Sólo
  `PostMessageW`/`SendMessageW` a una HWND del proceso bajo prueba, como en el 3.3a.
- Ningún test automático escribe ni vacía el portapapeles real.
- **Nada se ejecuta ni se envía:**
  - el prompt no llega a ningún agente ni al PTY;
  - la rama se lee de archivos;
  - los agentes se detectan como en el 3.3a.
- **Idioma:** código, identificadores, comentarios, textos de la UI y commits en inglés;
  documentación en español.
- **Commits sin ninguna atribución a Claude** (sin `Co-Authored-By`, sin `Claude-Session`).
- `cargo xtask ci` en verde antes de cada commit; commits convencionales.
- **Seguridad del 3.3a:** S16-S20 siguen vigentes. Toda acción de vista que venga de un clic
  pasa por la puerta de foco S20 (`chrome_click_accepted`).
- **Colores de Agent usage (del prototipo):**

  | Elemento | Color |
  |---|---|
  | Tarjeta | relleno `#0b0b0b`, trazo `#161616`, radio 10 |
  | Mini-barras | `#4a4a4a` |
  | Barras de entrada | `#3f3f3f` |
  | Barras de salida | `#4c9ffe` |
  | Barras de agentes | `#8a8a8a` |
  | Mapa de calor (menos → más) | `#141414`, `#1f1f1f`, `#3a3a3a`, `#6a6a6a`, `#a8a8a8`, `#d6d6d6` |
  | Píldora de variación | fondo `#0f2418`, texto `#4ade80` |
  | *Tooltip* | relleno `#161616`, trazo `#262626`, radio 8 |
  | Fila de modelo en *hover* | `#0f0f0f` |
  | Anthropic | `#d9775b` |
  | OpenAI | `#3aa58f` |
  | Google | `#5b8def` |
  | Otros proveedores | `#8a8a8a` |
  | Icono de Agent usage activo | fondo `#1d2a3d`, glifo `#8ab8ff`; *hover* `#141414` |

- **Medidas de Agent usage (DIP):**
  - margen lateral 32 y separación entre tarjetas 16;
  - tarjetas KPI de 140 de alto;
  - filas de MODELS de 26 y de AGENTS de 28.
- **Presupuestos (spec §8), sin cambios:**
  - memoria en reposo ≤ 60 MiB con una pestaña de terminal;
  - por pestaña adicional ≤ 8 MiB;
  - primer frame ≤ 200 ms;
  - tecla p95 ≤ 20,7 ms;
  - 0 frames en reposo;
  - CPU en reposo ≤ 10 ms en 10 s.

## Seguridad (continúa S1-S20)

- **S21 — `state.toml`** (Tasks 1-2):
  - vive en `%LOCALAPPDATA%\DolfTerm\state.toml`;
  - se lee como mucho 64 KiB;
  - `deny_unknown_fields`;
  - `last_agent` debe ser un nombre de `AGENTS`;
  - cada carpeta reciente se valida como `starting_directory` (absoluta, ≤ 4096 caracteres,
    sin controles ni bidi). Como mucho 10;
  - si es inválido o corrupto, se ignora y se reescribe en el siguiente guardado;
  - escritura atómica (temporal en la misma carpeta y `rename`);
  - nunca guarda contenido del terminal.
  - Tests: `state_rejects_unknown_agent_and_bad_folders` y `state_over_64_kib_is_ignored`.
- **S22 — Selector de carpeta** (Tasks 3 y 6):
  - sólo lo abre un clic real con foco (S20);
  - la ruta elegida se valida como `starting_directory` antes de usarse;
  - no se registra nunca.
  - Test: `picked_folder_is_validated`.
- **S23 — Rama git** (Tasks 1 y 6):
  - se leen como mucho 4 KiB de `<carpeta>\.git\HEAD`;
  - si `.git` es un archivo, se sigue **una** vez su `gitdir:`, que debe resolver a una ruta
    absoluta;
  - el nombre se sanea como un título (sin controles ni bidi) y se acota a 128 caracteres;
  - la lectura va en un hilo aparte que no se espera al cerrar;
  - un fallo no muestra rama.
  - Test: `branch_follows_one_gitdir_indirection_only`.
- **S24 — Datos de ejemplo de Agent usage** (Task 9):
  - sólo existen en compilaciones de depuración y con `--dev-usage-fixture`;
  - en *release* el código del *fixture* no se compila;
  - la app real nunca muestra datos inventados.
  - Test: `fixture_flag_is_debug_only`.

## Review Focus

1. **New session con una vista activa o sin pestañas de terminal.** La carpeta cae a
   `starting_directory` o al perfil, sin pánico. Test (Task 6):
   `new_session_folder_falls_back_without_a_terminal_tab`.
2. **La carpeta elegida se borra antes de pulsar Open terminal.** La pestaña de terminal se abre
   igual, en la carpeta de reserva (`choose_cwd`). Test (Task 6):
   `open_terminal_in_a_vanished_folder_uses_the_fallback`.
3. **`state.toml` corrupto, gigante o con claves desconocidas.** Se ignora, la vista funciona con
   valores por defecto y el siguiente guardado lo reescribe válido. Test (Task 2):
   `corrupt_state_is_replaced_on_save`.
4. **Ventana estrecha** (640 DIP con la barra lateral abierta).
   - Agent usage no solapa bloques: se apilan en una columna y la vista se desplaza con la
     rueda.
   - Ningún rectángulo sale del panel.

   Test (Task 8): `narrow_usage_layout_stacks_and_stays_inside`.
5. **Teclas en una pestaña de vista:**
   - nunca llegan a un PTY;
   - Esc cierra la vista;
   - `Ctrl+Shift+W` la cierra;
   - el texto se ignora.

   Test (Task 6): `keys_in_a_view_tab_never_reach_a_session`.

---

## File Structure

```
crates/dolf-platform/src/{paths,fsutil,git}.rs                                   # Task 1
crates/dolf-config/src/state.rs                                                  # Task 2
crates/dolf-window/src/folder_picker.rs                                          # Task 3
crates/dolf-ui/src/chrome/{mod,titlebar,sidebar,theme}.rs                        # Task 4
crates/dolf-ui/src/views/{mod,new_session}.rs                                    # Task 5
crates/dolf-app/src/{tabs,app,input,chrome,host,views}.rs  tests/app.rs          # Task 6
crates/dolf-ui/src/views/usage/{mod,model,format,fixture}.rs                     # Task 7
crates/dolf-ui/src/views/usage/{layout,draw}.rs  crates/dolf-render/src/ui/*     # Task 8
crates/dolf-app/src/{views,main,app}.rs  tests/app.rs                            # Task 9
tools/dolf-uibench/*  docs/*                                                     # Task 10
```

---

### Task 1: `dolf-platform` — carpeta de datos, escritura atómica y rama git

**Files:**
- Create: `crates/dolf-platform/src/fsutil.rs`, `crates/dolf-platform/src/git.rs`.
- Modify: `crates/dolf-platform/src/paths.rs`, `src/lib.rs`.

**Interfaces:**
- Produces:
  - `paths::data_dir() -> Option<PathBuf>`: `FOLDERID_LocalAppData\DolfTerm`. No crea nada.
  - `fsutil::read_bounded(path: &Path, max_bytes: u64) -> std::io::Result<Option<String>>`:
    - `Ok(None)` si no existe;
    - error `InvalidData` si pasa de `max_bytes` o no es UTF-8.
  - `fsutil::write_atomic(path: &Path, contents: &[u8]) -> std::io::Result<()>`:
    - crea la carpeta padre;
    - escribe `<nombre>.tmp-<pid>` en la misma carpeta;
    - `sync_all`;
    - `std::fs::rename` sobre el destino;
    - si falla, borra el temporal.
  - `git::branch_of(folder: &Path) -> Option<String>` (S23):
    - lee `folder\.git\HEAD`;
    - si `.git` es un archivo, lee su línea `gitdir: <ruta>` (relativa a `folder` o absoluta),
      resuelve una sola vez y lee `HEAD` allí;
    - con `ref: refs/heads/<rama>` devuelve la rama;
    - con un *hash* (HEAD separado) devuelve los 7 primeros caracteres;
    - en otro caso, `None`.
    - El nombre se sanea quitando controles y bidi (`char::is_control` más el conjunto bidi de
      `dolf-config`, duplicado aquí como `const`) y se acota a 128 caracteres.
  - Constantes `GIT_HEAD_MAX_BYTES = 4096` y `BRANCH_MAX_CHARS = 128`.

- [ ] **Step 1: Tests que fallan** (con `tempfile`)

```rust
#[test] fn read_bounded_rejects_oversized_files() { /* 65 bytes con max 64 → InvalidData; 64 → Ok(Some) */ }
#[test] fn read_bounded_missing_is_none() { /* ruta inexistente → Ok(None) */ }
#[test] fn write_atomic_replaces_and_leaves_no_temp() { /* escribir "a", luego "b": contenido "b" y sin archivos *.tmp-* en la carpeta */ }
#[test] fn branch_from_head_ref() { /* .git/HEAD = "ref: refs/heads/feat/x\n" → Some("feat/x") */ }
#[test] fn detached_head_shows_short_hash() { /* HEAD = 40 hex → Some(7 primeros) */ }
#[test] fn branch_follows_one_gitdir_indirection_only() { /* .git archivo → gitdir A con HEAD ref → rama; si A/HEAD no existe y A contiene otro .git archivo → None */ }
#[test] fn branch_is_sanitised_and_bounded() { /* "ref: refs/heads/a\u{202e}b" → "ab"; 300 caracteres → 128 */ }
#[test] fn huge_head_is_ignored() { /* HEAD de 5000 bytes → None */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-platform fsutil git` · Expected: FAIL.
- [ ] **Step 3: Implementar.**
- [ ] **Step 4: Verificar** — Run: `cargo test -p dolf-platform` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(platform): data dir, atomic writes and a bounded git branch reader"`

---

### Task 2: `dolf-config` — `state.toml`

**Files:**
- Create: `crates/dolf-config/src/state.rs`.
- Modify: `crates/dolf-config/src/lib.rs` (exportaciones; `validate_starting_directory` pasa a
  `pub(crate)` para reutilizarla), `Cargo.toml` (`serde` con `Serialize` si hace falta).

**Interfaces:**
- Consumes: `dolf_platform::fsutil::{read_bounded, write_atomic}` (Task 1). Si `dolf-config` no
  debe depender de `dolf-platform`, el llamador pasa el texto y recibe los bytes: elige lo que
  ya permita el grafo de *crates* y anótalo.
- Produces:
  - `pub const MAX_STATE_BYTES: u64 = 65_536;` y `pub const MAX_RECENT_FOLDERS: usize = 10;`.
  - `#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)] #[serde(deny_unknown_fields, default)] pub struct State { pub last_agent: Option<String>, pub recent_folders: Vec<PathBuf> }`.
  - `State::from_toml_str(s: &str, agents: &[&str]) -> Result<State, ConfigError>` (S21).
  - `State::load(path: &Path, agents: &[&str]) -> (State, bool)`: el `bool` es «había que
    reescribirlo». Inexistente → `(default, false)`; inválido → `(default, true)`.
  - `State::save(&self, path: &Path) -> std::io::Result<()>` (atómico).
  - `State::remember_folder(&mut self, folder: PathBuf)`: la sube al principio, sin duplicados
    (comparación sin distinguir mayúsculas, como Windows) y con tope de 10.

- [ ] **Step 1: Tests que fallan**

```rust
#[test] fn state_round_trips() { /* State{last_agent:Some("claude"), recent_folders:[C:\\dev]} → save → load == igual */ }
#[test] fn state_rejects_unknown_agent_and_bad_folders() { /* last_agent "rm -rf" → Err; carpeta relativa, con \u{202e} o de 5000 caracteres → Err */ }
#[test] fn state_over_64_kib_is_ignored() { /* archivo de 70 000 bytes → (default, true) */ }
#[test] fn corrupt_state_is_replaced_on_save() { /* "garbage = [" → (default, true); save() → load → (estado válido, false) */ }
#[test] fn unknown_keys_are_rejected() { /* "x = 1" → (default, true) */ }
#[test] fn remember_folder_dedups_and_caps() { /* 12 carpetas → 10, la última primera; repetir C:\\Dev con otra capitalización → no duplica */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-config state` · Expected: FAIL.
- [ ] **Step 3: Implementar.**
- [ ] **Step 4: Verificar** — Run: `cargo test -p dolf-config` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(config): validated state.toml for the last agent and recent folders"`

---

### Task 3: `dolf-window` — selector nativo de carpeta

**Files:**
- Create: `crates/dolf-window/src/folder_picker.rs`.
- Modify: `src/lib.rs`, `Cargo.toml` (*features* `Win32_System_Com`, `Win32_UI_Shell_Common`),
  `tests/window.rs`.

**Interfaces:**
- Produces: `Window::pick_folder(&self, initial: Option<&Path>) -> Option<PathBuf>`.
  - **COM:** `CoInitializeEx(COINIT_APARTMENTTHREADED)` con guardia que equilibra
    `CoUninitialize`, tolerando `RPC_E_CHANGED_MODE` y `S_FALSE`, como `ui/logos.rs`.
  - **Diálogo:** `IFileOpenDialog` con `FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM |
    FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR`, dueño la HWND de la ventana y carpeta inicial
    opcional.
  - **Resultado:** `GetResult` → `SIGDN_FILESYSPATH` → `PathBuf`. Cancelar o cualquier error
    devuelve `None`, y sólo se registra el código.
  - El bucle modal del diálogo ya pasa por `drive_modal` si hace falta. No se añaden timers.

- [ ] **Step 1: Tests que fallan** (ventana propia oculta)

```rust
#[test] fn folder_picker_cancel_returns_none() {
    /* un hilo espera ≤ 5 s al diálogo #32770 cuyo dueño es nuestra HWND (EnumThreadWindows del hilo de UI) y le envía WM_COMMAND IDCANCEL con PostMessageW (ventana de nuestro proceso); pick_folder devuelve None */
}
#[test] fn folder_picker_never_returns_a_relative_path() { /* prueba unitaria del convertidor de SIGDN: una ruta vacía o relativa → None */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-window folder_picker` · Expected: FAIL.
- [ ] **Step 3: Implementar.** Cada bloque `unsafe` lleva su `// SAFETY:`.
- [ ] **Step 4: Verificar** — Run: `cargo test -p dolf-window` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(window): native folder picker"`

---

### Task 4: `dolf-ui` — tipos de pestaña en el chrome e icono de Agent usage

**Files:**
- Modify:
  - `crates/dolf-ui/src/chrome/mod.rs`: `TabView` gana `kind`; `ChromeState` gana `usage_active`;
  - `titlebar.rs`: el icono de Agent usage se habilita;
  - `sidebar.rs`: sólo las pestañas de terminal tienen fila;
  - `theme.rs`.

**Interfaces:**
- Produces:
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum TabKind { Terminal, NewSession, Usage }`.
  - `TabView { title, logo, bell, kind: TabKind }`. El icono de la pestaña depende del tipo:
    - `Terminal` → `view.logo`;
    - `NewSession` → glifo `GLYPH_ADD`;
    - `Usage` → glifo `GLYPH_CHART`.

    Los glifos van en `TextStyle::Glyph` y color de texto de pestaña.
  - `ChromeState.usage_active: bool`. El icono de Agent usage se dibuja:
    - activo: relleno `#1d2a3d` en un cuadrado de 32 con radio `ICON_RADIUS` y glifo `#8ab8ff`;
    - con *hover*: relleno `SURFACE_2` y glifo `TEXT`;
    - en reposo: `ICON`.

    Actividad y globo siguen `DISABLED`.
  - Constantes nuevas en `theme.rs`:
    - `USAGE_ACTIVE_BG = Color(0x1d2a3d)`, `USAGE_ACTIVE_GLYPH = Color(0x8ab8ff)`;
    - las de Agent usage de Global Constraints: `CARD_BG`, `CARD_STROKE`, `MINI_BAR`,
      `INPUT_BAR`, `OUTPUT_BAR`, `AGENT_BAR`, `HEAT` (`[Color; 6]`), `DELTA_BG`, `DELTA_FG`,
      `TOOLTIP_BG`, `TOOLTIP_STROKE`, `ROW_HOVER`, `PROVIDER_ANTHROPIC`, `PROVIDER_OPENAI`,
      `PROVIDER_GOOGLE` y `PROVIDER_OTHER`.
  - `SessionRow` sólo se crea para pestañas `Terminal`. Eso lo decide el llamador (Task 6), y
    `draw_sidebar` no cambia.

- [ ] **Step 1: Tests que fallan** (grabador)

```rust
#[test] fn usage_icon_is_enabled_and_hovers() { /* hover=Usage → fill_round_rect SURFACE_2 bajo right_icons[0]; reemplaza el test disabled_right_icons_have_no_hover sólo para Usage (Activity/Globe siguen sin hover) */ }
#[test] fn active_usage_icon_is_highlighted() { /* usage_active → fill #1d2a3d y glifo E9D2 en #8ab8ff */ }
#[test] fn view_tabs_draw_their_glyph() { /* TabKind::NewSession → texto "\u{E710}" en el hueco del logo; Usage → "\u{E9D2}"; Terminal → op Logo */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-ui chrome` · Expected: FAIL.
- [ ] **Step 3: Implementar.** `chrome_state()` de `dolf-app` pasa `kind: TabKind::Terminal` y
  `usage_active: false` hasta la Task 6.
- [ ] **Step 4: Verificar** — Run: `cargo xtask ci` · Expected: exit 0.
- [ ] **Step 5: Commit** — `git commit -m "feat(ui): tab kinds and an enabled Agent usage icon"`

---

### Task 5: `dolf-ui` — vista New session

**Files:**
- Create: `crates/dolf-ui/src/views/mod.rs`, `crates/dolf-ui/src/views/new_session.rs`.
- Modify: `crates/dolf-ui/src/lib.rs`.

**Interfaces:**
- Consumes: `Canvas`, `TextStyle`, `LogoId`, `theme`, `AGENTS`.
- Produces:
  - `pub struct NewSessionModel { pub folder: String /* ruta para mostrar */, pub project: String /* último componente */, pub branch: Option<String>, pub agents: Vec<(String, LogoId)> /* detectados, en orden de AGENTS */, pub selected: Option<usize>, pub menu_open: bool, pub hover: Option<NewSessionHit>, pub pressed: Option<NewSessionHit>, pub focused: bool }`.
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum NewSessionHit { Folder, OpenTerminal, AgentSelector, AgentItem(usize), Prompt, Model, Permissions }`.
  - `pub struct NewSessionLayout { pub column: RectF, pub folder: RectF, pub branch: Option<RectF>, pub open_terminal: RectF, pub prompt: RectF, pub agent: RectF, pub model: RectF, pub permissions: RectF, pub menu: Vec<RectF> }`.
    - Se construye con
      `NewSessionLayout::compute(pane: RectF, m: &NewSessionModel, c: &mut dyn Canvas) -> NewSessionLayout`;
      el `Canvas` hace falta para medir.
    - Columna centrada: ancho `min(720, pane.w − 64)` y `y = pane.y + max(48, (pane.h − 260) / 3)`.
    - **Línea superior** (alto 32):
      - botón de carpeta: glifo `\u{E8B7}` y la ruta en `Body` recortada;
      - la rama como chip `Small` `#8a8a8a`, con relleno `SURFACE_2` y radio 6;
      - a la derecha, «Open terminal» (`BodySemi`), botón de 32 de alto con relleno `SURFACE_3`
        y radio 8.
    - **Prompt:** 12 más abajo, 120 de alto, relleno `SURFACE_1`, trazo `SEARCH_BORDER` y radio
      10. Lleva:
      - el *placeholder* «What should we build in {project}?» en `Body` `#8a8a8a`, arriba a la
        izquierda con padding 14;
      - el logo del agente elegido a 16 DIP abajo a la izquierda;
      - la nota «Agents arrive in Phase 4» en `Tiny` `DISABLED` abajo a la derecha.
    - **Fila inferior** (alto 32, 12 debajo):
      - selector de agente: logo, nombre (`Body`) y chevron `\u{E70D}`;
      - selector de modelo deshabilitado: «Default»;
      - permisos deshabilitado: «Ask before changes».
    - El menú se abre bajo el selector: filas de 32, una por agente detectado, con relleno
      `TOOLTIP_BG` y trazo `TOOLTIP_STROKE`. Sin agentes, una fila «No agents found» que no se
      puede elegir.
  - `pub fn draw_new_session(c: &mut dyn Canvas, l: &NewSessionLayout, m: &NewSessionModel)`.
  - `NewSessionLayout::hit(&self, m: &NewSessionModel, p: (f32, f32)) -> Option<NewSessionHit>`.
    Con el menú abierto, sólo responden las filas del menú y el selector. `Model` y
    `Permissions` existen, pero no hacen nada (spec §6.4).

- [ ] **Step 1: Tests que fallan** (grabador)

```rust
#[test] fn placeholder_names_the_project() { /* project "DolfTerm" → texto "What should we build in DolfTerm?" */ }
#[test] fn branch_chip_only_when_known() { /* branch None → sin chip; Some("main") → texto "main" */ }
#[test] fn open_terminal_is_right_aligned_in_the_column() { /* open_terminal.x + w == column.x + column.w */ }
#[test] fn column_is_centered_and_bounded() { /* pane 1000 de ancho → column.w 720 centrada; pane 400 → 336 */ }
#[test] fn menu_lists_detected_agents_and_hits_them() { /* 2 agentes, menu_open → 2 filas; hit en la 2.ª → AgentItem(1); hit en prompt con menú abierto → None */ }
#[test] fn no_agents_shows_a_disabled_row() { /* agents vacío, menu_open → texto "No agents found"; hit → None */ }
#[test] fn model_and_permissions_never_invent_options() { /* textos exactos "Default" y "Ask before changes"; ningún otro nombre de modelo */ }
#[test] fn long_folder_is_trimmed_before_the_button() { /* ruta de 300 caracteres: el rect del texto acaba antes de open_terminal.x */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-ui new_session` · Expected: FAIL.
- [ ] **Step 3: Implementar.**
- [ ] **Step 4: Verificar** — Run: `cargo test -p dolf-ui` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(ui): New session view"`

---

### Task 6: `dolf-app` — pestañas de vista y New session funcionando

**Files:**
- Create: `crates/dolf-app/src/views.rs` (estado de las vistas y su enrutado).
- Modify:
  - `crates/dolf-app/src/tabs.rs`: `Tab` gana `kind`, y los campos de terminal pasan a ser
    opcionales o a un `TerminalTab`;
  - `app.rs` (*frame* y `relayout`), `input.rs` (teclas en vistas), `chrome.rs` (acciones);
  - `host.rs`: `pick_folder`; `TestHost` lee `pick-folder.txt`;
  - `tests/app.rs`.

**Interfaces:**
- Consumes: Tasks 1-5. También `spawn_starter`, `start_session`, `shell::choose_cwd` y `Chrome`
  del 3.3a.
- Produces:
  - `pub(crate) enum TabKind { Terminal(TerminalTab), NewSession(NewSessionState), Usage(UsageState /* Task 9; aquí un marcador vacío */) }`.
    - `TerminalTab` contiene los campos de terminal actuales de `Tab`, más `cwd: Option<PathBuf>`
      (la carpeta real de lanzamiento).
    - `Tab` conserva `id`, `title`, `changed_at` y `bell`.
    - `Tabs::by_session`, `relayout`, `render`, `frame` y la entrada sólo miran pestañas
      `Terminal`.
  - Abrir y cerrar:
    - `Terminal::open_new_session(&mut self, window) -> Control` reemplaza a `open_tab` para
      `+`, `Ctrl+Shift+T` y New session (E9).
    - La primera pestaña al arrancar sigue siendo de terminal (`open_terminal_tab(cwd: Option<PathBuf>)`).
  - Estado de New session:
    - `NewSessionState { folder: PathBuf, branch: Option<String>, selected_agent: Option<usize>, menu_open, hover, pressed }`.
    - La carpeta inicial es la `cwd` de la última pestaña de terminal activa; si no hay,
      `shell::starting_directory(config)`; si no, el perfil.
    - La rama se lee en un hilo `dolf-git` desacoplado que entrega `(TabId, Option<String>)` por
      `Shared` y despierta la UI.
  - Acciones de vista. Todas pasan por la puerta de foco S20.
    - **`Folder`:** `host.pick_folder(window, Some(&folder))`; la ruta se valida como
      `starting_directory` (S22) y se vuelve a leer la rama.
    - **`OpenTerminal` o Intro:**
      - guarda `state.toml` (`remember_folder`, `last_agent`) en un hilo desacoplado;
      - **sustituye** la pestaña New session por una de terminal en la misma posición, con
        `cwd = folder`;
      - el arranque valida la carpeta con `choose_cwd`, que cae a la de reserva si ya no
        existe.
    - **`AgentSelector`:** abre o cierra el menú.
    - **`AgentItem(i)`:** elige y cierra el menú.
    - **Esc:** cierra el menú si está abierto. Si no, cierra la pestaña.
  - Teclas en una pestaña de vista:
    - los atajos de pestañas funcionan;
    - Intro y Esc según lo anterior;
    - el resto, incluidos texto, IME y `Ctrl+C`/`Ctrl+V`, se ignora sin enviar nada.
  - Puntero en el panel de una vista: va a `views::on_pointer`, no al terminal.
  - Barra lateral:
    - `SessionRow` sólo para las pestañas de terminal, con su índice de pestaña real;
    - el `group` es la carpeta de su `cwd`.
  - `chrome_state()` rellena `TabView.kind` y el `title`:
    - New session → «New session»;
    - Usage → «Agent usage»;
    - terminal → como antes.
  - `state.toml` se carga al arrancar desde `paths::data_dir()` (Tasks 1-2). `last_agent`
    preselecciona el agente si está detectado.

- [ ] **Step 1: Tests que fallan**

```rust
// unitarios en views.rs / tabs.rs
#[test] fn new_session_folder_falls_back_without_a_terminal_tab() { /* sin pestañas de terminal, config sin starting_directory → carpeta = perfil (o None manejado), sin pánico */ }
#[test] fn picked_folder_is_validated() { /* "relativa", con \u{202e}, de 5000 caracteres → se descarta y la carpeta no cambia */ }
#[test] fn escape_closes_menu_first_then_tab() { /* menu_open: Esc → menu cerrado, pestaña sigue; Esc → acción CloseTab */ }
#[test] fn sidebar_rows_only_for_terminal_tabs() { /* [Terminal, NewSession, Terminal] → filas con tab 0 y 2 */ }
// e2e (tests/app.rs, launch_with_test_host + post_test_command / chrome_click)
#[test] fn plus_opens_new_session_and_open_terminal_starts_a_shell() { /* clic en + → la pestaña nueva se llama "New session"; pick-folder.txt = carpeta temporal con marker.txt; clic en Folder; clic en Open terminal → 2 cmd.exe; en la nueva, "if exist marker.txt title OK\r" → wait_title "OK" */ }
#[test] fn open_terminal_in_a_vanished_folder_uses_the_fallback() { /* elegir carpeta, borrarla, Open terminal → aparece un 2.º cmd.exe, la app sigue viva */ }
#[test] fn keys_in_a_view_tab_never_reach_a_session() { /* pestaña 1 terminal; abrir New session; post_char "echo leak\r" con la vista activa; volver a la terminal; "title ok" → el título es "ok" y nunca aparece "leak" (captura o título) */ }
#[test] fn state_is_saved_after_open_terminal() { /* con --test-host-dir, state.toml vive en esa carpeta (sólo depuración); tras Open terminal existe y sus recent_folders contienen la carpeta elegida */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-app` · Expected: FAIL.
- [ ] **Step 3: Implementar.** Con `--test-host-dir` (sólo en depuración), la ruta de
  `state.toml` está dentro de esa carpeta. En *release*, siempre se usa `paths::data_dir()`.
- [ ] **Step 4: Verificar** — Run: `cargo xtask ci` · Expected: exit 0.
- [ ] **Step 5: Revisión visual:** captura de la vista New session con `capture_client`,
  guardada en el informe y descrita.
- [ ] **Step 6: Commit** — `git commit -m "feat(app): view tabs and a working New session view"`

---

### Task 7: `dolf-ui` — modelo de datos de Agent usage

**Files:**
- Create: `crates/dolf-ui/src/views/usage/mod.rs`, `model.rs`, `format.rs`, `fixture.rs` (este
  último `#[cfg(any(test, feature = "usage-fixture"))]`).

**Interfaces:**
- Produces:
  - `pub enum Provider { Anthropic, OpenAi, Google, Other }`.
  - `pub struct UsageData { pub agents: Vec<(String, LogoId)>, pub models: Vec<(String, Provider)>, pub records: Vec<UsageRecord> }`.
  - `pub struct UsageRecord { pub days_ago: u16, pub weekday: u8 /* 0 = lunes */, pub hour: u8, pub agent: usize, pub model: usize, pub input: u64, pub cached_input: u64, pub output: u64, pub turns: u32, pub tasks: u32, pub ms: u64 }`.
  - `#[derive(Clone, Copy, PartialEq, Eq, Debug)] pub enum Range { Days7, Days30, Days90, All }`,
    con `days(self) -> Option<u16>`.
  - `pub fn summarize(d: &UsageData, range: Range, agent: Option<usize>) -> UsageSummary`. Contiene:
    - **KPI:** `input`, `output`, `tasks` y `agent_ms`, cada uno con `delta_pct: Option<i32>`.
      La variación es contra el periodo anterior del mismo largo; `None` en `All` o si el
      anterior es 0.
    - **Subtítulos de los KPI:**
      - `% from cache` = cached / input;
      - `output per turn`;
      - `turns`;
      - `up to N at once` (máximo de agentes distintos en la misma hora de un mismo día).
    - **`mini: [Vec<u64>; 4]`:** mini-barras por día del rango, como mucho 30 barras;
      agrupar si hay más.
    - **`by_day: Vec<(u64, u64)>`:** entrada y salida por día.
    - **`days_active`** y **`per_day_avg`**.
    - **`heat: [[u64; 24]; 7]`** y **`busiest: Option<(u8, u8)>`**.
    - **`models`:** `(índice, entrada, salida, tareas)` ordenados por entrada descendente.
    - **`providers`:** proporción por proveedor en ‰.
    - **`agents`:** `(índice, entrada, salida, ms)` ordenados por entrada descendente.
  - Formato:
    - `pub fn format_tokens(n: u64) -> String`:

      | Entrada | Resultado |
      |---|---|
      | 11 600 000 000 | `"11.6B"` |
      | 61 300 000 | `"61.3M"` |
      | 22 900 | `"22.9K"` |
      | 950 | `"950"` |

    - `pub fn format_count(n: u64) -> String`: `1110` → `"1,110"`.
    - `pub fn format_duration(ms: u64) -> String`: < 1 h → `"23 min"`; si no, `"347 h"` o
      `"9.2 h"` (un decimal por debajo de 10 h).
    - `pub fn format_delta(p: i32) -> String`: `"+999%"` con tope de ±999, y `"−12%"`.
  - `pub fn fixture() -> UsageData`:
    - determinista y sin aleatoriedad: sólo fórmulas sobre el índice;
    - 120 días;
    - los 8 agentes de `AGENTS`;
    - modelos con nombres **genéricos** («model-a», «model-b»…, con proveedor), porque no se
      inventan nombres reales.

- [ ] **Step 1: Tests que fallan**

```rust
#[test] fn formats_match_the_reference() { /* tabla de format_tokens/format_count/format_duration/format_delta de arriba */ }
#[test] fn summary_of_empty_data_is_all_zero_and_no_deltas() { /* UsageData::default() → KPIs 0, delta None, models/agents vacíos, busiest None */ }
#[test] fn range_filters_records() { /* registros a 3, 10 y 40 días: Days7 cuenta 1, Days30 2, Days90 3, All 3 */ }
#[test] fn delta_compares_with_the_previous_period() { /* 100 en los últimos 7 días y 50 en los 7 anteriores → +100% */ }
#[test] fn agent_filter_restricts_every_block() { /* filtro agente 1 → KPIs, by_day, heat, models sólo de sus registros */ }
#[test] fn cache_share_and_per_turn() { /* input 1000 cached 980 → 98%; output 2290 en 100 turns → 22.9 */ }
#[test] fn fixture_is_deterministic_and_uses_generic_model_names() { /* fixture()==fixture(); ningún nombre de modelo contiene "gpt", "claude", "gemini", "opus" */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-ui usage` · Expected: FAIL.
- [ ] **Step 3: Implementar.**
- [ ] **Step 4: Verificar** — Run: `cargo test -p dolf-ui` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(ui): Agent usage data model, summaries and formatting"`

---

### Task 8: `dolf-ui` — dibujo de Agent usage

**Files:**
- Create: `crates/dolf-ui/src/views/usage/layout.rs`, `draw.rs`.
- Modify:
  - `crates/dolf-render/src/ui/mod.rs` y `fonts.rs`: nuevo `TextStyle::Kpi`, 32/500 con
    espaciado −0,32;
  - `crates/dolf-ui/src/chrome/recorder.rs`: tamaño de `Kpi`.

**Interfaces:**
- Consumes: `UsageSummary`, `UsageData`, `Range` y los formatos (Task 7); `theme` (Task 4).
- Produces:
  - `pub struct UsageViewState { pub range: Range, pub agent: Option<usize>, pub hover: Option<UsageHit>, pub pressed: Option<UsageHit>, pub scroll: f32, pub empty: bool }`.
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum UsageHit { Range(Range), Agent(usize), Model(usize), Esc }`.
  - Layout: `UsageLayout::compute(pane: RectF, s: &UsageSummary, st: &UsageViewState) -> UsageLayout`.
    - Lleva `content_h` y los rectángulos ya desplazados con `st.scroll`.
    - Todo se coloca con margen lateral 32 dentro de `pane`.
    - **Cabecera:**
      - título «Agent usage» (`Title`);
      - subtítulo con el rango: «Last 7 days», «Last 30 days», «Last 90 days» o «All time»;
      - a la derecha, el segmentado «7 days / 30 days / 90 days / All» y el chip «esc».
    - **KPI:** cuatro tarjetas de 140 de alto con separación de 16.
      - Etiquetas `Label`: «INPUT TOKENS», «OUTPUT TOKENS», «TASKS» y «AGENT TIME».
      - Cada una con su píldora de variación, el valor en `Kpi`, el subtítulo `Small`
        `#8a8a8a` y las mini-barras.
      - Si `pane.w < 760`, van en 2 × 2.
    - **Fila media:**
      - «TOKENS BY DAY»: barras divergentes, entrada hacia arriba en `INPUT_BAR` y salida hacia
        abajo en `OUTPUT_BAR`, con eje y rótulos de máximos;
      - «WHEN THEY WORK»: 7 × 24 celdas con radio 2, sombras de `HEAT` por cuantiles, letras
        M T W T F S S, eje 0/6/12/18, leyenda «less … more» y «most active {día} {h} h».
      - Lado a lado si `pane.w ≥ 1100`; si no, apilados.
    - **Fila inferior:**
      - «MODELS»: barra de reparto por proveedor y tabla de filas de 26 con columnas input,
        output y tasks. Como mucho 6 filas y la fila «N more»;
      - «AGENTS»: filas de 28 con logo, nombre, barra `AGENT_BAR` y columnas input, output y
        time, más el texto «click one to see only its usage». El agente elegido se resalta con
        `ROW_HOVER` y el resto se atenúa a `TEXT_SECONDARY`.
      - Misma regla de columnas que la fila media.
    - **Estado vacío** (`st.empty`):
      - mensaje centrado «No agent data yet» (`BodyMed`);
      - debajo, «Usage appears here once agents run (Phase 5)» (`Small`);
      - cada bloque se dibuja como esqueleto, con valores «—» y sin barras.
  - `pub fn draw_usage(c: &mut dyn Canvas, l: &UsageLayout, s: &UsageSummary, d: &UsageData, st: &UsageViewState)`.
    - Sin recorte en `Canvas`: no dibuja nada cuyo rectángulo quede fuera de `pane`. Lo que
      cruza el borde superior o inferior se omite entero.
    - El *tooltip* de MODELS se dibuja el último, con nombre del modelo, proveedor, input,
      output y tasks.
  - `UsageLayout::hit(&self, p) -> Option<UsageHit>`.
  - `pub fn clamp_scroll(scroll: f32, content_h: f32, pane_h: f32) -> f32`.

- [ ] **Step 1: Tests que fallan** (grabador, con `fixture()` y con datos vacíos)

```rust
#[test] fn kpi_labels_and_values_are_drawn() { /* textos "INPUT TOKENS", "OUTPUT TOKENS", "TASKS", "AGENT TIME" y format_tokens del summary */ }
#[test] fn empty_state_never_invents_numbers() { /* empty → "No agent data yet"; ningún texto con dígitos salvo los del segmentado ("7 days", "30 days", "90 days") y ejes */ }
#[test] fn heatmap_has_168_cells() { /* 7*24 fill_round_rect con colores de HEAT */ }
#[test] fn selected_agent_is_highlighted_and_others_dimmed() { /* agent=Some(1) → fill ROW_HOVER en su fila; nombres de otros en TEXT_SECONDARY */ }
#[test] fn model_tooltip_is_drawn_last() { /* hover=Model(0) → la última op es texto del tooltip y hay fill TOOLTIP_BG */ }
#[test] fn narrow_usage_layout_stacks_and_stays_inside() { /* pane 359x700: KPIs 2x2, filas apiladas; tras dibujar con scroll 0 y con scroll máximo, ninguna op tiene rect fuera de pane */ }
#[test] fn scroll_is_clamped() { /* clamp_scroll(-5,…) = 0; (1e9, 2000, 700) = 1300 */ }
#[test] fn range_segment_hits() { /* centro de cada segmento → UsageHit::Range(..) */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-ui usage` · Expected: FAIL.
- [ ] **Step 3: Implementar.** `TextStyle::Kpi` incluye un golden WARP en `tests/ui.rs`:
  `kpi_style_matches_golden`.
- [ ] **Step 4: Verificar** — Run: `cargo xtask ci` · Expected: exit 0.
- [ ] **Step 5: Commit** — `git commit -m "feat(ui): Agent usage view drawing and layout"`

---

### Task 9: `dolf-app` — pestaña Agent usage

**Files:**
- Modify:
  - `crates/dolf-app/src/views.rs`, `chrome.rs` (acción `Usage`), `app.rs`;
  - `main.rs`: flag `--dev-usage-fixture` sólo en depuración;
  - `Cargo.toml`: *feature* `usage-fixture` de `dolf-ui` sólo con `cfg(debug_assertions)` (vía
    `[target]` o dependencia de desarrollo; elige lo que compile limpio y anótalo);
  - `tests/app.rs`.

**Interfaces:**
- Consumes: Tasks 6-8.
- Produces:
  - Acción `Usage`:
    - abre **la** pestaña Agent usage (como mucho una) o la activa si ya existe;
    - `ChromeState.usage_active` es `true` mientras es la pestaña activa (spec §6.3);
    - pasa por S20.
  - `UsageState { data: UsageData, view: UsageViewState, summary: UsageSummary }`. El resumen
    se recalcula sólo al cambiar el rango o el agente, no en cada *frame*.
  - Datos:
    - `UsageData::default()` (estado vacío) en *release* y en depuración sin el flag;
    - `fixture()` sólo con `--dev-usage-fixture` en depuración (S24).
  - Interacción:
    - clic en el segmentado → rango;
    - clic en un agente → filtrar; otro clic en el mismo → quitar el filtro;
    - *hover* de modelo → *tooltip*;
    - rueda dentro del panel → `scroll` (paso de 3 líneas de 20 DIP; respeta `wheel_scroll_lines`);
    - Esc o clic en «esc» → cerrar la pestaña.
  - Las teclas de texto se ignoran, como en New session.

- [ ] **Step 1: Tests que fallan**

```rust
// main.rs
#[test] fn fixture_flag_is_debug_only() { /* en debug parse_args acepta --dev-usage-fixture; con cfg(not(debug_assertions)) es "unknown argument" (test con #[cfg]) */ }
// unitarios
#[test] fn usage_icon_opens_one_tab_and_reactivates_it() { /* dos acciones Usage → 1 pestaña Usage y activa */ }
#[test] fn summary_is_recomputed_only_on_filter_change() { /* contador de recalculos: hover no recalcula; cambiar rango sí */ }
// e2e
#[test] fn usage_view_shows_the_empty_state_in_real_runs() { /* launch_with_test_host sin flag; clic en el icono de usage (chrome_click) → título de pestaña "Agent usage"; captura estable distinta de la terminal */ }
#[test] fn usage_view_with_fixture_draws_data() { /* --dev-usage-fixture: captura con píxeles de OUTPUT_BAR (#4c9ffe) dentro del pane */ }
#[test] fn escape_closes_the_usage_tab() { /* abrir usage, post_key Esc → vuelve a 1 pestaña */ }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-app` · Expected: FAIL.
- [ ] **Step 3: Implementar.**
- [ ] **Step 4: Verificar** — Run: `cargo xtask ci` · Expected: exit 0.
- [ ] **Step 5: Revisión visual:** capturas de Agent usage vacía y con *fixture*, a 1280 × 800 y a
  ancho estrecho, guardadas y descritas en el informe.
- [ ] **Step 6: Commit** — `git commit -m "feat(app): Agent usage tab with empty state and dev fixture"`

---

### Task 10: presupuestos, documentación y cierre del 3.4

**Files:**
- Modify: `docs/superpowers/specs/2026-11-25-fase-3-interfaz-design.md` (E7-E11 y §10),
  `docs/architecture/ARCHITECTURE.md` (vistas, `state.toml`, selector de carpeta, rama git,
  S21-S24, decisiones nuevas desde D57 y valores medidos), `README.md`, `docs/roadmap.md`.

- [ ] **Step 1: Medir** — Run: `cargo xtask bench` (≥ 3 ejecuciones, sin mover el ratón sobre la ventana) · Expected: exit 0 y todos los presupuestos en verde. Las vistas no se abren en el bench: la memoria en reposo con una pestaña de terminal no debe subir.
- [ ] **Step 2: Documentar.**
- [ ] **Step 3: Lista de pruebas manuales para el usuario** (en el informe):
  - `+` abre New session;
  - el botón de carpeta abre el selector de Windows;
  - Open terminal abre la shell en esa carpeta;
  - la rama aparece en un repo;
  - el agente elegido se recuerda tras reiniciar;
  - el icono de Agent usage abre la vista, queda resaltado y Esc la cierra;
  - la vista vacía en la app real;
  - con `--dev-usage-fixture` en una compilación de depuración: segmentado, filtro por agente,
    *tooltip* y rueda.
- [ ] **Step 4: Commit** — `git commit -m "docs: record milestone 3.4"`
