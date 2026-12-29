# Fase 3 — Interfaz gráfica nativa: diseño

Fecha: 2026-11-25 · Rama: `fase-3` · Especificación base: [`ARCHITECTURE.md`](../../architecture/ARCHITECTURE.md)
· Referencia visual: [`REFERENCIA-VISUAL.md`](../../design/REFERENCIA-VISUAL.md), más dos
capturas que el usuario aportó el 2026-11-25: una sesión con paneles divididos y el panel "Agent
usage" de 30 días.

## 1. Intención

Convertir el núcleo de las Fases 1-2 en una **app de escritorio de Windows 11 que el usuario pueda
abrir y usar a diario** con sus agentes de programación. Debe ser fiel al diseño de referencia:

- negro puro;
- Geist y JetBrains Mono (E19);
- sidebar de agentes, pestañas y las vistas "New session" y "Agent usage";
- logos oficiales.

La prioridad del usuario es explícita: **ligera y rápida**. Cuando fidelidad, velocidad de
desarrollo y ligereza chocan, gana la ligereza, siempre que se cumplan los presupuestos.

## 2. Objetivos, no objetivos y anti-objetivos

**Objetivos**
- Terminal completa en una ventana nativa:
  - render GPU del grid;
  - teclado e IME;
  - selección, portapapeles y scroll del historial;
  - ratón para aplicaciones TUI;
  - redimensionado y DPI por monitor.
- Varias pestañas y **paneles divididos**: como en la referencia, dos o más terminales lado a
  lado o apiladas dentro de una pestaña.
- Barra de título propia con los botones nativos de Windows y Snap Layouts.
- Sidebar colapsable con las sesiones agrupadas por proyecto.
- Vista **New session** (§6.4) y vista **Agent usage** (§6.5) con el lenguaje visual de la
  referencia.
- Logos oficiales de agentes y proveedores (§6.6).
- Cabecera de proyecto en la pestaña: carpeta, rama git, cambios e icono del lenguaje (§6.7).
- Accesibilidad básica (UIA) para ventana, pestañas, botones y campos.
- Presupuestos de la Fase 3 (§8) medidos con un arnés automático en `cargo xtask bench`.

**No objetivos de la Fase 3** (van a fases posteriores):
- **Datos reales de agentes y métricas** (Fases 4-5):
  - el panel "Agent usage" muestra un estado vacío honesto;
  - la lista de modelos instalados y los estados Waiting/Working llegan con la Fase 4.
- **Lanzar un agente con un prompt desde New session** (Fase 4, junto con los modos de permisos
  por agente).
- **Proveedor de texto UIA completo del terminal** (`ITextProvider`): Fase 6.
- **Firma de ejecutables** (Fase 6). En este equipo Smart App Control está desactivado.

**Anti-objetivos** (aunque funcione, sería un fracaso):
- dibujar frames o consumir CPU en reposo;
- inventar datos o métricas;
- ejecutar comandos sin intención explícita del usuario;
- usar Electron, WebView o cualquier Chromium;
- tests o benchmarks que inyecten teclado o ratón globales en el escritorio del usuario.

## 3. Restricciones

- Windows 11 22H2+ (build ≥ 22621), Rust 1.100.0 y edición 2024, con los lints del workspace.
- Licencias sólo permisivas (`cargo-deny`). Las fuentes pueden ser OFL.
- `unsafe` permitido sólo en crates de FFI con `// SAFETY:` por bloque (como `dolf-platform` y
  `dolf-conpty`). El resto, `forbid(unsafe_code)`.
- Logs sin contenido del terminal (D24).
- Docs en español; código, comentarios y commits en inglés; **commits sin atribución a Claude**.
- Desarrollo con Smart App Control desactivado. Ningún flujo de build puede depender de él.

## 4. Enfoques considerados

Se construyeron y midieron dos prototipos desechables con el mismo núcleo, la misma vista y el
mismo script de medición (rama `spike/fase-3-ui`; informes en `spikes/*/REPORT.md`).

| Métrica | Nativo (D3D11 + DirectWrite + Direct2D) | GPUI (`gpui-pre` 0.3.14) |
|---|---|---|
| Memoria en reposo, 1 pestaña | **~49 MiB** | ~56 MiB |
| Arranque → primer frame | **~140 ms** | 221-480 ms ❌ |
| CPU en reposo (10 s) | **~0 ms** | ~170 ms ❌ (redibuja en cada vsync) |
| Latencia tecla → Present, p50 / p95 | **1,5 / 2,2 ms** | 4,5 / 7,0 ms |
| Ejecutable | **1,8 MiB** | 10,9 MiB |
| Dependencias / compilación limpia | **79 / 35 s** | 619 / 3 min 37 s |
| Licencias | OK | 3 MPL-2.0 (sólo en el grafo de macOS) |

1. **Nativo (elegido por el usuario).** Cumple todos los presupuestos con margen y apenas tiene
   dependencias. Coste: todo se construye a mano, incluidos los widgets, el campo de texto con
   IME, la accesibilidad y la barra de título.
