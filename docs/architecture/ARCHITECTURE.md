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
5. **`unsafe` confinado.** Sólo `dolf-platform` y `dolf-conpty` pueden contener `unsafe`,
   cada bloque con comentario `// SAFETY:`. El resto del workspace lo prohíbe por lint.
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
| Idioma | Documentación en español; identificadores, comentarios y commits en inglés |
| Licencias de dependencias | Sólo permisivas (MIT, Apache-2.0, BSD, ISC, Zlib, Unicode-3.0, MPL-2.0 con revisión). Prohibido GPL/LGPL/AGPL. Verificado por `cargo-deny`. |

## 3. Vista de módulos

```
                       ┌──────────────────────────────────────────┐
                       │ apps/dolfterm  (Fase 3: ventana + UI)    │
                       └──┬──────────┬─────────────┬──────────────┘
                          │          │             │
             ┌────────────▼──┐  ┌────▼─────────┐  ┌▼─────────────────┐
             │ dolf-render   │  │ dolf-session │  │ dolf-agents (F4) │
             │ (F3, GPU)     │  │              │  │ dolf-analytics   │
             └──────┬────────┘  └──┬───────┬───┘  │ dolf-store (F5)  │
                    │ snapshot     │       │      └──┬───────────────┘
                    │              │       │         │ sólo metadatos de
             ┌──────▼──────────────▼─┐  ┌──▼───────┐ │ sesión (pid, cwd,
             │ dolf-term             │  │dolf-conpty│ │ tiempos), nunca
             │ (emulador, sin OS)    │  │ (unsafe) │ │ contenido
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
| `dolf-platform` | Descubrimiento de shells, resolución segura de ejecutables, quoting de argumentos Windows, rutas de usuario, métricas de proceso (memoria, handles, CPU), hardening de proceso. | Sí | 1-2 |
| `dolf-conpty` | Wrapper seguro de ConPTY: crear pseudoconsola, lanzar proceso, pipes, resize, espera de salida, cierre ordenado. | Sí | 2 |
| `dolf-term` | Emulación VT sobre `alacritty_terminal`: alimentar bytes, grid, scrollback, búsqueda, selección, codificación de teclado y pegado, protección contra secuencias abusivas, política OSC 52. Sin dependencias de Windows: se prueba en cualquier SO. | No | 2 |
| `dolf-session` | Une `Pty` + `Terminal`: hilos de I/O por sesión, eventos coalescidos, ciclo de vida, `SessionManager` multisesión. | No | 2 |
| `dolf-config` | Esquema de configuración, carga, validación, valores por defecto. | No | 1 |
| `dolf-diag` | Inicialización de `tracing`, logs rotativos, hook de pánico. | No | 1 |
| `dolf-render` | Renderizado GPU del grid (atlas de glifos). | No* | 3 |
| `dolf-ui` / `apps/dolfterm` | Ventana, pestañas, paneles, vistas según referencias visuales. | No* | 3 |
| `dolf-agents` | Detección de agentes y adaptadores por proveedor. | No | 4 |
| `dolf-analytics`, `dolf-store` | Normalización, agregación, SQLite. | No | 5 |
| `tools/dolf-probe` | Herramienta de desarrollo: ejecuta un comando en una sesión y vuelca la pantalla. | No | 2 |
| `tools/dolf-bench` | Benchmarks de sistema (spawn, throughput, memoria, idle CPU, fugas). | No | 2 |
| `xtask` | Automatización: `ci`, `bench`. | No | 1 |

\* Si la integración D3D/DirectWrite requiere FFI propia, se aísla en un crate `dolf-gpu-sys`
con las mismas reglas que `dolf-platform`.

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
| `waiter` | 64 KiB | `WaitForSingleObject(proceso)` | Notifica salida del proceso al control |
| `killer` | 64 KiB | espera acotada a `CLOSE_GRACE` | Sólo existe durante el cierre: lo lanza `control` y termina el proceso si sigue vivo al vencer el plazo (§5.2) |

Async (`tokio`) se reevaluará sólo en Fase 4/5 si un adaptador lo necesita, y nunca en la
ruta del terminal.

### 4.4 Configuración: `serde` + `toml` 1.x

Archivo `%APPDATA%\DolfTerm\config.toml`. `deny_unknown_fields`, tamaño máx. 1 MiB,
validación de rangos con errores claros. Configuración inválida ⇒ se usan los defaults y se
informa del error (nunca se cae la app).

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

### 4.8 Interfaz gráfica (Fase 3) — **decisión pendiente del spike**

Referencia visual recibida: [`docs/design/REFERENCIA-VISUAL.md`](../design/REFERENCIA-VISUAL.md)
(sidebar de agentes, pestañas, vista "New session" con prompt, dashboard "Agent usage" con
KPIs, barras divergentes, heatmap, tablas y tooltips; tipografía Inter en lugar de SF Pro).
La Fase 3 empieza con un spike medido de los dos primeros candidatos que reproduzca la vista
"Agent usage" y un grid de terminal. Criterios en orden: memoria en reposo, latencia de entrada,
calidad de texto en Windows (ClearType/DirectWrite), capacidad de reproducir fielmente la
referencia, madurez, licencia.

Candidatos:
1. **GPUI** (Zed, Apache-2.0): UI declarativa con layout flexbox; en Windows renderiza con
   Direct3D 11 + DirectWrite. La referencia (dashboards, tooltips, campo de prompt) encaja con
   sus capacidades. Riesgos: dependencia grande, API que cambia, memoria base por medir.
   **Preferencia actual tras ver la referencia.**
2. **Renderer propio Direct3D 11 + DirectWrite** (atlas de glifos, como el AtlasEngine de
   Windows Terminal) con UI dibujada sobre la misma base. Mínima memoria y máxima fidelidad
   de texto; mucho más trabajo para dashboards, tooltips y campos de texto.
3. **wgpu + UI propia/iced**: portable, pero D3D12/Vulkan vía wgpu sube la memoria base y
   el texto no usa DirectWrite.

Descartados: Electron/WebView2 (requisito), egui (estética genérica, difícil ser fiel a una
referencia), Slint (licencia condicionada).

La frontera que la Fase 2 deja preparada: `Session::with_terminal(|t| ...)` da acceso al
`Terminal` bajo el mutex de la sesión; el renderer nunca toca `alacritty_terminal`. La API de
lectura para el renderer (`damage()` / `renderable()`, con su forma exacta) **se aplaza al
spike de la Fase 3** (D23): diseñarla sin un renderer real que la consuma fijaría una forma
equivocada. Queda pendiente también cómo accede el renderer a sesiones que el
`SessionManager` posee por valor (ámbito prestado o `Arc`).

### 4.9 Persistencia (Fase 5): `rusqlite` con feature `bundled` (MIT; SQLite dominio público)

Un único hilo escritor, modo WAL, inserciones por lotes, migraciones con `PRAGMA user_version`.
La base de datos sólo se abre si hay datos de agentes que guardar.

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
    Es la única modificación, está documentada y es estándar entre terminales.
- `PSEUDOCONSOLE_INHERIT_CURSOR` no se usa (exige responder DSR en el arranque; se evalúa en Fase 3).
- `ResizePseudoConsole` y `Terminal::resize` se aplican juntos bajo el mutex de la sesión.

### 5.2 Ciclo de vida y cierre

ConPTY **no** cierra el pipe de salida cuando el proceso termina; sólo al llamar a
`ClosePseudoConsole`. `ClosePseudoConsole` puede **bloquear** hasta que conhost
termina, y conhost puede bloquearse si nadie drena la salida. Secuencia obligatoria:

1. `waiter` detecta la salida del proceso (o el usuario pide cerrar) → mensaje al `control`.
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
manager lo invoca: cerrar la app con N pestañas atascadas no cuesta N × 5 s.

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
| Actualización sincronizada infinita | Buffer de `vte` acotado a 2 MiB + timeout 150 ms |
| Lectura del portapapeles vía OSC 52 | Nunca soportada; escritura sólo con política `CopyOnly` (defecto) |
| Pegado que escapa del bracketed paste (`\e[201~`) | `encode_paste` elimina ESC y controles C0/C1 salvo `\t`, `\n` (normalizado a `\r`) y los overrides bidi |
| Título con secuencias de control o texto engañoso | El título se sanea (sin C0/C1, sin controles bidi ni caracteres de ancho cero, máx. 256 caracteres) antes de salir de `dolf-term` (D17) |
| Scrollback infinito | Tope configurable (defecto 10 000); además `dolf_term::MAX_SCROLLBACK_LINES` = 100 000 recorta en `Terminal::new` sea cual sea el llamador; una aserción `const` en `dolf-probe` exige que sea igual a `dolf_config::MAX_SCROLLBACK` |
| Grid gigante (reserva de miles de millones de celdas) | `MAX_COLS` = 1000, `MAX_ROWS` = 500 en `dolf-term`; `Session` rechaza tamaños fuera de rango (D19) |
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

## 6. Presupuestos de rendimiento

Máquina de referencia: el equipo de desarrollo del usuario. `cargo xtask bench` falla si se supera un presupuesto.
Medido en build `release`. Los valores de los presupuestos vienen de `benches/budgets.toml`;
la tabla recoge la medición de la auditoría de las Fases 1-2 (`docs/audits/2026-fase-1-2.md`).

| Métrica | Presupuesto | Fase | Medido por | Medido (`fase-2`, 2026-11-24) |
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
| Arranque en frío → primer frame | ≤ 200 ms | 3 | por definir en Fase 3 | — |
| Latencia tecla → píxel | ≤ 1 frame + 4 ms | 3 | por definir en Fase 3 | — |
| Memoria app GUI en reposo, 1 pestaña | ≤ 60 MiB | 3 | por definir en Fase 3 | — |
| Sobrecoste de recolección de agentes | ≤ 1 % CPU, ≤ 5 MiB | 4-5 | por definir | — |

## 7. Integración de agentes (Fase 4) — diseño preliminar

- Los agentes son **procesos reales** dentro de una sesión. DolfTerm no los simula ni los envuelve.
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

Local-first, SQLite, opcional. Tablas: `agent_runs`, `token_usage`, `projects`, `daily_rollups`.
Agregados diarios/mensuales materializados por el hilo escritor (no al consultar). Heatmap a
partir de `daily_rollups`. Sin agentes instalados ⇒ la base de datos ni siquiera se crea.

## 9. Seguridad y fiabilidad

- **Hardening de proceso** (`dolf_platform::harden_process`, primera línea de todo `main`):
  `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)`,
  `HeapSetInformation(HeapEnableTerminationOnCorruption)`.
- **Flags de compilación** (`.cargo/config.toml`): `-Ccontrol-flow-guard`, `+crt-static`,
  enlazado con `/CETCOMPAT` y `/DEPENDENTLOADFLAG:0x800`. ASLR, DEP y HighEntropyVA vienen
  por defecto en MSVC.
- **Lints**: `unsafe_code = deny` en todo el workspace (permitido explícitamente sólo en
  `dolf-platform` y `dolf-conpty`), `clippy::undocumented_unsafe_blocks = deny`,
  `unsafe_op_in_unsafe_fn = deny`, `clippy::unwrap_used = deny`.
- **Cadena de suministro**: `cargo-deny` (licencias, avisos RustSec, crates duplicados/yanked,
  sólo el registro crates.io). `Cargo.lock` versionado.
- **Aislamiento de fallos**: un pánico en los hilos de una sesión termina esa sesión con
  `ExitStatus::Failed`, nunca la aplicación (`panic = "unwind"` en todos los perfiles).
- **Configuración y datos**: bajo `%APPDATA%`/`%LOCALAPPDATA%` del usuario (ACL privadas por
  defecto). En Fases 1-5 no se almacenan secretos.

## 10. Calidad y flujo de trabajo

- `cargo xtask ci` = `fmt --check` + `clippy --workspace --all-targets -D warnings` +
  `test --workspace` + `cargo deny check`. Obligatorio en verde antes de cada commit.
- Commits convencionales (`feat:`, `fix:`, `test:`, `chore:`, `docs:`, `perf:`), en inglés.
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
| Elección de framework UI sin referencia visual aún | Retrabajo en Fase 3 | Núcleo independiente de la UI; spike medido antes de decidir |
| Formatos locales de agentes cambian sin aviso | Métricas rotas | Adaptadores tolerantes y versionados; si un formato no se reconoce se marca "no disponible", nunca se inventa |
| `win32-input-mode` (modo 9001 de ConPTY) no soportado | Algunas combinaciones de teclas (AltGr, Ctrl+Espacio) pierden fidelidad en PSReadLine | Fase 3, cuando haya virtual-key/scan codes reales de la ventana; `KeyEvent` ya los transporta |

## 12. Registro de decisiones

| # | Fecha | Decisión | Motivo |
|---|---|---|---|
| D1 | 2026-11-24 | Rust stable 1.100.0, edición 2024, MSVC | Toolchain instalado y actual |
| D12 | 2026-11-24 | Sólo Windows 11 22H2+ (build ≥ 22621); se elimina Windows 10 | Decisión del usuario. 22H2 es el primer build con `DWMWA_SYSTEMBACKDROP_TYPE`, Cascadia Mono incluida y ConPTY más maduro |
| D2 | 2026-11-24 | `alacritty_terminal` encapsulado en `dolf-term` | §4.1 |
| D3 | 2026-11-24 | Hilos + canales `std`, sin `tokio` en el núcleo | §4.3 |
| D4 | 2026-11-24 | `windows-sys` + `winreg` para FFI | §4.2 |
| D5 | 2026-11-24 | Sin Job Object con kill-on-close | §5.2 |
| D6 | 2026-11-24 | `OscGuard` propio (64 KiB) | `vte` std no acota OSC (verificado en el código fuente) |
| D7 | 2026-11-24 | Framework UI: spike GPUI vs D3D11 propio al inicio de la Fase 3 (preferencia GPUI) | §4.8 y referencia visual |
| D10 | 2026-11-24 | Tipografía UI: Inter (OFL) en lugar de SF Pro | Licencia de SF Pro limitada a plataformas Apple |
| D11 | 2026-11-24 | Barra de título propia con botones nativos de Windows a la derecha (no semáforo de macOS) | Convención de la plataforma y Snap Layouts |
| D8 | 2026-11-24 | Sólo dependencias permisivas | Licencia del proyecto sin decidir |
| D9 | 2026-11-24 | Sin Codex; implementación y revisión con subagentes Claude | Decisión del usuario |
| D13 | 2026-11-24 | Memoria por sesión en reposo: presupuesto ≤ 6 MiB en las Fases 1-2 (antes ≤ 3 MiB) | Medido 5,2 MiB a 120 columnas: buffer de sync de `vte` 2,01 MiB (reserva anticipada), caché de filas de `alacritty_terminal` ~2,9 MiB (la activa el `ESC[2J` inicial de ConPTY), DolfTerm ~0,4 MiB. Sin fork ni filtrar `ESC[2J` (riesgo semántico). Fase 6: proponer cambios upstream (con permiso del usuario) para volver a ≤ 3 MiB |
| D14 | 2026-11-24 | Parser ASCII ≥ 60 MB/s (antes ≥ 200); throughput ConPTY sólo informativo, se acota `session_overhead_pct` ≤ 10 % | El parser lo limita el motor (scroll/historial de alacritty; ~168 MB/s sin scrollback) y aun así supera con creces lo que entrega ConPTY. El throughput extremo a extremo lo limita conhost (~1,5 MB/s con `cmd /c type`, escrituras de ~80 bytes); lo que controla DolfTerm es su sobrecoste sobre ese techo |
| D15 | 2026-11-24 | `OscGuard` con estado `EscSent` y emisión de `ESC \` al descartar | Cierra un bypass del guard y evita que una OSC descartada deje a `vte` a mitad de secuencia (hallazgos críticos de la Tarea 10) |
| D16 | 2026-11-24 | Títulos OSC 0/1/2 acotados a 2 KiB en el guard | Sin tope, la pila de títulos permitía amplificar ~256 MiB |
| D17 | 2026-11-24 | El saneado de títulos elimina además controles bidi y caracteres de ancho cero | Evita títulos de pestaña engañosos (suplantación) |
| D18 | 2026-11-24 | El guard arrastra los finales UTF-8 incompletos entre bloques | `vte` 0.15 pierde un carácter tras un carácter de 2 bytes partido entre lecturas ("ñoñería" → "ññería"); candidato a reportar upstream |
| D19 | 2026-11-24 | Grid máximo 1000 × 500 en `dolf-term`; scrollback máximo 100 000 líneas también en la librería | Límites en la capa más baja, no sólo en la configuración: ningún llamador puede pedir reservas gigantes |
| D20 | 2026-11-24 | Hilo `killer` por sesión durante el cierre; el plazo de gracia cuenta desde el inicio del cierre | El cierre queda acotado aunque `ClosePseudoConsole` tarde; `close_all` en paralelo con plazo compartido |
| D21 | 2026-11-24 | Eventos `Output`, `Bell`, título y portapapeles coalescidos; `ClipboardStore(id)` + `take_clipboard()` | Un hijo que imprime BEL en bucle hacía crecer sin límite el canal de eventos |
| D22 | 2026-11-24 | MPL-2.0 retirada de las licencias permitidas en `cargo-deny` | Sólo licencias permisivas (D8) |
| D23 | 2026-11-24 | La API de lectura para el renderer (`damage()` / `renderable()`) se aplaza al spike de la Fase 3 | Prometida en §4.8 pero sin consumidor real todavía; diseñarla antes fijaría una forma equivocada |
| D24 | 2026-11-24 | Los logs nunca contienen contenido del terminal (sólo ids, longitudes, estados y códigos); sin puente `tracing-log`; sólo objetivos `dolf*`; el hook de pánico registra sólo la longitud del mensaje | El contenido del terminal puede incluir secretos |
