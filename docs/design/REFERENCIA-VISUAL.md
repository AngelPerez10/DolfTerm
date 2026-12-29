# DolfTerm — Referencia visual

Fuente: 4 capturas aportadas por el usuario el 2026-11-24 (app de terminal para agentes vista en
un vídeo). Instrucción del usuario: **"lo quiero igual, mismo diseño y tipografía, y que incluya eso"**.
Las secciones 1 a 5 conservan el contexto de las capturas y las ideas de producto.
La sección 6 describe el dibujo actual de DolfTerm para Windows 11 con Direct3D 11 y DirectWrite.

## 1. Lenguaje visual

- El terminal usa **negro puro** (`#000`). La barra lateral y la de título usan #0d0d0d.
  Los botones y las tarjetas
  se dibujan en grises oscuros. Las pestañas y sesiones activas usan grafito `#242425`.
- Texto principal blanco/gris claro; secundario gris medio; etiquetas de sección en
  **MAYÚSCULAS pequeñas** gris (`TOKENS BY DAY`, `MODELS`, `AGENTS`…) seguidas de una línea
  horizontal fina hasta el dato resumen alineado a la derecha.
- Acentos: verde para deltas positivos (`+114%`), **azul** para "output", gris para "input",
  color de marca por proveedor (Anthropic naranja/coral, OpenAI verde azulado, Google azul).
- Esquinas redondeadas pequeñas (~6–8 px). Sin sombras marcadas, sin gradientes (salvo logos).
- Densidad alta, mucho aire alrededor de bloques, alineación tabular de números a la derecha.

## 2. Tipografía

- La interfaz nativa usa **Inter** y los iconos de Segoe Fluent Icons.
- Jerarquía observada: KPI ~32 px semibold; título de vista ("Agent usage") ~15 px semibold;
  cuerpo ~14 px regular; etiquetas de sección ~12 px en mayúsculas; subtítulos ~12 px gris.
- Fuente monoespaciada del terminal: no aparece en las capturas. **Decidida:** Cascadia Mono
  14 DIP (OFL, incluida en Windows 11), con Consolas como respaldo.

## 3. Estructura de la ventana

| Zona | Contenido |
|---|---|
| Barra de título | En la referencia: semáforo de macOS + botón de sidebar. **En Windows**: barra de título propia con los botones nativos minimizar/maximizar/cerrar a la derecha (con Snap Layouts) y botón de sidebar a la izquierda. |
| Pestañas | Logo, nombre de la sesión o vista y botón de cierre. La activa lleva fondo grafito y subrayado claro. El botón `+` queda junto a la última pestaña. |
| Derecha de la barra | **Agent usage** seguido de un separador y los iconos de actividad y globo, inactivos. |
| Barra lateral plegable | **New session**, carpeta inactiva, **Search agents**, filtros **All / Waiting / Working**, grupos de sesiones, logos de agentes y **Archived**. **Waiting** y **Archived** siguen inactivos. |

## 4. Vistas

### 4.1 New session
- Línea superior: carpeta del proyecto, rama git (`main`), acción **Open terminal** a la derecha.
- Prompt grande con placeholder **"What should we build in <proyecto>?"** e icono del agente.
- Controles: selector de agente (p. ej. "Antigravity"), selector de modelo ("Default"),
  modo de permisos, adjuntar archivo, micrófono.
- **(Requisito del usuario, 2026-11-24)** El icono junto al prompt es el **logo del último agente
  usado**. El selector de modelo es un desplegable con **todos los modelos instalados**, cada uno con
  el logo de su proveedor y el agente que lo ofrece. La lista sale de la configuración real de cada
  agente CLI (fuente a verificar por proveedor en la Fase 4); nunca se inventan modelos.
- **Modo de permisos por defecto: "Ask before changes"**. "Full access" sólo si el usuario lo elige
  explícitamente (§1.6 de la arquitectura: nada se ejecuta sin intención explícita).
