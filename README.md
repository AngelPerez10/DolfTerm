<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/cabecera-oscuro.svg">
  <img alt="DolfTerm" src="docs/images/cabecera-claro.svg" width="560">
</picture>

### La terminal nativa de Windows 11 para trabajar con agentes

Pestañas, paneles, el estado de tu repositorio y lo que consumen Claude Code y Codex, en una sola ventana.

<p>
  <img alt="Estado: pre-alpha" src="https://img.shields.io/badge/estado-PRE--ALPHA-f5a623?style=flat-square&labelColor=0d1117">
  <img alt="Versión 0.1.0" src="https://img.shields.io/badge/versión-0.1.0-1b6fe0?style=flat-square&labelColor=0d1117">
  <img alt="Windows 11 22H2 o posterior" src="https://img.shields.io/badge/Windows_11-22H2+-1b6fe0?style=flat-square&labelColor=0d1117">
  <img alt="Rust 1.100" src="https://img.shields.io/badge/Rust-1.100-1b6fe0?style=flat-square&labelColor=0d1117&logo=rust&logoColor=white">
  <img alt="Direct3D 11" src="https://img.shields.io/badge/Direct3D-11-1b6fe0?style=flat-square&labelColor=0d1117">
</p>

[Funciones](#funciones) &nbsp;•&nbsp; [Pantallas](#pantallas) &nbsp;•&nbsp; [Instalación](#instalación) &nbsp;•&nbsp; [Atajos](#atajos-y-ratón) &nbsp;•&nbsp; [Configuración](#configuración) &nbsp;•&nbsp; [Seguridad](#privacidad-y-seguridad) &nbsp;•&nbsp; [Rendimiento](#rendimiento) &nbsp;•&nbsp; [Desarrollo](#desarrollo)

</div>

> [!WARNING]
> **DolfTerm está en pre-alpha.** Es una versión temprana para pruebas: puede tener errores y sus funciones pueden cambiar. El instalador aún no está firmado. Consulta [qué falta](#estado-de-la-pre-alpha).

DolfTerm es una terminal escrita en Rust para quien tiene varios agentes de programación abiertos a la vez. La barra lateral dice cuál trabaja y cuál terminó, la cabecera de cada panel muestra la rama y los cambios, y Agent usage suma los tokens a partir de los registros que ya hay en tu equipo, sin usar la red.

<img src="docs/images/terminal.webp" alt="Ventana de DolfTerm: a la izquierda, tres sesiones agrupadas por carpeta, con Claude trabajando y Codex terminado; a la derecha, una terminal con la rama y los cambios en su cabecera, con el historial y las diferencias de git; abajo a la izquierda, los logos de Claude Code y Codex con un anillo que dice cuánto queda de su límite" width="100%">

<sub>Capturas de la aplicación con proyectos y datos de ejemplo.</sub>

## Funciones

### Terminal

| Función | Qué hace |
| --- | --- |
| **Shells** | Abre PowerShell 7, Windows PowerShell, `cmd`, Git Bash y tus distribuciones de WSL. |
| **Pestañas y paneles** | Hasta 32 pestañas y 8 paneles por pestaña, cada panel con su shell. Un panel nuevo se abre en la carpeta donde estás. |
| **Búsqueda** | Encuentra texto en el historial y marca todas las coincidencias. |
| **Selección y portapapeles** | Selecciona por palabra, línea o bloque y copia al soltar el botón. |
| **Pegado seguro** | Si el texto trae saltos de línea, enseña una vista previa y pide confirmación. |
| **Teclado, IME y emoji** | Teclas muertas, `AltGr`, `Alt`+numpad, composición en japonés, chino y coreano, y emoji en color. |

### Agentes y proyecto

| Función | Qué hace |
| --- | --- |
| **Barra lateral** | Agrupa las sesiones por carpeta y marca los agentes con *Working* o *Done*. |
| **New session** | Escribe qué quieres y abre Claude Code o Codex con esa petición, en la carpeta y con los permisos que elijas. |
| **Agent usage** | Tokens, coste estimado, tareas y tiempo de Claude Code y Codex, por día, modelo y agente. |
| **Límites del plan** | Cuánto te queda del límite de 5 horas y del semanal, y cuándo se renuevan. Al pasar el cursor por un agente, una tarjeta enseña cómo va la semana y si alcanza a este ritmo. |
| **Barra del proyecto** | Carpeta, rama, lenguaje y lo que cambió desde el último commit (`±3 +18 −2`). |

### Ventana

| Función | Qué hace |
| --- | --- |
| **Integración con Windows 11** | Barra de título propia con Snap Layouts, escala distinta por monitor y menú del sistema. |
| **Accesibilidad** | Botones, pestañas, campos, vistas y el texto de la terminal se exponen por UI Automation, que es lo que leen el Narrador y NVDA. |
| **Reposo** | Sin actividad no redibuja. |

## Pantallas

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/images/agent-usage.webp" alt="Vista Agent usage: arriba, los límites de los planes de Claude Code y Codex; debajo, tarjetas con tokens de entrada y salida, coste, tareas y tiempo, los tokens por día y el mapa de calor por hora">
      <br><b>Agent usage</b>
      <br><sub>Lo que consumen tus agentes en 7, 30 o 90 días, o desde el principio.</sub>
    </td>
    <td width="50%" valign="top">
      <img src="docs/images/new-session.webp" alt="Vista New session: carpeta y rama, una petición escrita para Claude y el menú de permisos abierto con Ask before changes, Agent settings y Full access">
      <br><b>New session</b>
      <br><sub>La petición, el agente y sus permisos, que se eligen cada vez.</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/images/paneles.webp" alt="Una pestaña dividida en tres paneles: diferencias de git, historial de commits y pruebas de otro proyecto en Python">
      <br><b>Paneles</b>
      <br><sub>Dos proyectos en una pestaña. La cabecera de cada panel dice dónde está y lo divide, lo mueve o lo maximiza.</sub>
    </td>
    <td width="50%" valign="top">
      <img src="docs/images/busqueda.webp" alt="Búsqueda de la palabra pedido en el historial, con la coincidencia actual en amarillo y el contador 1 of 8">
      <br><b>Búsqueda</b>
      <br><sub>La coincidencia actual resalta sobre las demás.</sub>
    </td>
  </tr>
</table>

## Instalación

Necesitas **Windows 11 22H2** o posterior (build 22621). Todavía no hay descargas publicadas, así que el instalador se crea desde el código, con [Rust](https://rustup.rs) y las herramientas de compilación de C++ de Visual Studio:

```powershell
git clone https://github.com/AngelPerez10/DolfTerm.git
cd DolfTerm
cargo xtask dist
```

El resultado es `target/dist/DolfTerm-<versión>-setup.exe`. Instala DolfTerm sólo para tu usuario, sin pedir administrador, y lo añade al menú Inicio.

- **Actualizar**: abre el instalador nuevo.
- **Quitar**: Configuración > Aplicaciones. Tu configuración y tus datos de uso se conservan.
- **Avisos de Windows**: como aún no está firmado, SmartScreen puede avisar la primera vez. Smart App Control puede bloquearlo; mientras no haya firma, DolfTerm necesita que esté desactivado.

Para probarlo sin instalar:

```powershell
cargo run --release -p dolf-app
```

## Atajos y ratón

| Acción | Atajo |
| --- | --- |
| Nueva pestaña | `Ctrl+Shift+T` o `+` |
| Cambiar de pestaña | `Ctrl+Tab` / `Ctrl+Shift+Tab` |
| Dividir el panel | Los botones de su cabecera, o `Alt+Shift+D` (automático), `Alt+Shift++` (a la derecha) y `Alt+Shift+-` (abajo) |
| Maximizar o restaurar el panel | `Alt+Shift+Intro` |
| Ir a otro panel | `Alt`+flechas |
| Cerrar el panel o la pestaña | `Ctrl+Shift+W` |
| Buscar en el historial | `Ctrl+Shift+F` |
| Copiar / pegar | `Ctrl+C` con selección / `Ctrl+V` |
| Interrumpir (`^C`) | `Ctrl+C` sin selección |

<details>
<summary><b>Todos los atajos y gestos</b></summary>

| Acción | Cómo |
| --- | --- |
| Convertir New session en terminal | Intro sin texto, u **Open terminal** |
| Abrir Agent usage | El icono de barras de la barra de título. `F5` actualiza y Esc la cierra, salvo si es la única pestaña |
| Cerrar una pestaña con el ratón | Su `×`. `Ctrl+W` sigue yendo a la shell |
| Cambiar el tamaño de los paneles | Arrastra el separador |
| Mover un panel | Arrastra su cabecera: a un borde de otro panel, se pone a ese lado; al centro, se intercambian. Esc cancela |
| Ordenar las pestañas | Arrástralas por la barra de título. Esc cancela |
| Mostrar u ocultar la barra lateral | El botón de la izquierda de la barra de título |
| Moverse por la búsqueda | Intro o `F3`, siguiente (hacia atrás en el historial); `Mayús+Intro` o `Mayús+F3`, anterior; Esc cierra |
| Filtrar la barra lateral | Clic en «Search agents», o `/` en Agent usage. Esc limpia el texto y después suelta el campo. *All* y *Working* filtran por estado |
| Editar un campo de texto | Flechas, Inicio/Fin y `Ctrl`+flechas (con `Mayús`, seleccionan); `Ctrl+A`; doble clic, palabra; `Ctrl+Retroceso`, borra la palabra; `Ctrl+C`/`X`/`V` |
| Salto de línea en la petición | `Mayús+Intro` |
| Copiar | También `Ctrl+Shift+C` y `Ctrl+Insert`. Al soltar el botón del ratón, la selección ya está copiada |
| Pegar | También `Ctrl+Shift+V` y `Shift+Insert` |
| Clic derecho | Con selección, la copia y la quita; sin selección, pega |
| Seleccionar | Arrastrar; doble clic, palabra; triple clic, línea; `Alt`+arrastrar, bloque; `Shift`+clic, amplía |
| Ratón en aplicaciones de consola | Va a la aplicación; `Shift` fuerza la selección local |
| Rueda | Desplaza el historial. Si la aplicación usa el ratón, la recibe ella; en `less` o `vim` sin ratón se envían flechas |
| Historial con teclado | `Shift+PageUp` / `Shift+PageDown`; `Ctrl+Shift+Up` / `Ctrl+Shift+Down`, una línea; `Ctrl+Shift+Home` / `Ctrl+Shift+End`, inicio y final |
| Ventana | Arrastra la zona libre de la barra; doble clic maximiza; clic derecho abre el menú del sistema |

</details>

## Configuración

El archivo es `%APPDATA%\DolfTerm\config.toml` y todo es opcional. Las rutas van entre comillas simples para no tener que escapar las barras.

```toml
starting_directory = 'C:\ruta\a\mi\carpeta'
default_shell = "Git Bash"
```

| Opción | Por defecto | Qué hace |
| --- | --- | --- |
| `starting_directory` | Carpeta del perfil | Dónde arranca la shell. Si la carpeta no existe, usa la del perfil. |
| `default_shell` | PowerShell 7 o, si no está, Windows PowerShell | La shell que se abre, por su nombre. `cargo run -p dolf-probe -- --list-shells` lista las tuyas. |
| `scrollback_lines` | `10000` | Líneas de historial por sesión, hasta 100 000. |
| `clipboard` | `"copy-only"` | Si una aplicación de consola puede copiar al portapapeles con una secuencia de la terminal (OSC 52). `"disabled"` lo impide. |
| `agent_usage` | `true` | Si Agent usage lee los registros de los agentes. |
| `shell_integration` | `true` | Si `cmd`, PowerShell y Git Bash avisan de su carpeta en cada prompt. |

<details>
<summary><b>Detalles de la integración de shell, los datos guardados y los flags</b></summary>

- **Integración de shell**: no toca tu perfil ni cambia tu prompt. En `cmd`, la salida de un `.bat` con el eco puesto lleva esos avisos aunque vaya a un archivo.
- **`%LOCALAPPDATA%\DolfTerm\state.toml`**: el último agente elegido y las carpetas recientes. Nunca contenido de la terminal.
- **`%LOCALAPPDATA%\DolfTerm\usage.json`**: las sumas de Agent usage. Recuerda también lo que el agente ya borró de sus registros.
- **`%LOCALAPPDATA%\DolfTerm\claude-quota.json`** y **`plan-pace.json`**: los últimos límites de Claude Code y cómo va el gasto de la semana. Sólo porcentajes y fechas. Si una versión de Claude Code no sabe responder, **`claude-quota.skip`** guarda cuál es, para no volver a preguntarle.
- **`--config <ruta>`** usa otro archivo de configuración y **`--log-dir <carpeta>`** escribe los logs en otra carpeta. Las dos rutas son absolutas.

</details>

## Agentes

**Lanzarlos.** New session abre Claude Code o Codex con tu petición y, al terminar, el panel sigue con tu shell. Los permisos empiezan siempre en *Ask before changes*, que pregunta lo que tu configuración del agente no permita ya. Si la carpeta ya no está o el agente no arranca, vuelves a la vista con tu texto. Gemini CLI, Copilot CLI, OpenCode y los demás se abren desde una terminal.

**Medirlos.** Agent usage se actualiza al abrirla, con `F5` y cuando un agente termina con la vista delante. Un clic en un agente filtra por él.

- **Est. cost** es lo que costarían esos tokens a precio de lista de la API, no lo que paga una suscripción. Un modelo sin precio conocido muestra «—» y el total lleva «≥».
- **Plan limits**: Codex deja escrito el porcentaje usado en sus registros. A Claude Code se lo pregunta DolfTerm con su propio `/usage`, que no gasta plan: al abrir la ventana, cuando termina un turno y al ir a verlos. Hace falta Claude Code 2.1.273 o posterior, con la sesión iniciada en un plan.

## Privacidad y seguridad

| Tema | Cómo funciona |
| --- | --- |
| **Consumo de los agentes** | Se lee de los registros locales. Los límites de Claude Code los pide el propio Claude Code con tu sesión; DolfTerm no usa la red, no ve credenciales y no guarda el texto de las conversaciones. Se apaga con `agent_usage = false`. |
| **Peticiones a un agente** | El texto va directo al programa, sin que ninguna shell lo interprete. El acceso completo hay que elegirlo cada vez. |
| **Repositorios ajenos** | DolfTerm lee el repositorio él mismo: no ejecuta `git`, ni *hooks*, ni nada que el repositorio configure, y no escribe en él. |
| **Pegado** | Con saltos de línea pide confirmación y el botón por defecto es Cancelar, salvo que la aplicación use *bracketed paste*. Más de 4 MiB se rechaza. |
| **Portapapeles** | DolfTerm sólo lo lee cuando tú pegas. Una secuencia de la terminal nunca puede pedir su contenido. |
| **Logs** | Guardan recuentos y tiempos, no el contenido de la terminal. |
| **Permisos** | Se instala y se ejecuta sin administrador. |

Las reglas completas están en la [sección 9 de la arquitectura](docs/architecture/ARCHITECTURE.md#9-seguridad-y-fiabilidad).

## Rendimiento

Un solo proceso nativo, sin navegador ni WebView. Cada sesión tiene sus propios hilos y la ventana sólo redibuja cuando algo cambia.

`cargo xtask bench` mide la compilación de release y falla si se pasa de estos límites:

| Medida | Límite |
| --- | --- |
| Primer fotograma | 200 ms |
| Latencia de una tecla (p95) | 20,7 ms |
| Memoria en reposo de `dolfterm.exe` | 60 MiB |
| Memoria por pestaña adicional | 8 MiB |
| CPU en 10 s de reposo | 10 ms |
| Fotogramas en reposo | 0 |

La lista completa está en [`benches/budgets.toml`](benches/budgets.toml).

## Desarrollo

Rust 1.100.0 con el target `x86_64-pc-windows-msvc` queda fijado en `rust-toolchain.toml`. `cargo xtask ci` necesita además [`cargo-deny`](https://github.com/EmbarkStudios/cargo-deny).

```powershell
cargo xtask ci        # formato, clippy, pruebas, dependencias, shaders e iconos
cargo xtask bench     # benchmarks contra los límites
cargo xtask dist      # instalador en target/dist

# Agent usage con datos de ejemplo (sólo en depuración)
cargo run -p dolf-app -- --dev-usage-fixture

# Shells detectadas, y una orden de prueba sin ventana
cargo run -p dolf-probe -- --list-shells
cargo run -p dolf-probe -- --shell "Command Prompt" --input "echo hola\r\nexit\r\n"
```

## Estado de la pre-alpha

La terminal, las vistas, los agentes, la cabecera de los paneles y el instalador ya funcionan. Falta:

- [ ] Firmar el ejecutable y el instalador
- [ ] Probar el instalador en un equipo limpio
- [ ] Probar con el Narrador y NVDA el texto de la terminal, que ya se expone
- [x] Auditoría de la fase 3
- [x] Compatibilidad con vim, nano, less, Python, Node y git
- [ ] Compatibilidad con htop en WSL y con ssh
- [ ] Fase 6: auditoría de seguridad y optimización

El detalle está en el [roadmap](docs/roadmap.md). Todavía no se ha elegido una licencia.

## Documentación

| Documento | Contenido |
| --- | --- |
| [Arquitectura](docs/architecture/ARCHITECTURE.md) | Módulos, decisiones, presupuestos y seguridad |
| [Roadmap](docs/roadmap.md) | Fases, hitos y lo que falta |
| [Referencia visual](docs/design/REFERENCIA-VISUAL.md) | Colores, medidas y componentes de la interfaz |
| Auditorías | [Fases 1-2](docs/audits/2026-fase-1-2.md), [3.1](docs/audits/2026-fase-3-1.md), [3.2a](docs/audits/2026-fase-3-2a.md), [3.2b](docs/audits/2026-fase-3-2b.md), [3.3a](docs/audits/2026-fase-3-3a.md), [3.3b-1](docs/audits/2026-fase-3-3b-1.md), [3.4](docs/audits/2026-fase-3-4.md), [consumo de los agentes](docs/audits/2026-consumo-de-agentes.md) y [cierre de la fase 3](docs/audits/2026-fase-3.md) |
