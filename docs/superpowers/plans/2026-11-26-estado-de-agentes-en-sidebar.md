# Logo y estado del agente en la barra lateral: plan de implementación

> **Para agentes:** SUB-SKILL OBLIGATORIA: usar superpowers:subagent-driven-development (elegido
> por el usuario). Los pasos usan casillas (`- [ ]`).

**Objetivo:** cuando en una pestaña de terminal corre `claude.exe` o `codex.exe`, la fila de la
barra lateral y el icono de la pestaña muestran el logo de ese agente. La fila muestra además
«Working», con un círculo de carga, mientras trabaja, y «Done» en verde, con un punto verde,
cuando termina.

**Arquitectura:**
- **`dolf-term`** reconoce `OSC 9;4` en `OscGuard` y lo saca como `TerminalEvent::Progress`.
- **`dolf-session`** lo publica como `SessionEvent::Progress`, coalescido.
- **`dolf-platform`** ofrece una instantánea de procesos (Toolhelp32) y el recorrido de
  descendientes con control de PID reutilizado.
- **`dolf-app`**:
  - una máquina de estados pura por pestaña (`AgentTrack`);
  - un hilo trabajador de instantáneas (`dolf-procs`);
  - un planificador de plazos de un solo disparo (`dolf-deadline`) que despierta la UI sólo
    cuando hay un plazo concreto.
- **`dolf-ui`** dibuja logo, superposición y subtítulo.
- **`dolf-render`** deja de pintar como emoji de color los caracteres con presentación de texto
  (`✳`).

**Tecnología:** Rust, `windows-sys` (Toolhelp32, `OpenProcess` con
`PROCESS_QUERY_LIMITED_INFORMATION` y `GetProcessTimes`), Direct2D (sin cambios de API).

**Spec:** [`docs/superpowers/specs/2026-11-26-estado-de-agentes-en-sidebar-design.md`](../specs/2026-11-26-estado-de-agentes-en-sidebar-design.md)

## Restricciones globales

- Rama `main`, sólo local: sin *push* ni tags.
- Commits con `git -c user.email=111476102+AngelPerez10@users.noreply.github.com commit`, sin
  `Co-Authored-By`, `Claude-Session` ni ninguna otra atribución.
- Documentación en español. Código, comentarios, cadenas de UI y commits en inglés. Las cadenas
  de UI son exactamente «Working» y «Done».
- Sin dependencias nuevas. `unsafe` sólo en `dolf-platform` y `dolf-render`, con `// SAFETY:`.
- **Seguridad y privacidad:**
  - de otros procesos sólo se leen nombre de imagen, PID, PID padre y hora de creación;
  - no se lee nunca su línea de comandos, entorno ni memoria;
  - `OpenProcess` sólo con `PROCESS_QUERY_LIMITED_INFORMATION`;
  - los logs nunca llevan nombres de proceso ni de agente, títulos o texto: sólo índices,
    recuentos, códigos de estado `OSC 9;4` (0-4) y tiempos.
- **Reposo:**
  - ningún temporizador periódico ni sondeo;
  - sin agentes, 0 *presents* y 0 CPU en reposo;
  - los plazos existen sólo mientras hay un agente detectado o una instantánea pendiente;
  - el círculo gira sólo si alguna fila visible está «Working» y la ventana no está minimizada.
- **Tests:**
  - sólo `PostMessage`/`SendMessage` a ventanas propias, sin entrada global;
  - ningún test toca el portapapeles real ni el `state.toml` real;
  - nunca se ejecuta el Claude Code ni el Codex reales.