- Seguridad: lanzar el agente sólo al confirmar el usuario (Enter); el prompt se pasa como
  argumento citado con `build_command_line`, nunca interpolado en una línea de shell.

### 4.1b Pestaña de proyecto (terminal) — requisito del usuario, 2026-11-24
- Cabecera sobre la terminal: carpeta (`~/dev/proyecto`), rama git, cambios de git
  (`±archivos +añadidas −eliminadas`, en amarillo/verde/rojo) y el **icono del lenguaje del proyecto**.
- Detección del lenguaje por archivos del proyecto, sin procesos en segundo plano: `Cargo.toml` → Rust,
  `package.json`/`tsconfig.json` → TypeScript/JavaScript, `pyproject.toml`/`requirements.txt` → Python,
  `go.mod` → Go, etc.
- El directorio actual llega por integración de shell (OSC 7 / OSC 9;9); la información de git se
  recalcula al cambiar de directorio o tras un comando, con *debounce*, nunca por sondeo periódico.

### 4.2 Agent usage (dashboard)
- Cabecera: título + rango de fechas; segmentado **7 days / 30 days / 90 days / All**; tecla **esc** para cerrar.
- Cinco tarjetas con **INPUT TOKENS**, **OUTPUT TOKENS**, **EST. COST**, **TASKS** y
  **AGENT TIME**. Según los datos disponibles, muestran la variación y las barras por día.
- **PLAN LIMITS** sigue visible sin agentes abiertos. Si el panel mide menos de 600 DIP
  de ancho o no hay actividad, los límites se colocan antes de las tarjetas. Cuando se
  conocen las cuotas pero falta el historial, los totales se muestran con una raya.
- **TOKENS BY DAY**: barras divergentes por día, input (gris) hacia arriba y output (azul) hacia
  abajo desde una línea base; escalas a la izquierda; resumen "N of M days with agents · X/day".
- **WHEN THEY WORK**: heatmap 7 filas (L–D) × 24 horas en escala de grises; "most active <día> <h>".
- **MODELS**: barra apilada por proveedor + leyenda con %; tabla modelo / barra proporcional /
  input / output / tasks; "N more"; **tooltip** al pasar el ratón: "<modelo> · <proveedor>",
  "% of total · tasks · responses", "input · % from cache · output".
- **AGENTS**: lista con logo y barra proporcional de uso.
- **TASKS THAT USED THE MOST TOKENS**: título de la tarea, proyecto, modelo, input…

## 5. Consecuencias para la arquitectura

- La interfaz usa el mismo renderizador nativo para los controles, el texto, los gráficos
  y las tablas. Las medidas se calculan en DIP y se adaptan a la escala de Windows.
- Datos que el dashboard necesita y que la Fase 4/5 deben conseguir **sin inventar**: tokens de
  input/output/caché por respuesta, modelo, proveedor, turnos/respuestas, tareas (título,
  proyecto), duración y concurrencia de agentes. Lo que un proveedor no exponga se muestra como
  "no disponible", nunca estimado sin marcarlo.
- Estados **Waiting / Working** de un agente: hay que investigar en la Fase 4 qué fuente fiable
  existe por proveedor (hooks o eventos oficiales). Si no existe, el filtro no se ofrece para ese agente.
- **Logos de proveedores (requisito del usuario)**: en todas partes donde aparece un agente o modelo
  (fila de agentes instalados de la barra lateral con punto de estado, leyenda y tabla de modelos,
  lista de agentes, New session). Se usan los recursos de marca oficiales de cada proveedor; uso
  personal correcto; si algún día se distribuye, revisar sus guías de marca.
- Maqueta de referencia (HTML, sólo visual): https://claude.ai/artifact/4tstvAvkS5yEP4Fm52QHYm

## 6. Ajustes de la interfaz nativa de Windows 11

Las medidas de esta sección se expresan en DIP. Prevalecen sobre la referencia inicial.

### Barra lateral

