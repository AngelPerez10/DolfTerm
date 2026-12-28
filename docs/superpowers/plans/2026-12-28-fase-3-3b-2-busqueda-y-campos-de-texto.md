# DolfTerm Fase 3, hito 3.3b-2: búsqueda, campos de texto y *tooltips*

Spec: `docs/superpowers/specs/2026-11-25-fase-3-interfaz-design.md` §6.1, §6.3, E2 y E8.
Arquitectura: `docs/architecture/ARCHITECTURE.md`. Siguen vigentes todas sus reglas (S1-S25, D24,
cero trabajo en reposo, sin entrada global en los tests).

## Qué se entrega

1. **Campo de texto (`dolf-ui::text_field`)**, lógica pura y reutilizable:
   - cursor, selección (Mayús+flechas, Inicio/Fin, `Ctrl`+flechas por palabra, `Ctrl+A`, doble
     clic), Retroceso, Supr, `Ctrl+Retroceso`;
   - copiar, cortar y pegar por el `Host`; IME (composición en el sitio, sólo entra lo
     confirmado);
   - una línea o varias (New session: `Mayús+Intro` inserta un salto), tope de caracteres, sin
     controles ni bidi;
   - se mueve por grafemas o, como mínimo, nunca parte un carácter;
   - se dibuja sobre `Canvas` con desplazamiento horizontal; el cursor no parpadea;
   - `Debug` redactado (D45).
2. **Búsqueda en el historial (`Ctrl+Shift+F`)** del panel con foco:
   - barra arriba a la derecha del panel: campo, «3 of 27», anterior, siguiente y cerrar;
   - Intro o `F3` va a la siguiente coincidencia (hacia atrás en el historial) y `Mayús+Intro` o
     `Mayús+F3` a la anterior; Esc cierra y devuelve las teclas a la shell;
   - las coincidencias visibles se resaltan, y la actual con otro color, desplazando el historial
     para enseñarla;
   - texto literal, sin distinguir mayúsculas; la búsqueda corre **fuera del hilo de UI**
     (spec §6.1) y sin retener el mutex de la sesión más de lo que tarda una porción acotada;
   - número de coincidencias y longitud del patrón acotados; con salida nueva se vuelve a buscar
     como mucho cada 250 ms y sólo con la barra abierta;
   - lo que se escribe en la barra nunca llega al PTY.
3. **Buscador de la sidebar** («Search agents», `/` cuando el foco no está en una terminal, y
   clic): filtra las filas por título, agente y carpeta; Esc lo limpia y después lo suelta.
4. **Segmentado All/Waiting/Working** de la sidebar con contadores: All y Working filtran.
   Waiting sigue deshabilitado: ninguna fuente lo da todavía.
5. **Prompt editable en New session** (termina E8). Intro sigue siendo Open terminal. El texto
   **no** se envía a nadie en este hito.
6. ***Tooltips*** de los botones del chrome (nombre y atajo) tras 500 ms de reposo del ratón, con
   el hilo `dolf-deadline` existente; ninguno pendiente en reposo.

## Seguridad

- **S27 — Texto de los campos**: nunca se registra (ni patrón, ni prompt, ni filtro; sólo
  longitudes), no se guarda en disco y no llega a ninguna sesión.
- Las acciones por clic pasan por la puerta de foco S20.

## Método

Tests primero. `cargo xtask ci` en verde antes de cada commit. Sin dependencias nuevas salvo
necesidad justificada. Al terminar: arquitectura (§4.15, D90 en adelante, S27), roadmap y README.
