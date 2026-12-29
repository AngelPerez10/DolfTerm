# DolfTerm — Roadmap

Fuente técnica: [`docs/architecture/ARCHITECTURE.md`](architecture/ARCHITECTURE.md).
Cada fase tiene su propio plan en `docs/superpowers/plans/` y termina con una **auditoría
técnica** (revisión de todo el código de la fase, `cargo xtask ci` + `cargo xtask bench` en
verde, actualización del registro de decisiones). No se empieza una fase sin cerrar la anterior.

| Fase | Objetivo | Criterio de salida | Plan |
|---|---|---|---|
| **1. Base técnica** | Workspace, toolchain fijado, lints, `cargo-deny`, `xtask ci`, configuración, logging, hardening, utilidades de plataforma | `cargo xtask ci` en verde; quoting y resolución de ejecutables probados | `2026-11-24-fase-1-2-nucleo-terminal.md` (tareas 1-6) — **completada** |
| **2. Núcleo del terminal** | ConPTY, sesiones, emulación VT, teclado/pegado, scrollback/búsqueda/selección, multisesión, `dolf-probe`, benchmarks de sistema | cmd, PowerShell 5.1, PowerShell 7, Git Bash y WSL (los instalados) funcionan en `dolf-probe`; presupuestos de Fase 2 (§6) cumplidos; auditoría superada | mismo plan (tareas 7-18) — **completada** (tag `fase-2`, auditoría en `docs/audits/2026-fase-1-2.md`). Presupuestos revisados en D13/D14 |
| **3. Interfaz** | Spike y decisión de framework UI (con la referencia visual), renderer GPU del grid, ventana, pestañas/paneles, selección con ratón, portapapeles, `win32-input-mode`, fidelidad a la referencia | Presupuestos de Fase 3 (arranque, latencia, memoria GUI); revisión visual contra la referencia aprobada por el usuario | `2026-11-25-fase-3-1-terminal-en-ventana.md` (hito 3.1) — **hito 3.1 completado**: terminal usable de una pestaña (D25). 3.2a, 3.2b, 3.3a, 3.4 y 3.3b-1 (paneles) hechos; sigue el resto del 3.3b (abajo) |
| **4. Agentes** | Inventario verificado de fuentes de datos por proveedor, detección por árbol de procesos, adaptadores aislados | Cada adaptador comprobado con registros reales; sobrecoste ≤ 5 MiB y nada en reposo; la app funciona igual sin agentes | `2026-12-28-consumo-real-de-agentes.md` — **hecho para Claude Code y Codex**; Gemini, Copilot y OpenCode esperan a tener registros con los que comprobarlos |
| **5. Analítica** | Agregados por día y hora, mapa de calor, estimación de costes con tabla de precios versionada, vistas de la UI | Exactitud comprobada contra un recuento independiente; sin agentes no se crea la caché | mismo plan — **hecho** con una caché JSON en lugar de SQLite (D84) |
| **6. Optimización y release** | Perfilado de memoria/CPU, auditoría de seguridad (incl. `unsafe`), matriz de compatibilidad (Windows 11 22H2, 23H2, 24H2 y 25H2; apps TUI: vim, htop vía WSL, ssh, python REPL, node, git), evaluación de `conpty.dll`/`OpenConsole.exe` redistribuible, empaquetado (MSIX o instalador), firma | Todos los presupuestos; sin hallazgos críticos; instalador probado en máquina limpia | por escribir |

## Fase 3: estado y siguientes hitos

- **3.1 Terminal en ventana — completado.** Ventana nativa con renderer D3D11 + DirectWrite,
  teclado, *resize* en vivo, DPI, `starting_directory` y arnés de presupuestos de GUI
  (`gui_*` en `cargo xtask bench`). Ejecutar: `cargo run --release -p dolf-app`.
