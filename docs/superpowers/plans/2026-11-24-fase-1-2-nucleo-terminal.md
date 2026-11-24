# DolfTerm Fases 1-2 (Base técnica + Núcleo del terminal) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Un núcleo de terminal headless, probado y medido: sesiones ConPTY con emulación VT completa para cmd, PowerShell 5.1/7, Git Bash y WSL, con multisesión, scrollback, búsqueda, selección, codificación de teclado/pegado segura y benchmarks contra presupuestos.

**Architecture:** Workspace Cargo con crates de responsabilidad única. `dolf-platform` y `dolf-conpty` concentran todo el `unsafe` (FFI Win32); `dolf-term` encapsula `alacritty_terminal` tras una API propia sin dependencias de Windows; `dolf-session` une ambos con tres hilos por sesión (reader/control/waiter) y eventos coalescidos. Sin runtime async.

**Tech Stack:** Rust 1.100.0 (edición 2024, MSVC), `alacritty_terminal` 0.26, `windows-sys` 0.61, `winreg` 0.56, `thiserror` 2, `tracing` 0.1, `serde` + `toml` 1, `criterion` 0.8, `proptest` 1, `tempfile`, `anyhow` (sólo binarios), `cargo-deny`.

**Spec:** `docs/architecture/ARCHITECTURE.md` (leerla entera antes de empezar; los § citados abajo remiten a ella). Roadmap: `docs/roadmap.md`.

## Global Constraints

- SO: **sólo Windows 11 22H2+** (`MIN_WINDOWS_BUILD = 22_621`); Windows 10 no se soporta. Target `x86_64-pc-windows-msvc`.
- Toolchain fijado: `rust-toolchain.toml` → `channel = "1.100.0"`; `edition = "2024"` en todos los crates.
- Código, identificadores, comentarios y mensajes de commit en **inglés**; documentación en español.
- `unsafe` sólo en `dolf-platform` y `dolf-conpty`; cada bloque con `// SAFETY:`. El resto del workspace lo tiene en `deny`.
- Prohibido `unwrap()` fuera de tests (`clippy::unwrap_used = "deny"`, `allow-unwrap-in-tests = true`).
- Errores: `thiserror` en librerías, `anyhow` sólo en `tools/*` y `xtask`.
- Licencias de dependencias sólo permisivas; `cargo deny check` en verde. Ninguna dependencia nueva sin añadirla a esta lista o justificarla en el informe de la tarea.
- Logs: nunca contenido del terminal, bytes de entrada, valores de entorno, portapapeles ni argumentos (§4.5).
- Cero trabajo en reposo: ningún hilo despierta sin datos, entrada o un plazo concreto (§1.3).
- `cargo xtask ci` en verde antes de cada commit. Commits convencionales.
- Tests que requieren Git Bash, PowerShell 7, WSL, git o python: si la herramienta no está, `eprintln!("SKIP: <motivo>")` y `return` (nunca pasar o fallar en falso).
- Ningún test depende de red ni de archivos fuera de directorios temporales.

## Review Focus

1. **Cerrar una sesión cuyo hijo ignora el cierre o inunda la salida** → `Session::close` vuelve en ≤ 5 s y no quedan procesos ni handles. Tests: Task 8 `close_console_completes_while_child_floods`, Task 14 `close_is_bounded_for_unresponsive_child`.
2. **DolfTerm lanzado con stdio redirigido** (scripts, `cargo test`, accesos directos con redirección) → la salida del hijo sigue pasando por ConPTY. Test: Task 7 `child_output_goes_through_pty_when_parent_stdio_redirected`.
3. **Inundación de salida** (`type` de un archivo enorme, bucle infinito de `echo`) → el canal de eventos no crece; como mucho un `Output` pendiente por sesión. Test: Task 14 `output_wakeups_are_coalesced_under_flood`.
4. **Secuencias hostiles** (OSC gigante sin terminar, lectura de portapapeles por OSC 52, ráfagas de consultas DA) → memoria acotada, sin respuestas de portapapeles, respuestas ≤ 4 KiB por bloque. Tests: Task 10.
5. **Pegado que intenta escapar del bracketed paste** (`\e[201~` dentro del texto pegado) → el texto llega como texto, nunca como comando. Test: Task 12 `paste_cannot_terminate_bracketed_paste_early`.

---

## File Structure

```
Cargo.toml                      workspace: members, deps, lints, profiles
rust-toolchain.toml  rustfmt.toml  clippy.toml  deny.toml  .gitignore  .gitattributes
.cargo/config.toml              alias xtask + rustflags de hardening
benches/budgets.toml            presupuestos (§6)
crates/dolf-platform/src/
  lib.rs                        re-exports, PlatformError
  harden.rs                     harden_process()
  paths.rs                      config_file(), log_dir()
  system.rs                     SystemView, Hive, RealSystem, (cfg(test)) FakeSystem
  command.rs                    quote_arg, build_command_line, resolve_executable
  shells.rs                     ShellKind, ShellProfile, discover_shells, default_shell
  metrics.rs                    ProcessMetrics, current_process_metrics
crates/dolf-conpty/src/
  lib.rs                        re-exports, PtyError
  size.rs                       PtySize
  env.rs                        build_environment_block
  pty.rs                        Pty, SpawnRequest, PtyReader, PtyWriter
  process.rs                    ProcessHandle
crates/dolf-conpty/tests/       spawn.rs, lifecycle.rs
crates/dolf-term/src/
  lib.rs                        re-exports
  terminal.rs                   Terminal, GridSize, TerminalConfig, ClipboardPolicy, TerminalEvent, CursorPos
  listener.rs                   EventProxy/Outbox (puente alacritty → TerminalEvent)
  osc_guard.rs                  OscGuard, MAX_OSC_BYTES
  sanitize.rs                   sanitize_title
  input.rs                      Key, Modifiers, KeyEvent, InputModes, encode_key
  paste.rs                      encode_paste
  history.rs                    Scroll, GridPoint, TextRange, SearchDirection, SelectionKind, SearchError
crates/dolf-term/tests/         vt_fixtures.rs, fixtures/*.vt|*.screen, hostile.rs, history.rs, input.rs, paste.rs
crates/dolf-term/benches/       parse.rs
crates/dolf-session/src/
  lib.rs  session.rs  manager.rs  threads.rs (reader/control/waiter bodies)  event.rs
crates/dolf-session/tests/      common/mod.rs, session.rs, manager.rs, compat.rs
crates/dolf-config/src/lib.rs   Config, ClipboardSetting, ConfigError, load_or_default
crates/dolf-diag/src/lib.rs     init, LogGuard, install_panic_hook
tools/dolf-probe/src/main.rs
tools/dolf-bench/src/main.rs (+ spawn.rs, throughput.rs, memory.rs, idle.rs, leak.rs)
xtask/src/main.rs  xtask/src/budgets.rs
```

---

## FASE 1 — Base técnica

### Task 1: Workspace, toolchain, lints, cargo-deny y `cargo xtask ci`

**Files:**
- Create: `Cargo.toml`, `rust-toolchain.toml`, `rustfmt.toml`, `clippy.toml`, `deny.toml`, `.cargo/config.toml`, `.gitignore`, `.gitattributes`
- Create: `crates/{dolf-platform,dolf-conpty,dolf-term,dolf-session,dolf-config,dolf-diag}/{Cargo.toml,src/lib.rs}`, `tools/{dolf-probe,dolf-bench}/{Cargo.toml,src/main.rs}`, `xtask/{Cargo.toml,src/main.rs}`

**Interfaces:**
- Produces: comando `cargo xtask ci` (fmt → clippy → test → deny; se detiene en el primer fallo y sale con código ≠ 0). Todos los crates heredan `[lints] workspace = true`.

- [ ] **Step 1: Inicializar git y herramientas**

```bash
git init -b main
cargo install cargo-deny --locked
```
Expected: repo creado; `cargo deny --version` imprime versión.

- [ ] **Step 2: Escribir la configuración del workspace**

`Cargo.toml` (valores fijados por la spec; las versiones exactas de dependencias las fija `Cargo.lock`):

```toml
[workspace]
resolver = "3"
members = ["crates/*", "tools/*", "xtask"]

[workspace.package]
version = "0.1.0"
edition = "2024"
rust-version = "1.100"
publish = false
license = "UNLICENSED"

[workspace.dependencies]
alacritty_terminal = "0.26"
windows-sys = "0.61"
winreg = "0.56"
thiserror = "2"
tracing = "0.1"
tracing-subscriber = { version = "0.3", features = ["env-filter", "fmt"] }
tracing-appender = "0.2"
serde = { version = "1", features = ["derive"] }
serde_json = "1"
toml = "1"
anyhow = "1"
criterion = "0.8"
proptest = "1"
tempfile = "3"

[workspace.lints.rust]
unsafe_code = "deny"
unsafe_op_in_unsafe_fn = "deny"
missing_debug_implementations = "warn"
unreachable_pub = "warn"
rust_2018_idioms = { level = "warn", priority = -1 }

[workspace.lints.clippy]
all = { level = "warn", priority = -1 }
pedantic = { level = "warn", priority = -1 }
undocumented_unsafe_blocks = "deny"
unwrap_used = "deny"
expect_used = "warn"
dbg_macro = "deny"
todo = "deny"
module_name_repetitions = "allow"
missing_panics_doc = "allow"

[profile.release]
opt-level = 3
lto = "fat"
codegen-units = 1
panic = "unwind"
debug = "line-tables-only"

[profile.bench]
inherits = "release"
debug = true
```

`.cargo/config.toml`:

```toml
[alias]
xtask = "run --quiet --package xtask --"

[target.x86_64-pc-windows-msvc]
rustflags = [
  "-Ccontrol-flow-guard",
  "-Ctarget-feature=+crt-static",
  "-Clink-arg=/CETCOMPAT",
  "-Clink-arg=/DEPENDENTLOADFLAG:0x800",
]
```

`rust-toolchain.toml`: `channel = "1.100.0"`, `components = ["rustfmt", "clippy"]`, `targets = ["x86_64-pc-windows-msvc"]`.
`rustfmt.toml`: `edition = "2024"`, `max_width = 100`, `newline_style = "Unix"`.
`clippy.toml`: `allow-unwrap-in-tests = true`, `allow-expect-in-tests = true`.
`.gitattributes`: `* text=auto eol=lf`, `*.vt binary`, `*.screen -text`.
`.gitignore`: `/target`.

`deny.toml`: `[licenses] allow = ["MIT", "Apache-2.0", "Apache-2.0 WITH LLVM-exception", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib", "Unicode-3.0", "MPL-2.0"]`, `confidence-threshold = 0.9`, `[licenses.private] ignore = true`; `[advisories] yanked = "deny"`; `[bans] multiple-versions = "warn"`, `wildcards = "deny"`; `[sources] unknown-registry = "deny"`, `unknown-git = "deny"`.

- [ ] **Step 3: Crear los crates vacíos**

Cada `Cargo.toml` usa `version.workspace = true`, `edition.workspace = true`, etc., y `[lints] workspace = true`. Cada `lib.rs` lleva sólo `//!` con la responsabilidad de §3.1. `dolf-platform/src/lib.rs` y `dolf-conpty/src/lib.rs` empiezan con `#![allow(unsafe_code)]` y un comentario que remite a §9. Los `main.rs` de `tools/*` imprimen `"not implemented"` y salen con 2.

- [ ] **Step 4: Implementar `xtask` con el subcomando `ci`**

`xtask/src/main.rs`: `fn main() -> anyhow::Result<()>`; subcomando `ci` ejecuta en orden, con `std::process::Command` y heredando stdio:
`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `cargo deny check`. Imprime `==> <comando>` antes de cada uno y aborta con error en el primer código ≠ 0. Subcomando desconocido o ausente → mensaje de uso y código 2.

- [ ] **Step 5: Verificar**

Run: `cargo xtask ci`
Expected: los cuatro pasos en verde (`cargo deny` puede advertir sobre versiones duplicadas; no es error).

- [ ] **Step 6: Commit**

```bash
git add -A
git commit -m "chore: scaffold workspace with lints, hardening flags and xtask ci"
```

---

### Task 2: `dolf-config` — esquema, carga y validación

**Files:**
- Modify: `crates/dolf-config/Cargo.toml` (deps: `serde`, `toml`, `thiserror`; dev: `tempfile`)
- Modify: `crates/dolf-config/src/lib.rs`
- Test: `crates/dolf-config/src/lib.rs` (módulo `tests`)

**Interfaces:**
- Produces:
  - `pub const DEFAULT_SCROLLBACK: u32 = 10_000; pub const MAX_SCROLLBACK: u32 = 100_000; pub const MAX_CONFIG_BYTES: u64 = 1_048_576;`
  - `#[derive(Debug, Clone, PartialEq, Eq, Deserialize)] #[serde(deny_unknown_fields, default)] pub struct Config { pub scrollback_lines: u32, pub clipboard: ClipboardSetting, pub default_shell: Option<String> }` con `Default` (10 000, `CopyOnly`, `None`).
  - `#[serde(rename_all = "kebab-case")] pub enum ClipboardSetting { Disabled, CopyOnly }` (TOML: `"disabled"`, `"copy-only"`).
  - `impl Config { pub fn from_toml_str(s: &str) -> Result<Config, ConfigError>; pub fn load(path: &Path) -> Result<Config, ConfigError> }`
  - `pub fn load_or_default(path: &Path) -> (Config, Option<ConfigError>)` — archivo inexistente ⇒ `(default, None)`; cualquier otro error ⇒ `(default, Some(err))`.
  - `#[derive(Debug, thiserror::Error)] pub enum ConfigError { Io { path: PathBuf, source: io::Error }, TooLarge { path: PathBuf, size: u64 }, Parse(#[from] toml::de::Error), Invalid(String) }`

