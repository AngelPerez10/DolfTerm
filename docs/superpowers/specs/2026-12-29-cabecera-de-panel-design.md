# Cabecera de cada panel: diseño

Fecha: 2026-12-29 · Estado: aprobado por el usuario el 2026-12-29 · Base:
[`ARCHITECTURE.md`](../../architecture/ARCHITECTURE.md) §4.14 y §4.18, y la spec de la Fase 3 §6.3,
§6.7 y E12.

## 1. Intención

Dividir, maximizar, mover y cerrar un panel con el ratón, sin saberse los atajos, y ver de un
vistazo qué corre en cada panel y en cuál se escribe. Hoy la barra de proyecto es una sola y sólo
habla del panel con foco, y dividir sólo se puede con el teclado.

La referencia del usuario es la cabecera de herdr. De tres maquetas eligió la B («El panel activo
manda») con los iconos de la A (de contorno, sin rellenar la mitad nueva).

## 2. Qué se ve

- **Cada panel tiene su cabecera**, de 32 DIP con su línea inferior. Sustituye a la barra de
  proyecto: los paneles de arriba no pierden filas y los demás pierden unas dos.
- **A la izquierda**, por este orden:
  1. logo y nombre de lo que corre: el agente («Claude Code») o la shell («powershell»);
  2. logo del lenguaje y carpeta;
  3. rama;
  4. `±archivos +añadidas −eliminadas`.
- **A la derecha**, cuatro botones de contorno: dividir a la derecha, dividir abajo, maximizar y
  cerrar.
- **Panel con foco:** fondo `TAB_ACTIVE`, nombre en `TEXT` y botones siempre visibles.
- **Los demás:** fondo `SURFACE_1`, nombre en `SESSION_META` y botones sólo con el ratón sobre su
  cabecera.
- **Asa:** con el ratón sobre la parte libre de la cabecera, el logo de la izquierda se cambia por
  seis puntos.
- Nada se anima: los cambios son inmediatos.

**Si falta ancho**, los botones conservan su tamaño y se quita, por este orden: los cambios, el logo
del lenguaje, la rama, la carpeta y el nombre. La carpeta sale entera si cabe todo; si no, sólo su
último nombre.

**Con un solo panel** la cabecera sólo tiene los dos botones de dividir: mover y maximizar no harían
nada, y la pestaña ya tiene su `×`.

## 3. Qué hace

- **Dividir:** divide ese panel, tenga o no el foco. El panel nuevo toma el foco, como hoy. Si no
  cabe (20 × 5 celdas, ahora sin contar la cabecera) o ya hay 8 paneles, el botón sale apagado y su
  *tooltip* dice por qué: «No room» o «8 panes at most».
- **Maximizar** (`Alt+Shift+Enter`, nuevo): el panel ocupa la pestaña entera y toma el foco. Su
  cabecera deja sólo restaurar y cerrar.
  - Los demás siguen corriendo con el tamaño que tenían: sus aplicaciones no se redibujan ni al
    ocultarse ni al volver.
  - Dividir con el teclado, `Alt+flechas` o ir a otro panel desde la barra lateral restaura antes.
  - No se recuerda al cerrar la app.
- **Cerrar:** cierra ese panel. El foco sólo cambia si lo tenía él.
- **Mover:** se arrastra desde la parte libre de la cabecera. Empieza al alejarse 4 DIP; antes es
  un clic, que sólo enfoca.
  - Sobre el cuarto exterior de otro panel, se pone a ese lado y lo parte por la mitad.
  - Sobre su centro, los dos se intercambian.
  - Un recuadro azul (`ACCENT`) marca dónde quedará. Donde no cabe no hay recuadro, y soltar ahí no
    hace nada.
  - Esc, perder el foco de la ventana o cambiar de pestaña lo cancela.
  - Ninguna sesión se reinicia: sólo cambian de sitio y de tamaño.
- **Doble clic:** tras dividir o cerrar, los botones ya no están donde estaban. El segundo clic, sin
  mover el ratón, no pulsa lo que haya llegado bajo el puntero.
- ***Tooltips*:** «Split right», «Split down», «Maximize» o «Restore», y «Close pane». El atajo sólo
  sale en el panel con foco, que es sobre el que actúa.