La columna mide 280 DIP. Los controles superiores se separan 8 DIP y dejan 14 antes de la
lista. Una carpeta de Segoe Fluent Icons precede al nombre del grupo. En las filas de 44 DIP
el logo empieza a 16 DIP del borde, el título y el estado a 42 y el tiempo termina a 12 del
borde derecho. La sesión activa usa fondo #242425 con una marca blanca de 3 × 18 DIP. El estado
Working usa gris #a2a2a4 y Done usa verde. El logo y la antigüedad se alinean con el título.
La línea siguiente queda libre para el estado. El icono de la pestaña repite la marca de la
sesión enfocada si está visible en la lista filtrada. Una marca circular hueca en el pie
identifica agentes con trabajo visible. Su forma no representa la cuota disponible.
Al dibujar títulos de terminal que sean rutas absolutas se muestra el último componente
sin la extensión .exe. Los títulos de agentes conservan sus nombres.

### Barra de título y pestañas

La pestaña activa se distingue por el fondo #242425 y un subrayado de 2 DIP en #ededed.
El foco del buscador se marca en blanco y la selección de texto de los campos usa #48484a.
El azul #4c9ffe se mantiene en los avisos y las barras de salida.
Los iconos de vista y de pestaña nueva miden 16 DIP y comparten eje con los logos.
La pestaña de terminal abrevia las rutas igual que la sesión lateral. Los títulos de los
agentes no se abrevian como rutas. Se reserva siempre el mismo espacio para cerrar.

### Barra del proyecto

La rama ocupa una etiqueta de 22 DIP de alto en grafito, con un icono de bifurcación de
12 DIP cuando cabe el nombre completo. En ventanas estrechas se conserva primero el texto.
Los recuentos de archivos, líneas añadidas y eliminadas tienen 10 DIP entre ellos.
Se mantienen los signos ±, + y − además de los colores amarillo, verde y rojo.

### New session

La columna mide hasta 768 DIP, con márgenes laterales mínimos de 28 DIP. El bloque empieza
al 42 % del espacio vertical libre para dejar sitio a los menús. Hay 8 DIP de separación entre
las tres filas. El campo enfocado lleva un contorno claro. Agente y permisos se reconocen
por sus botones con borde y el modelo inactivo se muestra en texto secundario, sin relieve.
La rama usa el mismo símbolo que la barra del proyecto cuando hay espacio.

### Agent usage

Las cinco tarjetas se separan 12 DIP. El relleno #0f0f10 y el borde #2a2a2c agrupan
cada valor con su variación y sus barras. La tabla de modelos y la de agentes usan filas
de 32 DIP, con pistas de fondo para comparar las proporciones. Los límites usan 30 DIP.
El gráfico diario distingue entrada en gris #85888d y salida en azul #4c9ffe. Al desplazar,
las barras, las celdas de actividad y las tarjetas muestran la fracción visible, manteniendo
su escala. Las etiquetas solo aparecen cuando caben enteras.

### Terminal

Los 16 colores ANSI predeterminados alcanzan al menos 4.5:1 sobre negro y sobre la
selección grafito #28282a. El azul normal es #4c9ffe y el intenso #91c5ff. El índice
ANSI 0 se representa en gris #929295 para poder leerlo sobre negro. También se aplica
cuando una aplicación solicita ese índice como fondo. El fondo predeterminado sigue
siendo #000000 y el texto predeterminado #e5e5e5. La pseudoconsola anuncia
`COLORTERM=truecolor`. Si el programa que abre DolfTerm impone `TERM=dumb`,
se recuperan las preferencias de terminal guardadas en Windows, incluida
`NO_COLOR`. Se respeta la elección explícita del usuario. Los índices del 16
al 255, los colores RGB explícitos y los colores personalizados por las
aplicaciones conservan sus valores.

### Controles inactivos y contraste

