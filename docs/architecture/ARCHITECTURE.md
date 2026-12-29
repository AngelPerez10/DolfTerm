# DolfTerm — Arquitectura

Estado: **borrador para revisión** · Fecha: 2026-11-24 · Responsable de arquitectura: Claude (lead)

Este documento es la especificación técnica de DolfTerm. Los planes de implementación
(`docs/superpowers/plans/`) argumentan a partir de él. Cualquier cambio de decisión se
registra en la sección 12 (Registro de decisiones) con fecha y motivo.

---

## 1. Principios

1. **Primero un terminal excelente.** Ninguna funcionalidad (agentes, analítica, UI) puede
   degradar latencia, memoria o compatibilidad del núcleo.
2. **El núcleo no conoce a nadie.** `dolf-term` y `dolf-conpty` no dependen de UI, agentes,
   analítica ni persistencia. Las dependencias apuntan siempre hacia el núcleo.
3. **Cero trabajo en reposo.** Sin temporizadores periódicos, sin sondeo. Los hilos duermen
   bloqueados en I/O o canales. Se despierta sólo por datos, entrada del usuario o un plazo
   concreto (p. ej. fin de actualización sincronizada).
4. **Memoria proporcional al uso.** El scrollback crece bajo demanda y tiene tope duro.
   Todos los buffers y canales hacia el exterior están acotados.
5. **`unsafe` confinado.** Sólo `dolf-platform`, `dolf-conpty`, `dolf-render`, `dolf-window` y
   `dolf-uiprobe` (de pruebas) pueden contener `unsafe`, cada bloque con comentario `// SAFETY:`.
   El resto del workspace lo prohíbe por lint.
6. **Nunca ejecutar nada sin intención explícita del usuario.** DolfTerm no reescribe
   comandos, no inyecta texto en shells y no ejecuta automáticamente.
7. **Medir, no suponer.** Cada presupuesto de rendimiento tiene un benchmark que lo verifica.
   Las métricas de agentes distinguen *medido* de *estimado*; nunca se inventan.

## 2. Requisitos de plataforma

| Aspecto | Valor |
|---|---|
| SO mínimo | **Sólo Windows 11**, versión 22H2 o posterior (build ≥ 22621). Windows 10 no se soporta. La app comprueba el build al arrancar y, si es menor, muestra un error claro y sale |
| Arquitectura | x86_64 (ARM64 evaluado en Fase 6) |
| Toolchain | Rust stable 1.100.0, target `x86_64-pc-windows-msvc` |
| Edición Rust | 2024 |
| Idioma | Documentación y commits en español (los commits, desde el 2026-12-28); identificadores y comentarios en inglés |
| Licencias de dependencias | Sólo permisivas (MIT, Apache-2.0, BSD, ISC, Zlib, Unicode-3.0, MPL-2.0 con revisión). Prohibido GPL/LGPL/AGPL. Verificado por `cargo-deny`. |

## 3. Vista de módulos

```
                       ┌──────────────────────────────────────────┐
                       │ apps/dolfterm  (Fase 3: ventana + UI)    │
                       └──┬──────────┬─────────────┬──────────────┘
                          │          │             │
             ┌────────────▼──┐  ┌────▼─────────┐  ┌▼─────────────────┐
             │ dolf-render   │  │ dolf-session │  │ dolf-usage       │
             │ (F3, GPU)     │  │              │  │ (registros de    │
             └──────┬────────┘  └──┬───────┬───┘  │ los agentes)     │
                    │ snapshot     │       │      └──┬───────────────┘
                    │              │       │         │ sólo rutas y E/S
             ┌──────▼──────────────▼─┐  ┌──▼───────┐ │ acotada; nunca
             │ dolf-term             │  │dolf-conpty│ │ contenido del
             │ (emulador, sin OS)    │  │ (unsafe) │ │ terminal
             └───────────────────────┘  └──┬───────┘ │
                                           │         │
             ┌─────────────────────────────▼─────────▼──┐
             │ dolf-platform (unsafe): shells, rutas,    │
             │ quoting, métricas, hardening de proceso   │
             └───────────────────────────────────────────┘
   transversales: dolf-config (TOML), dolf-diag (tracing)
```

### 3.1 Crates

| Crate | Responsabilidad | `unsafe` | Fase |
|---|---|---|---|
| `dolf-platform` | Descubrimiento de shells, resolución segura de ejecutables, quoting de argumentos Windows, rutas de usuario, métricas de proceso (memoria, handles, CPU), hardening de proceso. Desde el 3.2a, `clipboard::read_text(owner_hwnd, max_bytes)` y `clipboard::write_text(owner_hwnd, text)`: exigen una ventana propietaria (abrir con propietario NULL permitiría secuestrar la sesión de portapapeles de otra aplicación), reintentan como mucho 10 veces con 5 ms de espera y escriben con CRLF. Desde el 3.4, `paths::data_dir` (`%LOCALAPPDATA%\DolfTerm`), `fsutil` (`read_bounded`, lectura acotada; `write_atomic`, temporal en la misma carpeta y `rename`) y `git::branch_of` (rama desde `.git/HEAD`, S23). Desde el estado de agentes, `process` (`snapshot_processes`, `find_descendant`, `process_creation_time`; S25, §4.13). Para `dolf-project`, `git::git_dir`, `git::is_on_drive` y `drives::is_fixed`. | Sí | 1-2, 3.2a, 3.4, estado de agentes |
| `dolf-conpty` | Wrapper seguro de ConPTY: crear pseudoconsola, lanzar proceso, pipes, resize, espera de salida, cierre ordenado. | Sí | 2 |
| `dolf-term` | Emulación VT sobre `alacritty_terminal`: alimentar bytes, grid, scrollback, búsqueda, selección, codificación de teclado y pegado, protección contra secuencias abusivas, política OSC 52. Sin dependencias de Windows: se prueba en cualquier SO. Desde el 3.2a, la selección vive en el motor (`Side`, `SelectionKind::Word`, `viewport_point`, `start_selection`/`update_selection`/`clear_selection`/`has_selection`; `CellFlags::SELECTED`, que comparten las dos mitades de un carácter ancho) y expone el reporte de ratón y de foco (`MouseModes`, `MouseReport`, `encode_mouse`, `encode_focus`, `Terminal::mouse_modes`). Desde el estado de agentes, `Progress`, `ProgressReport` y el análisis de `OSC 9;4` en el `OscGuard` (§4.13). Desde el 3.3b-2, `search`: búsqueda literal por porciones (`LiteralPattern`, `SearchScan`, `visible_matches`, `show_match`; §4.15). | No | 2, 3.2a, estado de agentes, 3.3b-2 |
| `dolf-session` | Une `Pty` + `Terminal`: hilos de I/O por sesión, eventos coalescidos, ciclo de vida, `SessionManager` multisesión. Desde el estado de agentes, `SessionEvent::Progress` (`OSC 9;4`, coalescido en un `ProgressReport`: el último valor y si alguno era de trabajo) y `Session::take_progress` (§4.13). | No | 2, estado de agentes |
| `dolf-config` | Esquema de configuración, carga, validación, valores por defecto. Desde el 3.4, `state` (`State`: último agente y carpetas recientes de `state.toml`, S21) y `validate_starting_directory` público; depende de `dolf-platform` para la E/S acotada y atómica. | No | 1, 3.4 |
| `dolf-diag` | Inicialización de `tracing`, logs rotativos, hook de pánico. | No | 1 |
| `dolf-render` | Dispositivo D3D11/DXGI (swap chain *flip-model*), renderer del grid con atlas de glifos, DirectWrite y Direct2D. Expone una API segura; el COM queda dentro del crate. Desde el 3.3a, `Canvas` y `UiRenderer` (ver §4.11). Desde el 3.4, `TextStyle::Kpi` (32/500, *tracking* −0,32) y `Canvas::measure` redondeado hacia arriba a DIP enteros (D64). Desde el 3.3b-1, `GridRenderer::draw_panes` (varios paneles en un *frame*, cada uno recortado a su rectángulo, D76) y su propio `RectPx`. | Sí | 3.1, 3.3a, 3.4, 3.3b-1 |
| `dolf-window` | Ventana Win32, bucle de mensajes con *resize* modal en vivo, DPI por monitor v2, traducción de teclado a eventos propios y despertar desde otros hilos. Desde el 3.3a, barra de título propia (`WM_NCCALCSIZE`/`WM_NCHITTEST` con regiones fijadas por la app, §4.11) y `WindowEvent::MouseLeave`. Desde el 3.2a, eventos de ratón (`MouseDown` con contador de clics 1..=3, `MouseUp`, `MouseMove` coalescido, `Wheel` en coordenadas de cliente, `MouseCancel`), captura del ratón, temporizador de arrastre de 50 ms sólo mientras hay captura fuera del área de cliente, cursor en I, `Window::confirm`/`notify` (`MessageBoxW`, provisional hasta que el 3.3 tenga diálogos propios) y `wheel_scroll_lines`. Desde el 3.4, `Window::pick_folder` (`IFileOpenDialog` en modo carpeta, S22). Desde el 3.3b-1, cursores de redimensionado sobre los separadores de paneles (`ChromeRegions.resize` y `drag_cursor`, §4.14). Desde el 3.3b-2, cursor en I sobre los campos de texto y flecha sobre la barra de búsqueda (`ChromeRegions.text_fields` y `over_text`). Desde el 3.6, `access`: los proveedores de UI Automation, `AccessNode` y `WindowEvent::Access` (§4.20). `WindowEvent::SecondDisplay` y `MoveEnded` avisan de que un arrastre toca otra pantalla y de que terminó (D119). | Sí | 3.1, 3.2a, 3.3a, 3.4, 3.3b-1, 3.3b-2 |
| `dolf-ui` | Lógica segura de interfaz: teclas, layout, panel de terminal. Desde el 3.3a, `chrome` (`ChromeLayout`, dibujo de la barra de título, pestañas y sidebar, *hit testing*) y los atajos de pestañas. Sólo habla con eventos y con la API segura de `dolf-render`. Desde el 3.2a: `cell_at`, `PointerController` (sigue todos los botones reportados), `shortcut`, `plan_paste` (`MAX_PASTE_BYTES` = 4 MiB, vista previa de 5 líneas × 80) y `KeyTranslator::consumed` (el carácter de control de un atajo sigue tragado aunque un reinicio por pérdida de foco ocurra antes de su `WM_CHAR`, de modo que un `Ctrl+V` cuyo diálogo toma el foco nunca filtra `^V`). Desde el 3.4, `views`: New session (`NewSessionModel`/`Layout`/`Hit`, `draw_new_session`) y Agent usage (`views::usage`: modelo, `summarize`/`view_summary`, formatos, `UsageLayout`, `draw_usage` y el *fixture* tras la *feature* `usage-fixture`, D65); `TabKind` de visualización en el chrome y el icono de Agent usage activo. Desde el 3.3b-1, `panes` (`PaneTree`, `PaneId`, `Separator`, `PaneLayout`: el árbol de paneles en píxeles, D75) y los atajos de paneles (`pane_chord`). Desde el 3.3b-2, `text_field`, `search_bar`, `highlight`, `chrome::filter` y `chrome::tooltip` (§4.15); usa `unicode-segmentation` (D90). Desde el 3.6, `access` (`AccessTree`): lo dibujado, descrito para los lectores de pantalla (§4.20). | No | 3.1, 3.2a, 3.3a, 3.4, 3.3b-1, 3.3b-2 |
| `dolf-app` (binario `dolfterm`) | Composición: configuración, diagnóstico, `SessionManager`, ventana y UI. Desde el 3.3a, `tabs` (pestañas, `MAX_TABS` = 32) y `chrome` (estado y enrutado del ratón entre chrome y terminal). Desde el 3.2a, el trait `Host` (`RealHost`, y `TestHost` sólo en debug con `--test-host-dir`) aísla portapapeles y diálogos; `prepare_paste` obtiene el plan y los bytes de una sola lectura de los modos (sin carrera con *bracketed paste*); OSC 52 sólo se aplica con foco. Desde el 3.4, `views` (pestañas de vista, `TabContent`, escritor de `state.toml`, lector de ramas; §4.12). Desde el estado de agentes, `agents` (`AgentTrack`, máquina de estados pura por pestaña), `procs` (hilo `dolf-procs`) y `deadline` (hilo `dolf-deadline`), §4.13. Desde el 3.3b-1, cada pestaña de terminal es un árbol de paneles (`TerminalTab`, `Pane`) y la entrada se enruta por panel (§4.14). Desde el 3.3b-2, `fields` (foco y enrutado de los campos de texto), `search` (barra e hilo `dolf-search`) y `tooltip` (§4.15). | No | 3.1, 3.2a, 3.3a, 3.4, estado de agentes, 3.3b-1, 3.3b-2 |
| `dolf-uiprobe` | **Sólo pruebas y medición**: helpers FFI para enviar mensajes a ventanas propias y leer métricas de proceso. Nunca se enlaza en `dolfterm` (lo comprueba un test sobre `cargo tree`). Desde el 3.6, `AccessClient`, un cliente real de UI Automation (§4.20). | Sí | 3.1 |
| `tools/dolf-uibench` | Medición de los presupuestos de GUI sobre `dolfterm.exe` en release; usa `dolf-uiprobe`. Desde el 3.4 abre la segunda pestaña por New session (D66). | No | 3.1, 3.4 |
| `tools/dolf-setup` (binario `dolfterm-setup`) | Instalador y desinstalador por usuario (§4.21, S32); la app va dentro. Usa `create_shortcut`, `ask` y `show_info` de `dolf-window`. | No | 6, adelantado |
| `dolf-usage` | Lee los registros locales de Claude Code y Codex y los suma por hora y modelo, con su coste estimado y la caché `usage.json` (§4.16, S26). Sin red, sin credenciales y sin dependencias nuevas; lo que contesta Claude Code sobre su plan se lo da la app. | No | 4-5, adelantado |
| `dolf-project` | De una carpeta: raíz del repositorio, rama, lo que cambió desde el último commit y lenguaje (§4.17, S29). Sólo lee y nunca lanza `git`. La app lo muestra en la cabecera de cada panel (§4.22). | No | 3.5 |
| `tools/dolf-probe` | Herramienta de desarrollo: ejecuta un comando en una sesión y vuelca la pantalla. | No | 2 |
| `tools/dolf-bench` | Benchmarks de sistema (spawn, throughput, memoria, idle CPU, fugas). | No | 2 |
| `xtask` | Automatización: `ci`, `bench`, `shaders` e `icons` (genera el `.ico` y el `.res` del icono, §4.11). | No | 1, 3.3a |

Los crates con `unsafe` son `dolf-platform`, `dolf-conpty`, `dolf-render`, `dolf-window` y
`dolf-uiprobe` (éste, sólo de pruebas). Las mismas reglas que `dolf-platform` se aplican a todos
(§9). El diagrama de arriba es el de las Fases 1-2; en la Fase 3 `dolf-app` compone
`dolf-ui`, `dolf-window`, `dolf-render` y `dolf-session`.

## 4. Selección de tecnología

### 4.1 Emulación VT: `alacritty_terminal` 0.26 (Apache-2.0)

Evaluadas: `alacritty_terminal`, `vte` puro + grid propio, `wezterm-term`/`termwiz`.

- **Elegido `alacritty_terminal`**: parser `vte` probado en producción (Alacritty, Zed),
  grid con scrollback de crecimiento perezoso, daño por línea (`damage()`), selección,
  búsqueda por regex, modos DEC/xterm, actualizaciones sincronizadas (DEC 2026, buffer
  máx. 2 MiB con timeout 150 ms), OSC 52 con política configurable.
- `wezterm-term` no se publica como crate estable independiente; acoplarse a un monorepo
  es un riesgo de mantenimiento.
- Escribir grid propio: meses de trabajo para igualar la compatibilidad. Se descarta.
- **Encapsulado**: nada fuera de `dolf-term` importa `alacritty_terminal`. La API pública
  de `dolf-term` usa tipos propios, así un cambio de motor sólo toca un crate.
- **Hallazgos verificados en el código fuente (0.26 / vte 0.15)**:
  - Con la feature `std` (la que usa `alacritty_terminal`), `vte` **no acota** el buffer OSC
    (`osc_raw: Vec<u8>`). DolfTerm añade `OscGuard`: retiene cada OSC (máx. 64 KiB) y **descarta entera** la que supera el límite, que nunca llega al parser (truncar sería peor: un OSC 52 truncado copiaría datos parciales al portapapeles).
  - `Term` no codifica teclado: DolfTerm implementa el codificador (xterm) en `dolf-term::input`.
  - Las respuestas al PTY (DA, DSR, consultas de color) llegan como `Event::PtyWrite` /
    `Event::ColorRequest`: deben escribirse de vuelta al PTY o algunas apps se bloquean.
  - El fin de una actualización sincronizada sin `ESU` requiere llamar a
    `Processor::stop_sync` cuando vence `sync_timeout()`: el hilo de control de la sesión
    lo programa (único temporizador del sistema, sólo activo mientras hay sync abierto).
  - El crate compila sus módulos `tty`/`event_loop` (dependencias `polling`, `miow`) aunque
    no se usen. Coste aceptado; no se usan.

### 4.2 FFI de Windows: `windows-sys` 0.61 (MIT/Apache-2.0) + `winreg` 0.56 (MIT)

- `windows-sys`: bindings sin coste, compila rápido, oficial de Microsoft. Los handles se
  envuelven en `std::os::windows::io::OwnedHandle` (cierre RAII garantizado).
- `winreg` para lectura de registro (detección de Git for Windows y WSL): reduce `unsafe` propio.
- `windows` (crate con wrappers COM) se reserva para Fase 3 si D3D11/DirectWrite lo exigen.

### 4.3 Concurrencia: hilos + canales de `std`, sin runtime async

Los pipes anónimos de ConPTY no admiten I/O solapada, así que un runtime async no aporta
nada en el núcleo y añade memoria y dependencias. Por sesión:

| Hilo | Pila | Bloquea en | Hace |
|---|---|---|---|
| `reader` | 256 KiB | `ReadFile` (pipe de salida) | Lee hasta 64 KiB → `Terminal::advance` bajo mutex → reenvía respuestas al control → wakeup coalescido |
| `control` | 128 KiB | `recv_timeout` del canal de control | Escribe entrada al PTY, resize, cierre, vence plazo de sync |
| `waiter` | 64 KiB | `WaitForSingleObject(proceso)` | Notifica salida del proceso al control; tras un relevo (§5.2) espera al siguiente |
| `killer` | 64 KiB | espera acotada a `CLOSE_GRACE` | Sólo existe durante el cierre: lo lanza `control` y termina el proceso si sigue vivo al vencer el plazo (§5.2) |

Async (`tokio`) se reevaluará sólo en Fase 4/5 si un adaptador lo necesita, y nunca en la
ruta del terminal.

### 4.4 Configuración: `serde` + `toml` 1.x

Archivo `%APPDATA%\DolfTerm\config.toml`. `deny_unknown_fields`, tamaño máx. 1 MiB,
validación de rangos con errores claros. Configuración inválida ⇒ se usan los defaults y se
informa del error (nunca se cae la app).

`starting_directory` (opcional): carpeta de trabajo de las sesiones nuevas. Debe ser una ruta
absoluta de como máximo 4096 caracteres, sin controles ni caracteres bidi de anulación; se
valida al cargar la configuración, y si existe se comprueba al lanzar la sesión. Si no está
definida, o la carpeta no existe, se usa la carpeta del perfil del usuario; nunca hay una ruta
fija en el código. La ruta no se escribe en los logs (§4.5). En TOML conviene una cadena
literal: `starting_directory = 'C:\ruta'`.

`shell_integration` (por defecto `true`): si las shells avisan de su carpeta (§4.18).

### 4.5 Diagnóstico: `tracing` + `tracing-subscriber` + `tracing-appender`

