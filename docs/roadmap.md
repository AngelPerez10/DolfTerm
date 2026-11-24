# DolfTerm — Roadmap

Fuente técnica: [`docs/architecture/ARCHITECTURE.md`](architecture/ARCHITECTURE.md).
Cada fase tiene su propio plan en `docs/superpowers/plans/` y termina con una **auditoría
técnica** (revisión de todo el código de la fase, `cargo xtask ci` + `cargo xtask bench` en
verde, actualización del registro de decisiones). No se empieza una fase sin cerrar la anterior.

| Fase | Objetivo | Criterio de salida | Plan |
|---|---|---|---|
| **1. Base técnica** | Workspace, toolchain fijado, lints, `cargo-deny`, `xtask ci`, configuración, logging, hardening, utilidades de plataforma | `cargo xtask ci` en verde; quoting y resolución de ejecutables probados | `2026-11-24-fase-1-2-nucleo-terminal.md` (tareas 1-6) — **completada** |
| **2. Núcleo del terminal** | ConPTY, sesiones, emulación VT, teclado/pegado, scrollback/búsqueda/selección, multisesión, `dolf-probe`, benchmarks de sistema | cmd, PowerShell 5.1, PowerShell 7, Git Bash y WSL (los instalados) funcionan en `dolf-probe`; presupuestos de Fase 2 (§6) cumplidos; auditoría superada | mismo plan (tareas 7-18) — **completada** (tag `fase-2`, auditoría en `docs/audits/2026-fase-1-2.md`). Presupuestos revisados en D13/D14 |
| **3. Interfaz** | Spike y decisión de framework UI (con la referencia visual), renderer GPU del grid, ventana, pestañas/paneles, selección con ratón, portapapeles, `win32-input-mode`, fidelidad a la referencia | Presupuestos de Fase 3 (arranque, latencia, memoria GUI); revisión visual contra la referencia aprobada por el usuario | por escribir (referencia visual ya recibida) |
| **4. Agentes** | Inventario verificado de fuentes de datos por proveedor (Claude Code, Codex CLI, Gemini CLI, Copilot CLI, OpenCode), detección por árbol de procesos, adaptadores aislados, modelo de métricas con `source`/`confidence` | Cada adaptador con fixtures reales; sobrecoste ≤ 1 % CPU / 5 MiB; la app funciona igual sin agentes | por escribir |
| **5. Analítica** | `dolf-store` (SQLite WAL), agregados diarios/mensuales, heatmap, estimación de costes con tabla de precios versionada, vistas de la UI | Exactitud verificada contra fixtures; la base de datos no se crea sin agentes | por escribir |
| **6. Optimización y release** | Perfilado de memoria/CPU, auditoría de seguridad (incl. `unsafe`), matriz de compatibilidad (Windows 11 22H2, 23H2, 24H2 y 25H2; apps TUI: vim, htop vía WSL, ssh, python REPL, node, git), evaluación de `conpty.dll`/`OpenConsole.exe` redistribuible, empaquetado (MSIX o instalador), firma | Todos los presupuestos; sin hallazgos críticos; instalador probado en máquina limpia | por escribir |

## Entradas pendientes del usuario

- **Referencia visual**: recibida e inventariada en [`design/REFERENCIA-VISUAL.md`](design/REFERENCIA-VISUAL.md). Falta copiar las capturas originales a `design/` en la raíz del repo.
- Por aclarar en la Fase 3: qué hace el icono de globo de la barra superior; fuente monoespaciada del terminal.
- **Licencia** del proyecto (de momento proyecto personal, sólo dependencias permisivas).