- **Valores (spec):**
  - instantánea como mucho cada **2 s** por sesión, más una final si hubo actividad durante la
    espera;
  - calma de **3 s** sin salida → «Done»;
  - se ignora la salida de los **500 ms** siguientes a una tecla, pegado, cambio de tamaño,
    cambio de foco o activación de la pestaña;
  - `OSC 9;4` con estado **1, 3 o 4** → «Working»; **0 o 2** → «Done»; progreso fuera de
    **0-100** se ignora;
  - el mando de `OSC 9;4` es por ejecución del agente;
  - «Done» se quita al activar la pestaña o con la primera tecla o pegado en esa sesión;
  - verde **`#4ADE80`**; superposición de **8 DIP** en la esquina superior derecha del logo de
    16 DIP; círculo de carga a unos **10 fps**.
- **Agentes:** `claude.exe` → índice de `claude` en `AGENTS`; `codex.exe` → `codex`. Se
  comparan sin distinguir mayúsculas. Ningún otro de momento.

## Foco de revisión

1. **Un agente que arranca o sale dentro de la ventana de 2 s.** El logo aparece o desaparece
   igualmente gracias a la instantánea final, y nunca se queda un logo fantasma. Lo prueba
   `trailing_snapshot_catches_a_quick_exit` (Task 4).
2. **Muchas pestañas con agentes a la vez (8 o más).** Las peticiones del mismo periodo se
   sirven con **una** instantánea del sistema, no una por pestaña. Lo prueba
   `requests_in_one_window_share_one_snapshot` (Task 4).
3. **Pestaña cerrada con una instantánea en curso, o PID de la shell reutilizado.** El resultado
   se descarta: no aparece un logo en otra pestaña ni hay pánico. Lo prueban
   `result_for_a_closed_tab_is_dropped` (Task 5) y `reused_pid_is_not_a_descendant` (Task 2).
4. **Ventana minimizada o pestaña fuera de la vista con un agente trabajando.** No hay fotogramas
   de animación. Lo prueba `spinner_frames_stop_when_minimized_or_nothing_works` (Task 4).
5. **Escribir en el prompt del agente, pegar o redimensionar** no enciende «Working» ni apaga
   «Done» por error. Lo prueba `echo_after_input_is_not_activity` (Task 4).

---

### Task 1: `OSC 9;4` de punta a punta, con prueba de ConPTY

**Files:**
- Modify:
  - `crates/dolf-term/src/osc_guard.rs`: reconocer el OSC;
  - `crates/dolf-term/src/terminal.rs`: `TerminalEvent::Progress` y su coalescencia en
    `take_events`;
  - `crates/dolf-session/src/event.rs` y `threads.rs`: `SessionEvent::Progress` y la ranura
    coalescida, como la del portapapeles;
  - `crates/dolf-session/tests/…`: el e2e a través de ConPTY.

