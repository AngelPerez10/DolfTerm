# DolfTerm

Terminal nativo de alto rendimiento para **Windows 11** (22H2+), escrito en Rust, pensado para
trabajar con agentes de programación (Claude Code, Codex CLI, Gemini CLI, Copilot CLI, OpenCode)
y con analítica de uso local.

> Estado: **Fases 1-2 completadas** (base técnica y núcleo del terminal) y **hito 3.1 de la
> Fase 3 completado**: ya hay una ventana con un terminal de una pestaña. Selección y
> copiar/pegar llegan en el 3.2, y las pestañas en el 3.3. Ver el [roadmap](docs/roadmap.md).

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