## 4. No objetivos

- Mover paneles entre pestañas o ventanas, o con el teclado.
- Renombrar paneles, guardar su disposición o maximizar con doble clic.
- Ocultar las cabeceras desde la configuración.
- Volver a poner bajo el panel nada parecido a la franja de límites (D118).

## 5. Enfoques

1. **Cabecera por panel, con los botones en el que tiene el foco (elegido por el usuario).** Deja
   sitio a carpeta y rama y señala dónde se escribe. A cambio, el asa no se ve hasta pasar el ratón.
2. **Todo visible en todos los paneles**, como herdr. Se descubre antes, pero en un panel angosto no
   caben ni la carpeta ni la rama, y con 8 paneles hay 32 botones.
3. **Un menú por panel.** Es lo más limpio y enseña los atajos, pero dividir cuesta dos clics.

## 6. Cómo encaja

- **Reparto:** el rectángulo de cada hoja del árbol se parte en cabecera y contenido en un solo
  sitio. `Pane::rect` pasa a ser el contenido, así que rejilla, selección, búsqueda, IME y
  accesibilidad siguen igual. Los mínimos de dividir, de arrastrar separadores y de mover usan esa
  misma partición. `ChromeLayout` pierde `project_bar`.
- **`dolf-ui`:** un módulo `pane_header` (medidas, dibujo, qué hay bajo el ratón, nombres y
  accesibilidad), que sustituye a `project_bar`. `PaneTree` gana intercambiar dos hojas y llevar una
  al lado de otra. Todo es puro y se prueba sin ventana.
- **`dolf-app`:** las acciones de la cabecera, el panel maximizado en `TerminalTab` y el arrastre de
  un panel, hermano del de separadores y en su propio archivo.
- **Ratón:** las cabeceras van en `ChromeRegions.over_text`, que ya da la flecha en vez del cursor de
  texto. Una pulsación en la cabecera nunca llega a la aplicación del panel. Vale la regla S20: sólo
  con la ventana enfocada.
- **Lecturas del proyecto:** hoy sólo se lee el del panel con foco. Pasan a leerse los de los paneles
  visibles, de uno en uno y con el enfocado primero, con las mismas pausas y límites (S29). Dos
  paneles en la misma carpeta comparten la lectura.
- **Privacidad:** carpeta, rama y título se dibujan y nunca se registran (S17, D24).
- **Accesibilidad:** cada botón se publica con su nombre y se puede accionar. Los que están ocultos
  por falta de foco también.

## 6 bis. Mover las pestañas (añadido el mismo día, a petición del usuario)

- Se arrastra una pestaña por la barra de título. A los 4 DIP deja de ser un clic: pasa delante, sigue
  al ratón y las demás le hacen sitio en cuanto cubre más de medio hueco.
- No sale de la zona de las pestañas ni de la ventana. Con una sola pestaña no hay nada que mover.
- Esc, perder el foco o que otra pestaña pase al frente la devuelve a donde estaba. La barra lateral sigue el mismo orden.
- No objetivos: sacar una pestaña a otra ventana y moverla con el teclado.

## 7. Entregas

1. **Cabecera, botones y maximizar.** Ya es útil por sí sola.
2. **Mover arrastrando.** Es la parte con más casos límite.
3. **Mover las pestañas.**

## 8. Cómo se comprueba

- Pruebas puras: qué cabe a cada ancho, qué hay bajo el ratón, intercambiar y mover en el árbol
  (también con 8 paneles y en el mínimo), y el turno de las lecturas.
- Pruebas de extremo a extremo: dividir, maximizar, restaurar y cerrar desde la cabecera; que un
  panel oculto no reciba un cambio de tamaño; que una shell que termina durante un arrastre o con
  otro panel maximizado no deje nada colgado.
- Contraste de los textos de la cabecera sobre sus dos fondos (≥ 4,5).
- A ojo, al 100 % y al 125 %, con 1, 3 y 8 paneles.
- `cargo xtask ci` en verde y los presupuestos de `cargo xtask bench` sin cambios.

## 9. Documentación

Enmiendas E17 y E18 en la spec de la Fase 3, D120, D121, §4.11, §4.14, §4.20 y §4.22 en la
arquitectura, y la tabla de atajos y la captura de paneles del README.