**Interfaces:**
- Produces:
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum Progress { Clear, Normal(u8), Error(u8), Indeterminate, Warning(u8) }`
    en `dolf-term`, reexportado.
  - `TerminalEvent::Progress(Progress)`:
    - por lote sólo cuenta el último;
    - `ESC ] 9 ; 4 ; st [; pr] (BEL | ESC \)`, con `st` de 0 a 4;
    - `pr` opcional, de 0 a 100 (si falta, 0);
    - cualquier otra forma (estado > 4, `pr` > 100, no numérico, más de 2 campos tras el `4`) se
      descarta sin evento;
    - el OSC nunca llega al *parser* de alacritty.
  - `SessionEvent::Progress(SessionId, Progress)`:
    - coalescido con una ranura `Mutex<Option<Progress>>` y un `emit_once`, como el
      portapapeles: una ráfaga de 1000 OSC produce como mucho un evento pendiente con el último
      valor;
    - `Session::take_progress(&self) -> Option<Progress>`.

- [ ] **Step 1: Tests que fallan**

```rust
// dolf-term
#[test] fn osc_9_4_states_are_parsed() { /* "\x1b]9;4;1;50\x07" → Normal(50); ";3\x07" → Indeterminate; ";0\x07" → Clear; ";2;10\x1b\\" → Error(10); ";4;100\x07" → Warning(100) */ }
#[test] fn invalid_osc_9_4_is_dropped() { /* ";5;1", ";1;101", ";1;x", ";1;2;3", "9;5;1" → ningún Progress y la pantalla no cambia */ }
#[test] fn last_progress_of_a_batch_wins() { /* ;1;10 ;1;20 ;0 en un advance → un solo Progress(Clear) */ }
#[test] fn osc_9_4_split_across_reads_is_parsed() { /* el OSC partido en 3 advance → Normal(50) */ }
// dolf-session (unidad)
#[test] fn progress_flood_coalesces_to_one_event() { /* 1000 OSC seguidos → como mucho 1 SessionEvent::Progress pendiente; take_progress() == el último */ }
// dolf-session (e2e, ConPTY real)
#[test] fn osc_9_4_crosses_conpty() { /* powershell -NoProfile -Command escribe ESC]9;4;3BEL → llega SessionEvent::Progress(Indeterminate) en <= 5 s. Si ConPTY lo descarta, el test se marca #[ignore] con el motivo y el informe lo dice (ver Step 5) */ }
```

- [ ] **Step 2: Ver que fallan.** Run: `cargo test -p dolf-term osc_9` y
  `cargo test -p dolf-session progress`. Expected: no compila.
- [ ] **Step 3: Implementar.** Además, un `tracing::debug!(state = n, "progress osc")`. Sólo el
  número de estado, para la comprobación con Claude Code real.
- [ ] **Step 4: Verificar.** Run: `cargo xtask ci`. Expected: exit 0.
  - Si sólo falla `win32_mode_typing_reaches_the_shell` (Bloq Mayús del usuario activado,
    conocido), se repite una vez y se anota.
- [ ] **Step 5: Resultado de la prueba de ConPTY en el informe**, «pasa» o «ConPTY lo
  descarta». Es una decisión para las tasks 4 y 5: si lo descarta, el estado sólo usa la salida.
- [ ] **Step 6: Commit:** `feat(term): parse OSC 9;4 progress and publish it per session`

### Task 2: `dolf-platform` — instantánea de procesos y descendientes

**Files:**
- Create: `crates/dolf-platform/src/process.rs`.
- Modify: `src/lib.rs`, `Cargo.toml` (features de `windows-sys` que falten).

**Interfaces:**
- Produces:
  - `#[derive(Debug, Clone, PartialEq, Eq)] pub struct ProcessEntry { pub pid: u32, pub parent_pid: u32, pub exe: String }`:
    - `exe` es sólo el nombre de archivo;
    - **su `Debug` no imprime `exe`** (privacidad de logs).
  - `pub fn snapshot_processes() -> Result<Vec<ProcessEntry>, PlatformError>`: Toolhelp32, con
    el patrón de `dolf-uiprobe::child_processes`.
  - `pub fn process_creation_time(pid: u32) -> Option<u64>`: `OpenProcess` con
    `PROCESS_QUERY_LIMITED_INFORMATION` y `GetProcessTimes`; FILETIME en u64; `None` si no se
    puede abrir.
  - `pub fn find_descendant<F: Fn(u32) -> Option<u64>>(entries: &[ProcessEntry], root_pid: u32, created: F, matches: impl Fn(&str) -> Option<usize>) -> Option<usize>`.
    Algoritmo:
    - BFS desde `root_pid` por `parent_pid`;
    - un hijo cuenta sólo si `created(hijo) >= created(padre)`, con los dos `Some`;
    - si no, la rama se corta: es un PID reutilizado;
    - devuelve el `matches` del descendiente más cercano, por nivel BFS y, dentro del nivel, en
      el orden de `entries`;
    - límite de 4096 nodos visitados;
    - un ciclo de PIDs no cuelga.

- [ ] **Step 1: Tests que fallan** (puros, con datos sintéticos)

