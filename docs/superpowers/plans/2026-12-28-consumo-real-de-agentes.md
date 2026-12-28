# Consumo real de los agentes: plan

Spec: [`2026-12-28-consumo-real-de-agentes-design.md`](../specs/2026-12-28-consumo-real-de-agentes-design.md).
Cada tarea empieza por sus tests y termina con `cargo xtask ci` en verde y un commit.

1. **`dolf-platform`**: `time::utc_offset_minutes` (hora local de un instante, con horario de
   verano) y `lower_thread_priority`.
2. **`dolf-usage`, base**: fechas ISO 8601, lector de líneas acotado con filtro por cabecera,
   recorrido de carpetas sin enlaces, tabla de precios y sumas por hora.
3. **Adaptadores**: Claude Code y Codex, con *fixtures* sintéticas que copian la forma real.
   Comprobación aparte contra los registros de este equipo.
4. **Caché y `scan`**: archivos sin cambios, archivos borrados, versión de precios, corrupción.
5. **`dolf-ui`**: coste, cinco tarjetas, columna `cost`, PLAN LIMITS, estado de lectura.
6. **`dolf-app`**: hilo `dolf-usage`, refresco, `agent_usage`, aislamiento de los tests, e2e.
7. **Cierre**: medidas, README, arquitectura (D81 en adelante, S26), roadmap y auditoría.

En paralelo, en otra copia de trabajo, el hito 3.3b-2
([plan](2026-12-28-fase-3-3b-2-busqueda-y-campos-de-texto.md)).
