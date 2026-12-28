# DolfTerm

Terminal nativo de alto rendimiento para **Windows 11** (22H2+), escrito en Rust, pensado para
trabajar con agentes de programación (Claude Code, Codex CLI, Gemini CLI, Copilot CLI, OpenCode)
y con analítica de uso local.

> Estado: **Fases 1-2 completadas** (base técnica y núcleo del terminal) y **hitos 3.2a, 3.2b,
> 3.3a, 3.3b, 3.4 y 3.5 de la Fase 3 completados**, además del **consumo real de los agentes**:
> ventana con barra de título propia, pestañas, paneles divididos, barra del proyecto con la rama y
> los cambios, sidebar con las sesiones y los agentes instalados, vistas New session y Agent usage,
> búsqueda en el historial, selección con ratón, portapapeles, scrollback, ratón para TUIs, teclado
> completo, IME y emoji en color. Ver el [roadmap](docs/roadmap.md).

## Requisitos

- Windows 11 22H2 o posterior (build ≥ 22621)
- Rust 1.100.0 con target `x86_64-pc-windows-msvc` (fijado en `rust-toolchain.toml`)
- [`cargo-deny`](https://github.com/EmbarkStudios/cargo-deny) para `cargo xtask ci`

## Ejecutar

```powershell
cargo run --release -p dolf-app     # compila y abre DolfTerm (binario dolfterm)
```

- **Configuración**: `%APPDATA%\DolfTerm\config.toml`. Ejemplo con carpeta de arranque (usa
  una cadena literal de TOML, con comillas simples, para no escapar las barras):

  ```toml
  starting_directory = 'C:\ruta\a\mi\carpeta'
  ```

  Si no se define, o la carpeta no existe, el shell arranca en la carpeta del perfil.
- **Integración de shell**: `cmd`, PowerShell y Git Bash avisan a DolfTerm de su carpeta en cada
  prompt, sin tocar tu perfil ni tu prompt. Un panel nuevo se abre donde está la shell. En `cmd`,
  la salida de un `.bat` con el eco puesto lleva esos avisos aunque vaya a un archivo.
  `shell_integration = false` en `config.toml` lo apaga.
- **Flags**: `--config <ruta>` usa otro archivo de configuración y `--log-dir <carpeta>` escribe
  los logs en otra carpeta (ambas rutas absolutas).
- **Smart App Control**: Windows 11 puede bloquear binarios sin firmar compilados localmente
  (SAC). Los binarios de release se firmarán en la Fase 6; mientras tanto hay que tener SAC
  desactivado para ejecutar DolfTerm.

## Instalar

`cargo xtask dist` crea `target/dist/DolfTerm-<versión>-setup.exe`. Al abrirlo instala DolfTerm para
tu usuario, sin administrador, con su acceso en el menú Inicio. Para actualizar, abre el instalador
nuevo; para quitarlo, Configuración > Aplicaciones (tu configuración y tus datos de uso se quedan).
Aún no está firmado: Windows SmartScreen puede avisar la primera vez.

## Atajos y ratón

| Acción | Cómo |
|---|---|
| Nueva pestaña | `Ctrl+Shift+T` o el botón `+` (hasta 32): abre New session; Intro o Open terminal la convierte en terminal |
| Agent usage | El icono de barras de la barra de título; Esc la cierra (salvo si es la única pestaña) |
| Cerrar pestaña | `Ctrl+Shift+W` o su `×` (`Ctrl+W` sigue yendo a la shell) |
| Cambiar de pestaña | `Ctrl+Tab` / `Ctrl+Shift+Tab`, o clic en la pestaña |
| Sidebar | Botón de la izquierda de la barra: la muestra u oculta |
| Buscar en el historial | `Ctrl+Shift+F`; Intro o `F3` va a la siguiente coincidencia (hacia atrás), `Mayús+Intro` o `Mayús+F3` a la anterior; Esc cierra la barra |
| Filtrar la sidebar | Clic en «Search agents», o `/` en Agent usage; Esc limpia el texto y después suelta el campo. All y Working filtran por estado |
| Editar un campo de texto | Flechas, Inicio/Fin y `Ctrl`+flechas (con `Mayús`, seleccionan); `Ctrl+A`; doble clic = palabra; `Ctrl+Retroceso` borra la palabra; `Ctrl+C`/`X`/`V` |
| Copiar | `Ctrl+C` **con** selección; `Ctrl+Shift+C`; `Ctrl+Insert` |
| Interrumpir (`^C`) | `Ctrl+C` **sin** selección |
| Pegar | `Ctrl+V`; `Ctrl+Shift+V`; `Shift+Insert` |
| Clic derecho | Con selección, la copia y la quita; sin selección, pega |
| Copiar al seleccionar | Activado: al soltar el botón la selección ya está en el portapapeles |
| Seleccionar | Arrastrar; doble clic = palabra; triple clic = línea; `Alt`+arrastrar = bloque |
| Ampliar selección | `Shift`+clic |
| Aplicación con ratón (TUI) | El ratón va a la aplicación; `Shift` fuerza la selección local |
| Rueda | Desplaza el historial; con el ratón activado por la aplicación se le reporta a ella; en pantalla alternativa sin ratón (`less`, `vim`) se envían flechas |
| Historial con teclado | `Shift+PageUp` / `Shift+PageDown`; `Ctrl+Shift+Up` / `Ctrl+Shift+Down` (una línea); `Ctrl+Shift+Home` / `Ctrl+Shift+End` (inicio / final) |

**Ventana, pestañas y sidebar** (hito 3.3a):

- **Barra de título propia** con los botones de minimizar, maximizar y cerrar; al pasar sobre
  maximizar aparecen los Snap Layouts de Windows 11. Se arrastra por la zona libre, el doble clic
  maximiza y el clic derecho abre el menú del sistema.
- **Pestañas**: cada una es una sesión con su shell; el título es el que fija la aplicación y se
  recorta con «…». Se cierran con su `×` o con `Ctrl+Shift+W`.
- **Sidebar**: lista las sesiones abiertas agrupadas por carpeta, con su título y su tiempo, y al
  pie los logos de los agentes cuyo CLI está en el `PATH` (no se ejecuta nada para detectarlos).
  «Search agents» la filtra por título, agente o carpeta, y All y Working por estado. Waiting,
  actividad, el globo y la carpeta se dibujan pero aún no hacen nada.
- **Barra del proyecto**, sobre la terminal: la carpeta donde está la shell y, si es un repositorio,
  su rama, cuántos archivos y líneas cambiaron desde el último commit (`±3 +42 −7`) y el logo del
  lenguaje. Se actualiza al terminar cada orden, cuando un agente acaba su turno y al volver a la
  ventana. DolfTerm lee el repositorio él mismo: no ejecuta `git` ni nada de lo que el repositorio
  configure.
- ***Tooltips***: con el ratón medio segundo quieto sobre un botón aparece su nombre y su atajo.
- **Lectores de pantalla**: los botones, las pestañas, la sidebar, los campos y las vistas se
  exponen por UI Automation, que es lo que leen el Narrador y NVDA. De cada panel se dice el título y
  la carpeta, aún no el texto.
- **Icono** de DolfTerm en la ventana, la barra de tareas y el `.exe`.

**Vistas New session y Agent usage** (hito 3.4):

- **New session** (`+`, `Ctrl+Shift+T` o New session en la sidebar): la carpeta (el botón abre
  el selector de carpetas de Windows), la rama git leída de `.git/HEAD`, **Open terminal** para
  abrir la shell en esa carpeta, el prompt (`Mayús+Intro` inserta un salto) y el selector con los
  agentes detectados. Esc cierra el menú o la vista (salvo si es la única pestaña).
- **Lanzar un agente**: escribe qué quieres e Intro abre **Claude Code** o **Codex** con esa
  petición en la carpeta elegida; al terminar, el panel sigue con tu shell. Sin texto, Intro abre
  la terminal. Los permisos se eligen cada vez y empiezan en *Ask before changes*: pregunta lo que tu
  configuración del agente no permita ya. El texto va directo al agente, sin pasar por ninguna
  shell. Si la carpeta ya no está o el agente no arranca, vuelves a la vista con tu texto. Los demás
  agentes se abren desde una terminal.
- El último agente elegido y las carpetas recientes se guardan en
  `%LOCALAPPDATA%\DolfTerm\state.toml` (validado al leer; nunca contenido del terminal).
- **Agent usage** (icono de barras): lo que consumen **Claude Code** y **Codex** en este equipo.
  Tokens de entrada y salida, tareas, tiempo, tokens por día, mapa de calor, modelos y agentes,
  con rango de 7, 30 o 90 días o todo; un clic en un agente filtra por él.
  - Sale de los registros que esos agentes ya guardan en tu carpeta de usuario. DolfTerm sólo los
    lee: no usa la red, no abre credenciales y no guarda el texto de las conversaciones.
  - **Est. cost** es lo que costarían esos tokens a precio de lista de la API, no lo que paga una
    suscripción. Un modelo sin precio conocido muestra «—» y el total lleva «≥».
  - **Plan limits** sólo aparece con Codex, que deja escrito el porcentaje usado. Claude Code no
    lo escribe en sus registros.
  - Se actualiza al abrir la pestaña, con `F5` y cuando un agente termina con la vista delante.
  - Las sumas se guardan en `%LOCALAPPDATA%\DolfTerm\usage.json`. `agent_usage = false` en
    `config.toml` apaga la lectura. Ese archivo recuerda también lo que el agente ya borró.
  - En una compilación de depuración, `cargo run -p dolf-app -- --dev-usage-fixture` la llena con
    datos de ejemplo.

**Teclado, IME y emoji** (hito 3.2b):

- **Teclado completo**: cuando la aplicación de consola lo pide (`win32-input-mode`, como hacen
  PowerShell y cmd bajo ConPTY), DolfTerm envía cada pulsación con todos sus datos: teclas
  muertas (´+e), `AltGr` (@), Alt+numpad (Alt+0233), teclado numérico y `Ctrl+C` que interrumpe.
- **IME**: la composición (japonés, chino, coreano) se ve en el cursor y la ventana de
  candidatos aparece a su lado. Sólo se envía el texto confirmado; Esc cancela sin enviar nada.
- **Emoji en color**: se dibujan desde un atlas de color que sólo existe mientras haya emoji en
  pantalla, así que sin ellos no cuesta memoria. Las familias sin un glifo usan el respaldo de
  fuentes del sistema.

**Pegado seguro**: un texto con saltos de línea (incluido uno final) pide confirmación, con una
vista previa de hasta 5 líneas, salvo que la aplicación haya activado *bracketed paste*. El botón
por defecto es Cancelar. Un pegado de más de 4 MiB se rechaza con un aviso.

## Comandos

```powershell
cargo xtask ci          # longitud de archivos, fmt, clippy (pedantic), tests, cargo-deny, shaders e iconos
cargo xtask bench       # benchmarks contra los presupuestos de benches/budgets.toml
cargo xtask dist        # crea el instalador en target/dist
cargo run -p dolf-probe -- --list-shells
cargo run -p dolf-probe -- --shell "Command Prompt" --input "echo hola\r\nexit\r\n"
```

## Documentación

- [Arquitectura](docs/architecture/ARCHITECTURE.md): módulos, decisiones, presupuestos y seguridad
- [Roadmap](docs/roadmap.md)
- [Referencia visual](docs/design/REFERENCIA-VISUAL.md)
- [Auditoría de las Fases 1-2](docs/audits/2026-fase-1-2.md)
- Auditorías: [3.3a](docs/audits/2026-fase-3-3a.md), [3.4](docs/audits/2026-fase-3-4.md),
  [3.3b-1](docs/audits/2026-fase-3-3b-1.md) y [consumo de los agentes](docs/audits/2026-consumo-de-agentes.md)
