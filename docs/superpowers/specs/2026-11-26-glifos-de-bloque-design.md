# Glifos de bloque y de recuadro dibujados a mano

Fecha: 2026-11-26 · Tamaño: cambio pequeño · Antes del hito 3.3b

## Por qué

Claude Code dibuja su mascota en la cabecera con caracteres de bloque (`▐▛███▜▌`,
`▝▜█████▛▘`, `▘▘ ▝▝`). El marco de la caja donde se escribe lo dibuja con líneas de recuadro
(`╭─╮ │ ╰─╯`).

En DolfTerm esos caracteres salen de la fuente, igual que una letra. La fuente no los diseña
para llenar la celda de borde a borde, así que quedan rayas entre filas y bloques que no llegan
a la esquina, y la mascota no se ve bien. El usuario quiere que se vea como en Windows Terminal.

## Objetivo

Los caracteres de bloque y de recuadro llenan su celda con la forma exacta. Celdas vecinas
encajan sin huecos ni solapes, a cualquier escala de DPI y tamaño de fuente.

## Alcance

- **Bloques** (U+2580–U+259F, los 32):
  - mitades y octavos (`▀ ▄ ▌ ▐ ▁…▇ ▏…▉ ▔ ▕`);
  - bloque entero `█`;
  - sombreados `░ ▒ ▓`, como cobertura parcial uniforme del 25 %, 50 % y 75 %;
  - cuadrantes `▖ ▗ ▘ ▙ ▚ ▛ ▜ ▝ ▞ ▟`.
- **Recuadro** (U+2500–U+257F):
  - líneas finas y gruesas, con sus cruces y empalmes;
  - líneas dobles;
  - discontinuas;
  - esquinas redondeadas `╭ ╮ ╯ ╰`;
  - diagonales `╱ ╲ ╳`;
  - medias líneas `╴ ╵ ╶ ╷` y sus variantes.

## Fuera de alcance

- Símbolos Powerline y Nerd Fonts.
- Braille y Legacy Computing (U+1FB00…).
- Una mascota propia de DolfTerm.
- Detectar qué programa corre en la pestaña (eso es la fase 4).

## Anti-objetivos

- **Coste:**
  - nada de coste en reposo;
  - nada de memoria apreciable: son como mucho ~160 baldosas del atlas que ya existe;
  - nada de regresión en el primer *frame* ni en la latencia de tecla.
- **Comportamiento:**
  - no cambiar cómo se ve ningún otro carácter;
  - no tocar el interlineado ni la fuente.

## Enfoques considerados

1. **Rasterizar estos caracteres a mano al meterlos en el atlas de glifos — elegido por el
   usuario.**
   - Cada baldosa del atlas mide exactamente una celda, así que una forma que llena la baldosa
     encaja con la vecina.
   - Es lo que hacen Windows Terminal, kitty y WezTerm.
   - Toca sólo la rasterización del atlas, no el shader ni el formato de las celdas.
2. **Cambiar de fuente o de interlineado.** Descartado: depende de la fuente y cambia todo el
   texto.
3. **Dibujarlos como rectángulos en el shader de la GPU.** Descartado: es igual de exacto, pero
   toca el shader y el registro de cada celda. Más trabajo para el mismo resultado.

## Decisiones

- Los caracteres del alcance no se piden nunca a la fuente:
  - el clasificador de color no los manda al atlas de color;
  - negrita y cursiva se dibujan igual;
  - el color sigue siendo el del primer plano de la celda, como cualquier glifo.
- Las formas rectas (bloques, cuadrantes, líneas rectas) se alinean a píxeles enteros de la
  celda, sin antialias, para que el borde de una celda coincida con el de la siguiente.
- Las curvas y diagonales (esquinas redondeadas, `╱ ╲ ╳`) llevan antialias y empiezan y acaban
  en el centro exacto del borde de la celda, para empalmar con la línea vecina.
- El grosor de línea depende del tamaño de celda en píxeles:
  - fina: al menos 1 px;
  - gruesa: aproximadamente el doble de la fina;
  - doble: dos finas con un hueco.

  El grosor exacto lo decide quien lo construya, y queda anotado.

## Pruebas que lo demuestran

- **Píxel a píxel**, sobre la cobertura que sale del rasterizador:
  - `█` cubre el 100 % de la celda;
  - `▀` cubre exactamente la mitad superior (con altura de celda impar, el reparto queda
    documentado y `▀`+`▄` cubren la celda sin solaparse);
  - `▌`/`▐` y los cuadrantes, igual en horizontal;
  - `─` y `│` tocan los bordes izquierdo/derecho y superior/inferior, centradas;
  - una esquina `╭` empalma con `─` a su derecha y con `│` debajo.
- **Golden WARP** de un bloque de texto con la mascota de Claude Code y una caja
  `╭──╮ │ │ ╰──╯`, a dos tamaños de fuente o escalas: sin huecos entre filas ni columnas.
- **Rendimiento:** `cargo xtask bench` con los presupuestos en verde; la memoria en reposo no
  sube.
- **Comprobación visual:** captura de DolfTerm mostrando esos caracteres, sin ejecutar Claude
  (por ejemplo, con `type` de un archivo de texto de prueba en un test e2e).

## Para quien lo construya

- Dónde se enchufa la rasterización: hoy los glifos pendientes del atlas se rasterizan en
  `dolf-render` (`atlas.rs`, `grid.rs::glyph_slot`).
- Cómo se organiza la tabla de formas.
- El grosor exacto.
- El reparto de píxeles con dimensiones impares, documentado.