- [ ] **Step 1: Escribir los tests que fallan**

```rust
#[test] fn empty_document_yields_defaults() {
    assert_eq!(Config::from_toml_str("").unwrap(), Config::default());
}
#[test] fn parses_all_fields() {
    let c = Config::from_toml_str("scrollback_lines = 500\nclipboard = \"disabled\"\ndefault_shell = \"Git Bash\"").unwrap();
    assert_eq!(c.scrollback_lines, 500);
    assert_eq!(c.clipboard, ClipboardSetting::Disabled);
    assert_eq!(c.default_shell.as_deref(), Some("Git Bash"));
}
#[test] fn scrollback_zero_is_allowed() { assert_eq!(Config::from_toml_str("scrollback_lines = 0").unwrap().scrollback_lines, 0); }
#[test] fn scrollback_above_max_is_invalid() {
    assert!(matches!(Config::from_toml_str("scrollback_lines = 100001"), Err(ConfigError::Invalid(_))));
}
#[test] fn unknown_field_is_rejected() { assert!(matches!(Config::from_toml_str("colour = 1"), Err(ConfigError::Parse(_)))); }
#[test] fn unknown_clipboard_mode_is_rejected() {
    assert!(matches!(Config::from_toml_str("clipboard = \"copy-and-paste\""), Err(ConfigError::Parse(_))));
}
#[test] fn empty_default_shell_is_invalid() {
    assert!(matches!(Config::from_toml_str("default_shell = \"  \""), Err(ConfigError::Invalid(_))));
}
#[test] fn oversized_file_is_rejected_without_reading_it_all() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("config.toml");
    std::fs::write(&p, vec![b'#'; 1_048_577]).unwrap();
    assert!(matches!(Config::load(&p), Err(ConfigError::TooLarge { size: 1_048_577, .. })));
}
#[test] fn missing_file_gives_defaults_without_error() {
    let dir = tempfile::tempdir().unwrap();
    let (c, err) = load_or_default(&dir.path().join("nope.toml"));
    assert_eq!(c, Config::default()); assert!(err.is_none());
}
#[test] fn broken_file_gives_defaults_and_error() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("config.toml");
    std::fs::write(&p, "scrollback_lines = \"many\"").unwrap();
    let (c, err) = load_or_default(&p);
    assert_eq!(c, Config::default()); assert!(matches!(err, Some(ConfigError::Parse(_))));
}
```

- [ ] **Step 2: Verificar que fallan**

Run: `cargo test -p dolf-config`
Expected: FAIL (errores de compilación: `Config` no definido).

- [ ] **Step 3: Implementar**

`load` comprueba el tamaño con `fs::metadata` antes de leer. `from_toml_str` deserializa y luego valida (`validate(&self) -> Result<(), ConfigError>`).

- [ ] **Step 4: Verificar que pasan**

Run: `cargo test -p dolf-config`
Expected: PASS (10 tests).

- [ ] **Step 5: Commit** — `git commit -m "feat(config): add validated TOML configuration with safe defaults"` (tras `cargo xtask ci`).

---

### Task 3: Hardening de proceso, rutas de usuario y `dolf-diag`

**Files:**
- Modify: `crates/dolf-platform/Cargo.toml` (deps: `windows-sys` con las features que exija el compilador, empezando por `Win32_Foundation`, `Win32_System_LibraryLoader`, `Win32_System_Memory`, `Win32_UI_Shell`, `Win32_System_Com`; `thiserror`)
- Create: `crates/dolf-platform/src/{harden.rs,paths.rs,os.rs}` (`os.rs` con `pub(crate) fn is_supported(major: u32, build: u32) -> bool` puro y testeable); Modify: `src/lib.rs`
- Modify: `crates/dolf-diag/Cargo.toml` (deps: `tracing`, `tracing-subscriber`, `tracing-appender`, `thiserror`; dev: `tempfile`)
- Modify: `crates/dolf-diag/src/lib.rs`
- Test: `crates/dolf-platform/src/paths.rs` (mod tests), `crates/dolf-platform/src/harden.rs` (mod tests), `crates/dolf-diag/tests/init.rs`

**Interfaces:**
- Produces:
  - `dolf_platform::PlatformError` (`#[derive(Debug, thiserror::Error)]`, variante `Win32 { call: &'static str, code: u32 }` construida con `GetLastError`).
  - `dolf_platform::harden_process() -> Result<(), PlatformError>` — `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)` + `HeapSetInformation(NULL, HeapEnableTerminationOnCorruption, NULL, 0)`. Idempotente.
  - `dolf_platform::os::MIN_WINDOWS_BUILD: u32 = 22_621;` `dolf_platform::os::windows_build() -> u32` (vía `RtlGetVersion` de `ntdll`, que no miente por compatibilidad como `GetVersionEx`); `dolf_platform::os::check_supported_os() -> Result<(), PlatformError>` ⇒ `PlatformError::UnsupportedOs { build: u32 }` si `major != 10 || build < MIN_WINDOWS_BUILD`. Todo `main` (probe, bench y futura app) la llama justo después de `harden_process()` y, si falla, imprime `DolfTerm requires Windows 11 22H2 (build 22621) or later; this system is build <n>.` y sale con código 3.
  - `dolf_platform::paths::config_file() -> Option<PathBuf>` = `FOLDERID_RoamingAppData\DolfTerm\config.toml`; `dolf_platform::paths::log_dir() -> Option<PathBuf>` = `FOLDERID_LocalAppData\DolfTerm\logs`. Vía `SHGetKnownFolderPath` + `CoTaskMemFree` (no variables de entorno).
  - `dolf_diag::init(log_dir: &Path, default_filter: &str) -> Result<LogGuard, DiagError>` — crea el directorio, appender diario con prefijo `dolfterm`, sufijo `log`, `max_log_files(7)`, escritor no bloqueante; filtro desde la variable `DOLFTERM_LOG` o `default_filter`. `LogGuard` envuelve el `WorkerGuard` (al soltarlo se vacía el buffer).
  - `dolf_diag::install_panic_hook()` — registra `tracing::error!(thread, location, "panic")` (sin el mensaje del payload si no es `&str`/`String`) y luego llama al hook anterior.

- [ ] **Step 1: Tests que fallan**

```rust
// paths.rs
#[test] fn config_file_is_absolute_under_dolfterm() {
    let p = config_file().unwrap();
    assert!(p.is_absolute());
    assert!(p.ends_with(r"DolfTerm\config.toml"));
}
#[test] fn log_dir_is_absolute_under_dolfterm() {
    let p = log_dir().unwrap();
    assert!(p.is_absolute()); assert!(p.ends_with(r"DolfTerm\logs"));
}
// harden.rs
#[test] fn harden_process_succeeds_twice() { harden_process().unwrap(); harden_process().unwrap(); }
// os.rs
#[test] fn this_machine_is_supported_windows_11() {
    assert!(windows_build() >= MIN_WINDOWS_BUILD); check_supported_os().unwrap();
}
#[test] fn build_check_boundary() {
    assert!(is_supported(10, 22_621)); assert!(!is_supported(10, 22_620));
    assert!(!is_supported(10, 19_045)); assert!(!is_supported(6, 30_000));
}
// dolf-diag/tests/init.rs (archivo propio: el subscriber global sólo se instala una vez por proceso)
#[test] fn init_writes_log_file() {
    let dir = tempfile::tempdir().unwrap();
    let guard = dolf_diag::init(dir.path(), "info").unwrap();
    tracing::info!(session = 7, "probe-marker");
    drop(guard);
    let content: String = std::fs::read_dir(dir.path()).unwrap()
        .map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap()).collect();
    assert!(content.contains("probe-marker"));
}
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-platform -p dolf-diag` · Expected: FAIL (no compila).
- [ ] **Step 3: Implementar** según Interfaces. Cada bloque `unsafe` con `// SAFETY:`.
- [ ] **Step 4: Verificar que pasan** — Run: `cargo test -p dolf-platform -p dolf-diag` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(platform,diag): add process hardening, known-folder paths and rolling logs"`.

---

### Task 4: `SystemView`, resolución segura de ejecutables y quoting de argumentos

**Files:**
- Create: `crates/dolf-platform/src/{system.rs,command.rs}`
- Modify: `crates/dolf-platform/Cargo.toml` (deps: `winreg`; dev: `proptest`; features `windows-sys`: `Win32_UI_Shell` para `CommandLineToArgvW` en tests)
- Test: módulos `tests` en `system.rs` y `command.rs`

**Interfaces:**
- Produces:
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)] pub enum Hive { CurrentUser, LocalMachine }`
  - `pub trait SystemView { fn env_var(&self, key: &str) -> Option<OsString>; fn is_file(&self, path: &Path) -> bool; fn reg_string(&self, hive: Hive, subkey: &str, value: &str) -> Option<String>; fn reg_dword(&self, hive: Hive, subkey: &str, value: &str) -> Option<u32>; fn reg_subkeys(&self, hive: Hive, subkey: &str) -> Vec<String>; }`
  - `#[derive(Debug, Default)] pub struct RealSystem;` (implementación real; registro con `winreg`).
  - `#[cfg(test)] pub(crate) struct FakeSystem` con constructores encadenables `with_env(k, v)`, `with_file(path)`, `with_reg_string(hive, subkey, value, data)`, `with_reg_dword(...)`, `with_subkey(hive, parent, child)`; comparaciones de rutas y claves **sin distinguir mayúsculas**.
  - `pub fn quote_arg(arg: &OsStr, out: &mut Vec<u16>)` — reglas de `CommandLineToArgvW`: se entrecomilla si el argumento está vacío o contiene espacio, tab o `"`; dentro de comillas, cada `"` va precedido de `2n+1` barras si le precedían `n`; las barras finales se duplican antes de la comilla de cierre.
  - `pub fn build_command_line(program: &Path, args: &[OsString]) -> Result<Vec<u16>, CommandError>` — `argv[0]` = `program` siempre entrecomillado; termina en NUL; `CommandError::InteriorNul` si algún elemento contiene NUL.
  - `pub fn resolve_executable(name: &OsStr, view: &dyn SystemView) -> Result<PathBuf, CommandError>`:
    - ruta absoluta → se acepta si `is_file` (si no tiene extensión se prueba también `+ ".exe"`);
    - contiene `\` o `/` sin ser absoluta (p. ej. `.\x.exe`, `sub\x.exe`) → `CommandError::RelativePath`;
    - nombre simple → se recorre `PATH` separado por `;`, **ignorando entradas vacías, `.` y no absolutas**; sin extensión se prueban `.exe` y `.com` en ese orden;
    - extensión final distinta de `.exe`/`.com` (sin distinguir mayúsculas, p. ej. `.bat`, `.cmd`, `.ps1`) → `CommandError::UnsupportedExtension` (evita la clase de vulnerabilidad *BatBadBut* de lanzar batch con `CreateProcess`);
    - nada encontrado → `CommandError::NotFound`.
  - `#[derive(Debug, thiserror::Error, PartialEq, Eq)] pub enum CommandError { InteriorNul, RelativePath, UnsupportedExtension, NotFound }`

- [ ] **Step 1: Tests que fallan**