```rust
#[test] fn finds_the_nearest_matching_descendant() { /* shell 10 → node 11 → claude 12 → codex 13; matches claude=0, codex=1 → Some(0) */ }
#[test] fn reused_pid_is_not_a_descendant() { /* 12 tiene parent_pid 10 pero created(12) < created(10) → None */ }
#[test] fn cycles_and_huge_trees_terminate() { /* 1→2→1; 10 000 entradas en cadena → termina; visita como mucho 4096 */ }
#[test] fn missing_creation_time_cuts_the_branch() { /* created(11) = None → no se mira debajo */ }
#[test] fn debug_hides_exe_names() { /* format!("{:?}", entry) no contiene "claude.exe" */ }
#[test] fn real_snapshot_contains_this_process() { /* snapshot_processes() contiene std::process::id(); process_creation_time(own pid) es Some */ }
```

- [ ] **Step 2: Ver que fallan.** Run: `cargo test -p dolf-platform process`. Expected: no compila.
- [ ] **Step 3: Implementar.**
- [ ] **Step 4: Verificar.** Run: `cargo xtask ci`. Expected: exit 0 (misma nota del Bloq Mayús).
- [ ] **Step 5: Commit:** `feat(platform): process snapshot and descendant lookup`

### Task 3: `dolf-ui` y `dolf-render` — dibujo de logo, estado y subtítulo; `✳` como texto

**Files:**
- Modify:
  - `crates/dolf-ui/src/chrome/sidebar.rs`: `SessionRow` y `draw_row`;
  - `crates/dolf-ui/src/chrome/theme.rs`: `DONE_GREEN = Color(0x4ade80)`;
  - `crates/dolf-render/src/ui/canvas.rs`: regla del color.

