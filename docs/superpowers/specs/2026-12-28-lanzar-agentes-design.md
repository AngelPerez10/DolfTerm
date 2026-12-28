# Lanzar un agente desde New session: diseño

Fecha: 2026-12-28 · Base: [`ARCHITECTURE.md`](../../architecture/ARCHITECTURE.md) §4.12-§4.15,
spec de la Fase 3 §6.4 y [`REFERENCIA-VISUAL.md`](../../design/REFERENCIA-VISUAL.md) §4.1.

## 1. Intención

New session ya tiene carpeta, agente y un prompt que se puede escribir, pero no lo envía a nadie.
Con este hito, escribir el encargo y pulsar Intro abre el agente elegido trabajando en él.

## 2. Qué se ve

- **Intro con texto** en el prompt lanza el agente con ese texto. Con el prompt vacío, Intro sigue
  abriendo una terminal, como hasta ahora.
- **Botón de envío** dentro del cuadro, abajo a la derecha. Con el prompt vacío abre el agente sin
  encargo. Su *tooltip* dice qué va a pasar: «Start Claude Code».
- **Permissions** deja de estar deshabilitado. Tres opciones: «Ask before changes» (la inicial),
  «Agent settings» (lo que el usuario tenga configurado en su agente) y «Full access».
  - «Full access» se elige cada vez: nunca se recuerda y se pinta en ámbar.
- La nota bajo el prompt dice qué pasará al pulsar Intro o, si el agente elegido no se puede
  lanzar desde DolfTerm, por qué.
- **Al terminar el agente queda una shell** en la misma pestaña y carpeta, con todo lo que el
  agente dejó escrito en el historial. Un error de arranque también se lee.
- El selector de modelo sigue en «Default»: la lista tiene que salir de la configuración real de
  cada agente y esa fuente no está verificada.

## 3. No objetivos

- Lanzar agentes sin un encargo verificado de sus argumentos. Se empieza con **Claude Code** y
  **Codex**, los dos instalados aquí. Los demás se siguen detectando y se dice que hay que
  abrirlos desde la terminal.
- Adjuntar archivos, micrófono y elegir modelo.
- Guardar el historial de encargos.

## 4. Enfoques

1. **Ejecutar el agente como programa de la sesión y, cuando termine, la shell en la misma
   pseudoconsola (elegido).** El prompt va como un argumento, citado por `build_command_line`; ninguna
   shell lo interpreta. ConPTY admite varios procesos sucesivos en la misma consola mientras no se
   cierre, así que la pantalla y el historial se conservan.
2. **Abrir la shell y escribirle la orden.** Cada shell cita de una forma (cmd expande `%VAR%`
   incluso entre comillas; PowerShell 5.1 estropea las comillas dobles), y un prompt es texto
   libre: sería una inyección de órdenes esperando a ocurrir. La referencia lo prohíbe.
3. **Abrir el agente y pegarle el texto cuando esté listo.** No hay forma fiable de saber que está
   listo. Lo primero que muestra en una carpeta nueva es «¿confías en esta carpeta?», y el Intro del
   encargo contestaría que sí.
4. **Cerrar la pestaña al terminar el agente.** Se perdería lo que dejó escrito, incluida la orden
   para retomar la conversación.

## 5. Cómo se resuelve cada agente

Nunca se ejecuta un `.cmd` ni un `.ps1`: pasar texto libre a `cmd.exe` no se puede citar bien.

| Agente | Programa | Encargo |
|---|---|---|
| Claude Code | `claude.exe` del `PATH` | último argumento |
| Codex, instalación nativa | `codex.exe` del `PATH` | último argumento |
| Codex, npm o pnpm | `node.exe` con el `codex.js` al que apunta el `codex.cmd` del `PATH` | último argumento |

- Del `codex.cmd` sólo se lee la ruta del script: archivo de 64 KiB como mucho, ruta relativa a la
  carpeta del `.cmd` y que termine en `node_modules\@openai\codex\bin\codex.js`.
- La resolución ocurre en el hilo que busca los agentes, no al pulsar.
- **Argumentos de permisos** (`claude` 2.1.358 y `codex` 0.180.0):

  | Modo | Claude Code | Codex |
  |---|---|---|
  | Ask before changes | `--permission-mode manual` | `--sandbox read-only --ask-for-approval on-request` |
  | Agent settings | ninguno | ninguno |
  | Full access | `--permission-mode bypassPermissions` | `--dangerously-bypass-approvals-and-sandbox` |

- **Un encargo no puede hacerse pasar por una opción ni por una orden.** «update» o «--yolo» como
  único argumento cambiarían lo que hace el CLI. Si empieza por `-` o es una sola palabra se le
  antepone un espacio, que ningún analizador de argumentos toma por opción ni por subcomando. No
  se usa `--`: la biblioteca de Claude Code busca subcomandos también detrás.

## 6. Sesión con relevo

- `SessionSpec` gana `then`: el programa que toma la consola cuando el primero termina.
- `dolf-conpty` gana `Pty::relaunch`, que lanza otro proceso en la misma pseudoconsola.
- El hilo de control hace el relevo sólo si la sesión no se está cerrando. Si la shell no arranca,
  la sesión termina como siempre.
- Antes del relevo se apagan los modos que el primero dejó puestos (pegado entre corchetes, ratón,
  foco, teclas de aplicación, título). La pantalla alternativa no: la consola también sigue en ella.
- Un Ctrl+C repetido al salir del agente puede matar la shell que arranca: si ocurre en los
  primeros 10 s, se lanza otra vez.
- El PID de la sesión pasa a ser el del proceso vivo, porque de él cuelga la detección de agentes.
- El hilo que espera al proceso es el mismo para los dos: ningún hilo más.
- La detección de agentes mira también el propio proceso de la sesión, no sólo sus descendientes.

## 7. Seguridad (S28)

- El encargo sólo viaja como argumento de un `.exe`, tras Intro o clic del usuario. No se registra,
  no se guarda y su `Debug` está redactado. Es visible para otros procesos del mismo usuario
  mientras el agente corre, como cualquier línea de órdenes.
- Tope de 4000 caracteres (el del campo), lejos de los 32 767 de `CreateProcessW`.
- «Full access» nunca es el valor inicial, no se guarda en `state.toml` y no lo activa ninguna tecla.
- La carpeta pasa las mismas comprobaciones que Open terminal (S22).

## 8. Pruebas

- `dolf-conpty` y `dolf-session`: el relevo con `cmd.exe`, el historial de los dos, cerrar durante
  el relevo y una segunda orden que no existe.
- Los argumentos de cada agente y modo, los encargos que parecen opciones o subcomandos, comillas,
  `%PATH%`, saltos de línea y barras finales, comprobados con lo que recibe de verdad un proceso.
- La lectura de los `.cmd` de npm y de pnpm, y los que hay que rechazar.
- End-to-end con un agente simulado (como D73), nunca con los de verdad: no se gasta cuota.