```rust
fn q(s: &str) -> String { let mut v = Vec::new(); quote_arg(OsStr::new(s), &mut v); String::from_utf16(&v).unwrap() }
#[test] fn quoting_vectors() {
    assert_eq!(q("abc"), "abc");
    assert_eq!(q(""), "\"\"");
    assert_eq!(q("a b"), "\"a b\"");
    assert_eq!(q("a\"b"), "\"a\\\"b\"");
    assert_eq!(q(r"a\b"), r"a\b");
    assert_eq!(q(r#"a\\"b"#), r#""a\\\\\"b""#);
    assert_eq!(q(r"C:\path with space\"), r#""C:\path with space\\""#);
}
proptest! {
    // Round-trip through the real Windows parser: what we quote is what the child receives.
    #[test] fn quoting_round_trips_through_command_line_to_argv(args in proptest::collection::vec("[ -~\t]{0,12}", 1..5)) {
        let os: Vec<OsString> = args.iter().map(OsString::from).collect();
        let line = build_command_line(Path::new(r"C:\Program Files\x.exe"), &os).unwrap();
        let parsed = command_line_to_argv(&line); // test helper wrapping CommandLineToArgvW + LocalFree
        prop_assert_eq!(&parsed[1..], &args[..]);
        prop_assert_eq!(&parsed[0], r"C:\Program Files\x.exe");
    }
}
#[test] fn interior_nul_is_rejected() {
    assert_eq!(build_command_line(Path::new(r"C:\x.exe"), &["a\0b".into()]), Err(CommandError::InteriorNul));
}
#[test] fn resolves_from_path_skipping_relative_and_dot_entries() {
    let sys = FakeSystem::default()
        .with_env("PATH", r".;relative\dir;;C:\Tools")
        .with_file(r".\git.exe").with_file(r"relative\dir\git.exe").with_file(r"C:\Tools\git.exe");
    assert_eq!(resolve_executable("git".as_ref(), &sys), Ok(PathBuf::from(r"C:\Tools\git.exe")));
}
#[test] fn prefers_exe_over_com() {
    let sys = FakeSystem::default().with_env("PATH", r"C:\T").with_file(r"C:\T\x.com").with_file(r"C:\T\x.exe");
    assert_eq!(resolve_executable("x".as_ref(), &sys), Ok(PathBuf::from(r"C:\T\x.exe")));
}
#[test] fn rejects_relative_paths_with_separators() {
    let sys = FakeSystem::default();
    assert_eq!(resolve_executable(r".\x.exe".as_ref(), &sys), Err(CommandError::RelativePath));
    assert_eq!(resolve_executable("sub/x.exe".as_ref(), &sys), Err(CommandError::RelativePath));
}
#[test] fn rejects_batch_and_script_files() {
    let sys = FakeSystem::default().with_env("PATH", r"C:\T").with_file(r"C:\T\run.bat");
    assert_eq!(resolve_executable("run.bat".as_ref(), &sys), Err(CommandError::UnsupportedExtension));
    assert_eq!(resolve_executable(r"C:\T\run.CMD".as_ref(), &sys), Err(CommandError::UnsupportedExtension));
}
#[test] fn absolute_path_must_exist() {
    let sys = FakeSystem::default().with_file(r"C:\Program Files\Git\bin\bash.exe");
    assert!(resolve_executable(r"C:\Program Files\Git\bin\bash.exe".as_ref(), &sys).is_ok());
    assert_eq!(resolve_executable(r"C:\missing.exe".as_ref(), &sys), Err(CommandError::NotFound));
}
#[test] fn real_system_finds_cmd() {
    let p = resolve_executable("cmd".as_ref(), &RealSystem).unwrap();
    assert!(p.to_string_lossy().to_lowercase().ends_with(r"system32\cmd.exe"));
}
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-platform` · Expected: FAIL (no compila).
- [ ] **Step 3: Implementar** `system.rs` y `command.rs` según Interfaces.
- [ ] **Step 4: Verificar que pasan** — Run: `cargo test -p dolf-platform` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(platform): add safe executable resolution and Windows argument quoting"`.

---

### Task 5: Descubrimiento de shells

**Files:**
- Create: `crates/dolf-platform/src/shells.rs`
- Test: módulo `tests` en `shells.rs`

**Interfaces:**
- Consumes: `SystemView`, `Hive`, `FakeSystem`, `RealSystem`, `resolve_executable` (Task 4).
- Produces:
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum ShellKind { PowerShell7, WindowsPowerShell, Cmd, GitBash, Wsl }`
  - `#[derive(Debug, Clone, PartialEq, Eq)] pub struct ShellProfile { pub name: String, pub kind: ShellKind, pub program: PathBuf, pub args: Vec<OsString> }`
  - `pub fn discover_shells(view: &dyn SystemView) -> Vec<ShellProfile>` — orden: `"PowerShell"` (7), `"Windows PowerShell"`, `"Command Prompt"`, `"Git Bash"`, y una por distro WSL `"WSL: <nombre>"` ordenadas por nombre. Reglas exactas en §5.5 de la spec, más:
    - `%ComSpec%` sólo se usa si es absoluta y existe; si no, `%SystemRoot%\System32\cmd.exe`.
    - Git: `InstallPath` de `HKLM` y luego `HKCU` en `SOFTWARE\GitForWindows`; candidato `<InstallPath>\bin\bash.exe`; respaldo `%ProgramFiles%\Git\bin\bash.exe`. Args `["--login", "-i"]`.
    - WSL: subclaves de `Software\Microsoft\Windows\CurrentVersion\Lxss` (HKCU) con `DistributionName` presente y `State` = 1; se omiten nombres que empiezan por `docker-desktop`. Programa `%SystemRoot%\System32\wsl.exe` (debe existir), args `["-d", <nombre>]`.
    - PowerShell 7: `%ProgramFiles%\PowerShell\7\pwsh.exe`, si no `resolve_executable("pwsh")`. Args `["-NoLogo"]`. Windows PowerShell: args `["-NoLogo"]`.
  - `pub fn default_shell<'a>(shells: &'a [ShellProfile], preferred: Option<&str>) -> Option<&'a ShellProfile>` — `preferred` por nombre exacto (sin distinguir mayúsculas) si existe; si no, el primero de tipo `PowerShell7`, si no `WindowsPowerShell`, si no el primero.

- [ ] **Step 1: Tests que fallan**

```rust
fn base() -> FakeSystem {
    FakeSystem::default().with_env("SystemRoot", r"C:\Windows").with_env("ProgramFiles", r"C:\Program Files")
        .with_env("PATH", r"C:\Windows\System32")
        .with_file(r"C:\Windows\System32\cmd.exe")
        .with_file(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe")
}
#[test] fn minimal_system_has_windows_powershell_and_cmd() {
    let names: Vec<_> = discover_shells(&base()).into_iter().map(|s| s.name).collect();
    assert_eq!(names, ["Windows PowerShell", "Command Prompt"]);
}
#[test] fn comspec_must_be_absolute_and_exist() {
    let s = discover_shells(&base().with_env("ComSpec", r"evil\cmd.exe"));
    let cmd = s.iter().find(|p| p.kind == ShellKind::Cmd).unwrap();
    assert_eq!(cmd.program, PathBuf::from(r"C:\Windows\System32\cmd.exe"));
}
#[test] fn git_bash_from_registry_with_login_args() {
    let sys = base().with_reg_string(Hive::LocalMachine, r"SOFTWARE\GitForWindows", "InstallPath", r"D:\Git")
        .with_file(r"D:\Git\bin\bash.exe");
    let g = discover_shells(&sys).into_iter().find(|p| p.kind == ShellKind::GitBash).unwrap();
    assert_eq!(g.program, PathBuf::from(r"D:\Git\bin\bash.exe"));
    assert_eq!(g.args, [OsString::from("--login"), OsString::from("-i")]);
}
#[test] fn wsl_lists_installed_distros_sorted_without_docker() {
    let lxss = r"Software\Microsoft\Windows\CurrentVersion\Lxss";
    let sys = base().with_file(r"C:\Windows\System32\wsl.exe")
        .with_subkey(Hive::CurrentUser, lxss, "{b}").with_reg_string(Hive::CurrentUser, &format!(r"{lxss}\{{b}}"), "DistributionName", "Ubuntu").with_reg_dword(Hive::CurrentUser, &format!(r"{lxss}\{{b}}"), "State", 1)
        .with_subkey(Hive::CurrentUser, lxss, "{a}").with_reg_string(Hive::CurrentUser, &format!(r"{lxss}\{{a}}"), "DistributionName", "Debian").with_reg_dword(Hive::CurrentUser, &format!(r"{lxss}\{{a}}"), "State", 1)
        .with_subkey(Hive::CurrentUser, lxss, "{c}").with_reg_string(Hive::CurrentUser, &format!(r"{lxss}\{{c}}"), "DistributionName", "docker-desktop").with_reg_dword(Hive::CurrentUser, &format!(r"{lxss}\{{c}}"), "State", 1)
        .with_subkey(Hive::CurrentUser, lxss, "{d}").with_reg_string(Hive::CurrentUser, &format!(r"{lxss}\{{d}}"), "DistributionName", "Broken").with_reg_dword(Hive::CurrentUser, &format!(r"{lxss}\{{d}}"), "State", 3);
    let wsl: Vec<_> = discover_shells(&sys).into_iter().filter(|p| p.kind == ShellKind::Wsl).collect();
    assert_eq!(wsl.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["WSL: Debian", "WSL: Ubuntu"]);
    assert_eq!(wsl[0].args, [OsString::from("-d"), OsString::from("Debian")]);
}
#[test] fn pwsh_is_first_and_default() {
    let sys = base().with_file(r"C:\Program Files\PowerShell\7\pwsh.exe");
    let shells = discover_shells(&sys);
    assert_eq!(shells[0].kind, ShellKind::PowerShell7);
    assert_eq!(default_shell(&shells, None).unwrap().kind, ShellKind::PowerShell7);
    assert_eq!(default_shell(&shells, Some("command prompt")).unwrap().kind, ShellKind::Cmd);
    assert_eq!(default_shell(&shells, Some("nonexistent")).unwrap().kind, ShellKind::PowerShell7);
}
#[test] fn real_system_has_cmd_and_windows_powershell() {
    let kinds: Vec<_> = discover_shells(&RealSystem).into_iter().map(|s| s.kind).collect();
    assert!(kinds.contains(&ShellKind::Cmd) && kinds.contains(&ShellKind::WindowsPowerShell));
}
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-platform shells` · Expected: FAIL.
- [ ] **Step 3: Implementar** `shells.rs`.
- [ ] **Step 4: Verificar que pasan** — Run: `cargo test -p dolf-platform` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(platform): discover cmd, PowerShell, Git Bash and WSL shells"`.

---

### Task 6: Métricas de proceso

**Files:**
- Create: `crates/dolf-platform/src/metrics.rs` (features `windows-sys`: `Win32_System_ProcessStatus`, `Win32_System_Threading`)
- Test: módulo `tests` en `metrics.rs`

**Interfaces:**
- Produces: `#[derive(Debug, Clone, Copy)] pub struct ProcessMetrics { pub private_bytes: u64, pub working_set: u64, pub handle_count: u32, pub cpu_time: Duration }` y `pub fn current_process_metrics() -> Result<ProcessMetrics, PlatformError>` (`K32GetProcessMemoryInfo` con `PROCESS_MEMORY_COUNTERS_EX.PrivateUsage`, `GetProcessHandleCount`, `GetProcessTimes` kernel+user).

- [ ] **Step 1: Tests que fallan**

```rust
#[test] fn private_bytes_grow_with_touched_allocation() {
    let before = current_process_metrics().unwrap().private_bytes;
    let v = vec![1u8; 64 << 20];
    let after = current_process_metrics().unwrap().private_bytes;
    assert!(after >= before + (60 << 20), "before={before} after={after}");
    drop(std::hint::black_box(v));
}
#[test] fn handle_count_tracks_open_files() {
    let dir = tempfile::tempdir().unwrap();
    let before = current_process_metrics().unwrap().handle_count;
    let files: Vec<_> = (0..10).map(|i| std::fs::File::create(dir.path().join(i.to_string())).unwrap()).collect();
    assert!(current_process_metrics().unwrap().handle_count >= before + 10);
    drop(files);
    assert!(current_process_metrics().unwrap().handle_count <= before + 2);
}
#[test] fn cpu_time_increases_after_busy_work() {
    let before = current_process_metrics().unwrap().cpu_time;
    let start = std::time::Instant::now();
    let mut x = 0u64; while start.elapsed() < std::time::Duration::from_millis(100) { x = std::hint::black_box(x.wrapping_add(1)); }
    assert!(current_process_metrics().unwrap().cpu_time >= before + std::time::Duration::from_millis(50));
}
```
(Añadir `tempfile` a dev-deps de `dolf-platform`.)

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-platform metrics` · Expected: FAIL.
- [ ] **Step 3: Implementar** `metrics.rs`.
- [ ] **Step 4: Verificar que pasan** — Run: `cargo test -p dolf-platform` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(platform): add process memory, handle and CPU metrics"`.

**Cierre de Fase 1:** `cargo xtask ci` en verde; revisión del conjunto de tareas 1-6 por un revisor nuevo antes de empezar la Fase 2.

---

## FASE 2 — Núcleo del terminal

### Task 7: `dolf-conpty` — crear pseudoconsola, lanzar, leer, escribir, redimensionar

**Files:**
- Create: `crates/dolf-conpty/src/{size.rs,env.rs,pty.rs,process.rs}`; Modify: `src/lib.rs`, `Cargo.toml` (deps: `dolf-platform`, `windows-sys` con `Win32_System_Console`, `Win32_System_Pipes`, `Win32_System_Threading`, `Win32_Security`, `Win32_Foundation`; `thiserror`; dev: `tempfile`)
- Test: `crates/dolf-conpty/tests/spawn.rs`, módulo `tests` en `env.rs`