- **3.2a Selección, portapapeles y ratón — completado.** Selección con ratón (arrastre, palabra,
  línea, bloque), copiar/pegar con confirmación de pegados multilínea, scrollback con rueda y
  teclado, y ratón para TUIs. Seguridad S8-S11 y decisiones D32-D39 en la arquitectura.
- **3.2b Teclado, IME y emoji — completado.** `win32-input-mode` (teclado completo en
  PowerShell y cmd: teclas muertas, `AltGr`, Alt+numpad, teclado numérico), IME con IMM32
  (composición en el cursor), emoji en color desde un atlas de color perezoso y respaldo de
  fuentes, `ExtensionPointDisable` y `longPathAware`. S12-S15 y D40-D46 en la arquitectura.
  **Aplazado a un plan posterior:** el *backlog* de ventana (temporizador modal y similares) y el
  del 3.2a.
- **3.3a Chrome, pestañas y sidebar — completado.** Barra de título propia con Snap Layouts,
  pestañas multi-sesión (hasta 32; `Ctrl+Shift+T`, `Ctrl+Shift+W`, `Ctrl+Tab`), sidebar con las
  sesiones por carpeta y los agentes instalados, pipeline de logos, icono «Salto» y presupuesto
  nuevo de memoria por pestaña (5,3 MiB frente a 8). Enmiendas E3-E6 de la spec, S16-S19 y
  D47-D55 en la arquitectura. Memoria en reposo con el chrome: ~57 MiB (límite 60).
- **3.4 Vistas New session y Agent usage — completado** (antes que el 3.3b, enmienda E7).
  Pestañas de vista (`TabContent`): `+` y `Ctrl+Shift+T` abren New session (E9), con carpeta y
  selector de Windows, rama git desde `.git/HEAD` (E11), Open terminal, prompt de sólo lectura
  (E8) y selector de agente; el último agente y las carpetas recientes en `state.toml` con un
  único escritor. Agent usage con KPI, tokens por día, mapa de calor, modelos y agentes: estado
  vacío honesto en la app real y *fixture* sólo en debug. Enmiendas E7-E11, S21-S24 y D57-D66
  en la arquitectura; auditoría en [`audits/2026-fase-3-4.md`](audits/2026-fase-3-4.md).
  Memoria en reposo con una pestaña de terminal: ~55,5 MiB, igual o algo menos que en el 3.3a (límite 60).
- **Glifos de bloque y recuadro dibujados a mano — completado.** U+2500–U+259F se rasterizan a
  mano en el atlas y encajan sin rayas entre celdas (la mascota de Claude Code y su caja `╭─╮`
  se ven como en Windows Terminal); D67 en la arquitectura.
- **Estado de los agentes en la sidebar — completado.** Una pestaña con `claude.exe` o
  `codex.exe` muestra su logo y «Working»/«Done» (`OSC 9;4` o, sin él, la actividad de la salida),
  detectados por árbol de procesos sin timers en reposo; §4.13 y D68-D73 en la arquitectura.
- **3.3b-1 Paneles divididos — completado.** Hasta 8 paneles por pestaña, cada uno con su
  shell: `Alt+Shift+D`/`-`/`+` dividen, `Alt+flechas` mueven el foco, un clic enfoca el panel y
  la rueda desplaza el que está bajo el ratón, el separador se arrastra (mínimo 20 × 5 celdas,
  cursores de redimensionado), `Ctrl+Shift+W` y `exit` cierran el panel y la sidebar tiene una
  fila por panel. Enmienda E12 de la spec, §4.14 y D75-D80 en la arquitectura; auditoría en
  [`audits/2026-fase-3-3b-1.md`](audits/2026-fase-3-3b-1.md). Sin presupuestos nuevos: el bench
  sigue en verde y un segundo panel añade ~2 MiB (medido a mano en debug).