**Interfaces:**
- Produces:
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum RowStatus { None, Working { phase: u8 /* 0..8 */ }, Done }`.
  - `SessionRow` gana `status: RowStatus`. `logo` ya existe: el llamador pasa el logo del agente.
- **Dibujo** (`draw_row`, la fila sigue de 44 DIP):
  - **Sin estado:** el título va centrado, como hoy.
  - **Con estado:**
    - el título sube a la mitad superior (y + 6, alto 18);
    - el subtítulo `Small` va debajo (y + 22, alto 16), en la misma columna que el título;
    - «Working» en `TEXT_SECONDARY`, «Done» en `DONE_GREEN`.
  - **Superposición:** un cuadrado de 8 DIP con la esquina superior derecha en la del logo,
    desplazado +3/−3 DIP.
  - **Working:** 8 puntos de 1,5 DIP en círculo. El punto `phase` va en `TEXT`, el anterior en
    `TEXT_SECONDARY` y los demás en `DISABLED` (`Canvas` no tiene alfa).
  - **Done:** círculo `DONE_GREEN` de 7 DIP con `fill_round_rect` de radio 3,5, sobre un anillo
    de 1 DIP del color de fondo de la fila, para despegarlo del logo.
- **`dolf-render`, color en `Canvas::text`:** `D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT` sólo si
  la cadena contiene un carácter ≥ U+1F000 o un U+FE0F. Así `✳`, `◑` o `✔` se dibujan en el
  color del texto, y 😀 sigue en color.

- [ ] **Step 1: Tests que fallan**

```rust
// dolf-ui (grabador)
#[test] fn agent_row_draws_its_logo() { /* logo: LogoId::Claude → op Logo(Claude) en el rect del logo */ }
#[test] fn working_row_has_subtitle_and_spinner() { /* status Working{phase:2} → texto "Working" en TEXT_SECONDARY; 8 fills en la zona de superposición, el 3.º en TEXT */ }
#[test] fn done_row_is_green() { /* status Done → texto "Done" en Color(0x4ade80) y un fill_round_rect de ese color */ }
#[test] fn plain_row_is_unchanged() { /* status None → ningún "Working"/"Done", título centrado como antes */ }
#[test] fn subtitle_never_overlaps_the_age() { /* título largo + Done: el rect del subtítulo y el del título acaban antes del texto de la edad */ }
// dolf-render (WARP)
#[test] fn text_presentation_chars_use_the_text_colour() { /* "✳ Claude Code" en blanco sobre negro: ningún píxel con verde > rojo + 40 (no es emoji de color) */ }
#[test] fn emoji_presentation_still_draws_in_colour() { /* "😀" sigue teniendo píxeles de color (canales distintos) */ }
```

- [ ] **Step 2: Ver que fallan.** Run: `cargo test -p dolf-ui sidebar` y
  `cargo test -p dolf-render text_presentation`. Expected: FAIL.
- [ ] **Step 3: Implementar.** `dolf-app` pasa `status: RowStatus::None` hasta la Task 5.
- [ ] **Step 4: Verificar.** Run: `cargo xtask ci`. Expected: exit 0. Ningún golden antiguo
  cambia; si alguno lo hace, se explica.
- [ ] **Step 5: Commit:** `feat(ui): agent logo, Working/Done status and text-style symbols in session rows`

### Task 4: `dolf-app` — máquina de estados, trabajador de procesos y plazos

**Files:**
- Create:
  - `crates/dolf-app/src/agents.rs`: `AgentTrack`, tabla de nombres, `Activity`;
  - `crates/dolf-app/src/deadline.rs`: planificador de un solo disparo;
  - `crates/dolf-app/src/procs.rs`: trabajador `dolf-procs`.

**Interfaces:**
- Consumes: `Progress` (Task 1); `snapshot_processes`, `process_creation_time` y
  `find_descendant` (Task 2); `RowStatus` (Task 3).
- **Produces, en `agents.rs`:**
  - `pub(crate) fn agent_of_exe(exe: &str) -> Option<usize>`: el índice en `AGENTS`, para
    `claude.exe` y `codex.exe`, sin distinguir mayúsculas.
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub(crate) enum Activity { Idle, Working, Done }`.
  - `pub(crate) struct AgentTrack`. Métodos, todos con `now: Instant` explícito:
    - `on_output(now)`;
    - `on_user_input(now)` (tecla, pegado, cambio de tamaño, foco);
    - `on_activate(now)`;
    - `on_progress(p: Progress, now)`;
    - `on_agent(agent: Option<usize>, now)`;
    - `deadline(&self) -> Option<Instant>`;
    - `on_deadline(now)`;
    - `agent(&self) -> Option<usize>`;
    - `activity(&self) -> Activity`.
  - **Reglas** (spec, sección «Decisiones» y su ampliación):
    - sin agente → siempre `Idle`;
    - la salida dentro de 500 ms tras una entrada del usuario no cuenta;
    - sin el mando de `OSC 9;4`: la salida pasa a `Working`, y 3 s de calma pasan a `Done`;
    - con el mando, sólo `OSC 9;4` decide, y el mando se reinicia con cada `on_agent` que cambia
      de agente o lo quita;
    - `Done` pasa a `Idle` con `on_activate` o con `on_user_input` por tecla o pegado.
      Para distinguirlo, `on_user_input(now, kind: InputKind)` con
      `InputKind { Key, Paste, Resize, Focus }`; sólo `Key` y `Paste` apagan `Done`.
- **Produces, en `deadline.rs`:**
  - `pub(crate) struct Deadlines`, con un hilo `dolf-deadline` bloqueado en un canal;
  - `set(at: Option<Instant>)` reprograma el próximo despertar; al vencer, llama a
    `Waker::wake()` una vez;
  - sin plazo, el hilo duerme en `recv()` sin *timeout*.
- **Produces, en `procs.rs`:**
  - `pub(crate) struct ProcWorker` (hilo `dolf-procs`);
  - `request(tab: TabId, shell_pid: u32, now)`;
  - el trabajador agrupa las peticiones: como mucho una instantánea del sistema cada 2 s para
    todas, y una final si llegaron peticiones durante la espera;
  - entrega `Vec<(TabId, Option<usize>)>` por `Shared` y despierta la UI;
  - la lógica de agrupación es una función pura testeable,
    `fn schedule(pending, last_snapshot, now) -> Option<Instant>`.