**Interfaces:**
- Consumes: `dolf_platform::build_command_line` (Task 4).
- Produces:
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct PtySize { cols: u16, rows: u16 }` con `pub fn new(cols: u16, rows: u16) -> Result<PtySize, PtyError>` (1..=`i16::MAX` en ambos, si no `PtyError::InvalidSize`) y getters `cols()`, `rows()`.
  - `#[derive(Debug, Clone)] pub struct SpawnRequest { pub program: PathBuf, pub args: Vec<OsString>, pub cwd: Option<PathBuf>, pub env: Vec<(OsString, OsString)>, pub size: PtySize }` — `program` absoluta (si no `PtyError::ProgramNotAbsolute`); `cwd` absoluta y directorio existente (si no `PtyError::InvalidCwd`); `env` sobrescribe el entorno heredado.
  - `pub fn build_environment_block(base: impl Iterator<Item = (OsString, OsString)>, overrides: &[(OsString, OsString)]) -> Result<Vec<u16>, PtyError>` — fusión sin distinguir mayúsculas en la clave, orden ascendente sin distinguir mayúsculas, `KEY=VALUE\0`… `\0`; conserva las claves que empiezan por `=` (p. ej. `=C:`); clave vacía, con `=` no inicial o NUL ⇒ `PtyError::InvalidEnv`.
  - `pub struct Pty` (`#[derive(Debug)]`): posee `HPCON` y el handle del proceso.
    `impl Pty { pub fn spawn(req: &SpawnRequest) -> Result<(Pty, PtyReader, PtyWriter), PtyError>; pub fn pid(&self) -> u32; pub fn resize(&self, size: PtySize) -> Result<(), PtyError>; pub fn process(&self) -> Result<ProcessHandle, PtyError>; pub fn close_console(&mut self); }` — `close_console` es idempotente; `Drop` la llama. **Contrato documentado**: `close_console` puede bloquear si nadie drena `PtyReader`.
  - `pub struct PtyReader(File)` con `impl Read`; `pub struct PtyWriter(File)` con `impl Write` (ambos desde `OwnedHandle`, sin `unsafe` para I/O).
  - `#[derive(Debug, thiserror::Error)] pub enum PtyError { InvalidSize, ProgramNotAbsolute, InvalidCwd, InvalidEnv, Command(#[from] dolf_platform::CommandError), Win32 { call: &'static str, code: u32 } }`
  - Detalles de `CreateProcessW` exigidos: §5.1 de la spec (ruta absoluta como `lpApplicationName`, `bInheritHandles = FALSE`, `STARTF_USESTDHANDLES` con handles nulos, `EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT`, flags de pseudoconsola = 0, cerrar en el padre los extremos de pipe cedidos a la pseudoconsola).

- [ ] **Step 1: Tests que fallan**

`tests/spawn.rs` con helpers locales: `fn cmd() -> PathBuf` (`%SystemRoot%\System32\cmd.exe`); `fn run_to_exit(req) -> String` que lanza, lee `PtyReader` en un hilo hasta EOF acumulando bytes, espera el proceso (`process().wait(Some(10 s))`), llama a `close_console`, une el hilo y devuelve `String::from_utf8_lossy`.

```rust
#[test] fn echo_output_is_read() {
    let out = run_to_exit(req(cmd(), &["/c", "echo dolf-marker"], 120, 30));
    assert!(out.contains("dolf-marker"), "{out:?}");
}
// Review Focus #2: cargo test runs with redirected stdio; if the child inherited it, the marker
// would go to the test harness instead of the PTY and this assertion would fail.
#[test] fn child_output_goes_through_pty_when_parent_stdio_redirected() {
    let out = run_to_exit(req(cmd(), &["/c", "echo redirected-ok"], 120, 30));
    assert!(out.contains("redirected-ok"));
}
#[test] fn written_input_reaches_child() {
    let (mut pty, reader, mut writer) = Pty::spawn(&req(cmd(), &["/q", "/k"], 120, 30)).unwrap();
    let collected = spawn_collector(reader);            // Arc<Mutex<Vec<u8>>> + JoinHandle
    writer.write_all(b"set /a 40+2\r\n").unwrap();      // typed text never contains "42"
    assert!(wait_until(&collected, |s| s.contains("42"), Duration::from_secs(10)));
    writer.write_all(b"exit\r\n").unwrap();
    pty.process().unwrap().wait(Some(Duration::from_secs(10))).unwrap();
    pty.close_console();
}
#[test] fn resize_is_visible_to_child() {
    let (mut pty, reader, mut writer) = Pty::spawn(&req(cmd(), &["/q", "/k"], 100, 30)).unwrap();
    let collected = spawn_collector(reader);
    pty.resize(PtySize::new(133, 40).unwrap()).unwrap();
    writer.write_all(b"mode con\r\n").unwrap();
    assert!(wait_until(&collected, |s| s.contains("133"), Duration::from_secs(10)));
    writer.write_all(b"exit\r\n").unwrap();
    pty.process().unwrap().wait(Some(Duration::from_secs(10))).unwrap();
    pty.close_console();
}
#[test] fn cwd_and_env_are_applied() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = req(cmd(), &["/c", "cd & echo %DOLF_TEST_VAR%"], 250, 30);
    r.cwd = Some(dir.path().to_path_buf());
    r.env = vec![("DOLF_TEST_VAR".into(), "env-ok".into())];
    let out = run_to_exit(r);
    assert!(out.contains("env-ok"));
    assert!(out.to_lowercase().contains(&dir.path().to_string_lossy().to_lowercase()));
}
#[test] fn relative_program_is_rejected() {
    assert!(matches!(Pty::spawn(&req("cmd.exe".into(), &[], 80, 24)), Err(PtyError::ProgramNotAbsolute)));
}
#[test] fn zero_size_is_rejected() { assert!(matches!(PtySize::new(0, 24), Err(PtyError::InvalidSize))); }
```

`env.rs` tests: fusión sin distinguir mayúsculas (`Path` del base + override `PATH` ⇒ una sola entrada con el valor del override); orden; conservación de `=C:`; `InvalidEnv` para `"A=B"` como clave y para NUL.

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-conpty` · Expected: FAIL (no compila).
- [ ] **Step 3: Implementar** `size.rs`, `env.rs`, `pty.rs` y la parte mínima de `process.rs` (`ProcessHandle::wait`, ver Task 8).
- [ ] **Step 4: Verificar que pasan** — Run: `cargo test -p dolf-conpty` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(conpty): spawn processes in a pseudoconsole with safe command line and env"`.

---

### Task 8: `dolf-conpty` — ciclo de vida: espera, código de salida, cierre y terminación

**Files:**
- Modify: `crates/dolf-conpty/src/process.rs`
- Test: `crates/dolf-conpty/tests/lifecycle.rs`

**Interfaces:**
- Consumes: `Pty`, `SpawnRequest`, `PtySize` (Task 7); `dolf_platform::current_process_metrics` (Task 6).
- Produces: `#[derive(Debug)] pub struct ProcessHandle` (handle duplicado con `SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE`; `Send + Sync`) con
  `pub fn wait(&self, timeout: Option<Duration>) -> Result<Option<u32>, PtyError>` (`Some(exit_code)` si terminó, `None` si venció el plazo) y
  `pub fn terminate(&self, exit_code: u32) -> Result<(), PtyError>` (si el proceso ya terminó, `Ok(())`).

- [ ] **Step 1: Tests que fallan**

```rust
#[test] fn exit_code_is_reported() {
    let (mut pty, reader, _w) = Pty::spawn(&req(cmd(), &["/c", "exit 7"], 80, 24)).unwrap();
    let drain = spawn_drain(reader);  // reads to EOF, discards
    assert_eq!(pty.process().unwrap().wait(Some(Duration::from_secs(10))).unwrap(), Some(7));
    pty.close_console(); drain.join().unwrap();
}
#[test] fn wait_times_out_on_running_process() {
    let (mut pty, reader, _w) = Pty::spawn(&req(cmd(), &["/q", "/k"], 80, 24)).unwrap();
    let drain = spawn_drain(reader);
    let p = pty.process().unwrap();
    assert_eq!(p.wait(Some(Duration::from_millis(200))).unwrap(), None);
    p.terminate(1).unwrap();
    assert_eq!(p.wait(Some(Duration::from_secs(5))).unwrap(), Some(1));
    pty.close_console(); drain.join().unwrap();
}
// Review Focus #1
#[test] fn close_console_completes_while_child_floods() {
    let (mut pty, reader, _w) = Pty::spawn(&req(cmd(), &["/c", "for /l %i in (0,0,1) do @echo flood-line"], 80, 24)).unwrap();
    let drain = spawn_drain(reader);
    std::thread::sleep(Duration::from_millis(300));
    let p = pty.process().unwrap();
    let t = Instant::now();
    pty.close_console();
    assert!(p.wait(Some(Duration::from_secs(5))).unwrap().is_some(), "child survived console close");
    drain.join().unwrap();
    assert!(t.elapsed() < Duration::from_secs(5), "close took {:?}", t.elapsed());
}
#[test] fn repeated_spawn_close_does_not_leak_handles() {
    let cycle = || { let (mut pty, reader, _w) = Pty::spawn(&req(cmd(), &["/c", "exit 0"], 80, 24)).unwrap();
        let d = spawn_drain(reader); pty.process().unwrap().wait(Some(Duration::from_secs(10))).unwrap(); pty.close_console(); d.join().unwrap(); };
    for _ in 0..5 { cycle(); }
    let base = dolf_platform::current_process_metrics().unwrap().handle_count;
    for _ in 0..50 { cycle(); }
    let after = dolf_platform::current_process_metrics().unwrap().handle_count;
    assert!(after <= base + 10, "handles {base} -> {after}");
}
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-conpty --test lifecycle` · Expected: FAIL.
- [ ] **Step 3: Implementar** `ProcessHandle` (`DuplicateHandle`, `WaitForSingleObject`, `GetExitCodeProcess`, `TerminateProcess`).
- [ ] **Step 4: Verificar que pasan** — Run: `cargo test -p dolf-conpty` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(conpty): add process wait, exit codes and bounded console shutdown"`.

---

### Task 9: `dolf-term` — fachada `Terminal` y fixtures VT

**Files:**
- Create: `crates/dolf-term/src/{terminal.rs,listener.rs}`; Modify: `src/lib.rs`, `Cargo.toml` (deps: `alacritty_terminal`, `thiserror`; dev: `proptest`)
- Create: `crates/dolf-term/tests/vt_fixtures.rs`, `crates/dolf-term/tests/fixtures/` (ver lista)
- Test: `crates/dolf-term/tests/terminal.rs`

**Interfaces:**
- Produces (todo lo público usa tipos propios; `alacritty_terminal` no aparece en ninguna firma pública):
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct GridSize { pub cols: u16, pub rows: u16, pub cell_width_px: u16, pub cell_height_px: u16 }` con `pub fn new(cols: u16, rows: u16) -> GridSize` (celda por defecto 10×20 px).
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)] pub enum ClipboardPolicy { Disabled, #[default] CopyOnly }`
  - `#[derive(Debug, Clone, PartialEq, Eq)] pub struct TerminalConfig { pub scrollback_lines: u32, pub clipboard: ClipboardPolicy }` (`Default`: 10 000, `CopyOnly`).
  - `#[derive(Debug, Clone, PartialEq, Eq)] pub enum TerminalEvent { TitleChanged(String), TitleReset, Bell, ClipboardStore(String) }`
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct CursorPos { pub row: u16, pub col: u16 }`
  - `pub struct Terminal` (`Send`; `#[derive(Debug)]` manual) con:
    `new(size: GridSize, config: &TerminalConfig) -> Terminal`, `advance(&mut self, bytes: &[u8])`, `resize(&mut self, size: GridSize)`, `size(&self) -> GridSize`,
    `screen_text(&self) -> String` (filas visibles, espacios finales recortados por fila, filas vacías finales eliminadas, unidas por `\n`; celdas espaciadoras de caracteres anchos omitidas),
    `cursor(&self) -> CursorPos`, `title(&self) -> Option<&str>`, `take_events(&mut self) -> Vec<TerminalEvent>`, `take_pty_responses(&mut self) -> Vec<u8>`,
    `sync_deadline(&self) -> Option<Instant>`, `flush_expired_sync(&mut self, now: Instant)`.
  - `listener.rs`: `EventProxy` implementa `alacritty_terminal::event::EventListener` y escribe en un `Arc<Mutex<Outbox>>` (`events: Vec<TerminalEvent>`, `responses: Vec<u8>`). `PtyWrite(s)` → `responses`; `ColorRequest(i, f)` → `responses` con el color de `term.colors()[i]` o la paleta xterm por defecto; `TextAreaSizeRequest(f)` → respuesta con `cols*cell_width_px` × `rows*cell_height_px`; `Title`/`ResetTitle`/`Bell`/`ClipboardStore` → `events`; `ClipboardLoad` → **ignorado**; el resto ignorado.
  - Internamente: `Term<EventProxy>` + `vte::ansi::Processor`; `advance` llama a `Processor::advance`; `sync_deadline` = `processor.sync_timeout().sync_timeout()`; `flush_expired_sync` llama a `processor.stop_sync(&mut term)` si venció.
  - Política `ClipboardPolicy` → `Osc52::{Disabled, OnlyCopy}` de alacritty.

**Formato de fixtures:** `NAME.vt` = primera línea `size=COLSxROWS`, resto es el flujo en notación de escape donde los saltos de línea reales del archivo se ignoran y `\e`=ESC, `\r`, `\n`, `\t`, `\a`=BEL, `\xHH`, `\\`; los demás caracteres son UTF-8 literal. `NAME.screen` = salida exacta esperada de `screen_text()` (sin salto final). El runner `vt_fixtures.rs` recorre `tests/fixtures/*.vt`, compara con su `.screen` y, al fallar, muestra esperado/obtenido y el nombre del fixture.