2. **GPUI.** Su API acelera los widgets, pero no cumple el arranque ni la CPU en reposo sin
   mantener un fork. Además es un snapshot no oficial con mucha rotación de API. Descartado.
3. **wgpu + UI propia.** No se prototipó: añade la capa wgpu (memoria base mayor, texto sin
   DirectWrite) sin aportar nada que el enfoque nativo no tenga. Descartado.

**Hallazgos del prototipo que el diseño adopta:**
- **Memoria:** está dominada por el driver de la GPU (~45 MiB con la AMD 780M). La meta de
  ~40 MiB no es alcanzable con ninguna GPU; el límite queda en 60 MiB.
- **SVG en la GPU:** dibujarlos con Direct2D en la GPU dejó +13 MiB residentes (rellenos
  `evenodd`). Los iconos se rasterizan una vez en la CPU.
- **SVG no soportado:** Direct2D no soporta `<mask>` ni filtros. Los iconos que los usan
  (Antigravity) se pre-rasterizan fuera de línea con resvg a PNG.
- **Inyección de entrada:** la de teclado y ratón global durante las pruebas escribió en
  ventanas del usuario. Las pruebas sólo envían mensajes a la ventana propia.

## 5. Arquitectura

### 5.1 Crates nuevos

| Crate | Responsabilidad | `unsafe` |
|---|---|---|
| `dolf-render` | Dispositivo D3D11 y swap chain *flip-model* con objeto *waitable*; renderer del grid (atlas de glifos + quads instanciados); Direct2D/DirectWrite para la UI; caché de `IDWriteTextLayout`; atlas de iconos. Expone una API **segura**: `Renderer` y `Canvas` (rectángulos redondeados, líneas, texto, iconos, grid de terminal) | sí (COM) |
| `dolf-window` | Ventana Win32 y bucle de mensajes: DPI por monitor v2, barra de título propia (`WM_NCCALCSIZE`, `WM_NCHITTEST` con `HTMAXBUTTON` para Snap Layouts), traducción de teclado y ratón a eventos propios, TSF para IME y despertar desde otros hilos (`PostMessage`) | sí (Win32) |
| `dolf-ui` | Árbol de vistas inmediato, layout, *hit testing*, estado de foco y hover, tokens del tema; vistas: chrome, sidebar, pestañas, terminal, New session, Agent usage; sólo habla con `Canvas` y eventos | `forbid` |
| `dolf-app` (binario `dolfterm.exe`) | Composición: config, diagnóstico, `SessionManager`, ventana, UI; arranque en paralelo (shell y dispositivo GPU) | `forbid` |

`dolf-term` cierra la decisión D23: `Terminal::render_into(&self, &mut RenderFrame)` copia las
celdas visibles con colores resueltos bajo el mutex de la sesión. La copia es barata (16 B por
celda, medido en el prototipo). Añade una marca de filas sucias para que el renderer suba sólo
lo que cambió. La API del prototipo es el punto de partida; se revisa y se prueba como cualquier
otra.

### 5.2 Hilos y frames

- **Hilo de UI:** uno solo, dueño de la ventana, la UI y el renderer. En reposo bloquea en
  `WaitMessage`. Cuando hay algo sucio espera al objeto *waitable* del swap chain y a la entrada
  (`MsgWaitForMultipleObjectsEx`), dibuja y llama a `Present`. **Sin timers en reposo.**
- **Eventos de sesión:** un hilo reenviador pasa el `mpsc` de `SessionManager` a una cola y hace
  `PostMessage(WM_APP)`. Los eventos ya están coalescidos (D21).
- **El cursor no parpadea** por defecto. Un parpadeo opcional en la configuración sólo usaría
  timer mientras la ventana tiene el foco.
- **Arranque en paralelo:** la shell se lanza en su propio hilo mientras se crea el dispositivo
  GPU. El primer frame muestra la interfaz y el grid vacío.

### 5.3 Texto y fuentes

- **Terminal:** JetBrains Mono (OFL) 14 px embebida, con peso 500 y las negritas en 700 (E19), y
  Consolas como respaldo. Usa el *fallback* de DirectWrite para glifos ausentes y celdas dobles para caracteres anchos.
  - Antialiasing en escala de grises por defecto (como Windows Terminal); ClearType opcional.
  - El atlas tiene expulsión LRU en lugar de vaciarse entero.
- **UI:** Geist (OFL) embebida, en la misma colección privada (E19). Cifras tabulares (`tnum`) en
  números.
- **Shaders:** se compilan con `fxc` mediante `cargo xtask shaders` y los blobs `.cso` se
  versionan. CI comprueba que están al día. Así la compilación normal no necesita el SDK de
  Windows.

## 6. Comportamiento

### 6.1 Terminal
- Teclado: el texto llega por `WM_CHAR`; las teclas especiales y los modificadores se traducen a
  `dolf_term::KeyEvent`. Se respeta la codificación xterm existente.