- **Animación:** `pub(crate) fn spinner_due(any_working_visible: bool, minimized: bool, last: Instant, now: Instant) -> Option<Instant>`,
  con un fotograma cada 100 ms y fase `(fotogramas % 8)`.

- [ ] **Step 1: Tests que fallan** (puros, con `Instant` sintéticos)

```rust
#[test] fn output_then_calm_is_working_then_done() { /* agente Some; on_output(t0) → Working; on_deadline(t0+3s) → Done */ }
#[test] fn echo_after_input_is_not_activity() { /* Done; on_user_input(t, Resize); on_output(t+200ms) → sigue Done; on_output(t+600ms) → Working */ }
#[test] fn key_or_activation_clears_done() { /* Done; on_user_input(Key) → Idle; otro Done; on_activate → Idle; Resize no lo quita */ }
#[test] fn osc_latch_overrides_output_until_the_agent_changes() { /* on_progress(Indeterminate) → Working; 10 s de calma con salida → sigue lo que diga OSC; on_progress(Clear) → Done; on_agent(None) → Idle; nuevo agente sin OSC → la salida vuelve a mandar */ }
#[test] fn error_state_counts_as_done() { /* Progress::Error(_) → Done */ }
#[test] fn no_agent_means_idle_whatever_happens() { /* sin agente: salida y OSC → Idle */ }
#[test] fn agent_names_match_case_insensitively() { /* "CLAUDE.EXE" → claude; "codex.exe" → codex; "node.exe" → None */ }
#[test] fn requests_in_one_window_share_one_snapshot() { /* 8 peticiones en 1 s → schedule da una única instantánea */ }
#[test] fn trailing_snapshot_catches_a_quick_exit() { /* petición en t, instantánea en t; petición en t+0.5 s → próxima en t+2 s */ }
#[test] fn spinner_frames_stop_when_minimized_or_nothing_works() { /* spinner_due(false, _, ..) == None; (true, true, ..) == None; (true, false, last, last+50ms) == Some(last+100ms) */ }
#[test] fn deadline_thread_wakes_once_per_deadline() { /* set(Some(now+50ms)) → un wake en ~50 ms; set(None) → ningún wake en 300 ms */ }
```

- [ ] **Step 2: Ver que fallan.** Run: `cargo test -p dolf-app --lib agents deadline procs`.
  Expected: no compila.
- [ ] **Step 3: Implementar.** Todavía no se conecta a la app (Task 5). Se usa
  `#[cfg_attr(not(test), allow(dead_code))]` hasta entonces, con un comentario.
- [ ] **Step 4: Verificar.** Run: `cargo xtask ci`. Expected: exit 0 (nota del Bloq Mayús).
- [ ] **Step 5: Commit:** `feat(app): agent status machine, process worker and one-shot deadlines`

### Task 5: `dolf-app` — conexión, e2e con agente simulado, bench y documentación

**Files:**
- Modify:
  - `crates/dolf-app/src/app.rs`: eventos `Output`/`Progress`, plazos, animación;
  - `tabs.rs`: un `AgentTrack` en cada pestaña de terminal; `on_activate` en `enter_active`;
  - `input.rs`: `on_user_input` en teclas, pegado, cambio de tamaño y foco;
  - `chrome.rs`: `session_rows` y `chrome_state` con el logo del agente y el `RowStatus`;
  - `main.rs`: crea `ProcWorker` y `Deadlines`;
  - `tests/app.rs`;
  - `docs/architecture/ARCHITECTURE.md`: §4.x, D68+ y S25 si hace falta;
  - `docs/roadmap.md`.
- Create: `crates/dolf-app/examples/fake_agent.rs`, un agente simulado sólo para tests.