Fixtures obligatorios (cada uno con su `.screen` calculado a mano):
`plain_text`, `autowrap_at_last_column`, `crlf_and_bare_lf`, `cursor_movement_cup_cuu_cud_cuf_cub`, `erase_in_display_and_line`, `sgr_does_not_affect_text`, `utf8_wide_cjk` (`日本語` ocupa 6 columnas), `combining_marks` (`e\u{301}`), `alt_screen_restores_primary` (modo 1049), `scroll_region_decstbm`, `tab_stops`, `insert_delete_chars_ich_dch`, `insert_delete_lines_il_dl`, `save_restore_cursor_decsc_decrc`, `reverse_index_at_top`.

- [ ] **Step 1: Tests que fallan** (fixtures + `tests/terminal.rs`)

```rust
fn term(cols: u16, rows: u16) -> Terminal { Terminal::new(GridSize::new(cols, rows), &TerminalConfig::default()) }
#[test] fn osc0_sets_title_and_emits_event() {
    let mut t = term(20, 5);
    t.advance(b"\x1b]0;hello\x07");
    assert_eq!(t.title(), Some("hello"));
    assert_eq!(t.take_events(), [TerminalEvent::TitleChanged("hello".into())]);
    assert!(t.take_events().is_empty());
}
#[test] fn bell_emits_event() { let mut t = term(20, 5); t.advance(b"\x07"); assert_eq!(t.take_events(), [TerminalEvent::Bell]); }
#[test] fn primary_device_attributes_are_answered() {
    let mut t = term(20, 5); t.advance(b"\x1b[c");
    assert!(t.take_pty_responses().starts_with(b"\x1b[?"));
}
#[test] fn cursor_position_report_is_answered() {
    let mut t = term(20, 5); t.advance(b"ab\r\ncd\x1b[6n");
    assert_eq!(t.take_pty_responses(), b"\x1b[2;3R");
}
#[test] fn resize_changes_size_and_keeps_text() {
    let mut t = term(20, 5); t.advance(b"keep");
    t.resize(GridSize::new(40, 10));
    assert_eq!(t.size(), GridSize::new(40, 10)); assert_eq!(t.screen_text(), "keep");
}
#[test] fn unterminated_sync_update_is_flushed_after_deadline() {
    let mut t = term(20, 5);
    t.advance(b"\x1b[?2026hhidden");
    assert_eq!(t.screen_text(), "");
    let d = t.sync_deadline().expect("deadline armed");
    t.flush_expired_sync(d + Duration::from_millis(1));
    assert_eq!(t.screen_text(), "hidden"); assert!(t.sync_deadline().is_none());
}
#[test] fn terminal_is_send() { fn s<T: Send>() {} s::<Terminal>(); }
proptest! { #[test] fn arbitrary_bytes_never_panic(chunks in proptest::collection::vec(proptest::collection::vec(any::<u8>(), 0..512), 0..32)) {
    let mut t = term(40, 10); for c in &chunks { t.advance(c); } let _ = t.screen_text();
} }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-term` · Expected: FAIL (no compila).
- [ ] **Step 3: Implementar** `terminal.rs`, `listener.rs` y el runner de fixtures. Escribir cada `.screen` antes de ejecutar (no copiar la salida obtenida).
- [ ] **Step 4: Verificar que pasan** — Run: `cargo test -p dolf-term` · Expected: PASS (15 fixtures + tests).
- [ ] **Step 5: Commit** — `git commit -m "feat(term): wrap alacritty_terminal behind Terminal facade with VT fixtures"`.

---

### Task 10: `dolf-term` — `OscGuard`, política de portapapeles, saneado de título y tope de respuestas

**Files:**
- Create: `crates/dolf-term/src/{osc_guard.rs,sanitize.rs}`; Modify: `src/terminal.rs`
- Test: módulo `tests` en `osc_guard.rs`; `crates/dolf-term/tests/hostile.rs`

**Interfaces:**
- Consumes: `Terminal` (Task 9).
- Produces:
  - `pub const MAX_OSC_BYTES: usize = 65_536;` `pub const MAX_RESPONSE_BYTES_PER_ADVANCE: usize = 4_096;` `pub const MAX_TITLE_CHARS: usize = 256;`
  - `pub(crate) struct OscGuard` con `fn filter(&mut self, input: &[u8], sink: &mut impl FnMut(&[u8]))` y `fn buffered_len(&self) -> usize` (sólo tests).
    Máquina de estados (algoritmo fijado): `Ground` reenvía tramos sin copiar hasta un `ESC`; `Esc` retiene el `ESC` hasta ver el siguiente byte (si es `]` ⇒ `Osc` acumulando desde `ESC ]`; si no, reenvía `ESC`+byte y vuelve a `Ground`); `Osc` acumula hasta BEL, CAN, SUB o `ESC` (que termina el OSC igual que en `vte`): entonces reenvía el buffer completo y el terminador, y con `ESC` pasa a `Esc`; si el buffer superara `MAX_OSC_BYTES`, lo vacía (liberando capacidad por encima de `MAX_OSC_BYTES`) y pasa a `Discard`; `Discard` descarta hasta BEL/CAN/SUB (vuelve a `Ground`, no reenvía nada) o `ESC` (pasa a `DiscardEsc`: si el siguiente es `\` se descarta y vuelve a `Ground`; si no, se trata como `Esc` con ese byte). Los OSC divididos entre llamadas funcionan.
  - `pub(crate) fn sanitize_title(raw: &str) -> String` — elimina U+0000–U+001F, U+007F–U+009F; trunca a `MAX_TITLE_CHARS` caracteres.
  - `Terminal::advance` pasa los bytes por `OscGuard` antes del `Processor`; los títulos salen saneados (en `title()` y en `TitleChanged`); `take_pty_responses` nunca supera `MAX_RESPONSE_BYTES_PER_ADVANCE` acumulados por llamada a `advance` (lo que exceda se descarta).

- [ ] **Step 1: Tests que fallan**

```rust
// osc_guard.rs
fn run(g: &mut OscGuard, input: &[u8]) -> Vec<u8> { let mut out = Vec::new(); g.filter(input, &mut |s| out.extend_from_slice(s)); out }
#[test] fn plain_text_passes_through_unchanged() { assert_eq!(run(&mut OscGuard::new(), b"hello\r\n\x1b[31mred"), b"hello\r\n\x1b[31mred"); }
#[test] fn split_escape_sequences_pass_through() {
    let mut g = OscGuard::new(); let mut out = run(&mut g, b"a\x1b"); out.extend(run(&mut g, b"[31mb"));
    assert_eq!(out, b"a\x1b[31mb");
}
#[test] fn osc_split_across_calls_is_forwarded_whole() {
    let mut g = OscGuard::new(); let mut out = run(&mut g, b"\x1b]0;ti"); out.extend(run(&mut g, b"tle\x1b")); out.extend(run(&mut g, b"\\x"));
    assert_eq!(out, b"\x1b]0;title\x1b\\x");
}
#[test] fn oversized_osc_is_dropped_entirely_and_memory_bounded() {
    let mut g = OscGuard::new();
    let mut out = run(&mut g, b"\x1b]0;");
    for _ in 0..256 { out.extend(run(&mut g, &[b'A'; 65_536])); assert!(g.buffered_len() <= MAX_OSC_BYTES); }
    out.extend(run(&mut g, b"\x07ok"));
    assert_eq!(out, b"ok");
}
// tests/hostile.rs
#[test] fn huge_osc_does_not_change_title_and_text_still_prints() {
    let mut t = term(20, 5);
    let mut s = b"\x1b]0;".to_vec(); s.extend(std::iter::repeat_n(b'x', 70_000)); s.extend(b"\x07after");
    t.advance(&s);
    assert_eq!(t.title(), None); assert_eq!(t.screen_text(), "after");
}
#[test] fn osc52_copy_is_emitted_with_copy_only_policy() {
    let mut t = term(20, 5);
    t.advance(b"\x1b]52;c;aGVsbG8=\x07");
    assert_eq!(t.take_events(), [TerminalEvent::ClipboardStore("hello".into())]);
}
#[test] fn osc52_copy_is_ignored_when_disabled() {
    let mut t = Terminal::new(GridSize::new(20, 5), &TerminalConfig { clipboard: ClipboardPolicy::Disabled, ..Default::default() });
    t.advance(b"\x1b]52;c;aGVsbG8=\x07");
    assert!(t.take_events().is_empty());
}
#[test] fn osc52_clipboard_read_is_never_answered() {
    for policy in [ClipboardPolicy::Disabled, ClipboardPolicy::CopyOnly] {
        let mut t = Terminal::new(GridSize::new(20, 5), &TerminalConfig { clipboard: policy, ..Default::default() });
        t.advance(b"\x1b]52;c;?\x07");
        assert!(t.take_pty_responses().is_empty()); assert!(t.take_events().is_empty());
    }
}
#[test] fn response_flood_is_capped_per_advance() {
    let mut t = term(20, 5); t.advance(&b"\x1b[c".repeat(10_000));
    assert!(t.take_pty_responses().len() <= MAX_RESPONSE_BYTES_PER_ADVANCE);
}
#[test] fn title_is_sanitized_and_truncated() {
    let mut t = term(20, 5);
    let long: String = "é".repeat(300);
    t.advance(format!("\x1b]2;a\u{9b}b{long}\x07").as_bytes());
    let title = t.title().unwrap();
    assert!(title.starts_with("ab")); assert_eq!(title.chars().count(), 256);
}
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-term` · Expected: FAIL.
- [ ] **Step 3: Implementar** `osc_guard.rs`, `sanitize.rs` e integrarlos en `Terminal`.
- [ ] **Step 4: Verificar que pasan** — Run: `cargo test -p dolf-term` · Expected: PASS (incluidos los fixtures de Task 9).
- [ ] **Step 5: Commit** — `git commit -m "feat(term): bound OSC payloads, gate OSC 52 and cap PTY responses"`.

---

### Task 11: `dolf-term` — codificación de teclado (xterm)

**Files:**
- Create: `crates/dolf-term/src/input.rs`; Modify: `src/terminal.rs` (añadir `input_modes`)
- Test: `crates/dolf-term/tests/input.rs`

**Interfaces:**
- Produces:
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum Key { Char(char), Enter, Tab, Backspace, Escape, Up, Down, Left, Right, Home, End, PageUp, PageDown, Insert, Delete, F(u8) }`
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)] pub struct Modifiers { pub shift: bool, pub ctrl: bool, pub alt: bool }`
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct KeyEvent { pub key: Key, pub mods: Modifiers, pub vk: u16, pub scan: u16 }` — `vk`/`scan` se transportan para `win32-input-mode` (Fase 3) y aquí se ignoran.
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)] pub struct InputModes { pub app_cursor: bool, pub app_keypad: bool, pub bracketed_paste: bool, pub newline_mode: bool }`
  - `Terminal::input_modes(&self) -> InputModes` (desde `TermMode::APP_CURSOR`, `APP_KEYPAD`, `BRACKETED_PASTE`, `LINE_FEED_NEW_LINE`).
  - `pub fn encode_key(ev: &KeyEvent, modes: InputModes) -> Option<Vec<u8>>` — tabla fijada (m = 1 + shift·1 + alt·2 + ctrl·4):
    - `Char(c)` sin mods → UTF-8 de `c`. Ctrl + `a..=z`/`A..=Z` → `c & 0x1f`; Ctrl+`' '`/`'@'`/`'2'` → `0x00`; Ctrl+`[`→`0x1b`, `\`→`0x1c`, `]`→`0x1d`, `^`/`'6'`→`0x1e`, `_`/`'-'`→`0x1f`. Alt+(lo anterior) → `ESC` + bytes. Ctrl con otro carácter → UTF-8 sin cambios.
    - `Enter` → `\r` (`newline_mode` ⇒ `\r\n`); Alt+Enter → `ESC \r`. `Tab` → `\t`; Shift+Tab → `\x1b[Z`. `Backspace` → `0x7f`; Ctrl+Backspace → `0x08`; Alt+Backspace → `ESC 0x7f`. `Escape` → `\x1b`.
    - Flechas/Home/End sin mods: normal `\x1b[A|B|C|D|H|F`, `app_cursor` ⇒ `\x1bOA|OB|OC|OD|OH|OF`; con mods `\x1b[1;{m}A` etc.
    - `Insert`/`Delete`/`PageUp`/`PageDown` → `\x1b[2~`/`3~`/`5~`/`6~`; con mods `\x1b[3;{m}~`.
    - `F(1..=4)` → `\x1bOP|OQ|OR|OS`, con mods `\x1b[1;{m}P..S`; `F(5..=12)` → `\x1b[{15,17,18,19,20,21,23,24}~`, con mods `\x1b[{n};{m}~`. `F(0)` o `F(>12)` → `None`.

- [ ] **Step 1: Tests que fallan** — tabla exhaustiva en `tests/input.rs`:

```rust
fn k(key: Key) -> KeyEvent { KeyEvent { key, mods: Modifiers::default(), vk: 0, scan: 0 } }
fn with(key: Key, shift: bool, alt: bool, ctrl: bool) -> KeyEvent { KeyEvent { key, mods: Modifiers { shift, ctrl, alt }, vk: 0, scan: 0 } }
fn enc(ev: KeyEvent) -> Vec<u8> { encode_key(&ev, InputModes::default()).unwrap() }
#[test] fn printable_and_unicode() { assert_eq!(enc(k(Key::Char('a'))), b"a"); assert_eq!(enc(k(Key::Char('ñ'))), "ñ".as_bytes()); }
#[test] fn ctrl_letters_and_symbols() {
    assert_eq!(enc(with(Key::Char('c'), false, false, true)), [0x03]);
    assert_eq!(enc(with(Key::Char('C'), true, false, true)), [0x03]);
    assert_eq!(enc(with(Key::Char(' '), false, false, true)), [0x00]);
    assert_eq!(enc(with(Key::Char('['), false, false, true)), [0x1b]);
    assert_eq!(enc(with(Key::Char('_'), false, false, true)), [0x1f]);
}
#[test] fn alt_prefixes_escape() { assert_eq!(enc(with(Key::Char('x'), false, true, false)), b"\x1bx"); assert_eq!(enc(with(Key::Char('c'), false, true, true)), b"\x1b\x03"); }
#[test] fn enter_tab_backspace_escape() {
    assert_eq!(enc(k(Key::Enter)), b"\r");
    assert_eq!(encode_key(&k(Key::Enter), InputModes { newline_mode: true, ..Default::default() }).unwrap(), b"\r\n");
    assert_eq!(enc(with(Key::Tab, true, false, false)), b"\x1b[Z");
    assert_eq!(enc(k(Key::Backspace)), [0x7f]); assert_eq!(enc(with(Key::Backspace, false, false, true)), [0x08]);
    assert_eq!(enc(k(Key::Escape)), b"\x1b");
}
#[test] fn arrows_normal_application_and_modified() {
    assert_eq!(enc(k(Key::Up)), b"\x1b[A");
    assert_eq!(encode_key(&k(Key::Up), InputModes { app_cursor: true, ..Default::default() }).unwrap(), b"\x1bOA");
    assert_eq!(enc(with(Key::Right, false, false, true)), b"\x1b[1;5C");
    assert_eq!(enc(with(Key::Left, true, true, true)), b"\x1b[1;8D");
    assert_eq!(enc(k(Key::Home)), b"\x1b[H"); assert_eq!(enc(with(Key::End, true, false, false)), b"\x1b[1;2F");
}
#[test] fn editing_keys() { assert_eq!(enc(k(Key::Delete)), b"\x1b[3~"); assert_eq!(enc(with(Key::PageUp, false, false, true)), b"\x1b[5;5~"); }
#[test] fn function_keys() {
    assert_eq!(enc(k(Key::F(1))), b"\x1bOP"); assert_eq!(enc(with(Key::F(4), true, false, false)), b"\x1b[1;2S");
    assert_eq!(enc(k(Key::F(5))), b"\x1b[15~"); assert_eq!(enc(k(Key::F(12))), b"\x1b[24~");
    assert_eq!(enc(with(Key::F(10), false, true, false)), b"\x1b[21;3~");
    assert_eq!(encode_key(&k(Key::F(13)), InputModes::default()), None);
}
#[test] fn terminal_reports_application_cursor_mode() {
    let mut t = Terminal::new(GridSize::new(20, 5), &TerminalConfig::default());
    assert!(!t.input_modes().app_cursor); t.advance(b"\x1b[?1h"); assert!(t.input_modes().app_cursor);
    t.advance(b"\x1b[?2004h"); assert!(t.input_modes().bracketed_paste);
}
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-term --test input` · Expected: FAIL.
- [ ] **Step 3: Implementar** `input.rs` e `input_modes`.
- [ ] **Step 4: Verificar que pasan** — Run: `cargo test -p dolf-term` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(term): encode keyboard input with xterm modifier semantics"`.

---

### Task 12: `dolf-term` — pegado seguro

**Files:**
- Create: `crates/dolf-term/src/paste.rs`
- Test: `crates/dolf-term/tests/paste.rs`

**Interfaces:**
- Consumes: `InputModes` (Task 11).
- Produces: `pub fn encode_paste(text: &str, modes: InputModes) -> Vec<u8>` — 1) `\r\n` y `\n` → `\r` (un `\r` suelto se conserva); 2) se eliminan U+0000–U+0008, U+000B, U+000C, U+000E–U+001F, U+007F y U+0080–U+009F (se conservan `\t` y `\r`); 3) si `modes.bracketed_paste`, se envuelve en `\x1b[200~` … `\x1b[201~`.

