# Logo y estado del agente en la barra lateral

Fecha: 2026-11-26 · Tamaño: proyecto pequeño · Después de los glifos de bloque y antes del 3.3b
(adelanta un trozo de la fase 4)

## Por qué

El usuario trabaja con varios agentes a la vez, cada uno en una pestaña. Quiere ver en la barra
lateral, de un vistazo:
- **qué agente** hay en cada sesión;
- **si sigue trabajando**;
- **si ya terminó** y le está esperando.

Su referencia es la captura de otra terminal: el logo del agente con un círculo de carga
encima, «Working» debajo, y al terminar un punto verde y «Done» en verde.

Hoy cada fila muestra el icono genérico `>_`, y el título que pone Claude Code (`✳ Claude Code`)
sale con el `✳` como emoji verde.

## Objetivos

- **Logo.** En la fila de la barra lateral de una pestaña de terminal, y en el icono de la
  pestaña:
  - mientras dentro de la sesión corre un agente conocido, se ve **el logo de ese agente** en
    lugar de `>_`;
  - cuando el agente sale, vuelve `>_`.
- **Estado y subtítulo**, debajo del título de la fila:
  - **Trabajando:** círculo de carga animado superpuesto en la esquina superior derecha del
    logo, y el subtítulo «Working» en gris secundario.
  - **Terminado:** punto verde en esa esquina y el subtítulo «Done» en verde. Dura hasta que el
    usuario activa esa pestaña, o hasta que el agente vuelve a trabajar o sale.
  - **Sin agente, o agente parado y ya visto:** sin superposición ni subtítulo, como hoy.
- **Asterisco.** El `✳` (y los demás caracteres con presentación de texto por defecto) del
  título se dibuja como texto, del color del título, no como emoji de color.

## Fuera de alcance (fase 4)

- La línea de actividad detallada («Converting screenshot to PNG»).
- Leer archivos de sesión, transcripciones o configuración de cualquier agente.
- Agentes que sólo corren como `node.exe`/`python.exe` sin un ejecutable propio
  identificable.
- Costes, tokens y Agent usage con datos reales.
- Notificaciones del sistema.

## Anti-objetivos

- **Coste en reposo.** Nada de trabajo con todo en reposo: ni sondeo periódico de procesos, ni
  animación si no hay ningún agente trabajando, y 0 *presents* en reposo como siempre.
- **Privacidad.** No leer la línea de comandos, el entorno ni la memoria de otros procesos.
  Sólo nombres de imagen y la relación padre-hijo.
- **Logs.** Nunca registran nombres de proceso ni de agente: sólo índices y recuentos.
- **Sesión.** No cambiar nada de lo que se envía a la sesión.

## Enfoques considerados

1. **Señales de la terminal + árbol de procesos — elegido por el usuario.**
   - Qué agente: por el nombre del ejecutable entre los descendientes de la shell de la sesión.
   - Si trabaja o terminó: por lo que el agente manda a la terminal (la secuencia de progreso
     `OSC 9;4` si la usa, y si no, la actividad de salida).
   - No lee nada del agente.
2. **Leer los archivos de sesión del agente.** Daría la línea de actividad exacta, pero es la
   fase 4 entera, con un adaptador por agente y lectura de archivos privados. Queda para la
   fase 4.

## Decisiones

- **Qué es un agente:**
  - una tabla de nombres de imagen por agente de `AGENTS`, comparados sin distinguir
    mayúsculas;
  - para Claude Code, `claude.exe`, que es el instalador nativo del usuario;
  - para Codex, el ejecutable nativo que lanza su paquete npm/pnpm. Quien lo construya verifica
    el nombre exacto en esta máquina sin ejecutar Codex: buscándolo en la instalación de pnpm
    del usuario. Si no hay uno identificable, Codex queda fuera y se anota;
  - los demás agentes de `AGENTS` entran sólo si tienen un `.exe` propio conocido.
- **Cuándo se mira el árbol de procesos:**
  - nunca con un temporizador en reposo;
  - una instantánea Toolhelp32 se dispara por actividad de la sesión (salida o cambio de
    título), como mucho una vez cada 2 s por sesión, en un hilo que no es el de UI;
  - al terminar una sesión no se mira nada.
  - Si hay un agente detectado y la sesión deja de tener actividad, se hace **una** comprobación
    más tras el periodo de calma (abajo). Así se ve si el agente salió.
- **Árbol de procesos:**
  - se recorren los descendientes del PID de la shell que lanzó la sesión, comparando también
    la hora de creación para no confundir PIDs reutilizados;
  - el agente es el descendiente más cercano cuyo nombre está en la tabla.
- **Trabajando / terminado**, con un agente detectado:
  - si llega `OSC 9;4` con estado 1, 3 o 4 → trabajando;
  - con estado 0 → terminado;
  - si el agente nunca ha enviado `OSC 9;4`, la salida de la sesión pasa a trabajando, y 3 s
    seguidos sin salida pasan a terminado;
  - una vez que llega un `OSC 9;4`, para esa sesión manda esa secuencia y se ignora la heurística
    de salida;
  - el estado 2 (error) se trata como terminado, sin estado de error aparte.
- **«Done» visto.** Al activar la pestaña, el «Done» de esa fila desaparece. Si la pestaña ya
  está activa cuando el agente termina, «Done» se muestra igual: el usuario puede estar
  mirando otra ventana.
- **Animación:**
  - el círculo de carga gira a unos 10 fotogramas por segundo, sólo mientras alguna fila visible
    está trabajando y la ventana no está minimizada;
  - sin filas trabajando no queda ningún temporizador.