- Selección con ratón: arrastrar selecciona; doble clic selecciona palabra y triple clic, línea;
  `Alt` + arrastrar selecciona un bloque y `Shift` + clic amplía la selección.
  - **Copiar al seleccionar** (decisión del usuario, 2026-11-25): al soltar el botón, la
    selección ya está en el portapapeles.
  - Copiar: `Ctrl+C` **con** selección (sin selección, `Ctrl+C` sigue enviando la interrupción),
    `Ctrl+Shift+C` o `Ctrl+Insert`.
  - Pegar: `Ctrl+V`, `Ctrl+Shift+V` o `Shift+Insert`.
  - Clic derecho: si hay selección, la copia y la quita; si no, pega (como la consola clásica y
    Windows Terminal).
  - El pegado es siempre seguro (`encode_paste`). Un pegado multilínea en una shell sin
    *bracketed paste* pide confirmación.
- Rueda del ratón: desplaza el historial. Si la aplicación activó el ratón (modos 1000/1002/1003
  y SGR 1006), se envía el evento a la aplicación; con `Shift` se fuerza la selección local.
  `dolf-term` gana la codificación de ratón, con tests.
- Búsqueda en el historial (`Ctrl+Shift+F`) en un hilo aparte del de render, como se arrastró de
  la Fase 2.
- Campana: indicador visual en la pestaña, sin sonido.
- Título: el título saneado de la sesión se muestra en la pestaña.
- IME vía TSF compartido con los campos de texto: la composición se dibuja en línea en el cursor
  y la ventana de candidatos se coloca junto a él.

### 6.2 Ventana y chrome
- Barra de título propia: botón de sidebar a la izquierda, pestañas, botón `+` e iconos a la
  derecha (Agent usage, actividad, globo), y botones minimizar/maximizar/cerrar dibujados con
  Segoe Fluent Icons. Snap Layouts funciona al pasar el ratón sobre maximizar (`HTMAXBUTTON`).
- Fondo negro puro; `DWMWA_USE_IMMERSIVE_DARK_MODE` activado; sin Mica, porque la referencia es
  negro puro.
- Redimensionado sin parpadeo: `ResizeBuffers`, render síncrono dentro del bucle modal y supresión
  de `WM_ERASEBKGND`.

### 6.3 Pestañas, paneles y sidebar
- Una pestaña contiene uno o varios **paneles** de terminal, organizados como un árbol de
  divisiones verticales u horizontales (hecho en el 3.3b-1; detalles y valores en la enmienda
  E12).
  - Atajos como en Windows Terminal: `Alt+Shift+D` divide por el lado más largo,
    `Alt+Shift+-` hacia abajo y `Alt+Shift++` (`Alt+Shift+=` en teclado US) hacia la derecha;
    `Alt+flechas` mueven el foco (sólo con más de un panel).
  - Un clic en un panel lo enfoca; la rueda desplaza el panel que está bajo el ratón.
  - El separador se arrastra para redimensionar, hasta el mínimo de 20 × 5 celdas.
  - `Ctrl+Shift+W` cierra el panel enfocado; el último cierra la pestaña (E12).
- La pestaña muestra el icono y el título del panel enfocado: el título saneado que fija la
  aplicación (Claude Code pone ahí el nombre de la tarea). El logo del agente en la pestaña llega
  con la detección de la Fase 4; en la Fase 3 se muestra un icono de terminal.
- Cada pestaña es una o varias sesiones del `SessionManager`, o una vista: New session o Agent
  usage.
  - Al abrir la app, aparece una pestaña de terminal con la shell por defecto, en la carpeta
    `starting_directory` si está configurada (§6.4).
  - El botón `+` o `Ctrl+Shift+T` abre una pestaña New session (desde el 3.4, E9; en el 3.3a
    abrían una pestaña de terminal, E5).
  - El icono de barras abre o activa **la** pestaña Agent usage y queda resaltado mientras está
    activa (comportamiento validado en el prototipo).
  - `Ctrl+Shift+W` cierra la pestaña (E3); el cierre de la sesión ya está acotado. Con varios
    paneles cierra sólo el enfocado (E12).
- Sidebar colapsable con:
  - el botón New session con su atajo y el botón de carpeta;
  - el buscador "Search agents" (`/`);
  - el segmentado All/Waiting/Working con contadores;
  - la **lista de sesiones agrupadas por carpeta de proyecto**: cada una con logo, título, línea
    de estado y tiempo desde el último cambio; un clic lleva a esa pestaña o panel (una fila por
    panel, E12);
  - el estado vacío "No agents running";
  - la fila de agentes instalados con sus logos;
  - el pie "Archived" con contador.

  En la Fase 3 la lista muestra las sesiones abiertas con su título y su tiempo. El estado
  Waiting/Working/Done y la línea de actividad llegan con la Fase 4; mientras, no se muestra
  ningún estado (nunca se inventa). Archived se dibuja deshabilitado hasta que exista historial
  (Fase 5).

  La fila de agentes instalados sale de **detectar sus CLIs en `PATH`** con la resolución segura
  existente: sin rutas relativas y sin el directorio actual. No se ejecuta nada para detectarlos.
  Se buscan `claude`, `codex`, `gemini`, `antigravity`, `grok`, `copilot`, `opencode` y `junie`.
  El escaneo se hace al arrancar y al abrir New session.