Los iconos de actividad, globo, carpeta y archivo se dibujan en #525254. Una línea
vertical de 16 DIP separa la vista de consumo de las dos herramientas inactivas.
Waiting y Archived usan el estilo pequeño en #828284, sin resalte al pasar el puntero.
Los filtros disponibles usan texto de cuerpo y un tono más claro. El texto secundario
es #969699, también en filas seleccionadas. Los textos normales mantienen al menos
4.5:1 frente a sus fondos.

### Sesiones en curso

La barra de título y la lateral comparten el fondo #0d0d0d. El buscador y los filtros
usan #080809. La acción New session lleva un lápiz y una superficie #19191a.
Al abrir un agente sin tarea, la fila conserva el logo y queda en reposo. Los mensajes
de inicio, los cambios de título y las pulsaciones sin enviar no bastan para marcarla
como Working o Done. Se respeta el progreso explícito del agente. En su ausencia,
la actividad se deduce de la salida posterior al envío de una tarea.

### Cuotas en la barra lateral

Un separador divide los logos de agentes de la fila Archived. En el pie, un aro verde
de 25 DIP de diámetro y 2 DIP de grosor indica la proporción consumida de la cuota
más próxima a agotarse. El periodo de cinco horas tiene prioridad si hay empate.
Solo cuentan las cuotas generales vigentes del plan. La pista de un dato desconocido
es gris y fina. Los estados de trabajo pertenecen a las filas de sesión.

Tras medio segundo sobre el logo aparece un panel de hasta 312 DIP con cada ventana,
el porcentaje usado y su reinicio local. Resalta en verde la misma cuota que el aro.
La gráfica compara los tokens diarios de entrada y salida de ese agente durante los
últimos siete días, de izquierda a derecha. Si hay poca altura se conservan las cifras
y se omite la gráfica. Al retirarse el puntero, pulsar una tecla o perder el foco se
cierra el panel. Comparte el lector de Agent usage, sin sondeo periódico ni animación.
El pie y la sección **PLAN LIMITS** se pueden consultar desde una terminal normal,
sin abrir agentes. La última cuota válida se conserva hasta su reinicio. Cuando no hay
porcentaje, el panel lateral identifica las dos ventanas con una raya. La lista de
agentes que se pueden iniciar se calcula aparte. La muestra de depuración se identifica
como **Sample data**.

Codex aporta las cuotas que haya publicado en su registro local. Al iniciar Claude
Code desde New session, DolfTerm puede recibir `rate_limits.five_hour` y
`rate_limits.seven_day` por la entrada de la línea de estado. Pasa `--settings`
solo a esa sesión, sin editar la configuración de Claude. La integración automática
se omite si hay una línea personalizada, ajustes de proyecto, un perfil alternativo,
una ruta del ejecutable que no se puede usar literalmente en ambas shells o si se
desactiva `agent_usage`. Tampoco se inyecta en órdenes escritas a mano en la shell.

Claude puede omitir las ventanas hasta obtener una respuesta o si no están
disponibles en el plan. Se guardan únicamente cifras validadas y tiempos en
`%LOCALAPPDATA%\DolfTerm\claude-quota.json`. Los tokens de los registros locales
no se usan para inferir porcentajes. La lectura no requiere red ni credenciales.

La franja de consumo reserva 34 DIP bajo la última fila. En una terminal sin
agente se ven los límites vigentes de ambas cuentas si están disponibles. Al
trabajar con un agente, cada panel muestra la ventana con mayor porcentaje usado
de ese agente, con el reinicio si cabe. Sin cuota vigente se muestran los tokens
de entrada y salida de sus últimos siete días. Son totales por agente y cuenta,
no cifras atribuidas al panel.

En espacios estrechos se acortan primero los detalles. La franja se omite cuando
no hay datos útiles o si dejaría la cuadrícula por debajo de su tamaño mínimo.
Los indicadores de la barra lateral siguen disponibles sin sesiones de agente.
La franja queda fuera del área interactiva del terminal y no tapa el cursor.