- **Pestañas.** El icono de la pestaña usa el mismo logo del agente, sin superposición de
  estado; el estado sólo va en la barra lateral.
- **Asterisco.** Al dibujar títulos de UI, los caracteres con `Emoji_Presentation = No` sin
  VS16 se dibujan como texto. El cómo (por ejemplo, desactivar la fuente de color para esos
  rangos) lo decide quien lo construya.
- **Colores:**
  - verde de «Done» y del punto: `#4ADE80`, el verde de la referencia;
  - círculo de carga: arco de 270° en `TEXT_SECONDARY` sobre un fondo en anillo tenue;
  - los dos de 8 DIP, en la esquina superior derecha del logo de 16 DIP.

## Seguridad

- La instantánea de procesos y el recorrido del árbol sólo leen nombres, PIDs, PID padre y hora
  de creación.
- No se abre ningún proceso con más permisos que `PROCESS_QUERY_LIMITED_INFORMATION`, y sólo
  para la hora de creación.
- `OSC 9;4`:
  - se acota como el resto de OSC (`OscGuard`);
  - un valor de progreso fuera de 0-100 se ignora;
  - sólo cambia el estado visual: nunca ejecuta nada ni se refleja en la sesión.
- Cualquier proceso dentro de la sesión puede enviar `OSC 9;4` o llamarse `claude.exe`. El
  efecto es sólo cosmético: un logo o un «Working» falsos. Se acepta.

## Pruebas que lo demuestran

- **Unitarias:**
  - la máquina de estados (salida, calma de 3 s, `OSC 9;4` 0/1/2/3/4, activación de la
    pestaña, agente que sale);
  - el reconocimiento de nombres de imagen;
  - el recorrido del árbol con PIDs reutilizados (datos sintéticos);
  - el análisis de `OSC 9;4` en `dolf-term`, con valores inválidos.
- **Grabador de `dolf-ui`:**
  - fila con logo de agente;
  - superposición de carga y de punto verde;
  - subtítulos «Working» y «Done» con sus colores;
  - el `✳` como texto.
- **E2E:**
  - un ejecutable de prueba propio con un nombre de agente simulado (construido en los tests,
    nunca el agente real) que corre dentro de la sesión y emite `OSC 9;4` → la fila muestra el
    logo y «Working»;
  - cuando el ejecutable emite el estado 0 → «Done»;
  - al activar la pestaña → sin subtítulo;
  - al salir → `>_`.
- **Bench:**
  - presupuestos en verde;
  - 0 *presents* y 0 CPU en reposo sin agentes;
  - la memoria no sube.
- **Verificación con el usuario:** con Claude Code real, ver qué secuencias llegan registrando
  sólo los códigos (nunca el texto), y comprobar «Working» y «Done».

## Decisiones tomadas tras la revisión del diseño

Todas son decisiones mías (Claude), no del usuario, y puede corregirlas.

- **Prueba previa primero.** Antes de construir nada se comprueba con un ejecutable de prueba
  propio si `OSC 9;4` atraviesa ConPTY hasta `dolf-term`. Si ConPTY lo descarta, el estado se
  basa sólo en la salida, y se anota.
  - Con Claude Code real, la comprobación la hace el usuario una vez con una compilación de
    depuración que registra sólo los códigos de las secuencias, nunca el texto.
- **Qué salida cuenta como actividad.** No cuenta la salida que llega en los 500 ms siguientes
  a una tecla, un pegado, un cambio de tamaño, un cambio de foco o el cambio a esa pestaña: es
  eco o redibujado, no trabajo del agente. Así escribir en el prompt del agente no enciende
  «Working».
- **El «mando» de `OSC 9;4` es por ejecución del agente.** Se reinicia cuando se detecta un
  agente nuevo y cuando el agente sale. Un `OSC 9;4` de la shell sin agente se ignora. Si el
  agente sale sin enviar el estado 0, la fila vuelve a `>_` sin subtítulo.
- **Cuándo se quita «Done».** Al activar esa pestaña o, si ya estaba activa, con la primera
  tecla o pegado que el usuario envía a esa sesión.
- **WSL.** Un agente dentro de WSL no es visible para la instantánea de procesos de Windows, así
  que no tiene logo ni estado. Sin agente detectado no se muestra estado. Git Bash funciona,
  porque `claude.exe` sigue siendo un proceso de Windows.
- **Plazos.** El límite de 2 s entre instantáneas y la calma de 3 s se implementan con un plazo
  único por sesión, que sólo existe mientras hay un agente detectado o una instantánea
  pendiente. Es el mismo criterio que el plazo de la sincronización (E6 permite plazos
  concretos, no temporizadores periódicos).
  - Tras el límite de 2 s se hace una instantánea final si hubo actividad durante la espera,
    para no perder un agente que arranca o sale dentro del límite.
  - Tras la calma se hace una comprobación más, que también detecta un agente terminado a la
    fuerza.
- **Agentes incluidos.** De entrada `claude.exe`, y Codex si se encuentra su ejecutable nativo.
  Los demás de `AGENTS` se añaden cuando su nombre de ejecutable esté verificado.

## Para quien lo construya

- Dónde vive la detección (probablemente `dolf-session` o un módulo nuevo en `dolf-platform`
  para el árbol de procesos).
- El nombre exacto del ejecutable nativo de Codex.
- Cómo se pasa el estado al `ChromeState`.
- La forma exacta del círculo de carga.