### 6.4 New session (Fase 3: interfaz y abrir terminal)
- Línea superior: carpeta del proyecto, rama git y la acción **Open terminal**.
  - La carpeta es el directorio actual del panel enfocado, si se conoce (§6.7); si no, la carpeta
    del usuario.
  - Desde el hito 3.1, la opción `starting_directory` de la configuración (ruta absoluta
    validada, ≤ 4096 caracteres; ARCHITECTURE §4.4) fija la carpeta de las sesiones nuevas. Si
    falta o no existe, se usa la carpeta del perfil. Nunca hay una ruta fija en el código y la
    ruta no se registra en logs.
  - El botón de carpeta abre el selector nativo de Windows (`IFileOpenDialog` en modo carpeta).
- El último agente usado y las carpetas recientes se guardan en
  `%LOCALAPPDATA%\DolfTerm\state.toml`: tamaño acotado, validado al leer como la configuración y
  sin contenido del terminal. Si está corrupto se ignora y se reescribe.
- Campo de prompt con el placeholder "What should we build in <proyecto>?" y el logo del último
  agente usado.
- Selector de agente, alimentado por los CLIs detectados.
- Selector de modelo: muestra "Default" y queda deshabilitado con la nota "disponible en la
  Fase 4". Nunca se inventa una lista de modelos.
- Modo de permisos: muestra "Ask before changes" y no cambia nada hasta la Fase 4.
- En la Fase 3, Enter o Open terminal abre una pestaña de terminal en esa carpeta. El prompt
  **no** se envía a ningún agente hasta la Fase 4.
- En el 3.4 el campo de prompt no era editable (E8); lo es desde el 3.3b-2 (E13) y conserva la
  nota «Agents arrive in Phase 4». La rama sale de `.git/HEAD` sin `gix` (E11).

### 6.5 Agent usage (Fase 3: la vista, sin datos)
- Diseño fiel a la referencia:
  - cabecera con rango y segmentado 7/30/90/All;
  - cuatro KPI con mini-barras por día;
  - TOKENS BY DAY;
  - WHEN THEY WORK con la leyenda "less … more";
  - MODELS con tooltip y la fila "N more";
  - AGENTS con columnas input/output/time y **clic en un agente para filtrar todo el panel por
    él**. La interacción se construye en la Fase 3 sobre el *fixture*; con datos reales, en la
    Fase 5;
  - tareas.
- En la app real, sin datos hasta la Fase 5: estado vacío honesto («No agent data yet», E10) y,
  en cada bloque, el esqueleto con valores "—".
- El rango inicial es de 7 días (decidido en el 3.4).
- Un *fixture* de datos de ejemplo sólo se carga con una opción de desarrollo, para revisión
  visual y pruebas de imagen.

### 6.6 Logos (requisito del usuario)
- Fuente: `@lobehub/icons-static-svg` 1.106.0 (MIT), con aviso de marcas en
  `assets/icons/NOTICE.txt`.
- Agentes, con el logo de la marca del modelo (decisión del usuario):

  | Agente | Logo |
  |---|---|
  | Claude Code | `claude-color` |
  | Codex CLI | `openai` (ChatGPT) |
  | Gemini CLI | `gemini-color` |
  | Antigravity | `antigravity-color` |
  | Grok CLI | `grok` |
  | Copilot CLI | `githubcopilot` |
  | opencode | `opencode` |
  | Junie | `junie-color` |

- Proveedores de modelos: Anthropic → `claude-color`, OpenAI → `openai`, Google → `gemini-color`.
- Lenguajes de proyecto: iconos del mismo origen o de simple-icons (CC0) para Rust, TypeScript,
  JavaScript, Python y Go.
- Pipeline:
  - los SVG se rasterizan **una vez en la CPU** al arrancar y al cambiar de DPI, a un atlas de
    iconos;
  - los iconos monocromos usan el color del texto;
  - los que Direct2D no soporta (máscaras o filtros) se pre-rasterizan con resvg mediante
    `cargo xtask icons` a PNG versionados.

### 6.7 Cabecera de proyecto (requisito del usuario)
- Muestra carpeta, rama, `±archivos +añadidas −eliminadas` (amarillo, verde y rojo) e icono del
  lenguaje.
- El directorio actual llega por OSC 7 o OSC 9;9, que `dolf-term` gana como evento saneado (ruta
  acotada y validada). El fin de comando llega por OSC 133 (marcas de prompt y comando).
- **Integración de shell automática (decisión del usuario, 2026-11-25).** DolfTerm activa un
  pequeño *hook* de prompt al lanzar cada shell. Ese *hook* sólo emite la carpeta actual y las
  marcas de prompt/fin de comando. Por shell:
  - **PowerShell:** argumentos de lanzamiento que cargan un script de integración embebido en el
    ejecutable. El script envuelve la función `prompt` existente sin sustituirla y luego carga el
    perfil del usuario.
  - **Git Bash:** `--rcfile` con un script embebido que hace `source ~/.bashrc` y añade el
    *hook* a `PROMPT_COMMAND`.
  - **cmd:** variable `PROMPT` con las secuencias OSC 9;9 y 133 delante del prompt del usuario.
  - **WSL:** fuera de la Fase 3 (no instalado; Fase 6).
