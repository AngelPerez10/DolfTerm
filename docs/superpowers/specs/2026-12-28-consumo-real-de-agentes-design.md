# Consumo real de los agentes: diseño

Fecha: 2026-12-28 · Rama: `consumo-de-agentes` · Base: [`ARCHITECTURE.md`](../../architecture/ARCHITECTURE.md)
§7 y §8, spec de la Fase 3 §6.5.

## 1. Intención

La vista Agent usage existe desde el hito 3.4, pero en la app real está vacía. El usuario quiere
ver **cuánta IA consume y cuántos tokens usa** (petición del 2026-12-28), con
[yearin.ai](https://github.com/midudev/yearin.ai) como referencia. Este diseño le da datos
reales.

## 2. Qué se ve

- Los KPI, el gráfico por día, el mapa de calor, MODELS y AGENTS se llenan con los registros
  locales de **Claude Code** y **Codex CLI**.
- Una quinta tarjeta, **EST. COST**, y una columna `cost` en MODELS y AGENTS: lo que costarían
  esos tokens a precio de lista de la API. Quien paga una suscripción no paga esa cifra, así que
  la tarjeta dice «at API list prices». Un modelo sin precio conocido muestra «—» y la tarjeta
  avisa de cuántos hay; nunca se inventa un precio.
- **PLAN LIMITS**: el porcentaje del plan usado y cuándo se reinicia, si el agente lo deja
  escrito en su registro. Hoy sólo lo hace Codex. Un límite cuyo reinicio ya pasó no se muestra.
- La cabecera dice a qué hora se leyó. Se vuelve a leer al abrir o activar la pestaña, con `F5` y
  cuando un agente de DolfTerm termina un trabajo con la vista delante.
- Tres estados: leyendo, sin datos («No agent data yet») y con datos.

## 3. No objetivos

- Pedir límites o saldos **por red** o usar las credenciales de los agentes. Orca lo hace; aquí
  queda prohibido (S26).
- Texto de los prompts, nombres de proyecto o de archivo: ni se guardan ni se muestran.
- Gemini, Copilot, OpenCode y los demás. En este equipo no hay registros suyos con los que
  verificar un adaptador, y la regla del proyecto es no publicar ninguno sin comprobar.
- SQLite (ver §4).

## 4. Enfoques

1. **Lector propio en Rust con caché de agregados (elegido).** Un crate `dolf-usage` lee los
   JSONL, suma por hora y modelo, y guarda sólo esas sumas. Sin dependencias nuevas.
2. **Ejecutar yearin.ai y leer su salida.** Exige Node o Bun y ejecuta código de terceros sobre
   los registros del usuario. Va contra «nunca ejecutar nada» y contra «ligera».
3. **SQLite (`dolf-store`, previsto en §4.9 y §8).** Aporta consultas que la vista no necesita
   (lee todo de una vez) a cambio de compilar C y de más tamaño y memoria. Se descarta; si algún
   día hace falta historial consultable, se reevalúa.

## 5. Fuentes (verificadas en este equipo el 2026-12-28)

### Claude Code: `<raíz>\projects\**\*.jsonl`

Raíz: `CLAUDE_CONFIG_DIR` si es una ruta absoluta con letra de unidad y, además, `~\.claude`.

- Una respuesta ocupa **varias líneas** con el mismo `message.id` y `requestId`, cada una con su
  `usage`. Se cuenta una vez, con el valor mayor de cada contador.
- `input_tokens` **no** incluye la caché. La entrada de la vista es
  `input + cache_creation + cache_read`.
- `<synthetic>` no es un modelo y no se cuenta.
- Los subagentes (`isSidechain` o carpeta `subagents`) suman tokens y coste, pero no tareas ni
  tiempo: correrían dos veces en paralelo con la conversación principal.

### Codex CLI: `<raíz>\sessions\**` y `<raíz>\archived_sessions\**`, `rollout-*.jsonl`

Raíz: `CODEX_HOME` con la misma regla o, si no, `~\.codex`.

- `token_usage_record` trae el consumo de cada respuesta; su suma coincide con el total del
  propio Codex (comprobado). Las versiones antiguas sólo tienen
  `token_count`: se usa `last_token_usage` cuando el total cambia, y nunca las dos fuentes.
- `input_tokens` **sí** incluye la caché.
- Un hilo bifurcado (`forked_from_id`) empieza con una copia del historial del padre, que no se
  cuenta (los identificadores son UUIDv7: lo propio empieza en el primer turno posterior al hilo).
- `rate_limits` da el porcentaje usado, la ventana y el reinicio.

### Definiciones

| Métrica | Claude Code | Codex |
|---|---|---|
| Tarea | mensaje del usuario al que siguió al menos una respuesta | `task_started` con al menos una respuesta |
| Turno | respuesta del modelo | respuesta del modelo |
| Tiempo | suma de los intervalos entre el mensaje y las respuestas, cada uno con tope de 10 min | `duration_ms` del fin de tarea |

El tiempo de Claude es una **estimación**: el registro no lo da.

## 6. Coste

- Tabla de precios en el código, con versión, fecha y fuente (páginas oficiales de Anthropic y
  OpenAI, 2026-12-28).
- Se calcula **por respuesta**, no sobre los totales: hay precios por tamaño de la petición
  (Haiku 5.5 a partir de 100 000 tokens, GPT a partir de 272 000), modo rápido (×2) e
  inferencia en EE. UU. (×1,1).
- Se busca el identificador exacto, sin fecha ni sufijo de contexto. No se deduce por familia.
- Si cambia la versión de la tabla, los archivos que siguen en disco se vuelven a leer.

## 7. Caché

`%LOCALAPPDATA%\DolfTerm\usage.json`, escrito con `write_atomic`.

- Por archivo: tamaño, fecha, sumas por (día, hora, modelo) y el último límite. La clave es un
  hash del nombre, porque la ruta de Claude contiene la del proyecto.
- Un archivo sin cambios no se vuelve a abrir.
- Claude Code borra sus registros a los 30 días: las sumas de un archivo desaparecido **se
  conservan**, así que DolfTerm recuerda más que el propio agente.
- Si está corrupta, es de otra versión o pasa de 32 MiB, se ignora y se rehace.

## 8. Seguridad y rendimiento

- **S26 — Lectura de registros de agentes.** Sólo lectura, sólo local, nunca red, nunca las
  credenciales (`.credentials.json`, `auth.json` no se abren). Sólo raíces con letra de unidad;
  por debajo de la carpeta del agente no se sigue ningún enlace; profundidad máxima 6; los 20 000
  registros más recientes; líneas de más de 8 MiB se saltan. Los límites exactos y los que quedan
  están en S26 de la arquitectura. El identificador del modelo es texto ajeno: sólo ASCII visible y 64 caracteres. Los logs
  llevan recuentos, bytes y milisegundos.
- `agent_usage = false` en `config.toml` apaga la lectura.
- Con `--metrics-dir` y en los tests nunca se leen los registros del usuario.
- Un hilo `dolf-usage` de prioridad baja, sólo a petición, que termina al acabar. Nada en reposo.
  Un pánico del lector deja la vista como estaba.
- Presupuesto: releer sin cambios ≤ 50 ms; memoria adicional tras leer ≤ 5 MiB. Medido: 31-35 ms
  con 5 040 registros y +1 MiB.