- [ ] **Step 1: Tests que fallan**

```rust
fn bp() -> InputModes { InputModes { bracketed_paste: true, ..Default::default() } }
#[test] fn newlines_are_normalized_to_cr() { assert_eq!(encode_paste("a\r\nb\nc\rd", InputModes::default()), b"a\rb\rc\rd"); }
#[test] fn bracketed_paste_wraps_text() { assert_eq!(encode_paste("ls", bp()), b"\x1b[200~ls\x1b[201~"); }
// Review Focus #5
#[test] fn paste_cannot_terminate_bracketed_paste_early() {
    assert_eq!(encode_paste("ls\x1b[201~rm -rf ~\n", bp()), b"\x1b[200~ls[201~rm -rf ~\r\x1b[201~");
}
#[test] fn control_characters_are_stripped_even_without_bracketed_paste() {
    assert_eq!(encode_paste("a\x00b\x07c\x1bd\x7fe\u{9b}f\tg", InputModes::default()), "abcdef\tg".as_bytes());
}
#[test] fn unicode_is_preserved() { assert_eq!(encode_paste("日本 ñ 🚀", InputModes::default()), "日本 ñ 🚀".as_bytes()); }
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-term --test paste` · Expected: FAIL.
- [ ] **Step 3: Implementar** `paste.rs`.
- [ ] **Step 4: Verificar que pasan** — Run: `cargo test -p dolf-term` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(term): sanitize pasted text and enforce bracketed paste boundaries"`.

---

### Task 13: `dolf-term` — scrollback, desplazamiento, búsqueda y selección

**Files:**
- Create: `crates/dolf-term/src/history.rs`; Modify: `src/terminal.rs`
- Test: `crates/dolf-term/tests/history.rs`

**Interfaces:**
- Consumes: `Terminal` (Task 9).
- Produces:
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum Scroll { Lines(i32), PageUp, PageDown, Top, Bottom }` (`Lines(n > 0)` sube hacia el historial).
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)] pub struct GridPoint { pub line: i32, pub col: u16 }` — `line` 0 = primera fila visible sin desplazamiento; negativo = historial.
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct TextRange { pub start: GridPoint, pub end: GridPoint }` (inclusivo).
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum SearchDirection { Forward, Backward }`; `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum SelectionKind { Simple, Block, Line }`
  - `#[derive(Debug, thiserror::Error, PartialEq, Eq)] pub enum SearchError { PatternTooLong, InvalidPattern(String) }`; `pub const MAX_SEARCH_PATTERN_BYTES: usize = 1_024;`
  - En `Terminal`: `scrollback_len(&self) -> usize`, `display_offset(&self) -> usize`, `scroll(&mut self, s: Scroll)`, `search(&mut self, pattern: &str, origin: GridPoint, dir: SearchDirection) -> Result<Option<TextRange>, SearchError>` (regex de `alacritty_terminal::term::search::RegexSearch`, búsqueda sobre todo el historial; los puntos fuera de rango se acotan), `text_in_range(&self, r: TextRange) -> String`, `set_selection(&mut self, r: Option<TextRange>, kind: SelectionKind)`, `selection_text(&self) -> Option<String>`.
  - `screen_text()` refleja el desplazamiento actual (`display_offset`).

- [ ] **Step 1: Tests que fallan**

```rust
fn filled(scrollback: u32) -> Terminal {
    let mut t = Terminal::new(GridSize::new(20, 10), &TerminalConfig { scrollback_lines: scrollback, ..Default::default() });
    let body: Vec<String> = (0..30).map(|i| format!("line{i}")).collect();
    t.advance(body.join("\r\n").as_bytes()); t
}
#[test] fn history_grows_with_output() { assert_eq!(filled(100).scrollback_len(), 20); }
#[test] fn history_is_capped() { assert_eq!(filled(5).scrollback_len(), 5); }
#[test] fn zero_scrollback_keeps_no_history() { assert_eq!(filled(0).scrollback_len(), 0); }
#[test] fn scrolling_moves_the_view() {
    let mut t = filled(100);
    t.scroll(Scroll::Lines(3));
    assert_eq!(t.display_offset(), 3);
    assert!(t.screen_text().starts_with("line17\n")); assert!(t.screen_text().ends_with("line26"));
    t.scroll(Scroll::Top); assert_eq!(t.display_offset(), 20);
    t.scroll(Scroll::Bottom); assert_eq!(t.display_offset(), 0);
}
#[test] fn backward_search_finds_nearest_match_in_history() {
    let mut t = filled(100);
    let r = t.search(r"line1\d", GridPoint { line: 9, col: 19 }, SearchDirection::Backward).unwrap().unwrap();
    assert_eq!(t.text_in_range(r), "line19"); assert!(r.start.line < 0);
}
#[test] fn search_without_match_returns_none() {
    let mut t = filled(100); assert_eq!(t.search("absent", GridPoint { line: 0, col: 0 }, SearchDirection::Forward).unwrap(), None);
}
#[test] fn search_rejects_bad_patterns() {
    let mut t = filled(10);
    assert_eq!(t.search(&"a".repeat(1_025), GridPoint { line: 0, col: 0 }, SearchDirection::Forward), Err(SearchError::PatternTooLong));
    assert!(matches!(t.search("(", GridPoint { line: 0, col: 0 }, SearchDirection::Forward), Err(SearchError::InvalidPattern(_))));
}
#[test] fn simple_and_line_selection_text() {
    let mut t = filled(100);
    t.set_selection(Some(TextRange { start: GridPoint { line: 0, col: 0 }, end: GridPoint { line: 0, col: 4 } }), SelectionKind::Simple);
    assert_eq!(t.selection_text().as_deref(), Some("line2"));
    t.set_selection(Some(TextRange { start: GridPoint { line: 0, col: 2 }, end: GridPoint { line: 1, col: 2 } }), SelectionKind::Line);
    assert_eq!(t.selection_text().as_deref(), Some("line20\nline21"));
    t.set_selection(None, SelectionKind::Simple); assert_eq!(t.selection_text(), None);
}
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-term --test history` · Expected: FAIL.
- [ ] **Step 3: Implementar** `history.rs` y los métodos (conversión `GridPoint` ⇄ `alacritty_terminal::index::Point` confinada a `history.rs`).
- [ ] **Step 4: Verificar que pasan** — Run: `cargo test -p dolf-term` · Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(term): expose scrollback, regex search and selection"`.

---

### Task 14: `dolf-session` — `Session` (hilos, eventos coalescidos, cierre acotado)

**Files:**
- Create: `crates/dolf-session/src/{session.rs,threads.rs,event.rs}`; Modify: `src/lib.rs`, `Cargo.toml` (deps: `dolf-conpty`, `dolf-term`, `thiserror`, `tracing`)
- Test: `crates/dolf-session/tests/common/mod.rs`, `crates/dolf-session/tests/session.rs`