- Reglas de la integración:
  - nunca se modifican archivos del usuario;
  - los scripts se escriben en un directorio propio de `%LOCALAPPDATA%\DolfTerm` con un nombre
    derivado de su hash de contenido, y se reescriben si no coinciden;
  - la integración está documentada y se apaga con `shell_integration = false` en la config;
  - si algo falla, la shell arranca igual sin integración;
  - tests por shell verifican que el prompt del usuario y su perfil se conservan.
- Sin integración (apagada o shell desconocida), la cabecera muestra la carpeta de lanzamiento de
  la pestaña. Git se recalcula al recibir un cambio de carpeta o una marca de fin de comando.
- El lenguaje se detecta por los archivos de manifiesto del directorio y sus padres hasta la raíz
  del repo:
  - `Cargo.toml` → Rust;
  - `package.json` / `tsconfig.json` → TypeScript o JavaScript;
  - `pyproject.toml` / `requirements.txt` → Python;
  - `go.mod` → Go.
- Git se lee **sin lanzar procesos**, con `gix` (MIT/Apache, features mínimas) en un hilo de
  trabajo. Se recalcula con *debounce* de 300 ms, nunca por sondeo.
- Los números equivalen a `git diff --shortstat HEAD`: archivos rastreados, con los cambios
  *staged* y sin *stage* frente a HEAD; los archivos no rastreados no cuentan.
- Tope: si hay más de 1 000 archivos cambiados, más de 16 MiB por comparar o el cálculo pasa de
  2 s, se muestra sólo el número de archivos seguido de "…".

## 7. Seguridad y fiabilidad

- **Pegado:** sólo con `encode_paste`; confirmación en pegados multilínea sin *bracketed paste*.
- **Integración de shell:** scripts embebidos y verificados por hash; nunca escriben ni editan
  archivos del usuario; se pueden apagar.
- **OSC 7 y 9;9:** la ruta se valida (absoluta, sin controles, longitud ≤ 4 KiB). Nunca se
  ejecuta nada con ella; sólo se lee el sistema de archivos y git.
- **Detección de agentes:** sólo resolución en `PATH` con las reglas de `dolf-platform`; ningún
  CLI se ejecuta para detectarlo.
- **Fallos de GPU:** si se pierde el dispositivo (`DXGI_ERROR_DEVICE_REMOVED` o reset), se
  recrean el dispositivo y los atlas; las sesiones siguen vivas. Si el hardware no está
  disponible, se usa WARP con un aviso en el log.
- **Pruebas:** ninguna inyecta entrada global. El arnés de rendimiento envía mensajes a la HWND
  propia y aborta si la ventana objetivo no es la suya.
- **Logs:** sin texto del terminal, de títulos, del portapapeles ni de rutas del usuario. Las
  rutas sólo se registran como longitud.

## 8. Presupuestos (medidos por `cargo xtask bench`)

| Métrica | Presupuesto | Medido en el prototipo |
|---|---|---|
| Memoria privada en reposo, 1 pestaña de terminal | ≤ 60 MiB (se retira la meta de 40 MiB) | ~49-51 MiB |
| Memoria por pestaña de terminal adicional | ≤ 8 MiB | por medir |
| Arranque → primer frame | ≤ 200 ms | ~140-160 ms |
| Tecla → Present, p95 | ≤ 1 frame + 4 ms (20,7 ms) | 2,2 ms |
| CPU en reposo, 10 s, 4 pestañas | ≤ 10 ms | ~0 ms |
| Frames en reposo | 0 | 0 |
| Latencia de UI bajo inundación, p95 (`gui_flood_ui_latency_p95_ms`) | ≤ 50 ms | — |
| Muestras perdidas (`gui_key_samples_missing`) | = 0 | — |
| Crecimiento de memoria en inundación (`gui_flood_private_growth_mib`) | ≤ 20 MiB | — |

Valores medidos del hito 3.1 (2026-11-25): primer frame 111,4 ms, tecla p95 1,33 ms, reposo
50,30 MiB, CPU en reposo 0 ms, 0 presents en reposo, latencia de UI bajo inundación 0,35 ms,
crecimiento 0,00 MiB y 0 muestras perdidas. Detalle en ARCHITECTURE §6.

Valores medidos del hito 3.4 (2026-11-26): primer frame 145,71 ms, tecla p95 1,68 ms, reposo 55,50 MiB, 5,54 MiB por pestaña de terminal adicional, CPU en reposo 0 ms, 0 presents en reposo, latencia de UI bajo inundación 0,40 ms, crecimiento 0,00 MiB y 0 muestras perdidas; la vista Agent usage vacía añade ~0,9 MiB (informativo). Las vistas no se abren en los escenarios
de reposo, así que la memoria en reposo con una pestaña de terminal no debe subir respecto al
3.3a. Detalle en ARCHITECTURE §6 y en la [auditoría del 3.4](../../audits/2026-fase-3-4.md).

