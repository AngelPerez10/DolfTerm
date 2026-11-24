# DolfTerm

Terminal nativo de alto rendimiento para **Windows 11** (22H2+), escrito en Rust, pensado para
trabajar con agentes de programación (Claude Code, Codex CLI, Gemini CLI, Copilot CLI, OpenCode)
y con analítica de uso local.

> Estado: **Fases 1-2 completadas** (base técnica y núcleo del terminal: ConPTY, emulación VT,
> sesiones). La interfaz gráfica llega en la Fase 3. Ver el [roadmap](docs/roadmap.md).

## Requisitos

- Windows 11 22H2 o posterior (build ≥ 22621)
- Rust 1.100.0 con target `x86_64-pc-windows-msvc` (fijado en `rust-toolchain.toml`)
- [`cargo-deny`](https://github.com/EmbarkStudios/cargo-deny) para `cargo xtask ci`

## Comandos

```powershell
cargo xtask ci          # fmt, clippy (pedantic), tests y cargo-deny
cargo xtask bench       # benchmarks contra los presupuestos de benches/budgets.toml
cargo run -p dolf-probe -- --list-shells
cargo run -p dolf-probe -- --shell "Command Prompt" --input "echo hola\r\nexit\r\n"
```

## Documentación

- [Arquitectura](docs/architecture/ARCHITECTURE.md): módulos, decisiones, presupuestos y seguridad
- [Roadmap](docs/roadmap.md)
- [Referencia visual](docs/design/REFERENCIA-VISUAL.md)
- [Auditoría de las Fases 1-2](docs/audits/2026-fase-1-2.md)