**Interfaces:**
- Consumes: `Pty`, `SpawnRequest`, `PtySize`, `PtyReader`, `PtyWriter`, `ProcessHandle`, `PtyError` (Tasks 7-8); `Terminal`, `GridSize`, `TerminalConfig`, `TerminalEvent`, `KeyEvent`, `encode_key`, `encode_paste` (Tasks 9-12).
- Produces:
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)] pub struct SessionId(pub u64);`
  - `#[derive(Debug, Clone)] pub struct SessionSpec { pub program: PathBuf, pub args: Vec<OsString>, pub cwd: Option<PathBuf>, pub size: GridSize, pub terminal: TerminalConfig }`
  - `#[derive(Debug, Clone, PartialEq, Eq)] pub enum ExitStatus { Exited(u32), Killed, Failed(String) }` — `Killed` = DolfTerm tuvo que terminar el proceso tras el plazo; `Failed` = error interno o pánico.
  - `#[derive(Debug, Clone, PartialEq, Eq)] pub enum SessionEvent { Output(SessionId), TitleChanged(SessionId, String), TitleReset(SessionId), Bell(SessionId), ClipboardStore(SessionId, String), Exited(SessionId, ExitStatus) }`
  - `#[derive(Debug, Clone, PartialEq, Eq)] pub enum SessionState { Running, Closing, Exited(ExitStatus) }`
  - `#[derive(Debug, thiserror::Error)] pub enum SessionError { Spawn(#[from] PtyError), InputBackpressure, Closed }`
  - `pub const CLOSE_GRACE: Duration = Duration::from_secs(3); pub const CLOSE_LIMIT: Duration = Duration::from_secs(5); pub const INPUT_QUEUE: usize = 256; pub const READ_CHUNK: usize = 65_536;`
  - `pub struct Session` (`#[derive(Debug)]` manual):
    `spawn(id: SessionId, spec: SessionSpec, events: Sender<SessionEvent>) -> Result<Session, SessionError>`, `id()`, `pid() -> u32`,
    `write(&self, bytes: Vec<u8>) -> Result<(), SessionError>` (`try_send`; `Full` ⇒ `InputBackpressure`, desconectado ⇒ `Closed`),
    `send_key(&self, ev: &KeyEvent) -> Result<(), SessionError>` (codifica con los modos actuales; tecla sin codificación ⇒ `Ok(())`),
    `paste(&self, text: &str) -> Result<(), SessionError>`, `resize(&self, size: GridSize) -> Result<(), SessionError>`,
    `with_terminal<R>(&self, f: impl FnOnce(&mut Terminal) -> R) -> R` (pone `wake_pending = false`, aplica `flush_expired_sync(Instant::now())`, tolera mutex envenenado con `PoisonError::into_inner`),
    `state(&self) -> SessionState`, `begin_close(&self)` (no bloquea, idempotente), `close(self) -> ExitStatus` (= `begin_close` + unir hilos; vuelve en ≤ `CLOSE_LIMIT`).
    `Drop`: si no se cerró, `begin_close` y unir hilos.
  - Entorno añadido en `SpawnRequest.env`: `TERM_PROGRAM=DolfTerm`, `TERM_PROGRAM_VERSION=<CARGO_PKG_VERSION>`, `COLORTERM=truecolor`, `DOLFTERM_SESSION=<id>`.
  - Hilos (`threads.rs`, nombres `dolf-reader-<id>`, `dolf-control-<id>`, `dolf-waiter-<id>`; pilas 256/128/64 KiB; cuerpo dentro de `catch_unwind` ⇒ pánico se convierte en `Control::Failed(msg)`):
    - **reader**: bucle `read` de `READ_CHUNK` → lock terminal → `advance` → toma respuestas y eventos → unlock → respuestas a control como `Control::Write`, eventos mapeados a `SessionEvent`, `Output` sólo si `wake_pending.swap(true)` era `false`; si el plazo de sync pasó de `None` a `Some`, envía `Control::SyncArmed`. EOF/error ⇒ `Control::ReaderDone` y termina.
    - **waiter**: `ProcessHandle::wait(None)` ⇒ `Control::ProcessExited(code)`.
    - **control**: posee `Pty` y `PtyWriter`. `recv_timeout(plazo de sync)` o `recv()`. `Write` ⇒ `write_all`; `Resize` ⇒ `pty.resize` + `terminal.resize` bajo el mismo lock; plazo vencido ⇒ `flush_expired_sync` + `Output` coalescido; `ProcessExited(code)` ⇒ `close_console`; `Close` ⇒ estado `Closing`, lanza un hilo efímero `dolf-killer-<id>` que hace `wait(Some(CLOSE_GRACE))` y si no terminó `terminate(1)` (y marca `Killed`), luego `close_console`. Cuando tiene `ProcessExited` **y** `ReaderDone` (o `Failed`), fija `SessionState::Exited`, envía `SessionEvent::Exited` una sola vez y termina. Secuencia exacta: §5.2 de la spec.

- [ ] **Step 1: Tests que fallan**

`tests/common/mod.rs`: `pub fn cmd() -> PathBuf`; `pub fn spec(program, args, cols, rows) -> SessionSpec`; `pub fn wait_screen(s: &Session, pred: impl Fn(&str) -> bool, timeout: Duration) -> bool` (sondea `with_terminal(|t| t.screen_text())` cada 20 ms: aceptable sólo en tests); `pub fn wait_exit(rx: &Receiver<SessionEvent>, id, timeout) -> Option<ExitStatus>`.

```rust
#[test] fn runs_command_and_reports_exit() {
    let (tx, rx) = mpsc::channel();
    let s = Session::spawn(SessionId(1), spec(cmd(), &["/c", "echo session-marker"], 80, 24), tx).unwrap();
    assert_eq!(wait_exit(&rx, SessionId(1), Duration::from_secs(10)), Some(ExitStatus::Exited(0)));
    assert!(s.with_terminal(|t| t.screen_text()).contains("session-marker"));
    assert_eq!(s.state(), SessionState::Exited(ExitStatus::Exited(0)));
    assert_eq!(s.close(), ExitStatus::Exited(0));
}
#[test] fn exit_code_is_propagated() {
    let (tx, rx) = mpsc::channel();
    let _s = Session::spawn(SessionId(2), spec(cmd(), &["/c", "exit 3"], 80, 24), tx).unwrap();
    assert_eq!(wait_exit(&rx, SessionId(2), Duration::from_secs(10)), Some(ExitStatus::Exited(3)));
}
#[test] fn interactive_input_and_resize() {
    let (tx, _rx) = mpsc::channel();
    let s = Session::spawn(SessionId(3), spec(cmd(), &["/q", "/k"], 100, 30), tx).unwrap();
    s.write(b"set /a 40+2\r".to_vec()).unwrap();
    assert!(wait_screen(&s, |t| t.contains("42"), Duration::from_secs(10)));
    s.resize(GridSize::new(133, 40)).unwrap();
    s.write(b"mode con\r".to_vec()).unwrap();
    assert!(wait_screen(&s, |t| t.contains("133"), Duration::from_secs(10)));
    assert!(matches!(s.close(), ExitStatus::Exited(_) | ExitStatus::Killed));
}
#[test] fn session_environment_is_set() {
    let (tx, rx) = mpsc::channel();
    let s = Session::spawn(SessionId(7), spec(cmd(), &["/c", "echo %TERM_PROGRAM%-%DOLFTERM_SESSION%-%COLORTERM%"], 80, 24), tx).unwrap();
    wait_exit(&rx, SessionId(7), Duration::from_secs(10)).unwrap();
    assert!(s.with_terminal(|t| t.screen_text()).contains("DolfTerm-7-truecolor"));
}
// Review Focus #1
#[test] fn close_is_bounded_for_unresponsive_child() {
    let (tx, _rx) = mpsc::channel();
    let s = Session::spawn(SessionId(4), spec(cmd(), &["/c", "for /l %i in (0,0,1) do @ping -n 2 127.0.0.1 >nul"], 80, 24), tx).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let pid = s.pid(); let t = Instant::now();
    let status = s.close();
    assert!(t.elapsed() <= CLOSE_LIMIT, "close took {:?}", t.elapsed());
    assert!(matches!(status, ExitStatus::Exited(_) | ExitStatus::Killed));
    assert!(!process_is_alive(pid)); // helper in common: OpenProcess via dolf-conpty test helper or `tasklist /FI "PID eq <pid>"`
}
// Review Focus #3
#[test] fn output_wakeups_are_coalesced_under_flood() {
    let (tx, rx) = mpsc::channel();
    let s = Session::spawn(SessionId(5), spec(cmd(), &["/c", "for /l %i in (0,0,1) do @echo flood"], 80, 24), tx).unwrap();
    std::thread::sleep(Duration::from_secs(1));
    let outputs = rx.try_iter().filter(|e| matches!(e, SessionEvent::Output(_))).count();
    assert_eq!(outputs, 1, "expected one pending wakeup without consumer reads");
    s.with_terminal(|_| ());
    std::thread::sleep(Duration::from_millis(300));
    assert!(rx.try_iter().any(|e| matches!(e, SessionEvent::Output(_))));
    s.close();
}
#[test] fn title_and_bell_events_are_forwarded() {
    let (tx, rx) = mpsc::channel();
    let ps = r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe";
    let _s = Session::spawn(SessionId(6), spec(ps.into(), &["-NoProfile", "-Command", "[Console]::Write([char]27 + ']0;dolf-title' + [char]7 + [char]7)"], 80, 24), tx).unwrap();
    wait_exit(&rx, SessionId(6), Duration::from_secs(15)).unwrap();
    // events emitted before Exited are still in the channel history: collect them in wait_exit
}
```
(`wait_exit` devuelve también los eventos vistos; el último test comprueba que contienen `TitleChanged(SessionId(6), "dolf-title")` y `Bell(SessionId(6))`. Ajustar la firma del helper: `wait_exit(...) -> Option<(ExitStatus, Vec<SessionEvent>)>` y usarla igual en todos los tests.)

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-session --test session` · Expected: FAIL (no compila).
- [ ] **Step 3: Implementar** `event.rs`, `threads.rs`, `session.rs` según Interfaces y §5.2-5.3 de la spec. Log de cada transición de estado con `tracing::debug!(session = id.0, ...)` sin contenido.
- [ ] **Step 4: Verificar que pasan** — Run: `cargo test -p dolf-session` · Expected: PASS. Repetir 3 veces seguidas para descartar tests intermitentes: `for i in 1 2 3; do cargo test -p dolf-session || break; done`.
- [ ] **Step 5: Commit** — `git commit -m "feat(session): run terminal sessions with coalesced events and bounded shutdown"`.

---

### Task 15: `dolf-session` — `SessionManager` y aislamiento de fallos

**Files:**
- Create: `crates/dolf-session/src/manager.rs`; Modify: `src/session.rs` (gancho de test), `src/lib.rs`
- Test: `crates/dolf-session/tests/manager.rs`, módulo `tests` en `session.rs`

**Interfaces:**
- Consumes: `Session`, `SessionSpec`, `SessionId`, `SessionEvent`, `ExitStatus`, `SessionError` (Task 14).
- Produces: `#[derive(Debug)] pub struct SessionManager` con
  `new(events: Sender<SessionEvent>) -> Self`, `spawn(&mut self, spec: SessionSpec) -> Result<SessionId, SessionError>` (ids desde 1, monótonos, nunca reutilizados), `get(&self, id: SessionId) -> Option<&Session>`, `ids(&self) -> Vec<SessionId>` (orden ascendente), `len(&self) -> usize`, `close(&mut self, id: SessionId) -> Option<ExitStatus>`, `reap(&mut self, id: SessionId) -> Option<ExitStatus>` (elimina una sesión ya `Exited`; si sigue viva devuelve `None` y no la toca), `close_all(&mut self)` (llama a `begin_close` en todas y luego las une: cierre en paralelo).
  Gancho de fallo: `#[cfg(test)] Control::InjectPanic` que hace entrar en pánico al hilo de control.

- [ ] **Step 1: Tests que fallan**

```rust
#[test] fn sessions_are_isolated() {
    let (tx, rx) = mpsc::channel(); let mut m = SessionManager::new(tx);
    let ids: Vec<_> = (0..8).map(|i| m.spawn(spec(cmd(), &["/c", &format!("echo only-{i}")], 80, 24)).unwrap()).collect();
    for _ in 0..8 { wait_any_exit(&rx, Duration::from_secs(20)).unwrap(); }
    for (i, id) in ids.iter().enumerate() {
        let text = m.get(*id).unwrap().with_terminal(|t| t.screen_text());
        assert!(text.contains(&format!("only-{i}")));
        for j in (0..8).filter(|j| *j != i) { assert!(!text.contains(&format!("only-{j}"))); }
    }
}
#[test] fn ids_are_monotonic_and_never_reused() {
    let (tx, rx) = mpsc::channel(); let mut m = SessionManager::new(tx);
    let a = m.spawn(spec(cmd(), &["/c", "exit 0"], 80, 24)).unwrap();
    wait_any_exit(&rx, Duration::from_secs(10)).unwrap();
    assert_eq!(m.reap(a), Some(ExitStatus::Exited(0)));
    let b = m.spawn(spec(cmd(), &["/c", "exit 0"], 80, 24)).unwrap();
    assert!(b > a); assert_eq!(m.get(a).map(|_| ()), None);
}
#[test] fn reap_leaves_running_sessions_alone() {
    let (tx, _rx) = mpsc::channel(); let mut m = SessionManager::new(tx);
    let id = m.spawn(spec(cmd(), &["/q", "/k"], 80, 24)).unwrap();
    assert_eq!(m.reap(id), None); assert_eq!(m.len(), 1); m.close_all(); assert_eq!(m.len(), 0);
}
#[test] fn close_all_runs_in_parallel() {
    let (tx, _rx) = mpsc::channel(); let mut m = SessionManager::new(tx);
    for _ in 0..8 { m.spawn(spec(cmd(), &["/c", "for /l %i in (0,0,1) do @ping -n 2 127.0.0.1 >nul"], 80, 24)).unwrap(); }
    std::thread::sleep(Duration::from_millis(300));
    let t = Instant::now(); m.close_all();
    assert!(t.elapsed() < Duration::from_secs(7), "close_all took {:?}", t.elapsed());
}
// session.rs (unit test, cfg(test) hook)
#[test] fn control_thread_panic_fails_only_that_session() {
    let (tx, rx) = mpsc::channel();
    let bad = Session::spawn(SessionId(1), test_spec_interactive(), tx.clone()).unwrap();
    let good = Session::spawn(SessionId(2), test_spec_interactive(), tx).unwrap();
    bad.inject_panic();
    let ev = recv_until(&rx, |e| matches!(e, SessionEvent::Exited(SessionId(1), _)), Duration::from_secs(10)).unwrap();
    assert!(matches!(ev, SessionEvent::Exited(_, ExitStatus::Failed(_))));
    good.write(b"set /a 40+2\r".to_vec()).unwrap();
    assert!(wait_screen(&good, |t| t.contains("42"), Duration::from_secs(10)));
    drop(bad); good.close();
}
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-session` · Expected: FAIL.
- [ ] **Step 3: Implementar** `manager.rs` e `inject_panic` (`#[cfg(test)]`). Si el pánico ocurre en el hilo de control, el reader y el waiter deben terminar igualmente: el `Drop` del estado de control (guardia RAII) cierra la pseudoconsola y termina el proceso.
- [ ] **Step 4: Verificar que pasan** — Run: `cargo test -p dolf-session` · Expected: PASS (3 ejecuciones seguidas).
- [ ] **Step 5: Commit** — `git commit -m "feat(session): add multi-session manager with parallel shutdown and fault isolation"`.