Definiciones de medida (decididas al construir el arnés, D30; ningún presupuesto se relajó):

- **Primer frame**: mediana de 3 lanzamientos tras un lanzamiento de calentamiento descartado.
  El primer lanzamiento tras enlazar un binario nuevo y sin firmar (atribuido a antivirus y disco frío, sin verificar) se
  informa aparte como `gui_first_launch_after_build_ms`, sin límite.
- **Crecimiento en inundación**: se mide en una segunda inundación, con el scrollback de 10 000
  líneas ya saturado por una primera (esa memoria está diseñada y acotada por
  `scrollback_10k_120_mib`). El pico con el scrollback lleno es informativo
  (`gui_flood_peak_private_mib`).
- **Latencia de UI bajo inundación** (`gui_flood_ui_latency_p95_ms`, p95 ≤ 50 ms): sondas de
  mensaje registrado enviadas con `PostMessage`; latencia = entrega en `dolfterm` − envío, ambos
  tiempos con QPC (reloj común del sistema).
- **Muestras perdidas** (`gui_key_samples_missing`, = 0): teclas sin salida en 1 s más sondas no
  entregadas; si faltan muestras el bench falla.
- La memoria excluye al proceso hijo del shell y a conhost.

El arnés es la evolución de `spikes/measure.ps1`, con envío de mensajes a la propia ventana, en
`xtask` con un binario de medición en Rust. Los presupuestos quedan en `benches/budgets.toml`.

## 9. Pruebas

- `dolf-ui`: layout, *hit testing*, foco, pestañas y estados de vista con tests unitarios sin GPU,
  mediante un `Canvas` grabador que registra las operaciones de dibujo.
- `dolf-render`: tests de imagen con **WARP** (D3D11 por software, determinista en la misma
  máquina) que comparan contra PNG de referencia con tolerancia, para el grid y cada vista
  (incluidos los logos).
- `dolf-window`: pruebas de integración que crean una ventana real y le envían mensajes con
  `PostMessage`. Nunca `SendInput`.
- Revisión visual con el usuario al final de cada hito, contra la referencia.

## 10. Hitos

Cada hito termina con revisión, CI y bench en verde. Cada uno tiene su propio plan.

1. **3.1 Terminal en ventana:** `dolf-render`, `dolf-window`, `dolf-ui` mínimos; grid con atlas;
   teclado; resize; DPI; arnés de presupuestos; API de render de `dolf-term`. **Al terminar ya se
   puede usar DolfTerm como terminal de una pestaña.**
2. **3.2 Terminal completa**, en dos planes:
   - **3.2a:** selección, portapapeles, scroll y ratón para TUIs (lo primero, por petición del
     usuario);
   - **3.2b:** `win32-input-mode`, IME (IMM32, enmienda E1), emoji en color con respaldo de
     fuentes y la mitigación `ExtensionPointDisable`. La búsqueda pasa al 3.3 (E2). El
     *backlog* de ventana y del 3.2a queda aplazado a un plan posterior.
3. **3.3 Chrome**, en dos planes (E4):
   - **3.3a (completado):** barra de título propia con Snap Layouts, pestañas multi-sesión,
     sidebar con las sesiones por carpeta y los agentes instalados, atajos de pestañas, pipeline
     de logos e icono de la aplicación;
   - **3.3b:** **paneles divididos**, **búsqueda** en el scrollback (`Ctrl+Shift+F`, E2), campo
     de texto del buscador de la sidebar y *tooltips*. Los paneles divididos son el plan
     **3.3b-1 (completado, E12)** y el resto, el **3.3b-2 (completado, E13)**.
4. **3.4 Vistas (completado, antes que el 3.3b por E7):** New session (carpeta con el selector
   de Windows, rama, Open terminal, prompt de sólo lectura y selector de agente; el último
   agente y las carpetas recientes en `state.toml`) y Agent usage (estado vacío en la app real
   y *fixture* de desarrollo sólo en debug).
5. **3.5 Cabecera de proyecto (completado):** integración de shell (PowerShell, Git Bash, cmd), OSC 7/9;9/133,
   lenguaje y `gix`.
6. **3.6 Accesibilidad básica y auditoría de la fase** (tag `fase-3`).

**Enmiendas del hito 3.2b**

- **E1 — IME con IMM32 en lugar de TSF.** Windows 11 sirve todas sus IME a través de IMM32
  (capa CUAS), e implementar `ITextStoreACP` son miles de líneas de COM delicado frente a la
  regla "ligero y rápido". La composición se dibuja en línea en el cursor y la ventana de
  candidatos se coloca junto a él (§6.1). TSF se reevalúa cuando existan campos de texto
  propios (3.3/3.4).
- **E2 — La búsqueda pasa al 3.3.** Necesita una caja de texto, que no existe hasta que el 3.3
  construya el `Canvas` de la UI. El motor ya tiene `Terminal::search` desde la Fase 2.