Logs en `%LOCALAPPDATA%\DolfTerm\logs\`, rotación diaria, máx. 7 archivos.
**Prohibido registrar** contenido del terminal, bytes de entrada, valores de variables de
entorno, contenido del portapapeles o argumentos de comandos. Sólo IDs, longitudes,
códigos de error y tiempos.

### 4.6 Errores

`thiserror` 2 en librerías (enums de error por crate); `anyhow` sólo en binarios
(`tools/*`, `xtask`, `apps/*`). Sin `unwrap()` en código de producción (lint `clippy::unwrap_used = deny`).

### 4.7 Pruebas y benchmarks

- `cargo test` (unitarias + integración por crate).
- Fixtures VT: `crates/dolf-term/tests/fixtures/*.vt` (bytes de entrada) + `*.screen` (texto
  esperado de la pantalla). Sin crates de snapshot.
- `proptest` 1.x: bytes aleatorios al parser ⇒ sin pánicos, memoria acotada.
- `criterion` 0.8: microbenchmarks del parser.
- `tools/dolf-bench`: benchmarks de sistema con salida JSON, comparados contra
  `benches/budgets.toml` por `cargo xtask bench`.

### 4.8 Interfaz gráfica (Fase 3) — **decisión tomada: UI nativa D3D11 + DirectWrite + Direct2D; GPUI descartado**

Referencia visual: [`docs/design/REFERENCIA-VISUAL.md`](../design/REFERENCIA-VISUAL.md)
(sidebar de agentes, pestañas, vista "New session" con prompt, dashboard "Agent usage" con
KPIs, barras divergentes, heatmap, tablas y tooltips; tipografía libre en lugar de SF Pro: Geist, D122).
El spike de la Fase 3 midió los dos primeros candidatos sobre el mismo grid de terminal.
Criterios en orden: memoria en reposo, latencia de entrada, calidad de texto en Windows,
capacidad de reproducir la referencia, madurez, licencia.

| Medida (spike) | Nativo (D3D11 + DirectWrite + Direct2D) | GPUI |
|---|---|---|
| Memoria privada en reposo | ~49 MiB | ~56 MiB |
| Primer frame | ~140 ms | 221-480 ms |
| CPU en reposo | ~0 | ~170 ms por 10 s |
| Tecla → Present, p50 / p95 | 1,5 / 2,2 ms | 4,5 / 7,0 ms |
| Ejecutable | — | 10,9 MiB |
| Licencias nuevas | ninguna | 3 dependencias MPL-2.0 (prohibidas por D22) |

**Elegido el renderer nativo.** Gana en todos los criterios medidos, cumple la regla "cero
trabajo en reposo" (GPUI no la cumple: ~170 ms de CPU por 10 s sin hacer nada) y evita las tres
dependencias MPL-2.0. El coste es construir a mano los dashboards, tooltips y campos de texto
de la referencia; se asume en los hitos 3.3-3.4. Candidato descartado: wgpu + UI propia/iced
(D3D12/Vulkan vía wgpu sube la memoria base y el texto no usa DirectWrite).
Descartados antes: Electron/WebView2 (requisito), egui (estética genérica), Slint (licencia).

Implementación (hito 3.1): `dolf-render` (§3.1) dibuja el grid con instancias y un atlas de
glifos, y la UI con Direct2D/DirectWrite sobre la misma swap chain *flip-model*;
`dolf-window` aporta el bucle de mensajes y `dolf-ui` la lógica segura. En el atlas, los
caracteres de recuadro y de bloque (U+2500–U+259F) no se piden a la fuente: `boxdraw` los dibuja
a mano en la baldosa entera, en píxeles enteros, y se suben con `UpdateSubresource` (D67).

La frontera con el núcleo: `Session::with_terminal(|t| ...)` da acceso al `Terminal` bajo el
mutex de la sesión; el renderer nunca toca `alacritty_terminal`. **D23 queda cerrada** con la
API de lectura `Terminal::render_into(&self, &mut RenderFrame)`, que copia las celdas visibles
con los colores ya resueltos (16 B por celda) y marca las filas sucias; el renderer sube sólo
lo que cambió, y no los espacios sobre fondo negro, que ya pintó el borrado del destino (D123).

### 4.9 Persistencia

Sin base de datos. `state.toml` (§4.12) y `usage.json` (§4.16) se escriben enteros con
`write_atomic`. El plan inicial era `rusqlite` con WAL; se descartó en D84.

### 4.10 Teclado, IME y emoji (hito 3.2b)

- **`win32-input-mode`** (`CSI ? 9001 h/l`): ConPTY lo activa para las aplicaciones de consola
  nativas. `dolf-term` lo detecta con un escáner pasivo de la salida (CSI acotado a 64 bytes,
  S12) y expone `Terminal::win32_input_mode()`; `encode_win32_key` genera
  `CSI Vk;Sc;Uc;Kd;Cs;Rc _`. `dolf-ui` traduce los mensajes de teclado con un
  `Win32KeyTranslator` (key-down y key-up, estado de control, teclas muertas, `AltGr`,
  Alt+numpad y tecla extendida del teclado numérico). La decisión de modo se toma **por
  evento** y, al cambiar, se reinician los dos traductores (D42). Los atajos del 3.2a (copiar,
  pegar, historial) tienen prioridad en ambos modos. Una letra lleva su carácter Unicode en el
  key-down y sólo se descartan los `WM_CHAR` propios de esa tecla (D43, D44); el texto que no
  viene de una tecla (IME, pegado) va por el camino de texto.
- **IME con IMM32** (D40): `dolf-window` entrega `ImeComposition`, `ImeCommit` e `ImeEnd`; la
  composición se superpone en el cursor tras cada `render_into` (`overlay_composition`) y la
  ventana de candidatos se sitúa junto a él (`set_ime_area`). Sólo el texto confirmado llega al
  PTY (S13).
- **Atlas de color perezoso** (D41): al primer glifo de color se crea un segundo atlas
  (`B8G8R8A8`, alfa premultiplicado, ~0,3 MiB a 96 DPI para 256 glifos anchos, con expulsión
  LRU) y el shader lo compone con el bit `F_COLOR`. Sin emoji en pantalla no existe, de modo que
  la memoria en reposo no cambia. Los glifos de color se rasterizan en CPU/WARP con DirectWrite
  (`TranslateColorGlyphRun`: capas COLR v0 y bitmaps; nunca SVG ni COLR v1). Las secuencias ZWJ
  y los selectores de variación no se componen: la celda guarda un único `char`.

### 4.11 Chrome, pestañas y sidebar (hito 3.3a)

- **`Canvas` y `UiRenderer`** (`dolf-render::ui`): API segura de dibujo 2D sobre Direct2D y
  DirectWrite (rectángulos, texto con recorte «…», logos, iconos). La fuente de la UI es Geist
  y la de las terminales JetBrains Mono (D122): van dentro del ejecutable, en una colección privada
  (`dolf-render/src/embedded.rs`) que `TextSystem` busca antes que las instaladas. De respaldo quedan
  «Segoe UI Variable Text» y Consolas. Lo que se hace con una fuente embebida la lee por un cargador
  que vive con el `TextSystem`, así que quien lo guarda, guarda también un `TextSystem`. Los glifos de la barra salen de «Segoe
  Fluent Icons» («Segoe MDL2 Assets» de respaldo). Los textos se componen una vez y se guardan
  en una caché de diseños acotada. **Un solo dispositivo Direct2D por `Gpu`** (D56, sustituye a
  D49): `Gpu::d2d` crea la fábrica y el dispositivo en el primer uso y los comparten el atlas de
  glifos, el atlas de color y el renderer de la UI, cada uno con su propio contexto. En reposo
  hay un único dispositivo Direct2D de GPU (antes, dos: el del atlas de glifos y el de la UI; el
  del atlas de color es perezoso). Tras rasterizar glifos nuevos, los atlas siguen llamando a
  `ClearResources(0)`: con el dispositivo compartido eso vacía también las cachés de la UI,
  que su dibujo del mismo frame (va después del grid) vuelve a llenar; sólo cuesta CPU en los
  frames con glifos nuevos y mantiene la memoria en reposo en lo que retiene la UI. Una pérdida
  de dispositivo recrea el `Gpu`, así que todos reciben el dispositivo nuevo.
- **Logos** (D47): los SVG de `@lobehub/icons-static-svg` 1.106.0 (MIT) se rasterizan **en CPU**
  a un atlas de la UI, a la medida del DPI, por dos motivos: el renderer SVG de Direct2D no
  soporta `<mask>` ni `feGaussianBlur`, y dibujarlos con Direct2D en la GPU dejó ~13 MiB
  residentes en el prototipo. El logo de Antigravity se rasterizó antes con `resvg` (sólo
  herramienta externa, no enlazada). Procedencia, SHA-256 y copyright en
  `crates/dolf-render/assets/logos/NOTICE.txt`. Un cambio de DPI limpia las entradas, que se
  rehacen al dibujarlas.
- **Barra de título y área no cliente** (D48): `WM_NCCALCSIZE` quita el marco clásico y
  `WM_NCHITTEST` sólo devuelve los códigos de las regiones que fijó la app (arrastre, botones
  minimizar/maximizar/cerrar con `HTMAXBUTTON` para Snap Layouts, pestañas) y de los bordes de
  redimensionado, incluido el superior. La app dibuja los tres botones y los maneja ella: un
  botón actúa al soltar sobre el mismo botón donde se pulsó (S16); cerrar pasa por
  `CloseRequested` como un `WM_CLOSE`. El tamaño mínimo es 640 × 400 DIP de área de cliente.
  El estado «maximizada» se deriva de la ventana, no del mensaje (un `WM_SIZE` falsificado no lo
  cambia). Maximizada, el área de cliente deja libres 2 px en cada borde del monitor con una
  barra de tareas que se oculta sola (`SHAppBarMessage(ABM_GETAUTOHIDEBAREX)`, como Windows
  Terminal y Chromium): si cubriera el monitor entero, Windows la trataría como pantalla
  completa y la barra no volvería a salir.
- **Icono de la aplicación y `cargo xtask icons`** (D50): el icono «Salto» se rasteriza desde
  `assets/icon/dolfterm.svg` con `resvg` (dependencia sólo de `xtask`) y genera el `.ico` y el
  `.res` versionados **sin `rc.exe`**; `build.rs` enlaza el `.res` sólo en los binarios, y
  `icons --check` forma parte de `cargo xtask ci`. La ventana carga el tamaño adecuado con
  `LoadImageW`.
- **Pestañas y enrutado** (D51, D52): cada pestaña es una `Session` del `SessionManager`
  (como mucho 32, S19). Los eventos de salida se enrutan por id de sesión: sólo la pestaña
  activa redibuja el terminal. La sesión se crea **fuera** del bloqueo de `sessions` (se reserva
  el id, se lanza y después se inserta), porque `Session::spawn` tarda decenas de ms y
  bloquearía la UI. El cierre usa el `CLOSE_LIMIT` existente en un hilo aparte. El ratón se
  enruta entre chrome y terminal: la pulsación pertenece a quien la recibió hasta soltar. El
  *hover* sólo redibuja cuando cambia el elemento bajo el ratón, y sólo la
  caja de búsqueda no tiene. No se dibuja ningún botón que no haga nada (D115).
- **Botón de carpeta** (D115): el que está junto a New session abre el selector de Windows (S22) y,
  con lo elegido, una New session en esa carpeta. Si se cancela no se abre nada.
- **Atajos de pestañas**: `Ctrl+Shift+T` abre, `Ctrl+Shift+W` cierra (E3), `Ctrl+Tab` y
  `Ctrl+Shift+Tab` cambian. Nunca llegan al PTY y una tecla con auto-repetición no abre ni
  cierra (S19). `Ctrl+W` sigue yendo a la shell.
- **Sidebar**: sesiones agrupadas por carpeta con su título y su tiempo (E6: sin timer) y, en el
  pie, los logos de los agentes instalados. Se detectan buscando sus CLI en los directorios
  absolutos de `PATH` sin ejecutar nada (S18); de los que se pueden lanzar se lee además el `.cmd`
  de npm (§4.19). El escaneo corre en un hilo acotado y desprendido.
- **Gancho de prueba sólo en debug** (D53): el binario de debug acepta un mensaje de comando de
  prueba (`post_test_command`) que no existe en release; el bench de release abre la segunda
  pestaña con un clic enviado a la ventana propia sobre el botón `+`. Desde el 3.4 ese clic
  abre New session y el bench envía después Intro (Open terminal) a la ventana propia, sin
  `state.toml` (D66).

- **Orden de las pestañas** (E18, D121): `input/tab_drag.rs`. La pestaña pulsada pasa delante a los
  4 DIP, sigue al ratón sobre la barra y cambia de sitio en cuanto cubre más de medio hueco de otra
  (`ChromeLayout::slot_near`, `Tabs::move_tab`). Esc o perder el foco la devuelve a donde estaba, y también
  que otra pestaña pase al frente o que se cierre alguna. Se guarda por su `TabId`, porque los índices
  cambian con cada paso.

### 4.12 Vistas New session y Agent usage (hito 3.4)

- **Pestañas con contenido** (D58): `Tab { id, title, changed_at, bell, content: TabContent }`
  con `TabContent::{Terminal, NewSession, Usage}` en `dolf-app` (el `TabKind` de `dolf-ui` es
  sólo el tipo que dibuja el chrome). Sólo las de terminal tienen sesión, panel, grid y
  teclado; el enrutado de eventos, `relayout`, el render del grid y toda la entrada de terminal
  miran sólo esas. Open terminal convierte la pestaña de New session en una de terminal **en
  el mismo sitio y con el mismo `TabId`** (`Tabs::make_terminal`). Al arrancar se abre una
  pestaña de terminal (E9); `+`, `Ctrl+Shift+T` y el botón New session de la sidebar abren la
  vista. El icono de uso abre **una** pestaña Agent usage al final o activa la que ya existe.
- **Dibujo**: con una vista activa no se dibuja el grid; la capa de UI llena el área de cliente
  con `BG`, dibuja la vista en `layout.pane` y encima el chrome. Sin I-beam (no hay área de
  texto). Las vistas no tienen timers; el único hilo es el `dolf-git` que New session lanza al
  abrirse y en cada cambio de carpeta. El *hover* sólo redibuja al cambiar. Si la capa de UI
  falla sin perder el dispositivo, con una terminal se presenta el grid sin chrome (3.3a), pero
  con una vista no se presenta nada: la ventana conserva el frame anterior y el siguiente vuelve
  a dibujar.
- **Teclas en una vista** (`on_view_key`): los atajos de pestañas funcionan; copiar, pegar e
  historial no hacen nada; Intro (New session: lo que dice su nota, §4.19) y Esc (cierra el menú abierto
  y después la pestaña, salvo si es la única: Esc descarta una vista, nunca cierra la app; la ×
  y `Ctrl+Shift+W` sí la cierran, y con ella la ventana) actúan con foco; el resto se ignora,
  igual que el texto y la IME. El `WM_CHAR` y el key-up de la tecla nunca llegan a una sesión, aunque la tecla haya activado
  una pestaña de terminal (`TextGate`, §4.15), y toda tecla que bajó en una vista (también los
  modificadores, como el `Ctrl` de un `Ctrl+Tab`) tiene descartadas su auto-repetición y su
  key-up en la terminal que queda activa: una terminal nunca recibe un key-up sin su key-down
  (`HeldKeys`, §4.15).
- **Puntero**: el enrutador del chrome no cambia; lo que iría «al panel» va a la vista. Un clic
  actúa al soltar sobre el mismo elemento y pasa por la puerta de foco S20; el *hover* no la
  necesita y la rueda de Agent usage tampoco (D62). Model no es un destino; el
  prompt atiende sus propias pulsaciones (§4.15).
- **New session**:
  - carpeta inicial: el directorio de la última pestaña de terminal activa; si no,
    `starting_directory`; si no, el perfil. Sin acceso al sistema de archivos en el hilo de UI
    (una comprobación sobre una ruta UNC podría bloquear);
  - el botón de carpeta abre el selector de Windows (D60, S22) y la ruta elegida sólo se usa si
    es un `starting_directory` válido con letra de unidad;
  - la rama se lee en un hilo `dolf-git` desprendido, sólo para carpetas con letra de unidad
    (D61, S23); el resultado se descarta si la pestaña ya no es New session o la carpeta cambió
    (generación);
  - el selector de agente lista los CLI detectados (S18); el último agente usado se preselecciona
    si sigue detectado. Su menú se abre debajo si cabe en el panel, si no encima, y si no lo
    más abajo que permita el panel (sobre el selector), con filas de 32 DIP, así que en la
    ventana mínima los ocho agentes conocidos siguen visibles. Model se dibuja deshabilitado y no inventa opciones; el
    prompt se edita desde el 3.3b-2 (§4.15) y se envía al agente (§4.19);
  - Open terminal guarda la carpeta (si es válida) y el agente (si está detectado) en
    `state.toml` y después lanza la shell en la carpeta elegida si sigue siendo usable y, si no,
    en `starting_directory` o el perfil.
- **`state.toml`** (D59, S21): `%LOCALAPPDATA%\DolfTerm\state.toml`, o, en debug,
  `<test-host-dir>` o `<test-state-dir>`. Se carga al arrancar. **Un único escritor**: el hilo
  `dolf-state`, que nace con el primer guardado, recibe instantáneas por un canal y se queda con
  la más reciente, así que una antigua nunca pisa a una nueva; se une al cerrar para que el último guardado termine. Un fallo
  sólo registra el código. Una ejecución con `--metrics-dir` no lo lee ni lo escribe (D66).
- **Agent usage**: el resumen (`view_summary`: el filtrado por agente, con la lista de AGENTS
  sin filtrar del mismo rango) se calcula al abrir la pestaña y sólo cuando cambian el rango o
  el agente, nunca en *hover*, rueda ni frame; el frame pasa el mismo resumen al layout y al
  dibujo. Rango inicial de 7 días (D63). La rueda desplaza 20 DIP por línea del sistema
  (`WheelLines::Page` = alto del panel; los deltas parciales se acumulan) y el desplazamiento se
  acota antes del layout. Los datos reales llegan en §4.16; sin ellos, «No agent data yet» y el
  esqueleto con «—». Los datos de ejemplo sólo existen en debug con `--dev-usage-fixture` (D65, S24).
- **Medida del texto** (D64): `Canvas::measure` redondea el ancho hacia arriba a DIP enteros y
  `text` sigue recortando al ancho del rectángulo redondeado hacia abajo, así que un rectángulo
  tan ancho como su medida dibuja el texto entero («No ag…» ya no aparece) y un título nunca
  pasa de su caja (S17).

### 4.13 Estado de los agentes en la sidebar

Spec: `docs/superpowers/specs/2026-11-26-estado-de-agentes-en-sidebar-design.md`. Adelanta de la
fase 4 sólo la **detección por árbol de procesos**; no lee nada del agente (ni archivos de sesión
ni salida) y no hay adaptadores.

- **Qué se ve:** la fila de una sesión con un agente lleva el logo del agente en vez de `>_` y,
  debajo del título, «Working» (gris, con un círculo de 8 puntos girando sobre la esquina del
  logo) o «Done» (verde `#4ADE80`, con un punto verde). El título de una fila con agente pierde
  los símbolos de estado iniciales que el agente pone (`display_title`). La pestaña usa el mismo
  logo, sin estado.
- **Detección** (D68): el hilo `dolf-procs` toma una instantánea Toolhelp32 del sistema y busca
  el descendiente más cercano de la shell de cada pestaña pedida cuyo nombre de imagen sea
  `claude.exe` o `codex.exe` (sin distinguir mayúsculas; `find_descendant` compara también la
  hora de creación para no confundir PIDs reutilizados). Las peticiones salen de la UI con cada
  salida o cambio de título de una pestaña de terminal, y al vencer la comprobación tras la calma;
  se agrupan por pestaña y hay como mucho una instantánea cada 2 s para todas, más una final si
  llegaron peticiones durante la espera. Sin peticiones el hilo está bloqueado en `recv()`. Los
  resultados van a `Shared::procs` y despiertan la UI, que sólo los aplica si la pestaña sigue
  existiendo con su sesión (D72).
- **Working y Done** (D69, D70), con un agente detectado:
  - `OSC 9;4` con estado 1, 3 o 4 → Working; 0 o 2 terminan un Working en Done. Desde el primero,
    en esa ejecución del agente manda la secuencia y la salida ya no cuenta. Sin agente se ignora.
    Las secuencias que llegan antes de que la UI las recoja se juntan en un `ProgressReport` que
    recuerda si alguna era de trabajo, así que un `9;4;3` y un `9;4;0` en la misma lectura dan
    Working y luego Done (D74);
  - sin `OSC 9;4`, la salida pasa a Working y 3 s sin salida a Done, pero sólo si se le ha mandado
    algo: un prompt desde New session, o un Enter con texto escrito o pegado antes. Así una sesión
    recién abierta no sale como terminada. Sólo se cuentan los caracteres, no se guardan. Tras
    la primera tarea basta un Enter, porque acepta un permiso o repite un prompt del historial;
  - la salida de los 500 ms siguientes a una tecla, un pegado, un cambio de tamaño, un cambio de
    foco, un reporte de ratón, la rueda convertida en flechas en la pantalla alternativa o la
    activación de la pestaña es eco, no trabajo. Mientras la salida manda, esa entrada también
    aplaza la calma 3 s, así que escribir no da un Done falso. El foco y la activación la aplazan
    sólo esos 500 ms: con 3 s, alternar entre ventanas retenía el Working de un agente parado;
  - «Done» pasa a «Waiting» al activar la pestaña o con la primera tecla o pegado en ella: el
    usuario ya lo vio, pero el agente sigue parado a la espera de una respuesta, de un permiso o de
    otra tarea. Dura hasta que vuelve a trabajar o se cierra. Un agente al que nadie ha pedido nada
    no espera (D115);
  - si la instantánea ya no ve el agente (o ve otro), la fila vuelve a `>_` y el mando de
    `OSC 9;4` se reinicia. Tras la calma se pide una instantánea más, para ver un agente que salió
    sin más salida. Una instantánea que falla, también si `Process32NextW` falla por algo que no
    sea `ERROR_NO_MORE_FILES`, no entrega nada: cada pestaña conserva su agente.
- **Plazos** (D71): un único plazo para toda la app en el hilo `dolf-deadline`: el mínimo de las
  calmas y comprobaciones de todas las pestañas y del próximo fotograma del círculo. La UI lo
  recalcula tras cada evento y sólo lo envía si cambia (o tras despertar, porque el hilo pudo
  haberlo consumido). Al vencer, la UI ejecuta lo vencido y redibuja sólo si una fila cambió. El
  círculo gira a 10 fps sólo mientras la sidebar está abierta con alguna fila en Working y la
  ventana no está minimizada; cada fotograma avanza la fase y la hora del último, así que nunca
  se reprograma en el acto. **Sin agentes no hay plazo**: ni despertares ni frames en reposo.
- **Pruebas** (D73): la máquina de estados, los plazos y el trabajador se prueban con instantes
  sintéticos; los e2e lanzan un agente simulado (el ejemplo `fake_agent`, copiado como
  `claude.exe` y ejecutado por su ruta completa) y leen las filas con el comando de prueba 5.

### 4.14 Paneles divididos (hito 3.3b-1)

Spec: §6.3 y la enmienda E12. Una pestaña de terminal contiene de 1 a 8 paneles, cada uno con
su shell; una pestaña de un solo panel se comporta exactamente como antes.

- **Árbol de paneles** (`dolf-ui::panes`, D75): `PaneTree` es un árbol binario en un *arena*
  (hojas `PaneId`, divisiones `Right`/`Down` con una proporción) y sólo hace aritmética en
  píxeles físicos, sin sesiones ni ventanas. `layout(area, 1)` da el rectángulo de cada panel en
  orden de lectura y los separadores de 1 px; `split` divide al 50 %, `remove` deja el sitio al
  hermano, `drag` mueve un separador, `neighbour` da el vecino de `Alt+flechas` y `hit` dice qué
  hay bajo un punto (el separador gana dentro de su zona de agarre: ±3 DIP alrededor de su línea
  de 1 px, redondeando hacia arriba a píxeles enteros, `ceil(6 · dpi / 96) / 2` a cada lado; es
  decir, 7 px en total al 100 % y 9 px al 125 %). Un
  `Separator` se identifica por los dos paneles que separa (`between`: el último panel de la
  mitad izquierda o superior y el primero de la otra), no por el índice del nodo, así que un
  separador guardado sigue nombrando la misma división (o ninguna) aunque el árbol cambie.
- **Pestaña de terminal** (`dolf-app::tabs`, D77): `TerminalTab { tree, panes, focused }` y un
  `Pane` por hoja con todo lo que antes tenía la pestaña (sesión, `TerminalPane`, teclado,
  puntero, composición, agente, título, campana, carpeta). Las claves son `PaneId`, que nunca se
  reutiliza: los hilos de arranque, `dolf-procs`, los eventos de sesión (por id de sesión →
  `(TabId, PaneId)`) y las filas de la sidebar. `TerminalTab::split` y `TerminalTab::remove` son
  los únicos que cambian el árbol y la lista de paneles, siempre a la vez; un `split` rechazado
  no cambia nada. Todo cambio de foco dentro de la pestaña activa pasa por `switch_pane` →
  `leave_pane` (reinicia el teclado, suelta los botones que la aplicación vio pulsados, borra la
  composición y envía el *focus-out* 1004 si la ventana tiene el foco) → `enter_pane` (borra la
  campana y el Done del agente, *focus-in* 1004, título).
- **Dibujo** (D76): `GridRenderer::draw_panes` borra el destino una vez y dibuja cada panel con
  su origen (rectángulo + relleno) y un *scissor* a su rectángulo; el panel con foco dibuja el
  cursor de bloque si la ventana tiene el foco y los demás el cursor hueco. Los separadores se
  rellenan después en la capa de Direct2D (`PANE_SEPARATOR` = `#262626`), bajo el chrome. Toda
  salida de un panel visible (de la pestaña activa) se pinta al llegar; sólo el panel con foco
  da el título de la ventana, OSC 52 y las métricas.
- **Tamaño mínimo** (D78): 20 × 5 celdas **dentro del relleno** (`grid_for`). El árbol comprueba
  celdas enteras sin relleno; `TerminalTab::split` y `dragged_tree` comprueban además la rejilla
  real. El arrastre (`PaneTree::drag_within`, con la comprobación del relleno que le pasa
  `dragged_tree`) busca por bisección la posición más cercana a la pedida que respeta el
  mínimo, así que el separador se queda pegado al límite aunque el ratón vaya más lejos, con
  unos 20 intentos por movimiento como mucho en vez de uno por píxel de exceso.
- **Puntero** (D79): un clic en un panel sin foco lo enfoca (con la ventana enfocada, S20) y
  después llega a ese panel (selección, ratón de la aplicación), que es dueño del botón hasta
  soltarlo aunque salga de él. La rueda va al panel bajo el ratón sin mover el foco, y los
  movimientos sin botón también (sobre un separador, a ninguno). Copiar y pegar sólo actúan en el
  panel con foco. Las celdas se calculan con el origen y la rejilla del panel destino.
- **Separadores** (D79): `relayout` publica en `ChromeRegions.resize` la zona de agarre de cada
  separador de la pestaña activa (cursor ↔ o ↕). Pulsar en una con el botón izquierdo empieza
  un arrastre que es de la app: cada movimiento llama a `dragged_tree` y a `relayout` (que
  redimensiona sólo las sesiones cuya rejilla cambió) y `drag_cursor` muestra el cursor en todo
  el área de cliente. El arrastre termina al soltar, con `MouseCancel` (captura o foco
  perdidos), al perder el foco o si su separador desaparece (se cerró o dividió un panel, o
  cambió la pestaña activa); siempre se vuelven a publicar las regiones, porque la ventana nunca
  quita el cursor de arrastre por su cuenta.
- **Panel maximizado** (E17): `TerminalTab::set_maximized` le da toda la pestaña. Los demás conservan
  el tamaño y su salida se acepta sin dibujarla, como la de una pestaña de fondo; se pintan al
  volver. Dividir, ir a otro panel o cerrar el maximizado restaura la división.
- **Mover un panel** (E17, D121): `PaneTree::move_beside` y `PaneTree::swap` (`panes/moves.rs`)
  cambian el árbol y nada más, así que ninguna sesión se entera salvo por su tamaño. Dónde cae lo
  dice `tabs/moves.rs`: en el cuarto exterior de otro panel, a ese lado; más adentro, se intercambian.
  El arrastre (`input/pane_drag.rs`) empieza a los 4 DIP y termina sin mover nada con Esc, al perder
  el foco o la captura, o si cambia la pestaña o desaparece el panel. Mientras dura, los demás
  gestos esperan y el recuadro azul se vuelve a calcular si cambia la división.
- **Cierre** (E12): `Ctrl+Shift+W` cierra el panel enfocado y, si es el último, la pestaña.
  Cuando la shell de un panel termina, el panel se cierra y su hermano ocupa el sitio; recibe el
  foco sólo si el panel cerrado lo tenía (una shell de fondo que termina no desvía lo que se
  escribe). Un panel nuevo abre la shell por defecto en la carpeta en la que está la del panel
  enfocado (§4.18) o, si no la dice, en la que arrancó.
- **Sidebar** (D80): una fila por panel, en el orden del árbol. `ChromeHit::SessionRow { tab,
  pane }`: el *hover* es por fila y un clic activa la pestaña y enfoca ese panel
  (`Action::Activate { tab, pane: Some(p) }` → `show_pane`). Sólo se resalta la fila del panel
  con foco de la pestaña activa. Cada fila lleva el logo y el estado del agente de su panel.
- **Pruebas**: comandos de prueba 6 a 11 (sólo en debug con `--test-host-dir`, como D53):
  `SplitRight`, `SplitDown` y `FocusPane` a izquierda, derecha, arriba y abajo. El volcado de
  filas (comando 5) añade por fila `pane`, `focused`, `cols`, `rows`, el rectángulo del panel
  en píxeles y `drag` (si hay un arrastre de separador activo en la ventana), sin títulos ni
  carpetas. `dolf_uiprobe::post_capture_lost` (un `WM_CAPTURECHANGED` a la ventana propia)
  prueba el `MouseCancel` de un arrastre.
- **Memoria**: un panel cuesta como mucho lo que una pestaña (sesión + terminal, ≈ 5,5 MiB en
  release). Medido a mano en debug con el comando de prueba 6 (2026-11-27): 56,1 MiB con un
  panel, 58,2 con dos y 60,4 con tres (+2,0 y +2,2 MiB, menos que una pestaña; es una medida de
  debug y no se ha desglosado). Sin presupuesto nuevo.

### 4.15 Búsqueda, campos de texto y *tooltips* (hito 3.3b-2)

Spec: §6.1-§6.4 y la enmienda E13. No hay marco de UI: el campo de texto es propio, uno solo, y
lo usan la barra de búsqueda, el buscador de la sidebar y el prompt de New session.

- **Campo de texto** (`dolf-ui::text_field`, D90): `TextField` es lógica pura, sin ventana ni
  GPU: texto, cursor, selección, composición y tope de caracteres; toda posición cae en un límite
  de grafema (`unicode-segmentation`), así que nunca parte un carácter. `on_key` devuelve un
  `FieldKey` (`Moved`, `Edited`, `Copy`, `Cut`, `Paste` o `Ignored`): el campo no conoce el
  portapapeles ni quién lo usa, y lo que ignora (Intro, Esc, F3, los atajos) es de su dueño.
  `FieldLayout` lo coloca y lo dibuja sobre `Canvas` con desplazamiento (horizontal en una línea,
  vertical con ajuste en varias) y da el cursor para el IME y el índice bajo el ratón. El cursor
  no parpadea: en reposo no hay frames.
- **Foco de los campos** (`dolf-app::fields`, D91): `Focus::{Content, Search, Sidebar}` dice quién
  recibe las teclas; el prompt lo tiene dentro de `Content`, mientras New session es la pestaña
  activa. `keys` enruta teclas, texto, portapapeles (por `Host`) e IME; `pointer`, las
  pulsaciones y el arrastre que selecciona; `frame`, el dibujo. Una tecla que baja en un campo es
  suya hasta que se suelta: ni su repetición ni su `WM_KEYUP` ni su `WM_CHAR` llegan a la shell,
  aunque Esc o un clic hayan devuelto el foco; una que bajó en la shell se suelta en la shell. Todo
  comando de pestañas o paneles devuelve el foco al contenido. Con el foco en un campo, el panel
  dibuja el cursor hueco.
- **Caracteres de una tecla** (`dolf-app::input::text_gate`, D96): la ventana da la tecla y después
  sus caracteres, y entre medias pueden cambiar de manos el foco, el panel o la pestaña. `TextGate`
  guarda a quién fue el último key-down (`KeyTarget`: un panel, la barra de un panel, la sidebar,
  el prompt de una pestaña o una vista) y sólo ese destino recibe los caracteres; si la tecla era
  un atajo, o la repetición de una que bajó en otro sitio, no los recibe nadie. Vale igual en modo
  VT y win32. Un campo no escribe `Alt`+letra; `AltGr` (y el `Ctrl+Alt` equivalente) sí. Un
  carácter que llega tras soltar la tecla no es de ninguna (código `Alt`+numérico o texto de otro
  programa) y va a donde esté el foco. Si la shell del panel buscado termina con una tecla
  mantenida en la barra, sus repeticiones se descartan; la siguiente pulsación ya es del panel que
  toma el foco.
- **Teclas mantenidas** (`dolf-app::input::held`, D110): `HeldKeys` guarda dónde bajó cada tecla que
  sigue abajo: en un panel, o en una vista o un campo. Su repetición y su key-up no llegan a ningún
  otro sitio, tampoco de un panel al de al lado: sin eso, un Intro mantenido tras `exit` ejecutaba lo
  que hubiera a medio escribir en el panel que tomaba el foco.
- **Composición del IME al cambiar de destino**: `App::event` compara el `KeyTarget` de antes y de
  después de cada evento y, si ha cambiado, llama a `Window::cancel_composition`
  (`ImmNotifyIME` con `CPS_CANCEL`). Un solo sitio cubre clics, atajos, pestañas, paneles y el
  final de una shell. Lo que el IME conteste mientras se cancela no se entrega a nadie.
- **Motor de búsqueda** (`dolf-term::search`, D92): texto literal, sin distinguir mayúsculas,
  sobre las celdas (sigue las líneas partidas por el ajuste). `SearchScan` recorre el historial de
  lo nuevo a lo viejo en porciones de 65 536 celdas (`Terminal::search_step`), en tiempo lineal
  (KMP) sea cual sea el patrón. Topes: 256 caracteres de patrón y 10 000 coincidencias (el
  contador muestra «+» si hay más). La búsqueda por expresión regular de la Fase 2 sigue igual y
  no la usa la interfaz.
- **Número de línea** (`dolf-term::numbering`, D97): `MatchPoint::line` es un número que la salida
  nueva no cambia, tampoco con el historial en su tope, cuando cada línea nueva tira la más
  antigua; se traduce a una posición al desplazar y al resaltar. El motor no avisa de lo que tira,
  pero mueve las filas sin mover sus celdas: tras cada porción de salida (como mucho tantos bytes
  como líneas caben) se busca la que era la más nueva por la dirección de sus celdas, y lo que
  subió sin alargar el historial es lo que se ha tirado. Si no aparece (historial borrado, o más
  líneas de golpe de las que caben) todas reciben un número nuevo y ninguno pasa de una línea a
  otra. Una coincidencia cuya línea ya no está se descarta y no desplaza la vista. Un ancho nuevo
  vuelve a partir las líneas y sus números no valen hasta la búsqueda siguiente.
- **Pantalla alternativa**: sus líneas llevan otros números. Mientras un programa la tiene, la barra
  busca en ella y guarda aparte la coincidencia del historial, a la que vuelve cuando sale.
- **Hilo `dolf-search`** (D92): se crea con la primera búsqueda y se bloquea sin trabajo. Toma el
  mutex de la sesión sólo durante una porción y descansa 200 µs entre dos, para que ni la salida
  ni la UI se queden esperando (el bloqueo no es justo). Lee con `Session::read_terminal`, que no
  da por vistos la salida, la campana ni el título: eso sólo lo hace la UI (`with_terminal`).
  Cada petición lleva un número: una nueva deja a medias la anterior y un resultado viejo se
  descarta.
- **Barra de búsqueda** (`dolf-app::search`, `dolf-ui::search_bar`): `Ctrl+Shift+F` la abre
  arriba a la derecha del panel con foco, o vuelve a ella con el texto seleccionado. Intro o `F3`
  van a la siguiente coincidencia hacia atrás en el historial y `Mayús+Intro` o `Mayús+F3` a la
  anterior, dando la vuelta en los extremos; la primera es la más cercana hacia atrás desde lo que
  se veía. El historial de su propio panel se desplaza lo justo para enseñarla fuera de la barra.
  Se cierra con Esc, con su botón o cuando otro panel o pestaña toma el foco; la vista se queda
  donde está.
- **Resaltado**: las coincidencias visibles se buscan en la propia pantalla al pintar el panel,
  bajo el mismo bloqueo que copia sus celdas (`Terminal::visible_matches`), así que nunca quedan
  desplazadas aunque el resultado del hilo sea de antes; `overlay_matches` cambia los colores de
  las celdas y la actual lleva otro.
- **Salida nueva**: marca la búsqueda como atrasada y se repite como mucho cada 250 ms desde que
  empezó la anterior, sólo con la barra abierta y la ventana sin minimizar. La coincidencia
  actual se mantiene y la vista no se mueve.
- **Buscador y segmentado de la sidebar** (`dolf-ui::chrome::filter`, D93): `RowFilter` deja las
  filas cuyo título, agente o carpeta contiene el texto, sin distinguir mayúsculas; `Waiting`
  (las filas en Done o en Waiting) y `Working` filtran además por estado, y los tres cuentan las
  filas que deja el texto. El texto se escribe con un clic o con `/` en una
  vista sin un campo con foco (en el prompt, `/` es texto). Esc lo limpia y después lo suelta. El
  *spinner* sólo pide frames si el filtro deja ver alguna fila Working.
- **Prompt de New session** (D94): editable, de varias líneas (`Mayús+Intro` inserta un salto) y
  hasta 4000 caracteres. Tiene el foco al abrir la vista; Intro lanza el agente (§4.19) o, sin
  texto, es Open terminal, y Esc cierra la vista. Sólo lo recibe ese agente y no se guarda: se
  pierde con la vista.
- ***Tooltips*** (`dolf-app::tooltip`, D95): nombre y atajo del botón tras 500 ms de reposo del
  ratón, con el hilo `dolf-deadline`. Una pulsación, una tecla o la rueda lo quitan hasta que el
  ratón cambie de botón. Maximizar no tiene: ahí salen los Snap Layouts. La tarjeta de los límites
  de un agente sale a los 80 ms aunque el ratón se siga moviendo sobre su logo, y pasar de un logo
  al siguiente la cambia sin espera: es lo que se va a buscar ahí, no una ayuda.
- **Pruebas**: comandos de prueba 12 (`Find`), 13 (escribe `fields.txt`: qué campo tiene el foco,
  longitudes y recuentos, nunca texto) y 14 (el ratón reposa en `+`: a un movimiento enviado
  Windows responde con un `WM_MOUSELEAVE`, porque el ratón real está en otro sitio). E2E en
  `tests/search.rs`, `tests/text_input.rs` y `tests/held_keys.rs`. Un test de propiedades compara
  los números de línea de un historial lleno con los de uno que nunca se llena. Sin comprobar con
  un IME real: los tests sólo prueban que cancelar sin composición no hace nada y que lo
  contestado al cancelar no se entrega.

### 4.16 Consumo real de los agentes

Diseño: [`2026-12-28-consumo-real-de-agentes-design.md`](../superpowers/specs/2026-12-28-consumo-real-de-agentes-design.md).

- **Fuentes** (D81): sólo los JSONL que Claude Code (`~\.claude\projects`) y Codex
  (`~\.codex\sessions` y `archived_sessions`) dejan en el equipo. Un agente sin adaptador
  verificado no aparece; no se estima lo que no se ha leído.
- **`dolf-usage`** (D82): `walk` encuentra los archivos, `claude` y `codex` leen cada uno línea a
  línea con memoria acotada (`lines`), `tally` suma por (día, hora, modelo) en hora local
  (`clock`), `prices` calcula el coste por respuesta, `cache` guarda las sumas y `scan` lo une.
  Cada respuesta pertenece a un único registro, así que una copia (hilo bifurcado, línea
  repetida) no se cuenta dos veces.
- **Coste** (D83): tabla de precios de lista en el código, por identificador exacto de modelo.
  Un modelo sin precio muestra «—», un total con turnos sin precio lleva «≥», y la tarjeta dice
  cuántos son. Al cambiar un precio o un lector se sube `cache::READING` y todo se vuelve a leer.
- **Caché** (D84): `%LOCALAPPDATA%\DolfTerm\usage.json`, con `write_atomic`. Sólo hashes, tamaños,
  fechas y sumas. Un archivo sin cambios no se abre: su tamaño y su fecha salen del listado de la
  carpeta (con 5 040 registros, 33 ms en vez de 309). A los de Codex se les pregunta uno a uno,
  porque los mantiene abiertos y el listado no se actualiza hasta que los cierra.
- **La caché es la única memoria de lo que el agente ya borró** (Claude Code, a los 30 días). Si no
  se puede leer en ese momento o la escribió una versión posterior, no se toca; si está dañada, se
  aparta como `usage.json.damaged`.
- **Copias**: con `CLAUDE_CONFIG_DIR` se leen esa carpeta y `~\.claude`, cada una con sus claves, y
  los identificadores de las respuestas dicen qué es copia. En Codex, un hilo bifurcado empieza
  con la historia del padre: sus turnos propios se reconocen por el UUIDv7 o, en versiones que los
  numeran, por la hora, y los límites que trae la copia no cuentan.
- **Cuándo se lee** (D85): al abrir o activar la vista, con `F5`, cuando un agente termina de
  trabajar, al saber qué agentes hay instalados y al dejar el puntero en uno de los logos del pie si
  la última lectura tiene más de 15 s. Un hilo `dolf-usage` de prioridad baja por lectura, uno a la
  vez, con `catch_unwind`; deja el resultado en `Shared::usage`, despierta la UI y termina. No se
  une al cerrar: `Shared::shutdown` le pide que pare. En reposo no queda nada.
- **Vista** (D86): tarjeta EST. COST y columna `est. cost`; en una lista estrecha se quita
  `output` antes que el coste. PLAN LIMITS sólo sale si un agente dejó escrito un límite que no ha
  caducado, y cambia de color a partir del 90 %, como los anillos del pie y su
  tarjeta. La variación va en el mismo sitio en todas las tarjetas: junto a la etiqueta, junto a su forma corta o en una línea propia, lo primero que
  quepa en todas. Un número nunca se corta: si alguno no cabe, los cinco usan el tamaño pequeño
  (`TextStyle::KpiSmall`). En PLAN LIMITS la ventana va antes que el modelo, que es lo que se
  recorta.
- **Apagarlo**: `agent_usage = false` en `config.toml`. Las ejecuciones con `--metrics-dir` y los
  tests nunca leen los registros del usuario.
- **Límites del plan de Claude Code** (`usage::claude`, D116, S26): no están en sus registros, así
  que se le preguntan a él con su propio `/usage` (`claude -p /usage --output-format stream-json`).
  Lo contesta Claude Code con la sesión que el usuario tiene en él, sin turno de ningún modelo; no
  gasta plan. Tarda unos 2 s, en el hilo `dolf-usage` y después de enseñar lo que ya se sabía. Se
  pregunta al abrir la ventana, cuando un agente termina un turno y al ir a ver los límites, con 3
  minutos como mínimo entre dos; nunca con un reloj propio. Da igual desde dónde se abra Claude Code
  y qué línea de estado tenga. Los dos porcentajes y cuándo se renuevan quedan en
  `claude-quota.json`, así que al abrir salen al momento los últimos que no hayan caducado. Una
  ventana de 5 horas que aún no ha empezado sale como 0 % y «Not started».
- **Ritmo de la semana** (`dolf_usage::pace`, `quota::pace`, D117): ningún agente guarda cómo fue
  su gasto, así que cada lectura del límite semanal se añade a `plan-pace.json`, una por media hora
  como mucho y sólo de la ventana abierta. La tarjeta de cada agente dibuja esas lecturas desde el
  0 % con el que empieza la semana y prolonga la media hasta el reinicio: «At this pace, 53% used by
  the reset», o cuánto antes se acaba. Con menos de 6 horas de semana, o si la última lectura
  tiene más de 12, no se prevé nada; más de un día sin lecturas se dibuja a trazos. La cifra
  grande, las barras y los anillos dicen lo que **queda**; lo usado va con su palabra.
- **Versiones**: hace falta Claude Code 2.1.273 o posterior; con una anterior no se pregunta, porque
  podría tomar la orden por una tarea. Si alguna vez lo hace, no se le vuelve a preguntar.
- **Límites conocidos**: los límites de Claude Code no salen si se instaló con npm como `.cmd` ni con
  una clave de API en vez de un plan; su tiempo de trabajo es una estimación por intervalos con tope de 10 minutos.

### 4.17 Datos del proyecto (hito 3.5)

`dolf-project` lee lo que dirá la cabecera de un proyecto. `read(carpeta, usuario, límites, parar)`
es síncrona, para un hilo de trabajo, y devuelve un `Project`: raíz, rama, `Changes` y lenguaje.

- **Cambios**: lo mismo que `git diff --shortstat HEAD`. Cuentan los archivos rastreados, con y sin
  *stage*; un renombrado es uno solo. Antes del primer commit se compara con nada, donde `git` da
  un error.
- **Cómo** (D101, D102): `index` y `tree` recorren a la vez el índice y el último commit, `folders`
  dice qué hay en el disco y `compare` los une. Hasta 1 000 archivos rastreados se pregunta por cada
  uno; con más se lista cada carpeta una vez. Un archivo con el tamaño y la fecha que guardó el
  índice no se abre; los demás se convierten como lo haría `git` (`attributes`, `content`) y se
  compara su hash. Sólo de los que cambiaron se cuentan líneas (`renames`, `lines`).
- **Topes** (`Limits`): 1 000 archivos, 16 MiB entre las dos versiones y 2 s. Al pasar uno, o si algo
  no se puede saber, el resultado es parcial (`lines: None`): los archivos que seguro cambiaron, que
  pueden ser menos de los que hay y contar dos veces un renombrado. Con `parar` no hay resultado.
- **Plazo y memoria** (`Budget`): el plazo y `parar` se miran en cada archivo, carpeta y submódulo, y
  dentro de las listas largas. Lo que no se puede cortar tiene su propio tope para durar menos de
  unos 0,3 s: comparar un archivo (100 000 líneas; 12 000 con otro algoritmo) y una parte de los
  atributos. El índice, los atributos y las carpetas del commit salen de 128 MiB comunes a la lectura y
  a los submódulos que tiene abiertos.
- **Objetos de un pack** (`objects/pack`, D111): `gix-pack` encuentra el objeto y lee su cabecera;
  `chain` lo arma con sus diferencias, y `delta` aplica cada una. Cada parte tiene un tope que se sabe
  antes de hacerla: 256 diferencias, 1 GiB escrito entre todas, 64 MiB de memoria y, de cada flujo
  comprimido, lo que ocuparía sin comprimir. El plazo se mira en cada diferencia y antes de abrir cada
  pack.
- **Filtros externos** (D103): nunca se ejecutan. De Git LFS basta el tamaño: si es otro, cambió el
  puntero, que son dos líneas; si es el mismo no se sabe, y el resultado es parcial. Con cualquier
  otro filtro, también. Un filtro sin programa configurado no hace nada, como en `git`.
- **Configuración**: la de la instalación de Git, la del usuario y la del repositorio
  (`UserFiles`). Hace falta la primera porque Git para Windows activa ahí `core.autocrlf`. Se leen
  como bytes: uno que no es UTF-8 es el carácter con ese número (`text`), como en Git para Windows, así
  que una ruta en ANSI se encuentra y no descarta lo demás. Una de las del usuario puede ser un enlace a
  otra unidad con letra. Si está pero no se puede leer o entender, lo que depende de ella no se sabe,
  como con `include`.
- **Atributos**: como `git`, no cuentan las líneas de 2 048 bytes o más. Un patrón que `gix` podría
  tardar mucho en comparar no se compara (más de 4 `**`, 32 comodines, 4 `[:` o 256 bytes con
  comodines), ni una ruta de más de 1 024 bytes: de los archivos a los que podría afectar no se sabe,
  y el resultado es parcial.
- ***Sparse checkout***: como `git`, un archivo que no debería estar en el disco cuenta si está, salvo
  con `sparse.expectFilesOutsideOfPatterns`. Si está en una carpeta que el índice guarda entera
  (`--sparse-index`), el resultado es parcial.
- **Lenguaje**: el manifiesto más cercano, desde la carpeta hasta la raíz del repositorio; sin
  repositorio, sólo la carpeta. En una misma carpeta: `Cargo.toml`, `go.mod`, `pyproject.toml`,
  `requirements.txt`, `tsconfig.json` y `package.json`, que va al final porque muchos proyectos de
  otros lenguajes lo tienen para sus herramientas. Sólo se mira si existe.
- **Medidas** (*release*, disco local): este repositorio, unos 45 ms; 1 000 archivos sin
  cambios, unos 40 ms preguntando por cada uno, y 2 000, unos 20 ms listando; 20 000, de 140 a 210 ms, y
  unos 470 ms con 300 cambiados. Retiene como mucho 0,6 MiB tras 40 lecturas sin cambios, y 1,2 MiB con
  esos 300.
- **Límites conocidos**:
  - Con más de 1 000 archivos rastreados, uno que otro programa tiene abierto, o que se editó por otro
    enlace duro, puede parecer sin cambios: NTFS sólo pone al día la lista de la carpeta al cerrarlo
    y con el nombre que se usó. Preguntar por cada uno cuesta de 35 a 45 µs, como mucho 50 ms.
  - Un archivo con el mismo tamaño y fecha y otro contenido parece igual: la fecha de creación, que
    `git` también guarda, no se mira.
  - No se leen los archivos de `include.path`. De ellos sólo se cuenta con que pueden tener filtros
    y cambiar `core.autocrlf`: si está antes que el `include` o no está, un archivo con CRLF sin
    atributos que decidan da un resultado parcial.
  - No se miran `diff.renameLimit`, `git replace`, `diff.<driver>.binary` ni
    `diff.<driver>.algorithm`.
  - No hay cambios (`None`) con SHA-256, `reftable` ni `core.splitIndex`; tampoco con `packs` en una
    unidad extraíble o de red. Un disco USB externo es para Windows una unidad fija: quitarlo durante
    una lectura terminaría el proceso.
  - Lo que hay detrás de un enlace no se mira (S29). Si es el archivo de `core.attributesFile`, se
    sigue como si no estuviera. Un submódulo con `ignore = none` no cuenta sus archivos sin rastrear.
    Donde la respuesta no es la de `git`: D103.

### 4.18 Integración de shell

Cada shell dice en qué carpeta está y cuándo terminó la última orden. Así un panel nuevo se abre
donde está la shell, no donde arrancó, y la sidebar agrupa por la carpeta real.

- **Gancho** (D89, `dolf-platform/src/shells/integration.rs`): al mostrar su prompt, la shell
  escribe `OSC 133;D` y `OSC 9;9;<carpeta>`. No se crea ni se modifica ningún archivo:

  | Shell | Cómo recibe el gancho | Qué conserva |
  |---|---|---|
  | `cmd` | variable `PROMPT` | el `PROMPT` del usuario, detrás |
  | Git Bash | variable `PROMPT_COMMAND` | la orden del usuario, delante; `$?` |
  | PowerShell | `-NoExit -Command`, después del perfil | la función `prompt`, `$?`, `$LASTEXITCODE` y `$Error` |
  | WSL | sin gancho | — |

- En PowerShell lo escribe el host (`$Host.UI.Write`): `Write-Host` ensucia las transcripciones y
  `[Console]` pierde los caracteres que no están en su página de códigos. En Bash va dentro de una
  función, para que lo que imprima un `trap DEBUG` o `set -x` no caiga dentro del aviso.
- **Límites**: si algo quita el gancho (un perfil que sobrescribe `PROMPT_COMMAND`, `prompt` a mano
  en `cmd`, recargar un perfil de PowerShell que define `prompt`), el panel se queda con la última
  carpeta. En `cmd` los procesos hijos heredan `PROMPT`, así que la salida de un `.bat` con el eco
  puesto lleva los avisos también cuando va a un archivo.
- **Lectura** (`dolf-term/src/osc_guard/{report,shell}.rs`): también se entiende `OSC 7`
  (`file://`), que otros prompts ya emiten. Varios avisos entre dos lecturas se juntan en uno y
  `SessionEvent::Shell` se envía una vez hasta que la app lo recoge.
- **Apagarlo**: `shell_integration = false` en `config.toml`. Quita también el gancho heredado, si
  DolfTerm se abrió desde una de sus shells.

### 4.19 Lanzar un agente desde New session

Con algo escrito en el prompt, Intro abre el agente elegido con esa petición, en la carpeta de la
vista. Al terminar el agente, el mismo panel sigue con la shell por defecto (`SessionSpec::then`).

- **Qué hace Intro** lo decide `NewSessionModel::on_enter` y lo dice la nota bajo el prompt: sin
  texto abre una terminal; con texto, lanza el agente; y si el agente no se puede lanzar desde aquí,
  nada, y el texto se queda. Con un menú abierto sólo lo cierra. El botón de enviar lanza el agente
  también sin texto, pero no mientras el IME compone: lo provisional aún no está en el prompt. Sin
  elección previa, el agente es el primero que se puede lanzar. La nota dice también los permisos y
  si el prompt está lleno, porque a un pegado le puede faltar el final.
- **Dónde**: en la carpeta que muestra la vista o en ninguna. Una terminal se abre en otra si esa ya
  no está; un agente no, porque lo que se le pidió para un proyecto haría daño en otro.
- **Orden** (`dolf-app/src/agent_cli.rs`, S28): el prompt es **un** argumento del ejecutable. Sólo
  se lanzan los agentes con la línea de órdenes comprobada (D100):

  | Permisos | Claude Code (2.1.358) | Codex (0.180.0) |
  |---|---|---|
  | *Ask before changes* (inicial) | `--permission-mode manual` | `--sandbox read-only --ask-for-approval on-request` |
  | Los de la configuración del agente | — | — |
  | Acceso completo | `--permission-mode bypassPermissions` | `--dangerously-bypass-approvals-and-sandbox` |

  *Ask before changes* pregunta lo que no esté ya permitido: las reglas `permissions.allow` que el
  usuario tenga en Claude Code siguen valiendo.
- **Qué ejecutable**: el primero del `PATH`, carpeta a carpeta, que es el que se abre al escribir su
  nombre en una terminal. Si ese no se entiende (un `.bat`, o un `.ps1` sin el `.cmd` de npm, que
  PowerShell prefiere a un `.exe`), no se busca otra versión en esa carpeta ni más adelante.
- **Instalado con npm o pnpm**: lo que hay en el `PATH` es un `.cmd` que ejecuta `node` con un
  script. DolfTerm lee ese `.cmd`, saca la ruta del script y ejecuta `node` con ella; el `.cmd` no
  se ejecuta nunca.
- **Lo que no se recuerda**: ni el prompt ni los permisos. Cada New session empieza preguntando.
- **Si el agente no arranca** (lo desinstalaron, o la carpeta ya no está), vuelve la vista con el
  texto y con el motivo (`tabs/refused.rs`). No se abre la shell en su lugar: recibiría lo que se
  teclea para el agente.
- **Un Intro de más** no le llega mientras no haya enseñado nada (con un tope de 15 s) ni en el
  medio segundo siguiente (`tabs/unread.rs`): aceptaría sin leer lo primero que pregunte, si se
  confía en la carpeta, por ejemplo. Las demás teclas sí le llegan.
- **Si la carpeta desaparece mientras trabaja** (un disco que se desconecta), la shell que le sigue
  arranca en la del usuario, y la pantalla con lo que hizo no se pierde.

### 4.20 Accesibilidad con UI Automation (hito 3.6)

Un lector de pantalla (Narrador, NVDA) u otro cliente de UI Automation ve la ventana como un árbol:
los botones de la barra de título, las pestañas, la sidebar, la barra de búsqueda, New session,
Agent usage y cada panel. Puede activarlos y se entera de los cambios. De un panel dice el título, la
carpeta y el texto que se ve. La cabecera de un panel (§4.22) es un grupo con el nombre de lo que
corre, un texto con palabras en lugar de colores (`~\dev\app, Rust, branch main, 1 changed file, 4
lines added, 0 removed`) y sus botones, también los que sólo se ven con el ratón encima.

- **Reparto** (D104):

  | Crate | Qué hace |
  |---|---|
  | `dolf-ui` (`access` y los `access.rs` de cada zona) | Describe lo dibujado como una lista plana de nodos: identificador, padre, papel, nombre, rectángulo en DIP, estados y valor. Sale de los mismos *layouts* y modelos con los que se dibuja, sin Win32 |
  | `dolf-term` (`page`) | El texto que se ve de una terminal, con números de línea que no cambian |
  | `dolf-window` (`access`) | Los proveedores COM sobre una instantánea de esa lista, `WM_GETOBJECT` y los eventos |
  | `dolf-app` (`app/access.rs`) | Construye la lista tras cada frame y ejecuta lo que piden los clientes |

- **Nombres**: los textos que se ven o los del *tooltip*; las dos cosas salen de la misma función
  (`chrome_name`, `search_name`). Lo que se ve por el color o por un icono se dice con palabras
  (`READY, claude, Working`). Un control deshabilitado sigue ahí, y si tiene *tooltip*, su ayuda
  dice por qué.
- **Identidad**: el identificador es un hash de la etiqueta del elemento y de una clave que no
  cambia (el `TabId`, el `PaneId`…), así que una pestaña sigue siendo la misma al cerrar la de al
  lado. La etiqueta es también el `AutomationId`.
- **Nada si nadie pregunta** (D106): sin un cliente no se construye la lista. Con el primer
  `WM_GETOBJECT` de UI Automation la app describe la ventana antes de responder, y desde entonces lo
  hace tras cada `Present`. En reposo no hay frames, así que tampoco hay trabajo. La ventana compara
  la lista con la anterior y sólo avisa de lo que cambió (foco, hijos, nombre, valor, habilitado,
  expandido, seleccionado, texto, cursor o selección de un panel), y sólo si `UiaClientsAreListening`.
- **Hilos** (D105): los proveedores no usan `UseComThreading`, y UI Automation los llama desde sus
  hilos. Leen la instantánea, que se cambia entera: el candado sólo cubre copiar un `Arc` y nunca
  se tiene al llamar a UI Automation ni al enviar un mensaje. Los avisos salen de un hilo propio,
  `dolf-access`, que empieza con el primer cliente y duerme mientras no haya nada que contar: con un
  cliente colgado, cada aviso tarda unos 2 s, y en el hilo de la ventana la congelaba. Si se
  acumulan, sólo cuenta lo último. Por eso ni un cliente colgado detiene la ventana, ni una ventana
  ocupada al cliente.
- **Un identificador repetido** se descarta al publicar: el siguiente de un nodo repetido sería él
  mismo, y recorrer el árbol no acabaría nunca.
- **Peticiones**: pulsar, seleccionar, abrir un menú, enfocar o escribir no se ejecutan en ese hilo.
  Van a una cola de 64 y la ventana las entrega como `WindowEvent::Access`. La app vuelve a buscar
  el elemento en lo que hay en ese momento y hace lo mismo que un clic en él, con la puerta de foco
  S20 (S31). El cliente no espera: el resultado le llega como un cambio.
- **El texto de un panel** (D113) son las líneas que se ven, el cursor y la selección
  (`dolf_term::Page`). Se lee por caracteres, palabras, filas o líneas de la salida
  (`ITextProvider2`), se busca en él y se sabe dónde está dibujado cada trozo. Un carácter ancho es
  uno, y lo oculto (SGR 8) se lee como los espacios que se ven. Una selección en bloque
  (`Alt` + arrastrar) son varios tramos, uno por fila. Un rango guarda números de línea, que
  no cambian cuando la salida la empuja (los de §4.15), así que sigue con su texto; si la línea ya no
  se ve, queda en el sitio más cercano.
- **Lo que se dice solo** (`access/spoken.rs`): ni el Narrador ni NVDA leen lo que aparece en un texto
  que no conocen como terminal, pero sí lo que un programa les pide (`UiaRaiseNotificationEvent`). Se
  compara el texto con el anterior y se dice:
  - cada línea que no estaba, la ponga donde la ponga el programa: un agente escribe encima de su
    recuadro y lo vuelve a dibujar más abajo;
  - lo que ganó una línea, menos lo que tecleó el usuario, que ya se oye tecla a tecla;
  - la línea que se sustituyó si cambiaron sus letras, u otra orden del historial del shell;
  - la opción de un menú que queda marcada (`❯`, `(*)`, `[x]`) hasta 500 ms
    después de pulsar una tecla;
  - la línea en la que sólo cambian las cifras (un reloj, un contador), cuando lleva 2,5 s quieta. En
    un programa de pantalla completa, nunca.

  Se compara cuando el programa deja de escribir 60 ms, o a los 300 ms si no para: una pantalla a
  medio dibujar no dice nada. NVDA no descarta lo que ya tiene en cola, así que tampoco se habla
  mientras la voz debe de seguir ocupada (25 ms por carácter, 10 s como mucho; una tecla la da por
  callada). Lo que se acumula se resume en sus últimos 400 caracteres, y un aviso normal tiene 4 000
  como máximo: se conserva el final, donde están los errores. El hilo se despierta sólo si queda algo
  por decir.
  No se dice nada de un panel sin el foco ni al cambiar de ancho. Lo que llega mientras se mira el
  historial, o al salir de un programa de pantalla completa, se dice al volver.
- **Coste**: con un cliente, sacar el texto lleva unos 33 µs por frame con 120x30 celdas y 145 µs con
  250x70, lo mismo que preparar el frame. Sin cliente, nada.
- **Al cerrar**: los proveedores que alguien conserve responden que ya no están disponibles, y se
  llama a `UiaDisconnectProvider` y a `UiaReturnRawElementProvider(hwnd, 0, 0, NULL)`.
- **Lo que no se dice**: el historial que no se ve, al que se llega desplazándose; los colores y
  estilos del texto; el tiempo de cada sesión y los logos del pie de la
  sidebar; y los ejes de las gráficas, de las que se dan las cifras. La lista se queda como está
  mientras la ventana está minimizada. No hay `ScrollItem`: lo que queda fuera de la vista en Agent
  usage se lee y se pulsa, pero un cliente no puede desplazarse hasta ello.
- **Límites conocidos**: una pulsación que la puerta S20 ignora se anuncia igual como hecha. Un
  cliente no puede seleccionar texto del terminal. Sin probar con el Narrador ni con NVDA de verdad.
  La sugerencia en gris de un shell se dice como si fuera texto suyo. En una contraseña, el lector
  puede decir cada tecla según su configuración: nada le indica que el campo es secreto.
  La memoria casi no crece con los avisos: 18 700 dejaron 0,5 MB en la app. Los 2 KB por aviso que
  se midieron antes, con el cliente en el mismo proceso, serían entonces suyos.
- **Pruebas**: `dolf-uiprobe::AccessClient` es un cliente real (`IUIAutomation`). Con él se prueban
  la ventana sola (`dolf-window/tests/window/access.rs`) y la app (`dolf-app/tests/access/`): el
  árbol, los botones, las pestañas, los paneles, los campos, los menús, el cierre con un cliente
  conectado y que sin cliente no se construye nada (`access_idle.rs`).

### 4.21 Instalador

`cargo xtask dist` deja en `target/dist` un solo archivo, `DolfTerm-<versión>-setup.exe`
(`tools/dolf-setup`), con la app y los avisos de licencia dentro. Instala **para el usuario**, sin
administrador, sin red y sin scripts:

| Qué | Dónde |
|---|---|
| `dolfterm.exe`, `uninstall.exe`, `THIRD-PARTY.txt` | `%LOCALAPPDATA%\Programs\DolfTerm` |
| Acceso directo | menú Inicio del usuario |
| Entrada de Configuración > Aplicaciones | `HKCU\…\Uninstall\DolfTerm` |

- **Actualizar** es ejecutar el instalador nuevo, también con DolfTerm abierto: Windows no deja
  escribir sobre un programa en marcha, pero sí cambiarle el nombre. El abierto sigue y el siguiente
  arranque ya es el nuevo.
- **Todo o nada**: los tres archivos se escriben enteros en el disco, con otro nombre, antes de
  cambiar el primero. Si uno no se puede cambiar, vuelven los que había, y lo que dejara una
  instalación cortada sólo se borra cuando la nueva ya está en su sitio.
- **Desinstalar** borra sólo esos archivos, por su nombre. Lo que el usuario haya dejado en la
  carpeta, `config.toml`, `state.toml` y `usage.json` se quedan. Con DolfTerm abierto no toca nada,
  tampoco si es la copia de antes de una actualización. `uninstall.exe` no puede borrarse a sí mismo:
  se aparta a la carpeta temporal (`dolfterm-uninstall-<n>.exe`, unos 5 MB) o, si está en otro
  disco, a la de programas, y la siguiente instalación lo borra. Abierto a mano, desinstala.
- **De uno en uno**: mientras trabaja tiene `Programs\DolfTerm.lock`, que Windows borra al terminar;
  un segundo instalador lo dice y no toca nada.
- **Sin ventanas**: `--quiet`, y `--uninstall --quiet`; el código de salida dice el resultado.
- **Avisos** (`xtask/src/notices.rs`): las licencias de lo que va dentro del ejecutable, leídas de
  las fuentes con las que se compiló, más las de las fuentes Geist y JetBrains Mono y la de los logos.
- **Compilación**: en `target/dist/build`, para no chocar con una app abierta, y sin las carpetas de
  quien compila en los mensajes ni en la ruta de los símbolos. Las variables `RUSTFLAGS` de quien
  compila no se usan: anularían las protecciones de `.cargo/config.toml`.

### 4.22 Cabecera de cada panel (hito 3.5, E17)

Cada panel tiene la suya, de 32 DIP: qué corre (el agente o la shell), logo del lenguaje, carpeta (con
`~` en lugar de la del usuario), rama y `±archivos +añadidas −eliminadas`; a la derecha, los botones
de dividir, maximizar y cerrar. Sin repositorio sólo está la carpeta. `split_header`
(`tabs/place.rs`) es el único sitio donde el hueco de un panel se parte en cabecera y contenido:
`Pane::rect` es el contenido, y los tamaños mínimos (D78) se miden sin la cabecera.

- **Botones** (`dolf-ui/src/pane_header.rs`, `dolf-app/src/app/header.rs`): se ven siempre en el panel
  con foco y en los demás con el ratón encima; un panel solo tiene únicamente los de dividir. Actúan
  al soltar sobre el mismo botón, con la ventana enfocada (S20), y sobre su panel aunque no tenga el
  foco. Si no se puede dividir, el botón sale apagado y su *tooltip* dice por qué. Nada de lo que
  pasa en la cabecera llega a la aplicación del panel.
- **Un segundo clic** sin mover el ratón 4 DIP sólo vale para el mismo botón del mismo panel
  (`HeaderPointer::acted`). Los botones se mueven al dividir o cerrar: tras «Split down» en un panel
  solo, su × queda justo bajo el puntero, y un doble clic mataba lo que corría en él.
- **Si falta sitio** (`pane_header/fit.rs`) se quitan, por este orden, los cambios, el logo del
  lenguaje, la rama, la carpeta y el nombre; los botones no encogen. La carpeta sale entera o sólo con
  su último nombre: cualquier programa puede decir una con miles (S30), y así se mide como mucho dos
  veces. Con un resultado parcial (§4.17) no hay líneas y tras los archivos va «…»: hay al menos esos
  (`±12…`, o `±…` si aún no se halló ninguno).
- **Cuándo se lee** (D109, `dolf-app/src/app/project.rs`): cuando algo pudo cambiarlo. Es decir, la
  shell mostró un prompt o cambió de carpeta (§4.18), un agente terminó su turno, o la ventana
  recibió el foco, porque el usuario puede venir del editor. Sólo se leen los paneles que se ven, con
  el del foco primero; los demás quedan anotados y se leen al verlos. Con la ventana minimizada, nada.
- **Con qué ritmo** (`project/schedule.rs`): 300 ms después del aviso y una lectura a la vez. Los
  avisos que lleguen mientras tanto no la retrasan. Después, esa carpeta descansa cuatro veces lo que
  tardó, con un tope de 10 s; las demás no esperan por ella.
- **Si el disco no contesta**: al cambiar de carpeta, la lectura en marcha se manda parar y la
  siguiente empieza sin esperarla. Con tres así, sin terminar, no se abre otra. Lo mismo si pasa de
  4 s y otro panel que se ve espera la suya: una unidad de red caída no deja a los demás sin leer. La
  carpeta que no contestó no se pide otra vez hasta que termine esa lectura.
- **Si no dio tiempo a todo** (disco lento, equipo ocupado), se repite una sola vez tras el descanso.
- **Reparto** (`project/readings.rs`): los paneles de la misma carpeta comparten el resultado. El de
  una lectura parada no se usa y su carpeta se lee otra vez cuando se vea.
- **Hilo**: `dolf-project`, uno por lectura. Entrega por `Shared::projects`, y cerrar la ventana no lo
  espera. Su prioridad es la normal: con todos los núcleos ocupados por una compilación, por debajo
  de ella agotaba los 2 s en un repositorio pequeño (5 de 10 veces; con la normal, ninguna).
- **Al cambiar de carpeta** dentro del mismo repositorio se conserva lo que se sabía hasta la lectura
  siguiente, para que la cabecera no parpadee con cada `cd`; fuera de él se borra al momento. Si dentro
  hay otro repositorio (un submódulo, un clon), durante ese rato, unos 0,4 s, dice la rama del de
  fuera: saberlo antes exigiría mirar el disco desde el hilo de la interfaz.
- **En los tests** (`project/settings.rs`) sólo se lee dentro de la carpeta de la prueba, y la
  configuración de `git` del usuario, nunca. Con `--metrics-dir` no se lee ningún proyecto. El
  comando de prueba 15 escribe en `project.txt` lo que se sabe, sin la carpeta ni la rama.
- **Límites conocidos**: lo que cambie otro programa con la ventana ya enfocada se ve en el siguiente
  prompt. Sin integración de shell la carpeta es la de arranque.

## 5. Núcleo del terminal (Fase 2)

### 5.1 ConPTY

- `CreatePipe` ×2 → `CreatePseudoConsole(size, in_read, out_write, flags = 0)`.
  Los extremos que pasan a la pseudoconsola se cierran en el padre tras crearla.
- `InitializeProcThreadAttributeList` + `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE`.
- `CreateProcessW` con:
  - `lpApplicationName` = **ruta absoluta resuelta** (nunca `NULL`: evita que Windows busque
    el ejecutable en el directorio actual — vector de secuestro).
  - `lpCommandLine` = argumentos citados según las reglas de `CommandLineToArgvW`.
  - `EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT`, `bInheritHandles = FALSE`.
  - `STARTF_USESTDHANDLES` con los tres handles en `NULL`: si DolfTerm se lanzó con stdio
    redirigido (scripts, `cargo test`), el hijo no debe heredarlos y saltarse ConPTY.
  - Bloque de entorno explícito: entorno del padre + `TERM_PROGRAM=DolfTerm`,
    `TERM_PROGRAM_VERSION=<versión>`, `COLORTERM=truecolor`, `DOLFTERM_SESSION=<id>`.
    Es estándar entre terminales. Además, si el padre dice `TERM=dumb`, `TERM`, `NO_COLOR`, `PAGER`,
    `GIT_PAGER` y `GH_PAGER` pasan a ser los guardados en Windows, o ninguno
    (`dolf-session::environment`, D112).
  - Límite conocido: si el padre está aislado, lo está todo lo que se abra aquí. Codex abrió DolfTerm en
    un AppContainer de integridad baja (visto en el token del proceso). Ahí Git Bash no arranca
    (`NtCreateDirectoryObject … 0xC0000022`, igual sin DolfTerm), así que fallan los *hooks* de Claude
    Code que lo usan. No se sale del aislamiento: hay que abrir DolfTerm desde Windows.
- `PSEUDOCONSOLE_INHERIT_CURSOR` no se usa (exige responder DSR en el arranque; se evalúa en Fase 3).
- `ResizePseudoConsole` y `Terminal::resize` se aplican juntos bajo el mutex de la sesión. El tamaño
  pedido no va en la cola de entrada, que puede estar llena: se guarda aparte, sólo el último, y el
  hilo `control` lo aplica después de cada mensaje.

### 5.2 Ciclo de vida y cierre

ConPTY **no** cierra el pipe de salida cuando el proceso termina; sólo al llamar a
`ClosePseudoConsole`. `ClosePseudoConsole` puede **bloquear** hasta que conhost
termina, y conhost puede bloquearse si nadie drena la salida. Secuencia obligatoria:

1. `waiter` detecta la salida del proceso (o el usuario pide cerrar) → mensaje al `control`. Si
   la sesión tiene un segundo programa y no se está cerrando, no hay cierre sino **relevo** (abajo).
2. `control` llama a `ClosePseudoConsole` **mientras `reader` sigue drenando** el pipe.
3. `reader` recibe EOF/`ERROR_BROKEN_PIPE` y termina.
4. Al empezar el cierre, `control` lanza el hilo `killer`. Si el proceso sigue vivo
   `CLOSE_GRACE` (3 s) **contados desde el inicio del cierre** (hijo que ignora
   `CTRL_CLOSE_EVENT`), `killer` llama a `TerminateProcess` sobre el proceso directo. Un
   `ERROR_ACCESS_DENIED` mientras el proceso ya está saliendo no es un error (espera acotada a 1 s).
5. Se unen los hilos con un presupuesto `JOIN_BUDGET` (3,8 s); si vence, el *fallback* termina
   al hijo (`TERMINATE_MAX_WAIT` 1 s + `FALLBACK_MARGIN` 0,2 s). Una aserción `const` garantiza
   que la suma no supera `CLOSE_LIMIT` (5 s). `Session::close` devuelve el `ExitStatus`.
6. `SessionEvent::Exited` se emite **exactamente una vez** en todos los caminos (salida normal,
   fallo, pánico de un hilo, *fallback*): `finish` es "el primero gana" y `shutdown_until` lo
   fuerza con `ExitStatus::Failed` si al terminar los joins la sesión no ha salido.

`SessionManager::close_all` cierra todas las sesiones **en paralelo con un plazo compartido**
(`JOIN_BUDGET` desde la llamada, más el *fallback* de las sesiones que lo agoten), y `Drop` del
manager lo invoca: cerrar la app con N pestañas atascadas no cuesta N × 5 s. Antes, la app espera a
los hilos que arrancan o cierran una sesión, 10 s como mucho (`END_LIMIT`): un arranque atascado en
una carpeta de red termina con el proceso.

**Relevo (D88).** `SessionSpec::then` es un programa que toma la misma pseudoconsola cuando el
primero termina, con la pantalla y el historial como estaban: así un agente deja una shell al
acabar. `control` apaga antes los modos que el primero pudo dejar puestos si murió sin limpiar
(`Terminal::change_program`): con su pegado entre corchetes activo, pegar varias líneas en la shell
las ejecutaría sin preguntar (S8). Un Ctrl+C que llega antes de que la shell lo atienda la mata, así
que durante 10 s se vuelve a lanzar si termina con `STATUS_CONTROL_C_EXIT`. Si la carpeta de la
sesión ya no existe, arranca en la del usuario. Límites: si el primero
muere dentro de la pantalla alternativa, la consola sigue en ella; y lo que se tecleó y él no llegó a
leer lo recibe la shell, como en cualquier terminal.

No se usa Job Object con `KILL_ON_JOB_CLOSE`: mataría programas que el usuario lanza a
propósito desde la shell (`start notepad`), algo que Windows Terminal tampoco hace. Si
DolfTerm se cae, conhost detecta el pipe roto y cierra a sus clientes.

### 5.3 Flujo de datos y contrapresión

- Salida: `reader` lee bloques de 64 KiB y los procesa directamente (sin copias intermedias
  ni colas). El mutex del terminal se mantiene sólo durante `advance` de un bloque.
- Wakeups: un `AtomicBool wake_pending` por sesión. El `reader` envía
  `SessionEvent::Output(id)` sólo en la transición `false → true`; quien lee el terminal
  lo vuelve a `false`. Una inundación de salida (`type archivo_enorme`) genera como mucho
  un evento pendiente por sesión.
- Entrada: canal acotado (`sync_channel(256)`); `Session::write` usa `try_send` y devuelve
  `SessionError::InputBackpressure` si el hijo no consume (nunca bloquea al llamador).
- Eventos hacia la app: `std::sync::mpsc::Sender<SessionEvent>`. **Todos los tipos salvo
  `Exited` están coalescidos**, así que el canal tiene como mucho un evento pendiente de cada
  tipo por sesión aunque el hijo inunde (p. ej. BEL en bucle):
  - `dolf-term` ya colapsa cada lote de `advance`: como mucho un `Bell`, sólo el estado final del
    título y la última copia OSC 52.
  - `Output`, `Bell` y título (`TitleChanged` / `TitleReset`): una bandera pendiente por tipo,
    que limpia `with_terminal`. El título actual siempre se lee con `with_terminal(|t| t.title())`.
    El texto que lleva `TitleChanged` es el del momento del envío y puede quedar obsoleto si hay
    cambios posteriores suprimidos: el consumidor lo trata como aviso de "el título cambió" y lee
    el valor actual con `with_terminal`.
  - `ClipboardStore(id)`: ranura "la última gana"; el evento sólo se envía al pasar de vacía a
    llena y `Session::take_clipboard()` devuelve el texto y vacía la ranura. El evento no lleva
    el texto.
  - `Exited` se envía exactamente una vez y nunca se coalesce; los eventos que lleguen después
    de él se ignoran.

### 5.4 Seguridad del flujo VT

| Amenaza | Mitigación |
|---|---|
| OSC sin terminar / gigante (agota memoria) | `OscGuard` descarta entera toda OSC > 64 KiB |
| Saltarse el guard con `ESC <C0/DEL/0x80+/ESC> ]` | Estado `EscSent` en `OscGuard` que replica la máquina de estados de `vte` (D15) |
| OSC descartada que deja a `vte` a mitad de secuencia (`ESC[2` + OSC + `J` borraba la pantalla) | Al descartar, el guard emite `ESC \` para devolver a `vte` a estado base (D15) |
| Amplificación por la pila de títulos (~256 MiB) | OSC 0/1/2 acotadas a 2 KiB en el guard; los C0 que `vte` ignora no se almacenan (D16) |
| Actualización sincronizada infinita | Buffer de `vte` acotado a 2 MiB + timeout 150 ms. Quien la cierra al vencer avisa a la UI, también si sólo iba a leer los modos del teclado: si no, la pantalla se quedaba atrás |
| Lectura del portapapeles vía OSC 52 | Nunca soportada; escritura sólo con política `CopyOnly` (defecto) |
| Pegado que escapa del bracketed paste (`\e[201~`) | `encode_paste` elimina ESC y controles C0/C1 salvo `\t`, `\n` (normalizado a `\r`) y los overrides bidi |
| Título con secuencias de control o texto engañoso | El título se sanea (sin C0/C1, sin controles bidi ni caracteres que no se ven, máx. 256 caracteres) antes de salir de `dolf-term` (D17) |
| Scrollback infinito | Tope configurable (defecto 10 000); además `dolf_term::MAX_SCROLLBACK_LINES` = 100 000 recorta en `Terminal::new` sea cual sea el llamador; una aserción `const` en `dolf-probe` exige que sea igual a `dolf_config::MAX_SCROLLBACK` |
| Grid gigante (reserva de miles de millones de celdas) | `MAX_COLS` = 1000, `MAX_ROWS` = 500 en `dolf-term`; `Session` rechaza tamaños fuera de rango (D19) |
| Un carácter ancho en una sola columna (el motor no acaba nunca de recolocarlo y agota la memoria) | `MIN_TERM_COLS` = 2 en `dolf-term`, `dolf-session` y la rejilla de cada panel, para que ConPTY y el motor tengan siempre el mismo ancho |
| Consultas que fuerzan respuestas en bucle | Respuestas acotadas a 4 KiB por bloque leído; las respuestas de color se insertan en el orden de su consulta |
| Inundación de BEL / títulos / OSC 52 (canal de eventos sin límite) | Coalescido por tipo (§5.3) |

### 5.5 Shells soportadas y detección

| Perfil | Detección | Ejecutable y argumentos |
|---|---|---|
| Command Prompt | `%ComSpec%`, si no `%SystemRoot%\System32\cmd.exe` | `cmd.exe` |
| Windows PowerShell | `%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe` | `-NoLogo` |
| PowerShell 7 | `%ProgramFiles%\PowerShell\7\pwsh.exe`, si no `pwsh.exe` en `PATH` | `-NoLogo` |
| Git Bash | Registro `HKLM`/`HKCU\SOFTWARE\GitForWindows\InstallPath`, si no `%ProgramFiles%\Git` | `bin\bash.exe --login -i` |
| WSL | Registro `HKCU\Software\Microsoft\Windows\CurrentVersion\Lxss\{GUID}\DistributionName` | `%SystemRoot%\System32\wsl.exe -d <nombre>` |

La resolución en `PATH` **excluye el directorio actual y las rutas relativas**. La detección
se hace a través del trait `SystemView` para poder probarla con un sistema falso.
Perfil por defecto: PowerShell 7 si existe; si no, Windows PowerShell.

### 5.6 Programas interactivos

`dolf-session/tests/interactive.rs` usa los programas **de verdad** del equipo, cada uno en su carpeta
temporal y sin la configuración ni el historial de quien corre las pruebas. Si falta uno, lo dice con
`SKIP:`.

| Programa | Qué se comprueba |
|---|---|
| `vim`, `nano` | Dibujan la pantalla, escriben con tildes y CJK, guardan el archivo y devuelven la pantalla de antes; `vim`, también un cambio de tamaño |
| `less`, `git log` | Páginas, flechas, buscar, ir al final y salir |
| Python, Node | Responden, recuperan la línea anterior y la editan; `Ctrl+C` en Python y `Tab` en Node |
| `ping -t` | `Ctrl+C` lo termina y la shell sigue |

- **`ssh`** (`dolf-session/tests/ssh.rs`): una sesión entera con el servidor de Windows, que sólo
  escucha en este equipo y usa claves hechas para la prueba. Pasan las tildes, el cambio de tamaño y
  `Ctrl+C`. El código de salida llega siempre como 0: lo pierde ese servidor cuando hay terminal.
- **Sin probar**: `htop`, que necesita una distribución de WSL, y `ssh` con un equipo de Linux.
- **Límite conocido**: el `vim` de Git para Windows deja a veces el tamaño nuevo para la tecla
  siguiente, y si es una flecha puede tomarla por `Escape` y dos letras. Se vio también con sólo la
  consola de Windows entre los dos, sin sesión ni emulador: en 17 de 60 veces con las teclas como las
  envía DolfTerm (`win32-input-mode`).

## 6. Presupuestos de rendimiento

Máquina de referencia: el equipo de desarrollo del usuario. `cargo xtask bench` falla si se supera un presupuesto.
Medido en build `release`. Los valores de los presupuestos vienen de `benches/budgets.toml`;
la tabla recoge la medición de la auditoría de las Fases 1-2 (`docs/audits/2026-fase-1-2.md`) y,
para las filas de GUI del hito 3.1, la de `cargo xtask bench` del 2026-11-25 (máquina en reposo;
todas las filas en OK en la primera ejecución). Las filas de Fase 2 y de GUI se vuelven a medir al
cerrar cada hito (3.2a y 3.2b, más abajo).

| Métrica | Presupuesto | Fase | Medido por | Medido |
|---|---|---|---|---|
| Throughput del parser, ASCII plano | ≥ 60 MB/s (D14; antes ≥ 200) | 2 | criterion `parse_ascii` | 65,5 MB/s (entre 59 y 81 según la ejecución) |
| Throughput del parser, SGR denso | ≥ 50 MB/s | 2 | criterion `parse_sgr` | 149,6 MB/s |
| Spawn de sesión → primer byte (`cmd /c echo`) | p95 ≤ 200 ms | 2 | `dolf-bench spawn` | p95 28,6 ms |
| Sobrecoste de `Session` sobre ConPTY en bruto (mismo flujo) | ≤ 10 % (D14) | 2 | `dolf-bench throughput` | 0,6 % |
| Throughput extremo a extremo vía ConPTY | informativo, sin límite (D14; antes ≥ 20 MB/s) | 2 | `dolf-bench throughput` | 1,81 MB/s (techo de conhost) |
| Memoria privada, proceso con 1 sesión en reposo | ≤ 15 MiB | 2 | `dolf-bench memory` | 7,24 MiB |
| Memoria incremental por sesión en reposo (sin hijos) | ≤ 6 MiB (D13; antes ≤ 3, objetivo de la Fase 6) | 2 | `dolf-bench memory` | 5,19 MiB |
| Sesión con 10 000 líneas × 120 columnas de scrollback | ≤ 35 MiB | 2 | `dolf-bench memory` | 30,12 MiB |
| CPU en reposo, 10 s, 4 sesiones | ≤ 10 ms totales | 2 | `dolf-bench idle` | 0,00 ms |
| Fugas: 200 ciclos de spawn+close | memoria ≤ base + 2 MiB; handles ≤ base + 10 | 2 | `dolf-bench leak` | +0,39 MiB; +0 handles |
| Arranque → primer frame (`gui_first_frame_ms`) | ≤ 200 ms | 3.1 | `dolf-uibench` | 111,4 ms (mediana de 111,2 / 111,4 / 175,6) |
| Latencia tecla → Present, p95 (`gui_key_latency_p95_ms`) | ≤ 20,7 ms (1 frame + 4 ms a 60 Hz) | 3.1 | `dolf-uibench` | 1,33 ms (343 teclas) |
| Memoria privada de la GUI en reposo, 1 pestaña (`gui_idle_private_mib`) | ≤ 60 MiB (D27; antes meta de 40) | 3.1 | `dolf-uibench` | 50,30 MiB |
| CPU de la GUI en reposo, 10 s (`gui_idle_cpu_ms_10s`) | ≤ 10 ms | 3.1 | `dolf-uibench` | 0,00 ms |
| Presents en reposo (`gui_idle_presents`) | 0 | 3.1 | `dolf-uibench` | 0 |
| Latencia de UI bajo inundación, p95 (`gui_flood_ui_latency_p95_ms`) | ≤ 50 ms | 3.1 | `dolf-uibench` | 0,35 ms (50 de 50 sondas entregadas) |
| Crecimiento de memoria en la segunda inundación (`gui_flood_private_growth_mib`) | ≤ 20 MiB | 3.1 | `dolf-uibench` | 0,00 MiB |
| Muestras perdidas (`gui_key_samples_missing`) | = 0 | 3.1 | `dolf-uibench` | 0 |
| Memoria por pestaña de terminal adicional (`gui_per_tab_private_mib`) | ≤ 8 MiB (spec §8) | 3.3a | `dolf-uibench` | 5,29 MiB (5,3 a 5,9 en varias ejecuciones) |
| Sobrecoste de recolección de agentes | ≤ 1 % CPU, ≤ 5 MiB | 4-5 | por definir | — |

**Medición al cierre del 3.2a** (`cargo xtask bench`, 2026-11-25, todas las filas en OK en la
primera ejecución). El hito no añade presupuestos nuevos: el ratón y el portapapeles no deben
costar nada en reposo.

| Métrica | Medido en 3.2a |
|---|---|
| `gui_first_frame_ms` | 114,75 ms (114,7 / 116,8 / 114,5) |
| `gui_key_latency_p95_ms` | 1,28 ms (343 teclas) |
| `gui_idle_private_mib` | 48,82 MiB |
| `gui_idle_cpu_ms_10s` | 0,00 ms |
| `gui_idle_presents` | 0 (el ratón no añade trabajo en reposo) |
| `gui_flood_ui_latency_p95_ms` | 0,17 ms (50 de 50 sondas) |
| `gui_flood_private_growth_mib` | 0,00 MiB |
| `gui_key_samples_missing` | 0 |
| `parse_ascii_mb_s` / `parse_sgr_mb_s` | 62,22 / 122,47 MB/s |
| `spawn_first_byte_p95_ms` | 29,50 ms |
| `session_overhead_pct` | 0,37 % |
| `idle_one_session_private_mib` / `per_session_private_mib` | 7,27 / 5,18 MiB |
| `scrollback_10k_120_mib` | 30,03 MiB |
| `idle_cpu_ms_10s_4_sessions` | 0,00 ms |
| `leak_private_delta_mib` / `leak_handle_delta` | 0,34 MiB / 0 |

Informativas del 3.2a: primer lanzamiento tras enlazar (`gui_first_launch_after_build_ms`)
300,63 ms (mayor que los 147,4 ms del 3.1, atribuido como allí al antivirus y al disco frío sin
verificar; el primer frame medido tras el calentamiento no cambia), pico de memoria privada en la
inundación 83,75 MiB, 1529 presents, inundación de 3925 ms y 2,13 MB/s de throughput de PTY.

Informativas del hito 3.1 (sin límite): primer lanzamiento tras enlazar el binario
(`gui_first_launch_after_build_ms`) 147,4 ms; pico de memoria privada durante la inundación con
el scrollback lleno (`gui_flood_peak_private_mib`) 85,4 MiB; 1518 presents y una inundación de
3826 ms (`gui_presents`, `gui_flood_ms`).

**Medición al cierre del 3.2b** (`cargo xtask bench`, 2026-11-26, commit 1d8672a, exit 0 y todas
las filas en OK). El hito no añade presupuestos: sin emoji en pantalla no existe el atlas de
color y la memoria en reposo no sube.

| Métrica | Medido en 3.2b |
|---|---|
| `gui_first_frame_ms` | 114,17 ms |
| `gui_key_latency_p95_ms` | 1,10 ms |
| `gui_idle_private_mib` | 49,66 MiB |
| `gui_idle_cpu_ms_10s` | 0,00 ms |
| `gui_idle_presents` | 0 |
| `gui_flood_ui_latency_p95_ms` | 0,13 ms |
| `gui_flood_private_growth_mib` | 0,00 MiB |
| `gui_key_samples_missing` | 0 |
| `parse_ascii_mb_s` / `parse_sgr_mb_s` | 92,05 / 206,79 MB/s |
| `session_overhead_pct` | 0,99 % |
| `idle_one_session_private_mib` / `per_session_private_mib` | 7,31 / 5,18 MiB |
| `leak_private_delta_mib` / `leak_handle_delta` | 0,48 MiB / 0 |

Informativas del 3.2b: primer lanzamiento tras enlazar 303,25 ms, inundación de 3621 ms, pico de
memoria privada en la inundación 84,61 MiB y 2,19 MB/s de throughput de PTY.

**Medición al cierre del 3.3a** (`cargo xtask bench`, 2026-11-26, con el chrome completo;
presupuesto nuevo `gui_per_tab_private_mib` ≤ 8 MiB, D54). Las filas de memoria, primer frame y
reposo son de la ejecución con todo en OK; el resto, de la última ejecución completa.

| Métrica | Medido en 3.3a |
|---|---|
| `gui_first_frame_ms` | 145,06 ms (134 a 146 en seis ejecuciones; 114 en el 3.2b) |
| `gui_idle_private_mib` | 56,88 MiB (56,5 a 57,6; 49,66 en el 3.2b) |
| `gui_per_tab_private_mib` | 5,29 MiB (5,3 a 5,9) |
| `gui_idle_cpu_ms_10s` / `gui_idle_presents` | 0,00 ms / 0 (ver la nota de abajo) |
| `gui_key_latency_p95_ms` | 1,46 ms |
| `gui_flood_ui_latency_p95_ms` | 0,54 ms |
| `gui_flood_private_growth_mib` | 0,00 MiB |
| `gui_key_samples_missing` | 0 |
| `parse_ascii_mb_s` / `parse_sgr_mb_s` | 92,05 / 195,96 MB/s |
| `session_overhead_pct` | 3,24 % |
| `idle_one_session_private_mib` / `per_session_private_mib` | 7,32 / 5,22 MiB |
| `scrollback_10k_120_mib` | 31,18 MiB |
| `leak_private_delta_mib` / `leak_handle_delta` | 0,25 MiB / 0 |

El chrome costaba unos 7 MiB en reposo (49,66 a ~57 MiB), una parte por el segundo dispositivo
Direct2D de la UI (D49). En la corrección final del 3.3a se comparte un único dispositivo
(D56): en reposo baja de 57,67-57,85 MiB a 55,64-56,97 MiB (unos 1,3 MiB de mediana frente a
un control con el resto de correcciones y sin compartir, 57,13-57,55 MiB); el margen hasta 60 MiB
pasa de ~2 a ~4 MiB. **Nota de reposo:** en 3 de 7 ejecuciones del bench
`gui_idle_presents` o `gui_idle_cpu_ms_10s` salieron distintos de 0 (hasta 50 presents, 344 ms de
CPU y 74 MiB en una de ellas) sin que el código de reposo cambiara; se sospecha actividad
externa durante la medición (ratón sobre la ventana recién abierta, antivirus), no está
verificado y queda pendiente de investigar en la auditoría de la Fase 3. En la corrección final
se descartó una causa interna: la búsqueda de agentes podía terminar dentro de la ventana de
reposo y redibujar la sidebar, y ahora `ready` la espera (§6, definiciones). En seis
ejecuciones posteriores siguió apareciendo ruido suelto: una con 2 presents en reposo (y la
latencia de teclas a 708 ms en esa misma ejecución), una con un tick de CPU (15,62 ms, la
resolución de `GetProcessTimes`) sin ningún present, y una que no midió ninguna tecla.

**Medición al cierre del 3.4** (`cargo xtask bench`, 2026-11-26, commit `1a3fa3c`, con las vistas;
sin presupuestos nuevos). Las vistas no se abren en los escenarios de reposo, teclado ni
inundación. Valores de la ejecución con todo en OK y, entre paréntesis, el rango de las
ejecuciones completas.

| Métrica | Medido en 3.4 |
|---|---|
| `gui_first_frame_ms` | 145,71 ms (144,7 a 145,7; 145 en el 3.3a) |
| `gui_idle_private_mib` | 55,50 MiB (55,4 a 55,6; ~56 en el 3.3a tras D56) |
| `gui_per_tab_private_mib` | 5,54 MiB (5,5 a 5,9; 5,3 a 5,9 en el 3.3a) |
| `gui_idle_cpu_ms_10s` / `gui_idle_presents` | 0,00 ms / 0 en todas |
| `gui_key_latency_p95_ms` | 1,68 ms (1,41 a 1,68) |
| `gui_flood_ui_latency_p95_ms` | 0,40 ms (0,40 a 0,62) |
| `gui_flood_private_growth_mib` | 0,00 MiB (0,00 a 0,01) |
| `gui_key_samples_missing` | 0 |
| `parse_ascii_mb_s` / `parse_sgr_mb_s` | 68,81 / 134,33 MB/s (ver la nota) |
| `session_overhead_pct` | 0,23 % |
| `idle_one_session_private_mib` / `per_session_private_mib` | 7,17 / 5,27 MiB |
| `scrollback_10k_120_mib` | 30,10 MiB |
| `leak_private_delta_mib` / `leak_handle_delta` | −0,16 MiB / 0 |

Informativas del 3.4: Agent usage vacía añade 0,82 a 1,04 MiB (`gui_usage_view_private_mib`,
D66); primer lanzamiento tras enlazar 148 a 156 ms; pico en la inundación ~83 MiB.
**Nota del parser:** en dos de las ejecuciones `parse_ascii_mb_s` salió por debajo del
presupuesto (50,86 y 53,01 MB/s, con `parse_sgr` también bajo: 110 y 108). `dolf-term` y sus
dependencias no cambiaron en el 3.4, así que se atribuye a la carga del equipo (el valor ya
variaba entre 59 y 81 en las Fases 1-2). Las filas de GUI estuvieron en OK en todas las
ejecuciones completas. Sigue el ruido del bench en esta máquina: de seis ejecuciones de
`dolf-uibench` (cuatro dentro de `cargo xtask bench`), dos fallaron dentro de la herramienta,
en escenarios que el 3.4 no tocó: una no midió ninguna tecla y en otra la inundación terminó
antes de enviar sus 50 sondas. El escenario de la segunda pestaña funcionó en las seis.

**Medición al cierre del 3.3b-1** (`cargo xtask bench`, 2026-11-27, con los paneles divididos;
sin presupuestos nuevos). El bench no divide paneles: comprueba que una pestaña de un panel
sigue costando lo mismo. Dos ejecuciones completas, las dos con todo en OK.

| Métrica | Medido en 3.3b-1 |
|---|---|
| `gui_first_frame_ms` | 139,67 / 145,70 ms |
| `gui_idle_private_mib` | 55,36 / 55,67 MiB |
| `gui_per_tab_private_mib` | 6,26 / 5,68 MiB |
| `gui_idle_cpu_ms_10s` / `gui_idle_presents` | 0,00 ms / 0 en las dos |
| `gui_key_latency_p95_ms` | 2,03 / 1,53 ms |
| `gui_flood_ui_latency_p95_ms` | 0,15 / 0,32 ms |
| `gui_flood_private_growth_mib` | 0,00 / 0,59 MiB |
| `gui_key_samples_missing` | 0 / 0 |
| `parse_ascii_mb_s` / `parse_sgr_mb_s` | 89,09 / 170,70 y 98,82 / 197,01 MB/s |
| `per_session_private_mib` | 5,33 / 5,33 MiB |
| `scrollback_10k_120_mib` | 31,47 / 30,12 MiB |
| `leak_private_delta_mib` / `leak_handle_delta` | −0,07 / 0,13 MiB; 0 |

Un segundo panel, medido a mano en debug con el comando de prueba 6, añade ~2,0 MiB (§4.14).

**Definiciones de medida de la GUI** (D30; las mide `tools/dolf-uibench` sobre
`target/release/dolfterm.exe` en release):

- La memoria y el CPU se leen sólo del pid de `dolfterm.exe`; el shell hijo y conhost son procesos
  aparte y quedan **fuera** de esas cifras.
- **Primer frame**: mediana de 3 lanzamientos tras uno de calentamiento descartado. El
  lanzamiento de calentamiento (el primero tras enlazar un binario nuevo y sin firmar, con un sobrecoste
  atribuido a antivirus y disco frío, sin verificar) se informa como `gui_first_launch_after_build_ms` y no tiene límite;
  se revisará con un binario firmado e instalado en la Fase 6.
- **Crecimiento en inundación**: se mide en una **segunda** inundación, cuando la primera ya ha
  saturado el scrollback de 10 000 líneas. Esa memoria (~85 MiB de pico con el scrollback lleno,
  informativo) es memoria diseñada y su coste está acotado por `scrollback_10k_120_mib` ≤ 35 MiB;
  el presupuesto de 20 MiB vigila el crecimiento inesperado.
- **Latencia de UI bajo inundación**: dolf-uibench envía 50 mensajes registrados con `PostMessage`
  durante la segunda inundación y toma el QPC al enviarlos; `dolfterm` toma el QPC al entregarlos
  al hilo de UI. La latencia es la diferencia (el QPC es común al sistema). Mide si la UI atiende
  mensajes mientras entra salida a raudales, no el tiempo de render.
- **Muestras perdidas** (`gui_key_samples_missing`): teclas sin salida visible en 1 s más sondas
  no entregadas. Debe ser 0: una muestra perdida es la más lenta y no se ignora.
- **Memoria por pestaña adicional** (`gui_per_tab_private_mib`, D54): en un lanzamiento
  propio, la memoria privada con dos pestañas menos la memoria con una. La segunda se abre con
  un clic enviado al botón `+` (precedido del `WM_SETFOCUS` de una activación real, S20); desde
  el 3.4 ese clic abre New session, y el bench espera su título y envía Intro (Open terminal)
  tras otro `WM_SETFOCUS` (D66). Después espera a que exista su `cmd.exe` y un tiempo fijo de
  5 s para que lleguen su salida y sus frames (no comprueba que la app esté en reposo). Excluye
  los procesos hijo como el resto. A continuación abre Agent usage con un clic en su icono y
  mide lo que añade la vista vacía (`gui_usage_view_private_mib`, informativo).
- **Reposo** (`gui_idle_*`): empieza 5 s después de `ready`. Desde el cierre del 3.3a, `dolfterm
  --metrics-dir` crea `ready` sólo cuando un `Present` ya mostró la salida del shell **y** la
  búsqueda de agentes (hilo `dolf-agents`) se entregó a la UI, con el frame que la dibuja si
  hizo falta uno; así esa búsqueda no puede redibujar el pie de la sidebar dentro de la
  ventana de reposo. Sin `--metrics-dir` no cambia nada.
- El CPU en reposo se cuenta en ciclos (`QueryProcessCycleTime`) desde el cierre de la fase 3, y se
  pasa a milisegundos con los ciclos de un trabajo de duración conocida. Las medidas anteriores salen
  de `GetProcessTimes`, que cuenta de 15,6 en 15,6 ms: ahí «0,00» es menos de un tick, y un solo tick
  ya pasaba del presupuesto.

## 7. Integración de agentes (Fase 4) — diseño preliminar

- **Adelantado** (§4.16, D81-D86): los adaptadores de registros locales de Claude Code y Codex.
- Los agentes son **procesos reales** dentro de una sesión. DolfTerm no los simula ni los envuelve.
- **Adelantado al hito 3.x** (§4.13, D68): la detección por árbol de procesos de `claude.exe` y
  `codex.exe` para el logo y el estado de la sidebar. La identificación por línea de comandos y
  los demás agentes siguen siendo de la fase 4.
- **Detección**: árbol de procesos de la sesión (snapshot Toolhelp32 bajo demanda, disparado
  por actividad de la sesión con un intervalo mínimo; nunca sondeo continuo en reposo). Se
  identifica por imagen y línea de comandos (`claude`, `codex`, `gemini`, `copilot`, `opencode`;
  muchos son `node.exe` ⇒ se inspecciona el script).
- **Fuentes de datos, en orden de preferencia**: (1) APIs/telemetría oficiales y documentadas
  (p. ej. exportación OpenTelemetry que algunos CLIs soportan); (2) archivos locales de
  sesión que el propio agente escribe (p. ej. transcripciones JSONL con campos de uso);
  (3) nunca parseo de la salida del terminal como única fuente.
- Los formatos de archivos locales **no son APIs estables**: cada adaptador se versiona, es
  tolerante a campos desconocidos, sólo lee, y declara qué métricas obtiene. El inventario
  exacto de cada proveedor se verifica al inicio de la Fase 4 (no se asume nada aquí).
- Activar telemetría OTel de un agente exige modificar su entorno ⇒ **sólo con opt-in
  explícito por perfil**, nunca por defecto.
- **Aislamiento**: los adaptadores corren en un hilo de baja prioridad con `catch_unwind`,
  colas acotadas, y sólo reciben metadatos de sesión (pid, cwd, inicio/fin, `DOLFTERM_SESSION`).
  No tienen acceso a `dolf-term` ni a los bytes del PTY.
- **Modelo de datos**: cada métrica lleva `source` (`official_api`, `local_log`, `estimated`)
  y `confidence`. Los costes se calculan con una tabla de precios versionada (fuente + fecha)
  y siempre se marcan como estimados.

## 8. Analítica (Fase 5) — diseño preliminar

Local-first y opcional. Los agregados por día y hora ya existen en `usage.json` (§4.16); la base
de datos SQLite que preveía este apartado se descarta mientras la vista lea todo de una vez (D84).

## 9. Seguridad y fiabilidad

- **Hardening de proceso** (`dolf_platform::harden_process`, primera línea de todo `main`):
  `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)`,
  `HeapSetInformation(HeapEnableTerminationOnCorruption)`.
- **Flags de compilación** (`.cargo/config.toml`): `-Ccontrol-flow-guard`, `+crt-static`,
  enlazado con `/CETCOMPAT` y `/DEPENDENTLOADFLAG:0x800`. ASLR, DEP y HighEntropyVA vienen
  por defecto en MSVC.
- **Lints**: `unsafe_code = deny` en todo el workspace (permitido explícitamente sólo en
  `dolf-platform`, `dolf-conpty`, `dolf-render`, `dolf-window` y `dolf-uiprobe`), `clippy::undocumented_unsafe_blocks = deny`,
  `unsafe_op_in_unsafe_fn = deny`, `clippy::unwrap_used = deny`.
- **Cadena de suministro**: `cargo-deny` (licencias, avisos RustSec, crates duplicados/yanked,
  sólo el registro crates.io). `Cargo.lock` versionado.
- **Proceso de la interfaz (`dolfterm`, Fase 3.1)**:
  - Mitigaciones de proceso añadidas tras `harden_process` (`harden_gui_process`):
    `ProcessImageLoadPolicy` con `NoRemoteImages`, `NoLowMandatoryLabelImages` y
    `PreferSystem32Images`, y `StrictHandleCheck`. **No** se activan todavía ACG ni
    `ExtensionPointDisable` (a evaluar antes de la Fase 6). Un test comprueba con `GetProcessMitigationPolicy` que están activas.
  - Manifiesto embebido: `requestedExecutionLevel` `asInvoker` (sin elevación) y DPI
    `PerMonitorV2`.
  - Sin modos de prueba por variables de entorno: el binario sólo acepta los flags `--config
    <ruta>`, `--log-dir <carpeta>`, `--metrics-dir <carpeta>` (modo de medición de
    `dolf-uibench`) y `--test-panic-after-ms` (sólo en builds de depuración); las rutas son
    absolutas y validadas, de modo que ninguna prueba escribe en la configuración ni en los
    logs reales del usuario. `--test-host-dir` (S10), `--test-state-dir` (S21) y `--dev-usage-fixture` (S24)
    también existen sólo en debug. Con `--metrics-dir` no se lee ni se escribe `state.toml` (D66).
  - Sin inyección global de entrada en las pruebas (nada de `SendInput`, `keybd_event` ni
    `SetCursorPos`): sólo `PostMessageW` a una ventana del propio proceso bajo prueba, tras
    comprobar que el dueño de la HWND es ese pid (`dolf-uiprobe`).
  - `WM_COPYDATA` se ignora, y no se usan `ChangeWindowMessageFilterEx` ni `DragAcceptFiles`:
    ninguna otra aplicación puede inyectar datos en la ventana.
  - `dolf-uiprobe` nunca se enlaza en `dolfterm`; es dependencia de desarrollo de `dolf-app` y
    de `dolf-uibench`, y un test sobre `cargo tree` lo verifica.
  - Los binarios de release se firmarán en la Fase 6. Mientras tanto, Smart App Control (que
    bloquea binarios sin firmar) está desactivado en el equipo de desarrollo.
- **Pegado, portapapeles y ratón (hito 3.2a)**:
  - **S8 — Pegado**: todo pegado pasa por `dolf_term::encode_paste`. Sin *bracketed paste*, un
    texto con algún salto de línea (incluido uno final, que ejecutaría el comando) pide
    confirmación con una vista previa saneada (sin controles ni bidi) de hasta 5 líneas de 80
    caracteres, y el botón por defecto es **Cancelar**. Un texto codificado de más de
    `MAX_PASTE_BYTES` = 4 MiB no se pega y se avisa al usuario. Ningún camino pega sin una
    acción del usuario, salvo el clic derecho falsificado de S11 (mismo usuario e integridad). El plan y los bytes salen de una sola lectura de los
    modos (`prepare_paste`).
  - **S9 — Portapapeles**: se lee sólo como respuesta a un atajo o clic de pegar; OSC 52 nunca
    lee. Una escritura OSC 52 se aplica sólo si la ventana tiene el foco; si no, se descarta y se
    registra sólo su longitud. Abrir el portapapeles exige ventana propietaria y se reintenta
    como mucho 10 veces con 5 ms de espera, nunca indefinidamente.
  - **S10 — Host de pruebas sólo en debug**: `--test-host-dir <dir>` sólo existe con
    `debug_assertions`, exige una ruta absoluta a un directorio existente y sustituye
    portapapeles y diálogos por archivos de ese directorio, nunca los reales. Ningún test
    automático toca el portapapeles real; el único que lo hace (`write_then_read_round_trip`)
    lleva `#[ignore]`.
  - **S11 — Mensajes de ratón ajenos**: como S5, cualquier proceso del mismo usuario e
    integridad puede enviar `WM_LBUTTONDOWN` o `WM_RBUTTONDOWN` a la ventana, y un clic derecho
    falsificado pegaría. UIPI sigue bloqueando a los procesos de menor integridad. Primera
    defensa: el clic derecho sólo copia o pega con la ventana enfocada (`right_click_accepted`);
    un clic real sobre una ventana inactiva la activa antes de que llegue la pulsación, así que
    sólo se rechazan (con un `debug!` sin contenido) los clics enviados a una ventana en segundo
    plano. No es una barrera completa: el mismo proceso puede falsificar también `WM_SETFOCUS`,
    igual que con S9. Después lo mitiga S8, sólo sin *bracketed paste*: entonces un pegado con
    salto de línea pregunta. **Excepción**: con *bracketed paste* activo, un clic derecho
    falsificado pega texto multilínea sin preguntar; la aplicación lo recibe como pegado (datos
    entre marcas, no como comandos) y `encode_paste` quita ESC, de modo que el texto no puede
    cerrar la marca antes de tiempo. Se mantiene la prohibición de `ChangeWindowMessageFilterEx`
    y de `DragAcceptFiles`. Los tests e2e envían `WM_SETFOCUS` (`ui_probe::post_focus`) a la
    ventana de la app antes de cada clic derecho; enviar el mensaje no cambia el foco real del
    sistema.
- **Teclado, IME y mitigaciones (hito 3.2b)**:
  - **S12 — `win32-input-mode` sólo lo activa el PTY**: el modo cambia sólo con `CSI ? 9001 h/l`
    en la salida de la sesión. El escáner es pasivo (no modifica bytes) y abandona un CSI de más
    de 64 bytes. Una aplicación de la sesión puede activarlo como ConPTY; el efecto se limita a
    cambiar la codificación de las teclas que van a esa misma sesión. Test:
    `win32_mode_scanner_ignores_oversized_csi`.
  - **S13 — Composición IME**: el texto de composición no se registra, se acota a 256
    caracteres y sólo el texto confirmado (`GCS_RESULTSTR`) llega al PTY. El `Debug` de
    `KeyInput`, `Composition` y los eventos IME está redactado (D45). Test:
    `ime_result_is_sent_and_composition_is_not`.
  - **S14 — `ExtensionPointDisable`**: `harden_gui_process` lo activa y bloquea DLL de AppInit,
    *hooks* globales de ventana inyectados, LSP de Winsock e IME heredadas (no TSF). Las IME de
    Microsoft en Windows 11 siguen funcionando por IMM32/CUAS (D40, D46). Test:
    `gui_mitigations_are_active`.
  - **S15 — Manifiesto con `longPathAware`**: las rutas largas de `starting_directory` y de la
    configuración no fallan. Test: `manifest_requests_as_invoker`.
- **Chrome, pestañas y sidebar (hito 3.3a)**:
  - **S16 — Regiones de la barra de título**: `WM_NCHITTEST` sólo devuelve códigos de las
    regiones que fijó la app y de los bordes de redimensionado; un `WM_NCLBUTTONUP` falsificado
    sobre un botón sin un `WM_NCLBUTTONDOWN` previo sobre ese mismo botón no hace nada; cerrar
    sigue pasando por `CloseRequested`. Test: `forged_caption_button_up_without_down_is_ignored`.
  - **S17 — Texto de pestañas y sidebar**: los títulos ya llegan saneados por `dolf-term` (sin
    controles, sin bidi, ≤ 256 caracteres); la UI los recorta con «…» al ancho disponible y nunca
    los registra; el nombre de carpeta de un grupo se muestra pero no se registra. Test:
    `tab_title_is_trimmed_to_its_width`.
  - **S18 — Detección de agentes**: `dolf_platform::command::is_on_path` sólo mira directorios
    absolutos de `PATH`, nunca el actual ni `.`; nunca abre ni ejecuta el archivo; acepta `.exe`,
    `.com`, `.cmd`, `.bat` y `.ps1` porque los CLI de npm se instalan como *shims*. Test:
    `is_on_path_ignores_relative_and_dot_entries`.
  - **S19 — Pestañas**: como mucho 32 (`MAX_TABS`; con 32 abiertas, `Ctrl+Shift+T` no hace nada
    y lo registra a nivel `debug`); la auto-repetición no abre ni cierra pestañas; cada pestaña
    lanza su shell con la misma resolución segura (`shell::resolve`); al cerrar, la sesión se
    cierra con `CLOSE_LIMIT` en un hilo aparte, sin bloquear la UI. Test:
    `repeated_tab_shortcut_is_ignored`.
  - **S20 — Clics en el chrome con foco**: como el clic derecho de S11, un clic izquierdo
    falsificado podría abrir o cerrar pestañas, activarlas o plegar la sidebar. Las acciones del
    chrome (abrir y cerrar pestaña, activar, plegar la sidebar) sólo se ejecutan con la ventana
    enfocada (`chrome_click_accepted`); un clic real sobre una ventana inactiva recibe antes el
    `WM_SETFOCUS` de la activación, así que sólo se rechazan (con un `debug!` sin contenido) los
    clics enviados a una ventana en segundo plano. Como en S11, no es una barrera completa (el
    remitente puede falsificar también `WM_SETFOCUS`). Los botones minimizar, maximizar y cerrar
    van por `WM_NCLBUTTON*` (S16). Test: `unfocused_click_on_plus_opens_nothing`. Desde el
    3.3b-1 pasan también por esta puerta el clic que enfoca otro panel y la pulsación que empieza
    a arrastrar un separador (test `an_unfocused_window_click_does_not_move_the_pane_focus`); la
    rueda sobre un panel sin foco no la necesita (como D62). Desde el 3.4
    también pasan por esta puerta el icono de Agent usage y toda acción de una vista que venga
    de un clic (carpeta, Open terminal, selector y menú de agentes, rango, filtro por agente,
    «esc»), además de Intro y Esc en una vista. **Excepción** (D62): la rueda en Agent usage no
    exige foco, como el *hover*: sólo desplaza la vista y no ejecuta nada (Windows 11 entrega la
    rueda a ventanas inactivas por defecto, y el terminal también desplaza sin foco). Tests:
    `unfocused_click_on_folder_opens_no_picker`, `usage_range_click_and_wheel_change_the_view`.
  - **Entrada simulada**: ningún test ni herramienta inyecta entrada global; incluidos los
    mensajes `WM_NC*`, sólo se envían con `PostMessageW`/`SendMessageW` a una ventana del proceso
    bajo prueba. `dolf-uibench` abre la segunda pestaña con un clic enviado así, precedido de un
    `WM_SETFOCUS` enviado igual (S20), y desde el 3.4 un Intro enviado igual en New session.
- **Vistas New session y Agent usage (hito 3.4)**:
  - **S21 — `state.toml`**: vive en `%LOCALAPPDATA%\DolfTerm\state.toml`; se leen como mucho
    64 KiB; `deny_unknown_fields`; `last_agent` debe ser un nombre de `AGENTS`; cada carpeta
    reciente se valida como `starting_directory` (absoluta, ≤ 4096 caracteres, sin controles ni
    bidi) y hay como mucho 10. Si es inválido o corrupto se ignora y se reescribe en el siguiente
    guardado. Escritura atómica (temporal en la misma carpeta y `rename`) por un único escritor
    (D59). Nunca guarda contenido del terminal y su contenido nunca se registra. Los tests usan
    carpetas temporales: cada lanzamiento de los tests de extremo a extremo pasa
    `--test-state-dir` (sólo en debug) o `--test-host-dir`, así que ninguno lee ni escribe el
    `state.toml` del usuario; una ejecución con `--metrics-dir` no tiene `state.toml` (D66).
    Tests: `state_rejects_unknown_agent_and_bad_folders`, `state_over_64_kib_is_ignored`,
    `measurement_runs_have_no_state_file`, `tests_never_use_the_users_state_file`.
  - **S22 — Selector de carpeta**: sólo lo abre un clic real con foco (S20); el selector sólo
    devuelve rutas `X:\…` (nunca UNC ni de dispositivo) y la carpeta inicial sólo se le pasa si
    tiene letra de unidad, para no contactar con un servidor antes de que el usuario haga nada;
    la ruta elegida se valida como `starting_directory` con letra de unidad antes de usarse y no
    se registra nunca. Tests: `picked_folder_is_validated`,
    `folder_picker_never_returns_a_relative_path`, `folder_picker_cancel_returns_none`.
  - **S23 — Rama git**: sólo para carpetas con letra de unidad (`Prefix::Disk`/`VerbatimDisk`),
    nunca UNC ni dispositivos, porque abrir `\\servidor\…` puede enviar credenciales NTLM. Se
    leen como mucho 4 KiB de `<carpeta>\.git\HEAD`; si `.git` es un archivo se sigue **una**
    vez su `gitdir:`, que debe resolver a una ruta absoluta con letra de unidad. El nombre se
    sanea como un título (la misma lista, que una prueba de `dolf-app` compara) y se acota a 128
    caracteres. La carpeta, `.git`,
    el destino de `gitdir:` y `HEAD` no se siguen si son un enlace (simbólico, *junction* o punto
    de montaje), que podría llevar a un recurso UNC (límite que queda: D61). La lectura va en un
    hilo aparte que no se espera al cerrar; un fallo no muestra rama; la rama nunca se registra.
    Tests: `branch_follows_one_gitdir_indirection_only`, `gitdir_rejects_unc_and_device_targets`,
    `reparse_points_are_never_followed`, `branches_are_read_only_for_drive_letter_folders`.
  - **S24 — Datos de ejemplo de Agent usage**: sólo existen en compilaciones de depuración y
    con `--dev-usage-fixture`. En *release* el código del *fixture* no se compila (D65) y el flag
    es un argumento desconocido; la app real nunca muestra datos inventados. Test:
    `fixture_flag_is_debug_only`.
  - **S25 — Estado de los agentes**: de otros procesos sólo se leen nombre de imagen, PID, PID
    padre y hora de creación; nunca su línea de comandos, entorno ni memoria, y `OpenProcess`
    sólo con `PROCESS_QUERY_LIMITED_INFORMATION` (para la hora de creación). `OSC 9;4` se acota
    como el resto de OSC (`OscGuard`, 32 bytes de carga), un progreso fuera de 0-100 se descarta
    y sólo cambia el estado visual. Cualquier proceso de la sesión puede llamarse `claude.exe` o
    enviar `OSC 9;4`: el efecto es sólo un logo o un «Working» falsos (aceptado). Los logs llevan
    sólo ids de pestaña, recuentos, el código de estado 0-4 y tiempos, nunca nombres de proceso
    o agente ni títulos. El comando de prueba 5 sólo existe en debug con `--test-host-dir` y
    escribe sólo índices y estados. Tests: `real_snapshot_finds_no_agent_under_the_test_process`,
    `invalid_osc_9_4_is_dropped`, los e2e `fake_claude_*`.
  - **S26 — Registros de los agentes**: sólo lectura y sólo local. Las credenciales
    (`.credentials.json`, `auth.json`) no se abren: sólo se leen `*.jsonl` bajo las carpetas de
    sesiones. Raíces con letra de unidad (nunca UNC ni de dispositivo). La carpeta del agente
    puede ser un enlace (hay quien guarda ahí su configuración): se lee adónde apunta sin abrirlo
    y sólo se sigue a otra unidad con letra; por debajo no se sigue ninguno. Lo que está sólo en
    la nube (OneDrive y similares) no se abre, porque se descargaría. Profundidad máxima 6,
    500 000 entradas por carpeta, los 20 000 registros más recientes de cada agente, 4 GiB por
    registro y 8 MiB por línea. Límites que quedan, como en D61: una unidad con letra puede ser de
    red si el usuario la asignó así, y un enlace cambiado entre mirarlo y abrirlo se sigue.
    `usage.json` se trata como ajeno al leerlo: nombres, topes y porcentajes se comprueban otra
    vez. `write_atomic` crea siempre un archivo nuevo, así que no escribe a través de un enlace
    dejado con el nombre del temporal. El contenido es
    ajeno: el nombre del modelo se acota a 64 caracteres ASCII visibles y las sumas saturan. El
    texto de los mensajes no se guarda ni se muestra. A Claude Code
    (D116) se le pregunta con su ejecutable, buscado como en S28, sin shell, sin ventana, sin
    herramientas y sin la configuración, los *hooks* ni los servidores MCP del usuario o de un
    proyecto (`--safe-mode`, `--strict-mcp-config`, `--tools ""`), en la carpeta de datos de
    DolfTerm. Las credenciales no salen de él. De la respuesta se lee hasta 1 MiB, durante 30 s como
    mucho, y sólo se guardan números comprobados. `plan-pace.json` son
    porcentajes y fechas: como mucho 400 por agente, y se comprueban otra vez al leerlo. Tests: los de `claude_plan` y `usage::claude`; el
    que pregunta al de verdad se corre a mano. La clave de la caché es un hash porque la
    ruta contiene el nombre del proyecto. Los logs llevan recuentos, bytes y milisegundos (D24).
- **Búsqueda y campos de texto (hito 3.3b-2)**:
  - **S27 — Texto de los campos**: lo que se escribe en un campo (patrón, filtro o prompt) no se
    registra nunca, sólo su longitud y los recuentos; el `Debug` de `TextField`, `LiteralPattern`
    y los tipos que los contienen está redactado (D45). No se guarda en disco y no llega a ninguna
    sesión (el prompt, sólo al agente que se lanza con él, S28): el campo con foco consume teclas,
    texto, composición y pegado, con sus repeticiones y sus `WM_KEYUP`. Los caracteres de una tecla sólo van a quien recibió su key-down (`TextGate`),
    aunque el foco cambie con la tecla mantenida, y una composición a medias se cancela al cambiar
    de destino. Lo que entra pierde los controles, los caracteres bidi y los que no se ven (un texto
    pegado podría pedir con ellos al agente algo que el usuario no lee), y se corta en el tope (256,
    100 y 4000 caracteres). Copiar y pegar sólo salen de una tecla y pasan por el `Host`.
    Los clics en un campo, en la barra y en los segmentos pasan por la puerta de foco S20. Tests:
    `debug_never_shows_the_text`, los de `text_gate`, los e2e
    `the_bar_finds_shows_and_gives_the_keys_back`, `the_prompt_is_edited_and_sent_to_nobody` y
    `a_letter_held_in_a_field_never_reaches_the_shell`.
  - **S28 — Lanzar un agente**: un agente sólo arranca con Intro o con el botón de enviar, y con el
    foco en la ventana (S20). El prompt viaja como un único argumento, entrecomillado por
    `build_command_line`: ninguna shell lo lee, así que `&`, `%VAR%` o `"` llegan tal cual. Por eso
    nunca se ejecuta un `.cmd` o `.bat`, cuyos argumentos vuelve a leer `cmd`. Un prompt que empieza
    por `-`, o que es una sola palabra, lleva un espacio delante para que no sea una opción ni una
    orden del agente. El ejecutable se busca como en S18, sin la carpeta actual; del `.cmd` de npm
    se leen 64 KiB como mucho y sólo vale una ruta relativa que acabe en el script esperado. El
    acceso completo hay que elegirlo cada vez y la nota lo dice con todas las letras. Nunca arranca
    en otra carpeta que la que muestra la vista. La única excepción es la pregunta de los límites
    (S26): `claude -p /usage`, sin herramientas ni petición del usuario, y sólo si el ejecutable está
    en una unidad fija de este equipo. Los logs
    llevan sólo si hubo agente. Mientras corre, el prompt es visible en la línea de órdenes del
    proceso para los demás programas del usuario, como al escribirlo en una shell. Tests: los de
    `agent_cli` y los e2e de `tests/app/ask.rs`.
  - **S30 — La carpeta que dice la shell**: cualquier programa puede escribir esos avisos, también
    uno remoto. Sólo se acepta una ruta con letra de unidad (nunca UNC ni de dispositivo, que
    enviaría las credenciales a un servidor), sin flujos (`:`), sin controles ni caracteres que
    oculten o reordenen texto, sin nombres que acaben en punto o espacio (Windows los recorta: `..`
    y `... ` dirían una carpeta y abrirían otra) y de 4 KiB como mucho; en `OSC 7`, sólo de este
    equipo. Sirve para mostrarla, para leer su proyecto (S29) y para arrancar ahí la shell de
    un panel que abre el usuario (con las comprobaciones de S22), y no se registra. Límites que quedan: quien escriba el aviso elige
    en qué carpeta existente arranca esa shell y cuál propone New session, también para un agente
    (la vista la muestra antes de lanzarlo), y `cmd` busca los programas primero en su carpeta; y
    un enlace a otra máquina dentro de una unidad con letra se sigue, como en D61. Tests:
    `what_is_not_a_folder_of_this_computer_is_ignored`, `a_report_must_end_well_and_be_short`.
  - **S31 — Clientes de UI Automation**: cualquier programa del usuario puede ser uno. Lee lo que se
    ve (títulos, carpetas, lo escrito en los campos y, desde D113, el texto visible de los paneles) y
    oye lo que aparece en el que tiene el foco. Una contraseña que el programa no muestra no está en
    ese texto. Puede pulsar los botones, también el que lanza un agente (S28) y el que abre el selector de carpeta (S22). No
    gana nada que no pudiera hacer ya con `SendInput` o una captura, y según la documentación de
    Windows un proceso de menor integridad necesita `uiAccess`. Cada petición pasa por la puerta de
    foco S20: con la ventana en segundo plano no hace nada. No es una
    barrera contra un programa hostil, porque por defecto (`AutoSetFocus`) el cliente trae antes la
    ventana al frente; sí evita que algo ocurra sin que se vea. El elemento se busca otra vez al
    llegar la petición: si ya no está o está deshabilitado, no hace nada. Lo escrito entra como un
    pegado (sin controles ni bidi y con el tope de S27). La cola tiene 64 plazas; las demás se
    rechazan. Los mensajes con los que esto funciona no llevan datos: falsificarlos sólo hace que la
    ventana mire una cola vacía o conteste a quien pregunta. Los logs dicen la acción y la etiqueta
    del elemento, nunca nombres ni valores (D24). Tests:
    `a_window_without_the_focus_ignores_what_is_asked`, `only_what_would_change_something_is_done`,
    `an_agent_is_chosen_asked_and_started`, `closing_with_a_client_that_listens_ends_the_app` y los
    de `dolf-window/tests/window/access.rs`.
- **Datos del proyecto (hito 3.5)**:
  - **S29 — Un repositorio ajeno**: la carpeta puede venir de cualquiera y basta con entrar en ella
    para leerla. No se ejecuta nada de su configuración (filtros, `core.fsmonitor`, `textconv`,
    *hooks*) ni se lanza `git`. Nada lleva a la red: la carpeta, `gitdir:`, `commondir`,
    `alternates` y `core.attributesFile` sólo valen con letra de unidad, `include.path` no se sigue,
    lo que está sólo en la nube no se abre y un objeto que falta no se pide. Enlaces (simbólicos,
    *junctions* y puntos de montaje): dentro del repositorio no se cruza ninguno. En el camino a esos
    cuatro destinos tampoco, desde la raíz de la unidad (la configuración del usuario, que él mismo
    escribe, sí puede ser un enlace: se resuelve sin abrirlo); sólo se admiten los que ya están en el camino
    a quien los nombra (la carpeta, el `.git` o, para `core.attributesFile`, la del usuario). La
    carpeta que se lee sí puede estar detrás de un enlace, porque hay quien trabaja así: se lee a
    dónde lleva, sin abrirlo, y si no es una unidad de este equipo no se lee nada. La raíz del
    repositorio no se busca más arriba de un enlace.
    Una ruta del índice con `..`, `:`, un dispositivo o una ruta absoluta no se busca en el disco. No
    se escribe nada: ni el índice ni un `.lock`. Todo tiene tope: índice (64 MiB), ruta, objetos,
    diferencias encadenadas, atributos y sus patrones, memoria en toda la lectura, submódulos (3
    niveles) y tiempo (§4.17). Los packs se mapean sólo en unidades fijas, porque quitar la unidad
    terminaría el proceso; límite que queda: un disco USB externo cuenta como fijo. Un pánico
    al leer se queda en un resultado sin cambios. `Debug`, errores y logs no llevan rutas,
    ramas ni contenido (D24). Límites que quedan, como en D61: una letra puede ser de red si el
    usuario la asignó así, y un enlace cambiado entre mirarlo y abrirlo se sigue. Tests: los de
    `tests/git/hostile.rs`, `elsewhere.rs` y `slow.rs`, como `no_program_of_the_settings_is_ever_run`,
    `nothing_is_written`, `nothing_damaged_makes_it_panic`,
    `a_path_that_is_not_of_a_drive_is_never_used`, `nor_one_with_a_link_on_the_way` y
    `a_pattern_that_doubles_its_time_is_not_compared`.
- **Instalador (S32)**: sólo escribe donde el usuario ya puede; el manifiesto dice `asInvoker`, así
  que Windows no pide administrador por llamarse *setup*. Lleva las mismas mitigaciones que la app:
  se ejecuta desde la carpeta de descargas, donde cualquiera puede haber dejado una DLL. No descarga
  nada, no cambia el `PATH` ni las asociaciones y no se añade al inicio de sesión. **Sin firma
  todavía**: SmartScreen puede avisar la primera vez. Tests: los de `dolf-setup`, con carpetas y
  clave propias.
- **Aislamiento de fallos**: un pánico en los hilos de una sesión termina esa sesión con
  `ExitStatus::Failed`, nunca la aplicación (`panic = "unwind"` en todos los perfiles).
- **Configuración y datos**: bajo `%APPDATA%`/`%LOCALAPPDATA%` del usuario (ACL privadas por
  defecto). En Fases 1-5 no se almacenan secretos.

## 10. Calidad y flujo de trabajo

- `cargo xtask ci` = longitud de los archivos + `fmt --check` + `clippy --workspace
  --all-targets -D warnings` + el mismo `clippy` de la app y del instalador en *release* + `test --workspace` +
  `cargo deny check` + `cargo xtask shaders --check` (shaders precompilados al día) + `cargo xtask
  icons --check` (`.ico` y `.res` al día, desde el 3.3a). Obligatorio en verde antes de cada commit.
- **Archivos pequeños, una responsabilidad por archivo.** Ningún `.rs` pasa de 500 líneas (lo
  comprueba el CI); lo normal es quedarse por debajo de 400. Las pruebas unitarias largas van en
  un `tests.rs` hermano, y las de integración, repartidas por área en `tests/<binario>/`. Un
  módulo que crece se divide en submódulos con nombre propio, nunca en «parte 1» y «parte 2».
- `dolf-app` separa por módulos lo que hace `Terminal`: `app/startup` arranca, `app/events`
  reparte los eventos de la ventana, `app/wake` los de los hilos, `app/frame` dibuja, y `app/tabs`,
  `app/input`, `app/fields`, `app/search`, `app/tooltip`, `app/views`, `app/chrome`, `app/access` y `app/usage`
  llevan cada uno su parte. Son hijos de `app`, así que ven el estado privado de `Terminal` sin
  hacerlo público.
- Commits convencionales (`feat:`, `fix:`, `test:`, `chore:`, `docs:`, `perf:`, `refactor:`), en
  español desde el 2026-12-28.
- Ejecución: cada tarea del plan la implementa un subagente Claude y otro la revisa. Nunca
  dos agentes editan los mismos archivos a la vez. Auditoría técnica al cerrar cada fase.
- Pruebas que necesitan Git Bash, PowerShell 7 o WSL se **saltan con un mensaje** si la
  shell no está instalada (nunca fallan en falso ni pasan en falso).

## 11. Riesgos principales

| Riesgo | Impacto | Mitigación |
|---|---|---|
| Bugs del ConPTY inbox de Windows 11 (reflujo en resize, ancho de emoji distinto al de `unicode-width`) | Artefactos visuales | Pruebas de compatibilidad en Fase 2; en Fase 6 evaluar distribuir `conpty.dll` + `OpenConsole.exe` de Windows Terminal (MIT) con fallback al inbox |
| `ClosePseudoConsole` bloqueante | App colgada al cerrar pestaña | Se llama desde el hilo `control`, con el reader drenando y tope de 5 s (§5.2) |
| API de `alacritty_terminal` cambia entre versiones | Coste de mantenimiento | Encapsulado en `dolf-term`, versión fijada en `Cargo.lock`, fixtures VT como red de seguridad |
| UI nativa propia (D25): hay que construir a mano widgets, campos de texto, IME/TSF y accesibilidad (UIA) | Esfuerzo y riesgo de calidad en los hitos 3.2-3.6 | Núcleo independiente de la UI; hitos pequeños con revisión y presupuestos medidos en cada uno |
| Formatos locales de agentes cambian sin aviso | Métricas rotas | Adaptadores tolerantes y versionados; si un formato no se reconoce se marca "no disponible", nunca se inventa |
| `win32-input-mode` (modo 9001 de ConPTY) no soportado | Algunas combinaciones de teclas (AltGr, Ctrl+Espacio) pierden fidelidad en PSReadLine | Fase 3, cuando haya virtual-key/scan codes reales de la ventana; `KeyEvent` ya los transporta |

## 12. Registro de decisiones

| # | Fecha | Decisión | Motivo |
|---|---|---|---|
| D1 | 2026-11-24 | Rust stable 1.100.0, edición 2024, MSVC | Toolchain instalado y actual |
| D2 | 2026-11-24 | `alacritty_terminal` encapsulado en `dolf-term` | §4.1 |
| D3 | 2026-11-24 | Hilos + canales `std`, sin `tokio` en el núcleo | §4.3 |
| D4 | 2026-11-24 | `windows-sys` + `winreg` para FFI | §4.2 |
| D5 | 2026-11-24 | Sin Job Object con kill-on-close | §5.2 |
| D6 | 2026-11-24 | `OscGuard` propio (64 KiB) | `vte` std no acota OSC (verificado en el código fuente) |
| D7 | 2026-11-24 | Framework UI: spike GPUI vs D3D11 propio al inicio de la Fase 3 (preferencia GPUI) — **sustituida por D25** | §4.8 y referencia visual |
| D8 | 2026-11-24 | Sólo dependencias permisivas | Licencia del proyecto sin decidir |
| D9 | 2026-11-24 | Sin Codex; implementación y revisión con subagentes Claude | Decisión del usuario |
| D10 | 2026-11-24 | (Sustituida por D122.) Tipografía UI: Inter (OFL) en lugar de SF Pro | Licencia de SF Pro limitada a plataformas Apple |
| D11 | 2026-11-24 | Barra de título propia con botones nativos de Windows a la derecha (no semáforo de macOS) | Convención de la plataforma y Snap Layouts |
| D12 | 2026-11-24 | Sólo Windows 11 22H2+ (build ≥ 22621); se elimina Windows 10 | Decisión del usuario. 22H2 es el primer build con `DWMWA_SYSTEMBACKDROP_TYPE`, Cascadia Mono incluida y ConPTY más maduro |
| D13 | 2026-11-24 | Memoria por sesión en reposo: presupuesto ≤ 6 MiB en las Fases 1-2 (antes ≤ 3 MiB) | Medido 5,2 MiB a 120 columnas: buffer de sync de `vte` 2,01 MiB (reserva anticipada), caché de filas de `alacritty_terminal` ~2,9 MiB (la activa el `ESC[2J` inicial de ConPTY), DolfTerm ~0,4 MiB. Sin fork ni filtrar `ESC[2J` (riesgo semántico). Fase 6: proponer cambios upstream (con permiso del usuario) para volver a ≤ 3 MiB. La caché de filas ya se suelta al arrancar (D123) |
| D14 | 2026-11-24 | Parser ASCII ≥ 60 MB/s (antes ≥ 200); throughput ConPTY sólo informativo, se acota `session_overhead_pct` ≤ 10 % | El parser lo limita el motor (scroll/historial de alacritty; ~168 MB/s sin scrollback) y aun así supera con creces lo que entrega ConPTY. El throughput extremo a extremo lo limita conhost (~1,5 MB/s con `cmd /c type`, escrituras de ~80 bytes); lo que controla DolfTerm es su sobrecoste sobre ese techo |
| D15 | 2026-11-24 | `OscGuard` con estado `EscSent` y emisión de `ESC \` al descartar | Cierra un bypass del guard y evita que una OSC descartada deje a `vte` a mitad de secuencia (hallazgos críticos de la Tarea 10) |
| D16 | 2026-11-24 | Títulos OSC 0/1/2 acotados a 2 KiB en el guard | Sin tope, la pila de títulos permitía amplificar ~256 MiB |
| D17 | 2026-11-24 | El saneado de títulos elimina además controles bidi y caracteres de ancho cero. Desde el 2026-12-28, todos los `Default_Ignorable_Code_Point` y U+2028-2029 (`is_hidden`), salvo U+FE0E y U+FE0F | Evita títulos de pestaña engañosos (suplantación). Los dos que quedan eligen cómo se dibuja un emoji |
| D18 | 2026-11-24 | El guard arrastra los finales UTF-8 incompletos entre bloques | `vte` 0.15 pierde un carácter tras un carácter de 2 bytes partido entre lecturas ("ñoñería" → "ññería"); candidato a reportar upstream |
| D19 | 2026-11-24 | Grid máximo 1000 × 500 en `dolf-term`; scrollback máximo 100 000 líneas también en la librería | Límites en la capa más baja, no sólo en la configuración: ningún llamador puede pedir reservas gigantes |
| D20 | 2026-11-24 | Hilo `killer` por sesión durante el cierre; el plazo de gracia cuenta desde el inicio del cierre | El cierre queda acotado aunque `ClosePseudoConsole` tarde; `close_all` en paralelo con plazo compartido |
| D21 | 2026-11-24 | Eventos `Output`, `Bell`, título y portapapeles coalescidos; `ClipboardStore(id)` + `take_clipboard()` | Un hijo que imprime BEL en bucle hacía crecer sin límite el canal de eventos |
| D22 | 2026-11-24 | MPL-2.0 retirada de las licencias permitidas en `cargo-deny` | Sólo licencias permisivas (D8) |
| D23 | 2026-11-24 | La API de lectura para el renderer (`damage()` / `renderable()`) se aplaza al spike de la Fase 3 — **cerrada por D25 (`render_into`)** | Prometida en §4.8 pero sin consumidor real todavía; diseñarla antes fijaría una forma equivocada |
| D24 | 2026-11-24 | Los logs nunca contienen contenido del terminal (sólo ids, longitudes, estados y códigos); sin puente `tracing-log`; sólo objetivos `dolf*`; el hook de pánico registra sólo la longitud del mensaje | El contenido del terminal puede incluir secretos |
| D25 | 2026-11-25 | UI nativa Direct3D 11 + DirectWrite + Direct2D; GPUI descartado. `Terminal::render_into` cierra D23 | Spike medido (§4.8): ~49 vs ~56 MiB, primer frame ~140 vs 221-480 ms, CPU en reposo ~0 vs ~170 ms por 10 s, tecla → Present p95 2,2 vs 7,0 ms, y GPUI arrastra 3 dependencias MPL-2.0 (D22) |
| D26 | 2026-11-25 | Integración de shell automática y desactivable | Decisión del usuario: un *hook* de prompt mínimo (carpeta actual y marcas de prompt) al lanzar cada shell; se podrá desactivar en la configuración. Se implementa en el hito 3.5 (spec §6.7) |
| D27 | 2026-11-25 | Meta de 40 MiB de memoria GUI retirada; presupuesto ≤ 60 MiB | La base la domina el driver de GPU (~45 MiB de línea base), no el código de DolfTerm; el spike midió ~49 MiB con 1 pestaña |
| D28 | 2026-11-25 | Opción de configuración `starting_directory` (§4.4) | Requisito del usuario de arrancar en una carpeta concreta sin fijarla en el código: ruta absoluta validada, con respaldo en la carpeta del perfil; nunca se registra en logs |
| D29 | 2026-11-25 | `dolf-uiprobe`: crate propio sólo de pruebas y medición | `unsafe` de pruebas (envío de mensajes a ventanas propias, métricas de proceso) fuera de `dolf-platform` y sin posibilidad de enlazarse en `dolfterm`, aunque la unificación de *features* del workspace lo activara (S4) |
| D30 | 2026-11-25 | Definiciones de medida de los presupuestos de GUI (§6): primer frame = mediana de 3 lanzamientos tras uno de calentamiento; crecimiento de la inundación medido en una segunda inundación con el scrollback ya saturado; latencia de UI bajo inundación con sondas de mensaje registrado (QPC); muestras de tecla perdidas = 0 | El primer lanzamiento tras enlazar un binario nuevo sin firmar se atribuye al antivirus y al disco frío (entorno, no código; sin verificar); el scrollback de 10 000 líneas es memoria diseñada y ya está acotada por `scrollback_10k_120_mib`; la latencia "tecla" bajo inundación sólo medía la cadencia de presentación. Sin relajar ningún presupuesto |
| D31 | 2026-11-25 | Smart App Control desactivado en el equipo de desarrollo; los binarios de release se firmarán en la Fase 6 | SAC bloquea binarios sin firmar. Se revisará el arranque en frío con un binario firmado e instalado (el primer lanzamiento sin firmar se mide aparte como `gui_first_launch_after_build_ms`) |
| D32 | 2026-11-25 | La selección vive en el motor (`dolf-term`), no en la UI | Sigue al texto marcado y no a la posición de pantalla cuando llega salida, se prueba sin ventana y las dos mitades de un carácter ancho comparten `CellFlags::SELECTED` |
| D33 | 2026-11-25 | `MessageBoxW` como diálogo provisional (`Window::confirm`/`notify`) hasta que el 3.3 tenga diálogos propios | Confirmar un pegado multilínea es de seguridad (S8) y no puede esperar al chrome; el diálogo del sistema es accesible y no añade superficie de dibujo |
| D34 | 2026-11-25 | OSC 52 sólo con foco (S9) | Un proceso en segundo plano no debe cambiar en silencio lo que el usuario va a pegar; la lectura sigue prohibida |
| D35 | 2026-11-25 | Límite de pegado de 4 MiB (`MAX_PASTE_BYTES`) | Acota memoria y el tiempo de escritura al PTY ante un portapapeles enorme; se avisa en vez de truncar |
| D36 | 2026-11-25 | Copiar al seleccionar, activado | Decisión del usuario |
| D37 | 2026-11-25 | `Ctrl+C` copia sólo con selección; `Ctrl+C`/`Ctrl+V` como Windows Terminal; clic derecho copia (y quita la selección) o pega | Decisión del usuario; sin selección `Ctrl+C` sigue enviando `^C` |
| D38 | 2026-11-25 | El 3.2 se divide en 3.2a (selección, portapapeles, scrollback con ratón y teclado, ratón para TUIs) y 3.2b (búsqueda, IME/TSF, `win32-input-mode`, emoji y respaldo de fuentes, pendientes de la auditoría 3.1) | Entregar primero la prioridad del usuario con un hito revisable |
| D39 | 2026-11-25 | El portapapeles exige ventana propietaria (`owner_hwnd`) | Abrirlo con propietario NULL podría secuestrar la sesión de portapapeles de otra aplicación (resolución del controlador durante el 3.2a) |
| D40 | 2026-11-26 | IME con IMM32 en lugar de TSF (enmienda E1 de la spec) | Windows 11 sirve todas sus IME por IMM32 (CUAS); `ITextStoreACP` en Rust son miles de líneas de COM delicado frente a "ligero y rápido". Se reevalúa con campos de texto propios (3.3/3.4) |
| D41 | 2026-11-26 | Atlas de color perezoso, sólo COLR v0 y bitmaps, rasterizado en CPU/WARP | Sin emoji no existe y la memoria en reposo no sube; SVG y COLR v1 quedan fuera y no hicieron falta en Segoe UI Emoji de este equipo |
| D42 | 2026-11-26 | El modo de teclado (win32 o clásico) se decide por evento | `win32_input_mode()` se lee junto con la selección bajo un solo bloqueo; al cambiar de modo se reinician ambos traductores, sin estado colgado entre modos |
| D43 | 2026-11-26 | En modo win32 las letras llevan su Unicode en el key-down y se descarta el `WM_CHAR` de la tecla | Evita texto duplicado y mantiene el registro de tecla completo para la aplicación |
| D44 | 2026-11-26 | Se descartan sólo los `WM_CHAR` propios de la tecla, hasta el primero igual a su carácter, antes o después del key-up; **sustituye** la regla de la Task 3 (descartar todo hasta el siguiente key-down) | La regla anterior hacía que un Escape enviado con `PostMessage` se tragara el `type "..."` posterior del bench y la inundación nunca arrancaba. Prueba de regresión `text_after_a_posted_key_reaches_the_shell` |
| D45 | 2026-11-26 | `Debug` redactado en `KeyInput`, `Composition` y los eventos IME | D24 aplicado a la entrada: un `{:?}` accidental no puede dejar teclas ni texto de composición en los logs |
| D46 | 2026-11-26 | `ExtensionPointDisable` y `longPathAware` en el proceso de la GUI | Menos superficie de inyección (S14) y rutas largas en configuración y carpeta de arranque (S15) |
| D47 | 2026-11-26 | Los logos se rasterizan en CPU a un atlas de la UI | Dos motivos: el SVG de Direct2D no soporta `<mask>` ni `feGaussianBlur`, y dibujar los SVG con Direct2D en la GPU dejó ~13 MiB residentes en el prototipo. El atlas se hace a la medida del DPI y no cuesta nada si no hay logos |
| D48 | 2026-11-26 | Marco propio con `WM_NCCALCSIZE` y `WM_NCHITTEST`: regiones de la app y botones de la barra manejados por la app | Snap Layouts (`HTMAXBUTTON`), arrastre y bordes sin marco clásico; S16 acota lo que puede devolver el *hit test* |
| D49 | 2026-11-26 | El renderer de la UI crea su propio dispositivo Direct2D (segundo en reposo; el del atlas de color es perezoso) — **sustituida por D56** | Aísla la UI del grid y simplifica la propiedad; se comparte sólo si la memoria lo exigiera (medido: ~57 MiB frente al presupuesto de 60) |
| D50 | 2026-11-26 | `cargo xtask icons` genera `.ico` y `.res` sin `rc.exe`; `icons --check` en `ci` | Sin depender del SDK de recursos y con resultado reproducible y versionado; `resvg` sólo en `xtask` |
| D51 | 2026-11-26 | Las pestañas crean su sesión fuera del bloqueo de `sessions` (reservar id, lanzar, insertar) | `Session::spawn` tarda decenas de ms y bloqueaba la UI y a las demás pestañas |
| D52 | 2026-11-26 | Enrutado de eventos por id de sesión y del ratón por quien recibió la pulsación | Una pestaña en segundo plano no fuerza frames de terminal y un arrastre no cambia de dueño a mitad |
| D53 | 2026-11-26 | Gancho de comando de prueba sólo en debug; el bench de release usa un clic a la ventana propia | Los modificadores se leen con `GetKeyState`, de modo que un atajo no puede enviarse con `PostMessage`; el clic no inyecta entrada global |
| D54 | 2026-11-26 | Presupuesto `gui_per_tab_private_mib` ≤ 8 MiB, medido en un lanzamiento propio | Medido 5,3 a 5,9 MiB; sólo es la pestaña (sesión + terminal), sin hijos |
| D55 | 2026-11-26 | Cerrar pestaña con `Ctrl+Shift+W` (E3) y el 3.3 partido en 3.3a y 3.3b (E4) | `Ctrl+W` pertenece a la shell; el chrome y las pestañas se pueden usar antes que los paneles divididos y la búsqueda |
| D56 | 2026-11-26 | Un único dispositivo Direct2D por `Gpu` (`Gpu::d2d`, perezoso), compartido por los dos atlas y la UI; los atlas mantienen `ClearResources(0)` | Medido: ~1,3 MiB menos en reposo (mediana 55,98 frente a 57,27 MiB; 55,6-57,0 frente a 57,1-57,6). `ClearResources(0)` vacía también las cachés de la UI, que se rehacen en el mismo frame: CPU sólo en frames con glifos nuevos, sin memoria extra en reposo |
| D57 | 2026-11-26 | Enmiendas E7-E11 de la spec: el 3.4 antes que el 3.3b; prompt no editable hasta el 3.3b (Intro = Open terminal, Esc cierra); `+`/`Ctrl+Shift+T`/New session abren la vista; textos de la UI en inglés («No agent data yet»); rama desde `.git/HEAD` sin `gix` | Decisión del usuario: ver pronto las vistas del prototipo. El campo de texto con IME es del 3.3b y `gix` de la cabecera de proyecto del 3.5; leer `HEAD` basta para mostrar la rama sin dependencias nuevas |
| D58 | 2026-11-26 | `Tab` con `TabContent::{Terminal, NewSession, Usage}` en `dolf-app`; Open terminal convierte la vista en terminal en el mismo sitio y con el mismo `TabId` | Una vista no necesita sesión, grid ni teclado: no cuesta memoria de terminal y ninguna tecla puede llegar a un PTY por error. El nombre `TabContent` evita la confusión con el `TabKind` de visualización de `dolf-ui` |
| D59 | 2026-11-26 | `state.toml` con un único escritor (`dolf-state`, canal que se queda con la instantánea más reciente, unido al cerrar); `dolf-config` depende de `dolf-platform` para `read_bounded`/`write_atomic` | Dos guardados seguidos en hilos sueltos podían terminar en otro orden y dejar el estado antiguo. La dependencia no crea ciclos |
| D60 | 2026-11-26 | Selector de carpeta con `IFileOpenDialog` (`FOS_PICKFOLDERS`) en el hilo de UI; sólo devuelve rutas `X:\…` y la carpeta inicial sólo se pasa con letra de unidad | Es el diálogo nativo y accesible de Windows. Las rutas UNC o de dispositivo podrían contactar con un servidor (NTLM) al resolverlas |
| D61 | 2026-11-26 | Rama git sólo para carpetas con letra de unidad, también el destino de `gitdir:`; lectura en un hilo `dolf-git` desprendido por cambio de carpeta | Leer `\\servidor\…\.git\HEAD` puede enviar credenciales NTLM. Una unidad de red asignada (`Z:`) puede bloquear ese hilo hasta el tiempo de espera de SMB, pero no la UI; el servidor lo eligió el usuario. Un enlace (simbólico, *junction* o punto de montaje) en la carpeta, `.git`, el destino de `gitdir:` o `HEAD` no se sigue (`symlink_metadata`). Límite que queda: sólo se mira el último componente, así que un enlace en una carpeta antecesora se sigue, y uno cambiado entre la comprobación y la apertura también; sólo un enlace simbólico puede apuntar a un recurso UNC (una *junction* sólo apunta a volúmenes locales) y crearlo exige permisos de administrador o el modo de desarrollador, en una carpeta que el usuario abre. Los puntos de reanálisis que no son enlaces, como los archivos de OneDrive, se leen como siempre |
| D62 | 2026-11-26 | La rueda en Agent usage queda exenta de la puerta de foco S20, como el *hover* | Sólo desplaza la vista y no ejecuta nada; Windows 11 entrega la rueda a ventanas inactivas por defecto y el terminal también desplaza sin foco. Los clics de la vista siguen exigiendo foco |
| D63 | 2026-11-26 | Rango inicial de Agent usage: 7 días; el resumen se calcula sólo al abrir y al cambiar rango o agente (`view_summary`, con la lista de AGENTS sin filtrar) | La spec no fijaba el rango; 7 días coincide con el prototipo y con «Last 7 days» del estado vacío. Recalcular en *hover*, rueda o frame costaría CPU sin cambiar nada |
| D64 | 2026-11-26 | `Canvas::measure` redondea el ancho hacia arriba a DIP enteros (también el `Canvas` grabador); `text` sigue recortando al ancho redondeado hacia abajo | Un rectángulo tan ancho como su medida recortaba el texto («No ag…», «TOKENS BY D…»). Arreglarlo en la medida conserva la garantía de que un texto nunca pasa de su caja (S17) y no cambió ningún golden; una tolerancia en `text` la rompía |
| D65 | 2026-11-26 | *Fixture* de Agent usage tras `#[cfg(any(test, all(feature = "usage-fixture", debug_assertions)))]`; `dolf-app` activa siempre la *feature* y el flag `--dev-usage-fixture` es `#[cfg(debug_assertions)]` | Cargo no puede condicionar una *feature* a `debug_assertions`. Así *release* ni compila el *fixture* (comprobado: «model-c» no aparece en el `.exe` de release) y S24 se cumple al pie de la letra |
| D66 | 2026-11-26 | Una ejecución con `--metrics-dir` no lee ni escribe `state.toml`; `dolf-uibench` abre la segunda pestaña de terminal con un clic en `+` (New session) y un Intro enviado a la ventana propia tras `WM_SETFOCUS`, y mide aparte la vista Agent usage (`gui_usage_view_private_mib`, sin límite). Completa D53 | Desde E9 el clic en `+` ya no abría una terminal y el bench agotaba el tiempo. El bench usa el binario de release, que no tiene host de pruebas ni comando de prueba; Open terminal guardaría en el `state.toml` real. No se añade ningún gancho que salte S20: el flag sólo quita E/S, y así las mediciones no dependen de lo que recordó una sesión anterior |
| D67 | 2026-11-26 | U+2500–U+259F se rasterizan a mano en el atlas (`dolf-render::boxdraw`): la cobertura de la baldosa entera (`ancho × celdas` por `alto`, los mismos píxeles enteros que muestrea el *shader*) se calcula en CPU y se sube con `UpdateSubresource` tras el `EndDraw` de Direct2D; nunca pasan por el clasificador de color, y la clave del atlas ignora negrita y cursiva (dibujan la misma forma): una sola baldosa por carácter y ancho. Rectas a 0 o 255 en píxeles enteros; curvas (`╭╮╯╰`) y diagonales con supermuestreo 4×4; sombreados a 64/128/191. Línea fina `t = max(1, (ancho + 4) / 8)`, gruesa `max(t + 1, 2t)`, doble dos finas con `t` de hueco, centradas en `(n − grosor) / 2`. Con dimensiones impares las mitades se parten en `n / 2`: `▀` ocupa las filas `0..alto/2` y `▄` el resto (`▌` las columnas `0..ancho/2` y `▐` el resto), así que la mitad inferior o derecha lleva el píxel de más y las dos encajan sin solaparse. Los guiones (`┄┈╌` y sus verticales) dejan huecos iguales, también el que cruza el borde de la celda (la celda empieza con medio hueco y acaba con el resto), y reparten los píxeles sobrantes entre los guiones; con un hueco de 1 px el primer guion toca el borde: se prefiere el ritmo continuo entre celdas a guiones que nunca toquen el borde | Con el contorno de la fuente, los bloques no llenan la celda en píxeles enteros: según el tamaño quedan rayas entre filas, y en la mascota de Claude Code los cuadrantes salían desplazados un píxel y con bordes grises (captura e2e antes y después, plan de glifos de bloque, Task 3). Es lo que hacen Windows Terminal, kitty y WezTerm. Las fórmulas sólo dependen del tamaño de celda, así que los brazos de celdas vecinas coinciden; no toca el *shader* ni el registro de celda, y cuesta como mucho 160 baldosas del atlas existente (una por carácter; un carácter en celda ancha usa otra de dos celdas) |
| D68 | 2026-11-27 | Estado de agentes por árbol de procesos, adelantado de la fase 4: instantánea Toolhelp32 en el hilo `dolf-procs`, pedida por actividad de la sesión (salida o título) y por la comprobación tras la calma, agrupada para todas las pestañas (como mucho una cada 2 s, más una final); agente = descendiente más cercano de la shell llamado `claude.exe` o `codex.exe` | Es lo único que dice qué agente corre sin leer nada suyo. Agrupar para todas es más estricto que «2 s por sesión» de la spec: una sola instantánea sirve a todas las pestañas. `codex.exe` es el ejecutable nativo que lanza el paquete npm (verificado en la instalación de pnpm sin ejecutarlo). Un agente dentro de WSL no se ve |
| D69 | 2026-11-27 | `OSC 9;4` manda por ejecución del agente: desde el primero se ignora la heurística de salida; 1, 3 y 4 → Working; 0 y 2 sólo terminan un Working (desde Idle o Done no producen Done); sin agente se ignora y no fija el mando; un nuevo agente, uno distinto o su salida lo reinician. Un `OSC 9;4` terminado por un `ESC` suelto se descarta | Es la señal explícita del agente y no depende del ritmo de la salida. Un reset `9;4;0` al arrancar no debe mostrar un Done falso. Si el mismo agente sale y vuelve a arrancar entre dos instantáneas, la ejecución no se reinicia (se compara sólo el índice); queda como límite conocido |
| D70 | 2026-11-27 | Heurística de salida sin `OSC 9;4`: salida o cambio de título → Working; 3 s sin salida → Done. Se ignora la salida de los 500 ms tras tecla, pegado, cambio de tamaño, foco o activación; mientras la salida manda, esa entrada también lleva la calma a 3 s después de ella (el foco y la activación, sólo a 500 ms). «Done» se quita al activar la pestaña o con la primera tecla o pegado en ella | Sin eco, escribir en el prompt encendería Working; sin aplazar la calma, teclear sin parar acabaría en un Done falso. Si la pestaña ya está activa cuando el agente termina, Done se muestra igual (el usuario puede mirar otra ventana) |
| D71 | 2026-11-27 | Un solo plazo para toda la app en el hilo `dolf-deadline` (`recv()` sin espera cuando no hay ninguno): el mínimo de calmas, comprobaciones y del fotograma del círculo, recalculado tras cada evento y enviado sólo si cambia o tras un despertar. El círculo gira a 10 fps sólo con la sidebar abierta, alguna fila Working y la ventana sin minimizar; cada fotograma avanza la fase y la hora del último | Plazos concretos en vez de temporizadores periódicos (E6): sin agentes no hay plazo, ni despertares ni frames. Reenviar tras un despertar cubre el plazo que el hilo ya consumió; avanzar la hora en cada fotograma evita un bucle de reprogramación inmediata |
| D72 | 2026-11-27 | Los resultados de `dolf-procs` van a una cola en `Shared` y despiertan la UI; se aplican sólo si la pestaña existe, es de terminal y tiene sesión. El `ProcWorker` y el `Deadlines` se crean en `app::run` (necesitan el `Waker` de la ventana) y se cierran al soltar la app | Los `TabId` no se reutilizan y la sesión de una pestaña no cambia, así que basta la pestaña para saber que el resultado es de esa sesión; el de una pestaña cerrada se descarta sin más. Los dos hilos terminan al soltar sus *handles* (acotado: como mucho una instantánea en curso) |
| D73 | 2026-11-27 | Pruebas e2e con un agente simulado: el ejemplo de Cargo `fake_agent` (sólo lee sus argumentos) se copia a la carpeta temporal del test como `claude.exe` y se lanza **por su ruta completa**; las filas se leen con el comando de prueba 5 (`rows.txt`, sólo en debug con `--test-host-dir`) | Nunca se ejecuta el Claude Code real. Un `claude.exe` suelto lo encontró en el `PATH` durante el desarrollo: cmd se salta la carpeta actual cuando `NoDefaultCurrentDirectoryInExePath` está definida. El comando de prueba sigue las reglas del gancho de D53 |
| D74 | 2026-11-27 | Ajustes de la revisión final del estado de agentes: (1) un reporte de ratón o la rueda enviada como flechas en la pantalla alternativa abren la ventana de eco de 500 ms (`InputKind::Pointer`) sin quitar «Done»; (2) en títulos de la UI se usan fuentes de color para U+1F000 en adelante, U+FE0F o un carácter del BMP con `Emoji_Presentation=Yes` (tabla de 33 rangos en `dolf-render::ui::canvas`, de `emoji-data.txt`), y el resto (`✳` U+2733, los puntos braille) se dibuja en el color del texto; (3) `OSC 9;4` se coalesce en un `ProgressReport` (último valor + si alguno era 1, 3 o 4) en el `OscGuard`, la cola del terminal y la ranura de la sesión; (4) `snapshot_processes` devuelve error si el recorrido acaba con otro código que `ERROR_NO_MORE_FILES` | (1) En una TUI a pantalla completa, desplazar o hacer clic la hace redibujar: sin eco salía un Working y luego un Done falsos. No quita Done porque mover la rueda no es responder al agente. (2) Sin la tabla, ✅ ⭐ ⚡ salían monocromos en contra de la spec; la tabla es pequeña y fija, y los símbolos de estado de los agentes son `Emoji_Presentation=No`. (3) Con sólo el último valor, una ejecución corta (inicio y fin en una lectura) llegaba como un `0` desde Idle y se perdía su Done. (4) Una lista truncada haría que todas las pestañas perdieran su agente (logo que parpadea y mando de `OSC 9;4` reiniciado) |
| D75 | 2026-11-27 | El árbol de paneles es puro y vive en `dolf-ui` (`PaneTree` en un *arena*, aritmética en píxeles físicos); un `Separator` se nombra por los dos paneles que separa (`between`), no por el índice de su nodo | Se prueba sin ventana ni GPU. El índice de un nodo cambia al dividir o cerrar (el *arena* se compacta): un arrastre guardado movería otra división; el par de paneles consecutivos sólo puede nombrar esa división o ninguna |
| D76 | 2026-11-27 | `GridRenderer::draw_panes`: un solo borrado y, por panel, su origen, un *scissor* a su rectángulo y un `DrawInstanced`; `dolf-render` define su propio `RectPx` (no depende de `dolf-ui` ni de `dolf-window`) y `dolf-app` lo convierte. El cursor hueco marca el panel sin foco; los separadores (1 px `#262626`) se dibujan en la capa de Direct2D | Un panel nunca pinta sobre otro; no hace falta un *render target* por panel. El cursor hueco ya existía para la ventana sin foco: E12 no pide más indicadores |
| D77 | 2026-11-27 | `TerminalTab { tree, panes, focused }` con un `Pane` por hoja; `PaneId` (nunca reutilizado) es la clave de arranques, `dolf-procs`, eventos y filas; `split` y `remove` son los únicos que cambian árbol y paneles; todo cambio de foco pasa por `switch_pane` → `leave_pane`/`enter_pane` | Árbol y paneles no pueden desincronizarse; un resultado tardío de un panel cerrado se descarta solo. Un único par de funciones garantiza 1004, IME, botones soltados, campana y agente en splits, `Alt+flechas`, clics, filas de la sidebar y cierres |
| D78 | 2026-11-27 | El mínimo de 20 × 5 celdas se comprueba con el relleno (`grid_for`) al dividir y al arrastrar; el arrastre busca por bisección la posición válida más cercana a la pedida | El árbol sólo ve celdas enteras sin relleno y aceptaría paneles de 18 columnas reales. La bisección deja el separador pegado al límite aunque el ratón vaya más lejos o rápido |
| D79 | 2026-11-27 | Ratón por panel: la pulsación enfoca el panel bajo el ratón (puerta S20) y es dueña del botón hasta soltar; rueda y movimientos sin botón van al panel bajo el ratón sin mover el foco; copiar y pegar sólo en el panel con foco. El arrastre del separador es de la app y publica `drag_cursor`, que la app quita al soltar, con `MouseCancel`, al perder el foco o si el separador desaparece | Como Windows Terminal: el clic que enfoca también selecciona, y la rueda desplaza lo que está bajo el ratón. Un clic falsificado a una ventana de fondo no cambia a dónde van las teclas. La ventana no sabe cuándo acaba un arrastre, así que nunca quita el cursor por su cuenta |
| D80 | 2026-11-27 | Una fila de la sidebar por panel: `ChromeHit::SessionRow { tab, pane }` con *hover* por fila; el clic activa la pestaña y enfoca el panel; sólo se resalta la fila del panel con foco de la pestaña activa (`SessionRow::focused`) | Con dos filas resaltadas no se sabría qué panel recibe las teclas; el índice de pestaña solo no distingue las filas de una misma pestaña |
| D81 | 2026-12-28 | El consumo sale sólo de los registros locales de Claude Code y Codex; ni red ni credenciales | Es lo que el agente ya escribió: exacto y sin permisos nuevos. Pedir los límites al proveedor exigiría usar sus credenciales |
| D82 | 2026-12-28 | Lector propio (`dolf-usage`) en vez de ejecutar yearin.ai | No exige Node ni ejecuta código de terceros sobre los registros del usuario |
| D83 | 2026-12-28 | Precio por identificador exacto y por respuesta; lo desconocido se dice | Hay precios por tamaño de petición y por modo; deducir por familia inventaría cifras |
| D84 | 2026-12-28 | Caché de sumas en JSON; se descarta SQLite | La vista lee todo de una vez: SQLite sólo añadiría C, tamaño y memoria |
| D85 | 2026-12-28 | Lectura a petición en un hilo que termina, sin vigilar carpetas | Cero trabajo en reposo |
| D86 | 2026-12-28 | La variación usa el mismo sitio en todas las tarjetas y las etiquetas tienen forma corta | Elegido tarjeta a tarjeta saltaba de un lugar a otro y aplastaba las barras |
| D87 | 2026-12-28 | Ningún `.rs` de más de 500 líneas, comprobado por el CI; los módulos de `dolf-app` son hijos reales de `app` | Había archivos de más de 2000 líneas; la regla sin comprobación no se mantiene |
| D88 | 2026-12-28 | Relevo de programas en la misma pseudoconsola (`Pty::relaunch`) en vez de escribir la orden en una shell | El encargo de un agente es texto libre: como argumento de un `.exe` nadie lo interpreta, y al terminar queda la shell con todo lo escrito |
| D89 | 2026-12-28 | El gancho de la shell viaja en una variable o en un argumento, no en un script en disco | Sin archivos que verificar ni que limpiar, y la política de ejecución de PowerShell no lo bloquea |
| D90 | 2026-12-28 | Campo de texto propio en `dolf-ui`, lógica pura con posiciones en límites de grafema; dependencia nueva `unicode-segmentation` (MIT/Apache-2.0, sin dependencias) | No hay marco de UI y un `EDIT` de Win32 no se dibuja sobre el *swap chain*. Se prueba sin ventana. Los emoji compuestos y los acentos combinados se mueven y borran enteros, y las tablas de Unicode no se escriben a mano |
| D91 | 2026-12-28 | Un único `Focus` en la app; el campo con foco atiende la tecla antes que nadie y es su dueño hasta soltarla (`HeldKeys`, el mismo registro que las vistas y los paneles) | Un solo sitio decide a dónde va una tecla: lo escrito en un campo no puede acabar en la shell, ni una tecla quedarse pulsada en ella |
| D92 | 2026-12-28 | Búsqueda literal por porciones en un hilo `dolf-search` perezoso, con un descanso de 200 µs entre porciones, en vez de la `Terminal::search` con regex de la Fase 2 | La spec (§6.1) pide que no corra en el hilo de UI. Recorrer 100 000 líneas con el mutex tomado pararía la salida; el mutex no es justo y sin descanso el hilo lo recuperaría siempre |
| D93 | 2026-12-28 | El filtro de la sidebar se aplica al construir el modelo del chrome; los recuentos son de lo que deja el texto, y `Waiting` sigue deshabilitado | El *hit testing* y el dibujo ven las mismas filas sin cambios. Nunca se inventa un estado (§4.13) |
| D94 | 2026-12-28 | El prompt tiene el foco al abrir New session, por lo que `/` se escribe en él; un clic en la zona libre lo suelta | Es la vista donde se escribe, y `/` empieza los comandos de los agentes. En Agent usage `/` va directo al buscador |
| D95 | 2026-12-28 | *Tooltips* con el hilo `dolf-deadline` y un solo plazo pendiente (el menor entre agentes, búsqueda y *tooltip*) | Cero trabajo en reposo: sin `WM_TIMER` ni un hilo más |
| D96 | 2026-12-28 | Los caracteres van sólo al destino que recibió el key-down (`TextGate`, en la app); se retira el `consumed()` de los dos traductores de teclado | Un traductor sólo sabía tragarse un carácter de control y sólo en la sesión activa: una letra mantenida al cambiar el foco, o `Alt+Mayús+D`, escribía en la shell. Un solo sitio vale para los dos modos y para los campos |
| D97 | 2026-12-28 | Las coincidencias guardan números de línea que no cambian, contados por la dirección de las celdas de la fila más nueva del historial | Con el historial lleno, un índice desde la línea más antigua cambia con cada línea nueva. El motor no expone cuántas tira y no se mantiene un *fork*; guardar líneas de más para contarlas costaría memoria. Depende de un detalle del motor (versión fijada) y un test de propiedades lo vigila |
| D99 | 2026-12-28 | El prompt de New session es un argumento del ejecutable del agente, no texto escrito en una shell ni una orden de `cmd`; con npm se ejecuta `node` y el script en vez del `.cmd` | Es la única forma en que ninguna shell interpreta lo escrito. Entrecomillar para `cmd` no lo garantiza, y escribirlo en la shell depende de cuál sea y de si ya está lista |
| D100 | 2026-12-28 | Sólo se lanzan desde New session los agentes con la línea de órdenes comprobada (Claude Code y Codex); los demás se ven en el menú, con la nota de abrirlos desde una terminal. Permisos iniciales: preguntar | Una opción supuesta podría dar más permisos de los que dice la vista. Los permisos no se recuerdan, para que el acceso completo sea siempre una elección de ese momento |
| D101 | 2026-12-28 | `dolf-project` usa subcrates de `gix` (`gix-pack`, `gix-object`, `gix-hash`, `gix-attributes`, `gix-imara-diff`, `gix-zlib`, `gix-validate`), no `gix` entero | Con las mínimas *features*, `gix` traía unos 90 crates nuevos a la app; así son unos 40. Además abre por su cuenta lo que dicen `alternates` y la configuración, también en la red (S29). Por eso son propios el recorrido de objetos sueltos, las referencias y la configuración |
| D102 | 2026-12-28 | Lector propio del índice en vez de `gix-index` 0.59 | Comprobado con índices hechos a mano: uno de 1,4 MB con la extensión `TREE` muy anidada desborda la pila y termina el proceso, y uno de 1,3 MB en versión 4 pide 4 GB pese a su límite de memoria. El propio guarda el archivo y una ruta |
| D103 | 2026-12-28 | Lo que no se sabe se dice (resultado parcial), y no se imita a `git` donde su respuesta no es lo que hay guardado | Si los finales de línea se configuran de otro modo después de `git add`, `git` compara el archivo sin convertir aunque diga que no cambió; aquí cuenta lo que hay en el índice. `diff.renames=copies` se trata como `true`: una copia es un archivo nuevo con todas sus líneas. Las líneas pueden variar un poco: con el algoritmo de fábrica, 2 de 4 968 comparaciones de historiales reales dieron una línea añadida y otra quitada de más o de menos; con textos al azar, 1 de unos 2 850 repositorios con ese, y ninguna con `minimal`. Con `histogram` y `patience`, que se trata como `histogram`, son frecuentes: el 8 % y el 17 % de esos textos |
| D104 | 2026-12-28 | La accesibilidad es una lista plana de nodos que `dolf-ui` saca de los *layouts* del dibujo, y proveedores COM propios en `dolf-window` con la *feature* `implement` de `windows` | Lo que se dice y lo que se ve no se pueden separar, y se prueba sin Win32. Sin dependencias nuevas: `windows-core`, que la macro necesita, ya estaba en el árbol |
| D105 | 2026-12-28 | Los proveedores leen una instantánea desde los hilos de UI Automation y las peticiones llegan a la app como un evento de ventana, sin que el cliente espere | Con `UseComThreading` cada lectura esperaría al hilo de la ventana. Ejecutar la acción en el hilo de COM exigiría compartir el estado de la app, y esperarla bloquearía al cliente si abre un diálogo |
| D106 | 2026-12-28 | Todo empieza con el primer `WM_GETOBJECT` de UI Automation; `uiautomationcore.dll` se enlaza sin carga diferida | Quien no usa un lector de pantalla no paga la lista ni los eventos. Enlazar la DLL no se nota: 14 arranques alternados dan una mediana de 55,7 MiB y 206 ms al primer frame, frente a 56,0 MiB y 222 ms sin ella y 55,7 MiB y 218 ms con `/DELAYLOAD`, que sólo añadiría otra forma de fallar |
| D107 | 2026-12-28 | Instalador propio por usuario en vez de MSIX, Inno Setup o WiX | MSIX exige una firma de confianza, y los otros dos, una herramienta más para compilar. Lo que hace falta es copiar tres archivos, un acceso directo y una clave: unas 300 líneas sin dependencias nuevas |
| D108 | 2026-12-28 | Al desinstalar se quedan la configuración y los datos de uso | `usage.json` recuerda consumo que los agentes ya borraron de sus registros: no se puede recuperar |
| D109 | 2026-12-28 | El proyecto se relee por avisos (prompt, fin de turno de un agente, foco de la ventana), sin vigilar el disco ni preguntar cada cierto tiempo | `ReadDirectoryChangesW` sobre el repositorio despertaría con cada archivo de una compilación y dejaría la carpeta abierta: no se podría borrar ni renombrar. Un temporizador rompe el reposo a cero. Quien cambia los archivos es casi siempre una orden de la shell o un agente, y de los dos se sabe cuándo terminan |
| D110 | 2026-12-28 | Cada tecla que sigue abajo se recuerda con el panel donde bajó, no sólo si fue en una vista o un campo; una que nadie vio bajar es del primer panel donde se repite | Al terminar una shell, el foco pasa al panel de al lado con la tecla todavía abajo, y su repetición era una orden que nadie dio. Una tecla abajo desde antes de que la ventana tuviera el foco no viene de ningún otro panel |
| D111 | 2026-12-28 | Los objetos de un pack los arma código propio; de `gix-pack` quedan el índice, las cabeceras y el mapeo | `decode_entry` no se puede cortar y sigue cada flujo comprimido hasta donde acabe. En un pack hecho para eso, los de una cadena comparten una cola que no da ningún byte y se recorre una vez por cada uno: 9,0 s con 52 MB, que son 80 KB en un zip; ahora, 44 ms. Son unas 170 líneas, cotejadas con el SHA-1 de 46 337 objetos de tres repositorios reales |
| D112 | 2026-12-28 | Si quien abre DolfTerm dice `TERM=dumb`, las variables que dicen cómo escribir sin terminal (`TERM`, `NO_COLOR`, `PAGER`, `GIT_PAGER` y `GH_PAGER`) pasan a ser las que el usuario tiene guardadas en Windows | Un agente dice a lo que lanza que no hay terminal (Codex: `NO_COLOR=1`, `TERM=dumb`, `PAGER=cat`). Si lo que lanza es DolfTerm, aquí sí la hay: Claude Code salía sin colores y `git log`, sin páginas. No se rehace todo el entorno porque se perdería lo que se necesita heredar (carpeta temporal, *proxy*); `LANG`, `LC_*` y `CODEX_CI` se quedan, porque no hablan de la terminal. Nunca se fuerza el color: un `NO_COLOR` sin `TERM=dumb`, o con un `TERM=dumb` guardado por el usuario, se respeta. Lo que cuesta: un `NO_COLOR` puesto a mano en una consola que ya decía `TERM=dumb` se pierde, y lo guardado no se ve si el agente usa otra cuenta de Windows |
| D113 | 2026-12-28 | El texto visible de cada panel se publica con la lista de accesibilidad, y lo nuevo se anuncia con una notificación | Leer la sesión desde los hilos de UI Automation: esperarían al candado del emulador y verían un texto distinto del dibujado. Publicar también el historial: hasta 100 000 líneas por frame. Avisar sólo de que el texto cambió: ningún lector lo diría en voz alta |
| D123 | 2026-12-29 | Al primer borrado de ConPTY se sueltan, una sola vez, las filas que `alacritty_terminal` reserva de más; cada fotograma omite los espacios que ya cubre el fondo | Era la reserva de 1 000 filas de D13 (~2,9 MiB por sesión), sin fork ni filtrar `ESC[2J`. Si la salida ya se desplaza se conserva: volvería a crecer al momento. Medido por pestaña: de 6,2 a 3,4 MiB. Con el historial lleno el pico es el mismo |
| D122 | 2026-12-29 | Geist en la interfaz y JetBrains Mono en las terminales, las dos embebidas; en la interfaz nada pasa de peso 500 | Pedido del usuario, que las conocía de herdr. JetBrains Mono no viene con Windows, y Cascadia Mono sí: embeberla cuesta 0,6 MB y a cambio se ve igual en todos los equipos; sin Inter (0,9 MB), el ejecutable pesa menos que antes. En las terminales, el peso 400 queda delgado sobre negro: se usa 500, como herdr. La celda pasa de 16 a 18 px de alto al 100 %: caben menos filas |
| D121 | 2026-12-29 | Un panel y una pestaña se mueven con el ratón, cada uno con su propio arrastre | Un solo arrastre con variantes: el de separadores, el de paneles y el de pestañas sólo comparten el umbral de 4 DIP y cuándo se cancelan. Mover el panel dibujado con el ratón en vez de marcar el destino: habría que redimensionar sus aplicaciones a cada paso. La pestaña sí se mueve en vivo, porque sólo cambia el orden de una lista |
| D120 | 2026-12-29 | Cada panel tiene su cabecera, con los botones a la vista sólo en el que tiene el foco; sustituye a la barra del proyecto | El usuario la eligió entre tres maquetas. Con todos los botones siempre a la vista, como herdr, en un panel angosto no caben la carpeta ni la rama. Con un menú, dividir cuesta dos clics. Un panel de abajo pierde unas dos filas |
| D118 | 2026-12-29 | Se quita la franja de los límites bajo cada panel | Lo pidió el usuario. Repetía lo que ya dicen los anillos y la tarjeta, y quitaba filas a la terminal |
| D119 | 2026-12-29 | Mover la ventana no espera al dibujo, y al tocar una segunda pantalla se carga aparte el controlador de la otra tarjeta gráfica | En un arrastre, cada texto que llegaba dejaba el hilo de la ventana hasta 50 ms esperando turno para dibujar: entre 21 y 53 de los 81 pasos medidos pasaban de 30 ms y ahora, 0 o 1. Solo `WM_SIZE` espera, porque un tamaño nuevo sin su cuadro se ve vacío. Con cada pantalla en una tarjeta (portátil con AMD y NVIDIA), el primer cruce cargaba el controlador en ese mismo hilo: de unos 250 ms baja a entre 60 y 80. Se carga una vez por ejecución y no al arrancar ni en cada arrastre: cada carga deja unos 10 MB que Windows no devuelve. Se conserva hasta que la ventana cruza, y desde entonces la mantiene Windows; quien solo roza la otra pantalla gasta unos 50 MB hasta cruzar. Un salto con el teclado (`Win+Mayús+flecha`) no avisa antes y sigue pagando la carga la primera vez |
| D117 | 2026-12-29 | La tarjeta de límites enseña lo que queda, en grande, y el ritmo de la semana; el anillo pasa a la esquina del logo | Pedido con una imagen de referencia. Los tokens de 7 días dejan la tarjeta si hay plan semanal: siguen en Agent usage. La previsión es la media desde que empezó la semana: con el último tramo, una tarde de trabajo daría un final distinto cada hora |
| D116 | 2026-12-29 | Los límites de Claude Code se le preguntan con `claude -p /usage`; sustituye a D114 | La línea de estado (D114) sólo valía en sesiones abiertas desde New session, y nunca si el usuario ya tenía una suya o el proyecto tenía configuración: quien más lo usa no veía sus límites. Poner DolfTerm en su `settings.json` cambiaría Claude Code también fuera de aquí. Llamar al servidor con su credencial obligaría a leerla. Cuesta un proceso de 2 s cada 3 minutos como mucho, mientras se usa |
| D115 | 2026-12-29 | Se quitan los botones sin función (actividad, globo y Archived). `Waiting` es un agente que terminó su turno y no ha vuelto a trabajar | Dejarlos apagados: ocupan sitio y parecen un fallo. Que `Waiting` sean sólo los permisos: ningún agente dice de forma fiable si espera un permiso o la siguiente tarea |
| D114 | 2026-12-29 | (Sustituida por D116.) Los límites de Claude Code se reciben por su línea de estado, sólo en las sesiones que abre New session | Pedirlos por la red: haría falta la credencial del usuario. Escribir la línea de estado en `settings.json`: cambiaría Claude Code también fuera de DolfTerm |