---

### Task 16: `dolf-probe` y pruebas de compatibilidad de shells y herramientas

**Files:**
- Modify: `tools/dolf-probe/{Cargo.toml,src/main.rs}` (deps: `dolf-session`, `dolf-platform`, `dolf-config`, `dolf-diag`, `dolf-term`, `anyhow`)
- Create: `crates/dolf-session/tests/compat.rs` (dev-dep: `dolf-platform`)

**Interfaces:**
- Consumes: `SessionManager`/`Session` (Tasks 14-15), `discover_shells`, `default_shell`, `RealSystem`, `resolve_executable`, `harden_process`, `paths::config_file` (Tasks 3-5), `load_or_default` (Task 2).
- Produces: CLI `dolf-probe`:
  - `dolf-probe --list-shells` → una línea por perfil: `<name>\t<program> <args...>`.
  - `dolf-probe [--shell <NAME> | --program <PATH-or-NAME>] [--size <COLS>x<ROWS>] [--timeout-ms <N>] [--input <TEXT>] [-- <ARGS>...]` — sin `--shell` ni `--program` usa `default_shell(.., config.default_shell)`; `--program` pasa por `resolve_executable`; `--input` admite `\r`, `\n`, `\e` y se envía tras 300 ms; espera a la salida del proceso o al timeout (por defecto 10 000; al vencer, cierra la sesión); imprime `screen_text()` por stdout; código de salida = el del hijo, 124 en timeout, 2 en error de uso. Primera línea de `main`: `harden_process()`. Análisis de argumentos manual (sin crates de CLI).
  - `compat.rs`: un test por perfil, cada uno con `SKIP` si la shell no se encuentra. Comando enviado y criterio (el texto tecleado nunca contiene el resultado esperado):

| Test | Shell | Entrada | Espera en pantalla | Timeout |
|---|---|---|---|---|
| `compat_cmd` | Command Prompt | `set /a 6*7\r` | `42` | 10 s |
| `compat_windows_powershell` | Windows PowerShell | `6*7\r` | `42` | 20 s |
| `compat_pwsh` | PowerShell (7) | `6*7\r` | `42` | 20 s |
| `compat_git_bash` | Git Bash | `echo $((6*7))\r` | `42` | 20 s |
| `compat_wsl` | primera `WSL: *` | `echo $((6*7))\r` | `42` | 60 s |
| `compat_unicode_powershell` | Windows PowerShell | `[char]0x65E5 + [char]0x672C\r` | `日本` | 20 s |
| `compat_git_cli` | Command Prompt (si `git` resuelve) | `git --version\r` | `git version` | 15 s |
| `compat_python_cli` | Command Prompt (si `python` resuelve y no es el alias de la Store) | `python -c "print(6*7)"\r` | `42` | 15 s |
| `compat_ssh_cli` | Command Prompt (si `ssh` resuelve) | `ssh -V\r` | `OpenSSH` | 15 s |

  Cada test cierra la sesión al final y comprueba que `close()` vuelve en ≤ `CLOSE_LIMIT`. Los alias de App Execution de la Store (`%LOCALAPPDATA%\Microsoft\WindowsApps\python.exe`) se tratan como "no instalado".

- [ ] **Step 1: Escribir `compat.rs`** (tests que fallan por no compilar sin el helper `run_shell(profile, input, expect, timeout)`).
- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p dolf-session --test compat` · Expected: FAIL.
- [ ] **Step 3: Implementar** el helper y `dolf-probe`.
- [ ] **Step 4: Verificar**
  - Run: `cargo test -p dolf-session --test compat -- --nocapture` · Expected: PASS; las líneas `SKIP:` indican qué shells faltan (en esta máquina se espera `SKIP` para `pwsh` y `wsl`).
  - Run: `cargo run -p dolf-probe -- --list-shells` · Expected: al menos `Windows PowerShell`, `Command Prompt` y `Git Bash`.
  - Run: `cargo run -p dolf-probe -- --shell "Git Bash" --input "echo hola-dolf\r exit\r"` · Expected: la pantalla impresa contiene `hola-dolf`; código 0.
- [ ] **Step 5: Commit** — `git commit -m "feat(probe): add dolf-probe and shell/tool compatibility tests"`.

---

### Task 17: Benchmarks y presupuestos (`criterion`, `dolf-bench`, `cargo xtask bench`)

**Files:**
- Create: `crates/dolf-term/benches/parse.rs` (`[[bench]] name = "parse"`, `harness = false`; dev-dep `criterion`)
- Modify: `tools/dolf-bench/{Cargo.toml,src/main.rs}`; Create: `tools/dolf-bench/src/{spawn.rs,throughput.rs,memory.rs,idle.rs,leak.rs}` (deps: `dolf-session`, `dolf-term`, `dolf-conpty`, `dolf-platform`, `serde`, `serde_json`, `anyhow`)
- Create: `benches/budgets.toml`, `xtask/src/budgets.rs`; Modify: `xtask/src/main.rs`, `xtask/Cargo.toml` (deps: `serde`, `serde_json`, `toml`)
- Test: módulo `tests` en `xtask/src/budgets.rs`

**Interfaces:**
- Consumes: todo lo anterior; `current_process_metrics` (Task 6).
- Produces:
  - Criterion: grupos `parse_ascii` (1 MiB de líneas imprimibles de 80 columnas con `\r\n`) y `parse_sgr` (1 MiB repitiendo `\x1b[38;2;{r};{g};{b}mx` con valores variados), ambos con `Throughput::Bytes(1 << 20)`, sobre un `Terminal` de 120×40 creado fuera del bucle medido.
  - `dolf-bench <spawn|throughput|memory|idle|leak|all>` imprime un objeto JSON plano `{"<metric>": <f64>, ...}` con las claves de `benches/budgets.toml`:
    - `spawn`: 20 ejecuciones de `cmd /c echo x` (tras 3 de calentamiento); tiempo desde `Pty::spawn` hasta el primer byte leído; `spawn_first_byte_p95_ms`.
    - `throughput`: archivo temporal de 50 MiB de líneas ASCII; `cmd /c type <archivo>` vía `Session`; bytes del archivo / tiempo hasta `Exited`; `pty_throughput_mb_s`.
    - `memory`: `idle_one_session_private_mib` (memoria privada del proceso con 1 sesión `cmd /q /k` en reposo tras 2 s), `per_session_private_mib` ((memoria con 5 sesiones − con 1) / 4), `scrollback_10k_120_mib` (delta de memoria privada al llenar un `Terminal` de 120×40 con scrollback 10 000 con 10 040 líneas de 120 caracteres).
    - `idle`: 4 sesiones `cmd /q /k`, 1 s de asentamiento, delta de `cpu_time` del proceso en 10 s; `idle_cpu_ms_10s_4_sessions`.
    - `leak`: 20 ciclos de calentamiento y 200 ciclos de `spawn` + `close` de `cmd /c exit`; `leak_private_delta_mib`, `leak_handle_delta`.
  - `benches/budgets.toml` (valores de §6 de la spec):

```toml
parse_ascii_mb_s = { min = 200.0 }
parse_sgr_mb_s = { min = 50.0 }
spawn_first_byte_p95_ms = { max = 200.0 }
pty_throughput_mb_s = { min = 20.0 }
idle_one_session_private_mib = { max = 15.0 }
per_session_private_mib = { max = 3.0 }
scrollback_10k_120_mib = { max = 35.0 }
idle_cpu_ms_10s_4_sessions = { max = 10.0 }
leak_private_delta_mib = { max = 2.0 }
leak_handle_delta = { max = 10.0 }
```

  - `xtask/src/budgets.rs`: `#[derive(Debug, Deserialize)] pub struct Bound { pub min: Option<f64>, pub max: Option<f64> }`, `#[derive(Debug, PartialEq)] pub struct Violation { pub metric: String, pub value: Option<f64>, pub bound: String }`, `pub fn check(report: &BTreeMap<String, f64>, budgets: &BTreeMap<String, Bound>) -> Vec<Violation>` (métrica ausente en el informe ⇒ violación con `value: None`); `pub fn criterion_mb_s(estimates_json: &str) -> anyhow::Result<f64>` (lee `mean.point_estimate` en ns por iteración de 1 MiB ⇒ MB/s con MB = 10⁶ bytes).
  - `cargo xtask bench`: ejecuta `cargo bench -p dolf-term --bench parse`, lee `target/criterion/parse_ascii/new/estimates.json` y `parse_sgr/...`, ejecuta `cargo run --release -p dolf-bench -- all`, fusiona, escribe `target/bench/report.json`, imprime una tabla `metric | value | bound | OK/FAIL` y sale con 1 si hay violaciones.

- [ ] **Step 1: Tests que fallan** (`budgets.rs`)

```rust
#[test] fn within_bounds_has_no_violations() {
    let b = toml::from_str::<BTreeMap<String, Bound>>("a = { min = 10.0 }\nb = { max = 5.0 }").unwrap();
    let r = BTreeMap::from([("a".to_string(), 12.0), ("b".to_string(), 5.0)]);
    assert!(check(&r, &b).is_empty());
}
#[test] fn out_of_bounds_and_missing_metrics_are_violations() {
    let b = toml::from_str::<BTreeMap<String, Bound>>("a = { min = 10.0 }\nb = { max = 5.0 }\nc = { max = 1.0 }").unwrap();
    let r = BTreeMap::from([("a".to_string(), 9.9), ("b".to_string(), 5.1)]);
    let v = check(&r, &b);
    assert_eq!(v.iter().map(|x| x.metric.as_str()).collect::<Vec<_>>(), ["a", "b", "c"]);
    assert_eq!(v[2].value, None);
}
#[test] fn criterion_estimate_converts_to_mb_per_second() {
    // 1 MiB in 5_000_000 ns => 1_048_576 / 0.005 s = 209.7152 MB/s
    let json = r#"{"mean":{"point_estimate":5000000.0}}"#;
    assert!((criterion_mb_s(json).unwrap() - 209.7152).abs() < 1e-6);
}
```

- [ ] **Step 2: Verificar que fallan** — Run: `cargo test -p xtask` · Expected: FAIL.
- [ ] **Step 3: Implementar** `budgets.rs`, el subcomando `bench`, `parse.rs` y `dolf-bench`.
- [ ] **Step 4: Verificar**
  - Run: `cargo test -p xtask` · Expected: PASS.
  - Run: `cargo xtask bench` · Expected: tabla completa y código 0. **Si algún presupuesto falla, no se relaja el presupuesto**: se informa del valor medido y se abre una tarea de optimización (o se propone al responsable de arquitectura cambiar §6 con justificación medida).
- [ ] **Step 5: Commit** — `git commit -m "perf: add parser and system benchmarks with budget enforcement"`.

---

### Task 18: Auditoría técnica de cierre de las Fases 1-2

**Files:**
- Modify: `docs/architecture/ARCHITECTURE.md` (registro de decisiones §12, valores medidos en §6), `docs/roadmap.md` (estado)
- Create: `docs/audits/2026-fase-1-2.md`

**Interfaces:**
- Consumes: todo el workspace.

- [ ] **Step 1: Verificación completa** — Run: `cargo xtask ci` y `cargo xtask bench` · Expected: ambos con código 0. Guardar `target/bench/report.json` en el informe de auditoría.
- [ ] **Step 2: Auditoría de `unsafe`** — Run: `rg -n "unsafe" crates tools xtask` · Expected: aparece sólo en `dolf-platform` y `dolf-conpty`, y cada bloque tiene `// SAFETY:` que justifica validez de punteros, tamaños de buffer, propiedad de handles y vida de las listas de atributos. Registrar en el informe cada función `unsafe` y su invariante.
- [ ] **Step 3: Auditoría de logs** — Run: `rg -n "tracing::(trace|debug|info|warn|error)|(trace|debug|info|warn|error)!\(" crates tools` · Expected: ningún log incluye bytes del PTY, texto de pantalla, entrada, entorno, portapapeles ni argumentos (§4.5).
- [ ] **Step 4: Revisión independiente** — usar `superpowers:requesting-code-review` sobre toda la rama, pidiendo expresamente revisar los 5 puntos de *Review Focus* y §5.2 (secuencia de cierre). Resolver o documentar cada hallazgo.
- [ ] **Step 5: Prueba manual de humo** con `dolf-probe` en cada shell instalada (incluida una app interactiva: `dolf-probe --shell "Git Bash" --input "vim --version | head -1\r exit\r"` si `vim` está disponible en Git Bash). Anotar resultados en el informe.
- [ ] **Step 6: Actualizar documentación** — valores medidos en §6, nuevas decisiones en §12, estado de Fases 1-2 en `docs/roadmap.md`.
- [ ] **Step 7: Commit y etiqueta**

```bash
git add -A
git commit -m "docs: phase 1-2 technical audit"
git tag fase-2
```