- **3.3b-2 Búsqueda, campos de texto y *tooltips* — completado.** `Ctrl+Shift+F` busca en el
  historial del panel con foco (texto literal, en un hilo aparte y por porciones), «Search agents»
  y los segmentos All/Working filtran la sidebar, el prompt de New session se edita y los botones del chrome tienen *tooltip*. Campo de texto propio con IME,
  selección y portapapeles. Enmienda E13 de la spec, §4.15, S27 y D90-D97 en la arquitectura. Una
  dependencia nueva: `unicode-segmentation`.
- **Consumo real de los agentes — completado** (fases 4 y 5, adelantadas). Agent usage lee los
  registros locales de Claude Code y Codex: tokens, tareas, tiempo, coste estimado a precio de
  lista y los límites del plan: los que Codex deja escritos y los que Claude Code contesta a su
  `/usage` (D116). DolfTerm no usa la red ni credenciales (S26), y no hace nada en
  reposo. §4.16 y D81-D86 en la arquitectura; auditoría en
  [`audits/2026-consumo-de-agentes.md`](audits/2026-consumo-de-agentes.md).
- **Integración de shell — completado.** `cmd`, PowerShell y Git Bash dicen en qué carpeta están;
  un panel nuevo se abre ahí. §4.18, S30 y D89 en la arquitectura; enmiendas E14 y E15.
- **Lanzar agentes desde New session — completado** (adelantado de la fase 4). Claude Code y Codex
  arrancan con el prompt y los permisos elegidos, y al terminar queda la shell. §4.19, S28, D99 y
  D100 en la arquitectura; enmienda E16.
- **3.5 Barra del proyecto — completado.** Sobre la terminal: carpeta, rama, archivos y líneas que
  cambiaron desde el último commit y logo del lenguaje. Lee el repositorio sin lanzar `git` y sólo
  cuando algo pudo cambiar. §4.17, §4.22, S29, D101-D103 y D109 en la arquitectura.
- **Instalador — completado** (adelantado de la fase 6). `cargo xtask dist` crea un solo archivo que
  instala, actualiza y desinstala para el usuario. §4.21, S32, D107 y D108 en la arquitectura. Falta
  la firma, que necesita un certificado, y probarlo en un equipo limpio.
- **3.6 Accesibilidad básica — completado.** Un lector de pantalla ve la ventana como un árbol de
  UI Automation: botones, pestañas, sidebar, búsqueda, New session, Agent usage y paneles. Puede
  activarlos y oye los cambios. Sin un cliente no cuesta nada.
  §4.20, S31 y D104-D106 en la arquitectura; falta probarlo con el Narrador y NVDA.
- **Auditoría de la fase 3 — completada.** Sin hallazgos críticos; los importantes, corregidos:
  [`audits/2026-fase-3.md`](audits/2026-fase-3.md). D110 y D111 en la arquitectura.
- **Texto del terminal para lectores de pantalla — completado** (fase 6). Se lee por líneas, palabras y
  caracteres, y lo que aparece se dice en voz alta. §4.20, S31 y D113 en la arquitectura; falta
  probarlo con el Narrador y NVDA.
- **Compatibilidad — en curso** (fase 6). `vim`, `nano`, `less`, `git log`, Python, Node, `ssh` y
  `Ctrl+C` se prueban con los programas de verdad. §5.6 en la arquitectura. Faltan `htop` en WSL,
  `ssh` con Linux y otras versiones de Windows 11.
- **Auditoría de la fase 6 — en curso.** Lo hecho hasta el 2026-12-29 está revisado y corregido:
  [`audits/2026-fase-6.md`](audits/2026-fase-6.md), con lo que queda.
- **Código en archivos pequeños — completado.** Ningún `.rs` pasa de 500 líneas y el CI lo
  comprueba (D87, §10).

## Entradas pendientes del usuario

- **Referencia visual**: recibida e inventariada en [`design/REFERENCIA-VISUAL.md`](design/REFERENCIA-VISUAL.md). Falta copiar las capturas originales a `design/` en la raíz del repo.
- **Licencia** del proyecto (de momento proyecto personal, sólo dependencias permisivas).
