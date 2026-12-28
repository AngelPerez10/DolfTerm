# Auditoría: consumo real de los agentes

Fecha: 2026-12-28 · Plan: [`2026-12-28-consumo-real-de-agentes.md`](../superpowers/plans/2026-12-28-consumo-real-de-agentes.md)
· Spec: [`2026-12-28-consumo-real-de-agentes-design.md`](../superpowers/specs/2026-12-28-consumo-real-de-agentes-design.md)

## 1. Veredicto

**Cerrado en código y revisado.** Agent usage muestra lo que Claude Code y Codex dejaron escrito en
este equipo: tokens, turnos, tareas, tiempo, coste estimado a precio de lista y, con Codex, los
límites del plan. Sin red, sin credenciales y sin nada en reposo.

La revisión de errores encontró diez fallos importantes y la de seguridad cinco menores. Están
todos corregidos (§3), cada uno con una prueba que se vio fallar antes; los límites que se aceptan
están en §4.

## 2. Verificación

- `cargo xtask ci`: exit 0 sobre el código final.
- Recuento independiente: las sumas de los registros reales de este equipo se compararon con un
  programa aparte escrito para la ocasión; coincidían en tokens, turnos y modelos.
- Relectura sin cambios: 31-35 ms con 5 040 registros sintéticos (presupuesto 50 ms) y 1-2 ms con
  los reales. Leer por primera vez 113 MB reales: 203 ms.
- Memoria: abrir la vista añade 1 MiB (presupuesto 5 MiB).
- `cargo xtask bench`: ver §2.1.

### 2.1 Rendimiento de la aplicación

`cargo xtask bench` sobre el código final (con el relevo de programas en una sesión, que va en otro
commit, ya incluido): exit 0, todo en OK.

| Métrica | Valor | Presupuesto |
|---|---|---|
| `gui_first_frame_ms` | 170,19 | ≤ 200 |
| `gui_idle_private_mib` | 56,95 | ≤ 60 |
| `gui_idle_cpu_ms_10s` / presents | 0 / 0 | ≤ 10 / 0 |
| `gui_per_tab_private_mib` | 5,54 | ≤ 8 |
| `gui_key_latency_p95_ms` | 1,52 | ≤ 20,7 |
| `gui_flood_ui_latency_p95_ms` | 0,62 | ≤ 50 |
| `parse_ascii` / `parse_sgr` MB/s | 94,19 / 196,89 | ≥ 60 / 50 |
| `per_session_private_mib` | 5,24 | ≤ 6 |
| `scrollback_10k_120_mib` | 31,46 | ≤ 35 |

Una ejecución anterior dio 1 186 ms en el primer fotograma, con otra compilación en marcha. Para
descartar una regresión se midieron 48 arranques alternos de la versión previa y de la nueva: el
mínimo fue 171 ms en las dos y la mediana, 200 y 204 ms.

## 3. Hallazgos corregidos

**Revisión de errores** (independiente, todo el cambio):

| Qué fallaba | Prueba |
|---|---|
| Una tarea con imagen pegada, una *skill* o un resumen automático no contaba como tarea | `what_is_injected_before_the_answer_does_not_undo_the_task` |
| Con `CLAUDE_CONFIG_DIR` en una copia de `~\.claude`, los totales alternaban entre dos valores | `a_copied_config_folder_counts_once_and_always_the_same` |
| Si otro programa tenía abierto `usage.json`, se perdía para siempre lo que el agente ya había borrado | `a_cache_that_cannot_be_read_now_is_not_written_over`, `the_cache_of_a_newer_version_is_left_alone`, `a_damaged_cache_is_set_aside` |
| El límite del plan de un Codex antiguo salía como el de un modelo llamado «other» | `a_limit_without_a_name_is_the_plans` |
| Bifurcar un hilo de Codex devolvía un porcentaje viejo como si fuera el último | `a_fork_does_not_bring_back_old_limits` |
| Un hilo bifurcado con turnos numerados no contaba nada | `a_fork_with_numbered_turns_counts_its_own` |
| `deepseek-v3` y `deepseek-v4`, o `qwen3:8b` y `qwen3:70b`, se sumaban como un solo modelo | `model_names_are_normalised` |
| Con más de 20 000 archivos se dejaban fuera los más recientes | `the_newest_logs_are_the_ones_kept` |
| El coste se cortaba con «…» en ventanas corrientes | `no_card_ever_cuts_a_number` |
| Dos límites del mismo modelo se veían iguales porque se cortaba la ventana | `two_windows_of_one_model_are_told_apart_at_any_width` |

Al corregir el coste apareció otro: un mínimo («≥») de más de un millón se redondeaba hacia arriba
(`costs_never_look_more_exact_than_they_are`).

**Revisión de seguridad** (independiente, sin hallazgos altos ni medios):

| Qué fallaba | Prueba |
|---|---|
| Si la carpeta del agente era un enlace a un recurso de red, se seguía | `a_link_never_leads_to_the_network`, `the_folder_of_an_agent_can_be_a_link` |
| Un registro que estaba sólo en la nube se descargaba al leerlo | `what_is_only_in_the_cloud_is_not_opened` |
| El archivo temporal se podía escribir a través de un enlace puesto con su nombre | `write_atomic_never_writes_through_what_is_already_there` |
| Un `usage.json` manipulado podía cerrar la aplicación en depuración | `a_damaged_cache_cannot_break_the_numbers` |
| Un registro de varios TB no se terminaba nunca de leer | `a_log_too_long_is_left_out_and_told` |

**Limpieza previa:** la relectura preguntaba por cada archivo (309 ms con 5 040); ahora usa el
listado de la carpeta. Un registro de Codex abierto se quedaba sin leer hasta el final
(`a_rollout_still_open_is_read_to_its_end`).

## 4. Límites conocidos

- Claude Code no escribe los límites del plan en sus registros: no se muestran.
- El tiempo de trabajo de Claude Code es una estimación por intervalos con tope de 10 minutos. El
  de Codex es el que Codex apunta.
- El coste es a precio de lista de la API (páginas oficiales de Anthropic y OpenAI, 2026-12-28), no
  lo que paga una suscripción. Un modelo sin precio se dice, no se estima.
- Gemini, Copilot, OpenCode y los demás no aparecen: no hay registros suyos en este equipo con los
  que comprobar un lector.
- Una unidad de red asignada a una letra se acepta si el usuario mueve ahí la carpeta (S26).

## 5. Sin comprobar

- Un hilo de Codex bifurcado de verdad: no hay ninguno en este equipo. El arreglo sale de leer cómo
  los escribe el código fuente de Codex.
- Un enlace real a un recurso de red: crearlo pide permisos de administrador. Se prueba la decisión,
  no el enlace.
- Un archivo real de OneDrive sin descargar: se prueba con el atributo «sin conexión».
