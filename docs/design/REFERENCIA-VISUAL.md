# DolfTerm — Referencia visual

Fuente: 4 capturas aportadas por el usuario el 2026-11-24 (app de terminal para agentes vista en
un vídeo). Instrucción del usuario: **"lo quiero igual, mismo diseño y tipografía, y que incluya eso"**.
Este documento es el inventario que la Fase 3 debe reproducir. Las capturas originales deben
guardarse en `design/` (pendiente: el usuario las copia ahí) para la revisión visual.

## 1. Lenguaje visual

- Fondo **negro puro** (`#000`) en todo; superficies elevadas (tarjetas, sidebar, pestaña activa,
  segmentado activo) en gris muy oscuro (~`#0d0d0d`–`#161616`) con borde de 1 px apenas visible.
- Texto principal blanco/gris claro; secundario gris medio; etiquetas de sección en
  **MAYÚSCULAS pequeñas** gris (`TOKENS BY DAY`, `MODELS`, `AGENTS`…) seguidas de una línea
  horizontal fina hasta el dato resumen alineado a la derecha.
- Acentos: verde para deltas positivos (`+114%`), **azul** para "output", gris para "input",
  color de marca por proveedor (Anthropic naranja/coral, OpenAI verde azulado, Google azul).
- Esquinas redondeadas pequeñas (~6–8 px). Sin sombras marcadas, sin gradientes (salvo logos).
- Densidad alta, mucho aire alrededor de bloques, alineación tabular de números a la derecha.

## 2. Tipografía

- La referencia usa la fuente del sistema de macOS (**SF Pro**). Su licencia de Apple **no permite
  usarla en Windows**. Sustituto propuesto: **Inter** (SIL OFL 1.1, diseñada sobre las mismas
  proporciones), con cifras tabulares (`tnum`) en tablas y KPIs. Alternativa: Geist (OFL).
- Jerarquía observada: KPI ~32 px semibold; título de vista ("Agent usage") ~15 px semibold;
  cuerpo ~14 px regular; etiquetas de sección ~12 px en mayúsculas; subtítulos ~12 px gris.
- Fuente monoespaciada del terminal: no aparece en las capturas → por decidir (propuesta:
  Cascadia Mono, OFL, incluida en Windows 11).

## 3. Estructura de la ventana

| Zona | Contenido |
|---|---|
| Barra de título | En la referencia: semáforo de macOS + botón de sidebar. **En Windows**: barra de título propia con los botones nativos minimizar/maximizar/cerrar a la derecha (con Snap Layouts) y botón de sidebar a la izquierda. |
| Pestañas | Icono de terminal + ruta (`~/Dev/proyecto`) o "New session"; pestaña activa con fondo elevado; botón `+`. |
| Derecha de la barra | Iconos: **Agent usage** (barras, resaltado cuando está activo), **actividad** (pulso), **globo** (por aclarar con el usuario). |
| Sidebar (colapsable) | Botón **New session** con atajo; botón de carpeta; buscador **Search agents** con atajo `/`; segmentado **All / Waiting / Working**; lista de agentes en ejecución o estado vacío **"No agents running · Start Claude Code, Codex, Gemini… in any t…"**; fila de iconos de agentes instalados (con indicador de estado); pie **Archived** con contador. |

## 4. Vistas

### 4.1 New session
- Línea superior: carpeta del proyecto, rama git (`main`), acción **Open terminal** a la derecha.
- Prompt grande con placeholder **"What should we build in <proyecto>?"** e icono del agente.
- Controles: selector de agente (p. ej. "Antigravity"), selector de modelo ("Default"),
  modo de permisos ("Full access"), adjuntar archivo, micrófono.
- Seguridad: lanzar el agente sólo al confirmar el usuario (Enter); el prompt se pasa como
  argumento citado con `build_command_line`, nunca interpolado en una línea de shell.

### 4.2 Agent usage (dashboard)
- Cabecera: título + rango de fechas; segmentado **7 days / 30 days / 90 days / All**; tecla **esc** para cerrar.
- 4 tarjetas KPI: **INPUT TOKENS** (`% from cache`), **OUTPUT TOKENS** (`per turn`), **TASKS** (`turns`),
  **AGENT TIME** (`up to N at once`); cada una con delta % frente al periodo anterior y mini-barras por día.
- **TOKENS BY DAY**: barras divergentes por día, input (gris) hacia arriba y output (azul) hacia
  abajo desde una línea base; escalas a la izquierda; resumen "N of M days with agents · X/day".
- **WHEN THEY WORK**: heatmap 7 filas (L–D) × 24 horas en escala de grises; "most active <día> <h>".
- **MODELS**: barra apilada por proveedor + leyenda con %; tabla modelo / barra proporcional /
  input / output / tasks; "N more"; **tooltip** al pasar el ratón: "<modelo> · <proveedor>",
  "% of total · tasks · responses", "input · % from cache · output".
- **AGENTS**: lista con logo y barra proporcional de uso.
- **TASKS THAT USED THE MOST TOKENS**: título de la tarea, proyecto, modelo, input…

## 5. Consecuencias para la arquitectura

- La UI no es sólo un grid de terminal: tiene layout flexible, tooltips, campo de texto rico,
  gráficos y tablas ⇒ el framework de UI debe dar layout tipo flexbox y texto de calidad. Esto
  inclina la decisión D7 hacia **GPUI** (en Windows renderiza con Direct3D 11 + DirectWrite), a
  validar con el spike de la Fase 3 frente a los presupuestos de memoria y latencia.
- Datos que el dashboard necesita y que la Fase 4/5 deben conseguir **sin inventar**: tokens de
  input/output/caché por respuesta, modelo, proveedor, turnos/respuestas, tareas (título,
  proyecto), duración y concurrencia de agentes. Lo que un proveedor no exponga se muestra como
  "no disponible", nunca estimado sin marcarlo.
- Estados **Waiting / Working** de un agente: hay que investigar en la Fase 4 qué fuente fiable
  existe por proveedor (hooks o eventos oficiales). Si no existe, el filtro no se ofrece para ese agente.
- Logos de proveedores: uso personal correcto; si algún día se distribuye, revisar las guías de marca.