**Enmiendas del hito 3.3a**

- **E3 — Cerrar pestaña con `Ctrl+Shift+W`, no `Ctrl+W`.** `Ctrl+W` borra la palabra anterior
  en bash/readline y en PSReadLine (modo Emacs) y es el prefijo de ventanas de vim; robarlo
  rompería la edición en la shell. Windows Terminal usa `Ctrl+Shift+W` por el mismo motivo. Esto
  sustituye lo dicho en §6.3 sobre `Ctrl+W`.
- **E4 — El 3.3 se parte en dos planes**: 3.3a (chrome, pestañas, sidebar, logos e icono) y
  3.3b (paneles divididos, búsqueda, campo de texto del buscador de la sidebar y *tooltips*).
- **E5 — En el 3.3a, `+` y New session abren directamente una pestaña de terminal.** La vista
  New session llega en el 3.4; entonces `+` pasa a abrirla (sustituye lo dicho en §6.3).
- **E6 — El tiempo de cada fila de la sidebar se recalcula sólo cuando se dibuja un frame por
  otro motivo.** No se añade ningún timer, para mantener 0 frames en reposo; un tiempo puede
  quedarse atrasado mientras nada cambia. El 3.4 reevalúa un timer de minuto que sólo corra con
  la ventana enfocada. *(El 3.4 no lo añadió: E6 sigue vigente y el timer queda pendiente.)*

**Enmiendas del hito 3.4**

- **E7 — El 3.4 va antes que el 3.3b** (decisión del usuario, 2026-11-26): las vistas del
  prototipo se ven antes que los paneles divididos y la búsqueda.
- **E8 — En el 3.4 el campo de prompt no es editable.** El campo de texto llega en el 3.3b.
  Hasta entonces se dibuja con su *placeholder* y la nota «Agents arrive in Phase 4». En New
  session, Intro equivale a Open terminal y Esc cierra la vista (o, antes, el menú de agentes),
  salvo si es la única pestaña: entonces Esc no hace nada (ola de correcciones del 3.4).
- **E9 — `+`, `Ctrl+Shift+T` y New session abren ahora la vista New session.** Termina E5. Al
  arrancar la app sigue abriéndose una pestaña de terminal (§6.3).
- **E10 — Textos de la interfaz en inglés,** como el resto de la UI. El estado vacío de Agent
  usage dice «No agent data yet» (sustituye al texto en español de §6.5).
- **E11 — La rama de New session se lee de `.git/HEAD` sin `gix`.** `gix` llega con la cabecera
  de proyecto del 3.5 (§6.7). Sólo se lee en carpetas con letra de unidad (nunca UNC), como
  mucho 4 KiB y siguiendo una sola vez un `gitdir:`.

**Enmiendas del hito 3.3b**

- **E12 — Paneles divididos (plan 3.3b-1, aprobado por el usuario con el plan el 2026-11-27).**
  - **Atajos:** `Alt+Shift+D` divide el panel enfocado por su lado más largo; `Alt+Shift+-` lo
    divide hacia abajo y `Alt+Shift++` (`Alt+Shift+=` en teclado US) hacia la derecha. El panel
    nuevo abre la shell por defecto en la carpeta del panel enfocado. `Ctrl+Shift+W` cierra el
    **panel** enfocado; si es el último, cierra la pestaña (como Windows Terminal).
  - **Foco:** `Alt+flechas` mueve el foco al panel vecino en esa dirección, sólo si la pestaña
    tiene más de un panel; con un solo panel la tecla llega a la shell como antes. Un clic en un
    panel lo enfoca y además llega a ese panel (selección, ratón de la aplicación).
  - **Límites:** como mucho **8 paneles por pestaña**. Una división se rechaza, sin hacer nada,
    si alguno de los dos paneles quedaría por debajo de **20 columnas × 5 filas**. El arrastre
    del separador se detiene en ese mismo mínimo.
  - **Aspecto:** separador de 1 px en `#262626`, con una zona de arrastre de 6 DIP. El panel sin
    foco dibuja el cursor hueco, como la ventana sin foco. No hay más indicadores.
  - **Comportamiento:** cuando la shell de un panel termina, el panel se cierra, su hermano ocupa
    el sitio y recibe el foco. La pestaña muestra el título, el logo y la campana del panel
    enfocado. La barra lateral tiene **una fila por panel**; un clic activa la pestaña y enfoca
    el panel.
  - **Precisiones de la implementación:** el hermano recibe el foco sólo si el panel cerrado lo
    tenía (una shell de fondo que termina no desvía lo que se escribe); la carpeta del panel
    nuevo es la carpeta donde arrancó la shell del panel enfocado, no su directorio actual; la
    rueda va al panel bajo el ratón sin mover el foco; el clic que enfoca un panel pasa por la
    puerta de foco S20 como los clics del chrome; en la barra lateral sólo se resalta la fila
    del panel con foco de la pestaña activa. Arquitectura: §4.14 y D75-D80.
  - **Presupuestos:** sin presupuestos nuevos; un panel cuesta como mucho lo que una pestaña
    (≈ 5,5 MiB) y las pestañas de un panel se comportan y miden como antes.

