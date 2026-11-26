# DolfTerm

Terminal nativo de alto rendimiento para **Windows 11** (22H2+), escrito en Rust, pensado para
trabajar con agentes de programación (Claude Code, Codex CLI, Gemini CLI, Copilot CLI, OpenCode)
y con analítica de uso local.

> Estado: **Fases 1-2 completadas** (base técnica y núcleo del terminal) y **hitos 3.2a y 3.2b de
> la Fase 3 completados**: ventana con un terminal de una pestaña, selección con ratón,
> portapapeles, scrollback, ratón para TUIs, teclado completo, IME y emoji en color. Siguen el
> chrome (pestañas, barra de título, sidebar) y la búsqueda en el 3.3.
> Ver el [roadmap](docs/roadmap.md).

## Requisitos

- Windows 11 22H2 o posterior (build ≥ 22621)
- Rust 1.100.0 con target `x86_64-pc-windows-msvc` (fijado en `rust-toolchain.toml`)
- [`cargo-deny`](https://github.com/EmbarkStudios/cargo-deny) para `cargo xtask ci`

## Ejecutar

```powershell
cargo run --release -p dolf-app     # compila y abre DolfTerm (binario dolfterm)
```

- **Configuración**: `%APPDATA%\DolfTerm\config.toml`. Ejemplo con carpeta de arranque (usa
  una cadena literal de TOML, con comillas simples, para no escapar las barras):

  ```toml
  starting_directory = 'C:\ruta\a\mi\carpeta'
  ```

  Si no se define, o la carpeta no existe, el shell arranca en la carpeta del perfil.
- **Flags**: `--config <ruta>` usa otro archivo de configuración y `--log-dir <carpeta>` escribe
  los logs en otra carpeta (ambas rutas absolutas).
- **Smart App Control**: Windows 11 puede bloquear binarios sin firmar compilados localmente
  (SAC). Los binarios de release se firmarán en la Fase 6; mientras tanto hay que tener SAC
  desactivado para ejecutar DolfTerm.

## Atajos y ratón

| Acción | Cómo |
|---|---|
| Copiar | `Ctrl+C` **con** selección; `Ctrl+Shift+C`; `Ctrl+Insert` |
| Interrumpir (`^C`) | `Ctrl+C` **sin** selección |
| Pegar | `Ctrl+V`; `Ctrl+Shift+V`; `Shift+Insert` |
| Clic derecho | Con selección, la copia y la quita; sin selección, pega |
| Copiar al seleccionar | Activado: al soltar el botón la selección ya está en el portapapeles |
| Seleccionar | Arrastrar; doble clic = palabra; triple clic = línea; `Alt`+arrastrar = bloque |
| Ampliar selección | `Shift`+clic |
| Aplicación con ratón (TUI) | El ratón va a la aplicación; `Shift` fuerza la selección local |
| Rueda | Desplaza el historial; con el ratón activado por la aplicación se le reporta a ella; en pantalla alternativa sin ratón (`less`, `vim`) se envían flechas |
| Historial con teclado | `Shift+PageUp` / `Shift+PageDown`; `Ctrl+Shift+Up` / `Ctrl+Shift+Down` (una línea); `Ctrl+Shift+Home` / `Ctrl+Shift+End` (inicio / final) |

**Teclado, IME y emoji** (hito 3.2b):

- **Teclado completo**: cuando la aplicación de consola lo pide (`win32-input-mode`, como hacen
  PowerShell y cmd bajo ConPTY), DolfTerm envía cada pulsación con todos sus datos: teclas
  muertas (´+e), `AltGr` (@), Alt+numpad (Alt+0233), teclado numérico y `Ctrl+C` que interrumpe.
- **IME**: la composición (japonés, chino, coreano) se ve en el cursor y la ventana de
  candidatos aparece a su lado. Sólo se envía el texto confirmado; Esc cancela sin enviar nada.
- **Emoji en color**: se dibujan desde un atlas de color que sólo existe mientras haya emoji en
  pantalla, así que sin ellos no cuesta memoria. Las familias sin un glifo usan el respaldo de
  fuentes del sistema.

**Pegado seguro**: un texto con saltos de línea (incluido uno final) pide confirmación, con una
vista previa de hasta 5 líneas, salvo que la aplicación haya activado *bracketed paste*. El botón
por defecto es Cancelar. Un pegado de más de 4 MiB se rechaza con un aviso.

## Comandos

```powershell
cargo xtask ci          # fmt, clippy (pedantic), tests, cargo-deny y shaders --check
cargo xtask bench       # benchmarks contra los presupuestos de benches/budgets.toml
cargo run -p dolf-probe -- --list-shells
cargo run -p dolf-probe -- --shell "Command Prompt" --input "echo hola\r\nexit\r\n"
```

## Documentación

- [Arquitectura](docs/architecture/ARCHITECTURE.md): módulos, decisiones, presupuestos y seguridad
- [Roadmap](docs/roadmap.md)
- [Referencia visual](docs/design/REFERENCIA-VISUAL.md)
- [Auditoría de las Fases 1-2](docs/audits/2026-fase-1-2.md)