**Interfaces:**
- Consumes: Tasks 1-4.
- **Conexión:**
  - cada evento `Output`/`TitleChanged` de una pestaña de terminal → `track.on_output` y
    `procs.request(tab, session.pid(), now)`;
  - `Progress` → `track.on_progress`;
  - resultados de `ProcWorker` → `track.on_agent` sólo si la pestaña existe todavía y su
    sesión sigue siendo la misma;
  - después de cada cambio, `Deadlines::set` con el mínimo de los plazos de todas las
    pestañas y de `spinner_due`;
  - al vencer el plazo, `on_deadline` y redibujado del chrome sólo si algo cambió;
  - fila: `logo` = logo del agente o `LogoId::Terminal`; `status` según la `Activity` y la fase
    del círculo;
  - pestaña: el mismo logo, sin estado.
- **`fake_agent`:**
  - un ejemplo de Cargo que se compila con `cargo test`;
  - el test lo copia a una carpeta temporal como `claude.exe` y lo lanza dentro de la sesión
    con un comando escrito en la shell del test (sólo `PostMessage` a la ventana propia);
  - según sus argumentos imprime `ESC]9;4;3BEL`, espera, imprime `ESC]9;4;0BEL` y sigue vivo N
    segundos, o imprime texto sin OSC y se calla;
  - nunca lee nada del sistema.

- [ ] **Step 1: Tests que fallan**

```rust
// e2e (tests/app.rs, launch_with_test_host; leer el estado con un comando de prueba de depuración nuevo
// "DolfTerm.TestCommand" wParam 5 = volcar en <test-host-dir>/rows.txt una línea por fila "tab=<i> logo=<idx|terminal> status=<idle|working|done>")
#[test] fn fake_claude_with_osc_shows_working_then_done() { /* lanzar fake claude.exe (OSC 3, 2 s, OSC 0, vivo 10 s) → rows: logo=claude working; luego done */ }
#[test] fn fake_claude_without_osc_uses_output_activity() { /* imprime texto 1 s, calla → working y, a los ~3 s, done */ }
#[test] fn agent_exit_restores_the_terminal_logo() { /* el fake sale → en <= 5 s logo=terminal status=idle */ }
#[test] fn activating_the_tab_clears_done() { /* done en la pestaña 2 (inactiva); activar la 2 → idle */ }
#[test] fn result_for_a_closed_tab_is_dropped() { /* cerrar la pestaña con petición en curso → sin pánico; las demás filas sin cambio */ }
#[test] fn idle_app_without_agents_schedules_nothing() { /* unidad: sin agentes, el mínimo de plazos es None */ }
```

- [ ] **Step 2: Ver que fallan.** Run: `cargo test -p dolf-app`. Expected: FAIL.
- [ ] **Step 3: Implementar.** El comando de prueba 5 sigue las reglas del gancho existente:
  sólo en depuración y sólo con `--test-host-dir`.
- [ ] **Step 4: Verificar.**
  - `cargo xtask ci` → exit 0, con la nota del Bloq Mayús.
  - `cargo xtask bench` dos veces → presupuestos en verde, 0 *presents* y 0 CPU en reposo.
- [ ] **Step 5: Captura.** `capture_client` de la barra lateral con el agente simulado en
  «Working» y en «Done», guardada en el informe y descrita.
- [ ] **Step 6: Documentar.**
  - ARCHITECTURE: detección por árbol de procesos (adelantada de la fase 4), `OSC 9;4`, los hilos
    `dolf-procs` y `dolf-deadline`, y las decisiones D68+;
  - roadmap: una línea;
  - en el informe, lista de pruebas manuales para el usuario con Claude Code real:
    - «Working» mientras responde;
    - «Done» al terminar;
    - «Done» se quita al entrar;
    - el logo desaparece al salir con `/exit`;
    - con `DOLFTERM_LOG=debug`, ver si llegan líneas `progress osc` (sólo el código).
- [ ] **Step 7: Commits:** `feat(app): show the running agent and its Working/Done status in the sidebar`
  y `docs: record agent status in the sidebar`.