- **E13 — Búsqueda, campos de texto y *tooltips* (plan 3.3b-2).** Termina E2 y E8.
  - **Búsqueda:** `Ctrl+Shift+F` abre una barra en el panel con foco; texto literal, sin
    distinguir mayúsculas. Intro o `F3` van hacia atrás en el historial; `Mayús+Intro` o
    `Mayús+F3`, hacia delante; Esc la cierra.
  - **Sidebar:** «Search agents» filtra por título, agente y carpeta (`/` en una vista, o un
    clic); All y Working filtran y cuentan; Waiting sigue deshabilitado.
  - **Prompt:** editable, con `Mayús+Intro` para un salto de línea. Tiene el foco al abrir la
    vista, así que ahí `/` es texto. No se envía a nadie hasta la Fase 4.
  - ***Tooltips*:** en inglés, como el resto de la interfaz (E10), y sólo en los botones del
    chrome y de la barra de búsqueda: «Available in Phase 4» en Waiting y «Not available yet» en
    los que aún no tienen fase (carpeta, actividad y globo, éste como «To be defined»). Archived y
    los selectores de modelo y de permisos no son botones y no tienen.
  - Arquitectura: §4.15, S27 y D90-D97.

## 11. Decisiones del arquitecto (para revisar)

- `win32-input-mode` (el modo 9001 de ConPTY) entra en el hito 3.2. Desde el 3.1, los eventos de
  teclado de `dolf-window` llevan virtual-key, scan code, Unicode y modificadores, para no tener
  que rehacer la tubería de teclado.
- Elementos sin comportamiento en la Fase 3: icono de actividad, globo, Archived, segmentado
  Waiting/Working y selectores de modelo y de permisos. Se dibujan como en la referencia, pero
  deshabilitados y con el tooltip "Disponible en la Fase N" (el globo: "Por definir").
- Peticiones del usuario (2026-11-25): **copiar y pegar** (comandos y salida) pasa a ser lo
  primero del hito 3.2; las **pestañas** (abrir y cerrar) se eligen frente a ventanas separadas
  (3.3); el **icono de la aplicación** (barra de tareas, ventana, `.exe`, Inicio) y los iconos
  de la interfaz (Segoe Fluent Icons) entran en el 3.3.
- Cursor sin parpadeo por defecto, para tener cero CPU en reposo.
- Sin Mica: la referencia es negro puro.
- Shaders e iconos especiales precompilados y versionados, para no exigir el SDK de Windows en
  cada build.
- `gix` para git en lugar de ejecutar `git`, por la regla de no ejecutar nada sin intención del
  usuario.
- New session no lanza agentes ni lista modelos hasta la Fase 4. Agent usage no muestra datos
  hasta la Fase 5.
- Firma de ejecutables en la Fase 6; en este equipo Smart App Control está desactivado.

## 12. Qué queda para quien implemente

- Forma exacta de los tipos de `Canvas` y de los eventos de `dolf-window`.
- Tamaños del atlas y política LRU.
- Estructura de módulos dentro de cada crate.
- Formato de los PNG de referencia y su tolerancia.
- Teclas secundarias no listadas: siguiendo las convenciones de Windows Terminal.

**Enmiendas del hito 3.5**

- **E14 — La integración de shell no escribe scripts en disco.** Sustituye a lo que §6.7 dice de
  cómo se instala: el gancho va en una variable de entorno (`cmd`, Git Bash) o en el argumento
  `-Command` (PowerShell). No hay archivos que verificar, actualizar ni borrar, y la política de
  ejecución de PowerShell no lo impide. WSL queda sin gancho.
- **E15 — Un panel nuevo se abre donde está la shell del enfocado,** no donde arrancó (E12): ahora
  la shell lo dice.
- **E16 — New session lanza agentes.** Adelanta lo que §11 dejaba para la Fase 4 y sustituye a E8 en
  lo del prompt: Intro con texto lanza el agente elegido con esa petición, y sin texto sigue siendo
  Open terminal. *Permissions* deja de estar deshabilitado y ofrece tres opciones; *Model* sigue
  deshabilitado, porque ningún CLI dice qué modelos tiene.
- **E17 — Cada panel tiene su cabecera** (2026-12-29). Sustituye a la barra del proyecto: dice qué
  corre en él y dónde, y tiene botones para dividirlo, maximizarlo y cerrarlo. Arrastrada, mueve el
  panel a otro lado de la pestaña. Diseño: `2026-12-29-cabecera-de-panel-design.md`.
- **E18 — Las pestañas se ordenan arrastrándolas** por la barra de título (2026-12-29). La sidebar
  sigue el mismo orden.
- **E19 — Geist y JetBrains Mono** (2026-12-29). Sustituyen a Inter y a Cascadia Mono (§5.3): las
  pidió el usuario, que las conocía de herdr. En la interfaz destacan el color y un solo grado de
  peso (500), nunca la negrita, y las etiquetas pierden el *tracking*.
