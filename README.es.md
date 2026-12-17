# MyAIStats

Un panel de escritorio local para tu uso de herramientas de IA para programar. MyAIStats lee los
registros que Claude Code, Codex CLI, Gemini CLI, Google Antigravity, GitHub Copilot, Cline,
Roo Code, Kilo Code, OpenCode y otras herramientas ya dejan en tu ordenador. Te muestra cuántos
tokens has usado, cuánto costaría eso a precios de API, qué herramientas y modelos prefieres,
cuándo trabajas y lo cerca que estás de los límites de tu suscripción.

Totalmente local: sin cuenta, sin telemetría, no se sube nada. Funciona en Windows 10/11, macOS y
Linux.

[English](README.md) · [Русский](README.ru.md) · [Deutsch](README.de.md) · Español

![Resumen, tema oscuro](docs/screenshots/overview-dark.png)

## Funciones

- **Resumen:** hoy, semana, mes y todo el tiempo en tokens y dólares. Rentabilidad de la
  suscripción («Claude Max cuesta $100, has usado $640 a precios de API»), rachas, la sesión más
  cara, una previsión del mes y avisos de gasto inusual.
- **Tokens y coste:** entrada, salida, razonamiento, lectura y escritura de caché a lo largo del
  tiempo, coste por herramienta o modelo. El coste informado aparece junto al coste equivalente
  de API, con un panel «¿y si fuera con el modelo X?».
- **Herramientas y modelos:** tus favoritos por tokens, coste o sesiones, y cómo cambiaron tus
  preferencias mes a mes.
- **Tiempo:** un mapa de calor del año, horas activas por día, hora × día de la semana, rachas y
  una insignia de noctámbulo o madrugador.
- **Proyectos y sesiones:** gasto por repositorio (los worktrees se agrupan con su repositorio).
  Las sesiones están en una tabla virtualizada con búsqueda, cronología por petición, etiquetas
  y notas. El **enlace con git** opcional relaciona las sesiones con commits, ramas y PRs.
- **Ahorro:** dónde un modelo más barato, una mejor caché o un contexto más pequeño te habrían
  ahorrado dinero.
- **Eficiencia:** salud de las sesiones (A–F con motivos), dinero perdido en llamadas fallidas,
  rechazadas e interrumpidas, el peso de CLAUDE.md, servidores MCP y skills en cada solicitud,
  compactaciones, solicitudes de permiso con reglas sugeridas para copiar, servidores MCP y skills
  sin uso y el árbol de subagentes de cada sesión.
- **Tiempo y ritmo:** cuánto trabaja la IA mientras esperas y cuánto te espera a ti, velocidad
  de los modelos por día con los días lentos marcados y las mejores horas para empezar trabajo
  pesado.
- **Código:** el tipo de trabajo de cada sesión (función, corrección, refactorización, tests,
  documentación) según la rama, los mensajes de commit y los archivos editados, corregible a mano;
  cuánto código escrito por la IA sigue ahí a los 7, 30 y 90 días; coste por carpeta y archivo en
  un treemap; lenguajes y el stack detectado de cada proyecto.
- **Cuentas:** una cuenta personal y otra de trabajo en Claude Code, Codex o Gemini CLI se
  distinguen por sus carpetas de configuración; filtro por cuenta en todas las pantallas, nombres
  propios y límites por cuenta.
- **Modelos locales:** peticiones a Ollama y LM Studio contadas por un proxy en 127.0.0.1
  (opcional): tokens, velocidad, tiempo hasta el primer token y lo que costarían los mismos tokens
  en un modelo similar en la nube.
- **Vista en el móvil:** una página de solo lectura en el móvil dentro de la misma red, conectada
  con un código QR de un solo uso; el modo incógnito se aplica y un botón desconecta todos los
  dispositivos.
- **Límites:**
  - ventanas de 5 horas y semanales de Claude Code: a partir de los datos oficiales de la línea
    de estado (asistente de línea de estado) o de una consulta a Anthropic (activada
    por defecto); nunca estimadas;
  - límites de Codex desde sus propios registros y cuotas de Antigravity;
  - presupuestos con avisos en la bandeja y notificaciones.
- **Wrapped:** resumen mensual y anual en tarjetas, exportable como PNG, ZIP o vídeo.
- **Logros:** más de 20 insignias, calculadas de forma retroactiva.
- **Ciudad 3D** de tu año de noche: un barrio por mes, un edificio por día, calidad ajustada a tu
  dispositivo; exportable como STL para impresión 3D.
- **Informe semanal** en Markdown o HTML y una **tarjeta** SVG de estadísticas para tu README de
  GitHub.
- **Servidor MCP:** pregunta a tu herramienta de IA por tu propio uso (solo lectura). Consulta
  [docs/mcp.md](docs/mcp.md).
- **Plugins de fuentes:** añade una herramienta nueva como plugin WebAssembly en un entorno
  aislado. Consulta [docs/plugins.md](docs/plugins.md).
- **Paleta de comandos** (`Ctrl/Cmd+K`) para pantallas, ajustes, sesiones y acciones.
- **Modo incógnito** (`Ctrl+Mayús+H` o la bandeja): los nombres de proyectos, repositorios y
  equipos se convierten en «Project A» y «Machine 1» en todas partes, también en exportaciones y
  notificaciones. Pensado para compartir pantalla.
- **Temas:** oscuro, claro, neón, terminal y pastel, además de tu propio color de acento (el
  contraste se ajusta automáticamente).
- **Versión portátil** para una memoria USB. Consulta [docs/portable.md](docs/portable.md).
- Importación desde **ccusage** y **Tokscale** y exportación a ellos. Exportación a CSV y JSON,
  copia de seguridad y restauración.
- Inglés, ruso, alemán y español.

| | | |
| --- | --- | --- |
| ![Tokens](docs/screenshots/tokens.png) | ![Tiempo](docs/screenshots/time.png) | ![Sesiones](docs/screenshots/sessions.png) |
| ![Límites](docs/screenshots/limits.png) | ![Ciudad](docs/screenshots/city.png) | ![Paleta de comandos](docs/screenshots/palette.png) |

### Temas

| Oscuro | Claro | Neón | Terminal | Pastel |
| --- | --- | --- | --- | --- |
| ![Oscuro](docs/screenshots/theme-dark.png) | ![Claro](docs/screenshots/theme-light.png) | ![Neón](docs/screenshots/theme-neon.png) | ![Terminal](docs/screenshots/theme-terminal.png) | ![Pastel](docs/screenshots/theme-pastel.png) |

Todas las capturas proceden del modo demo con datos sintéticos.

## Privacidad

- **Solo local.** Por defecto, la aplicación hace tres tipos de peticiones de red, y puedes
  desactivar cada una en Ajustes:
  - una vez al día, la lista pública de precios de modelos de LiteLLM (desactivada, se usa una
    copia incluida);
  - «Consultar mis límites de Claude a Anthropic»: los límites de tu plan de Claude desde el
    endpoint de uso no oficial de Anthropic, como mucho una vez por minuto, con el inicio de
    sesión de Claude Code o de la app de Claude. Sin sesión no se envía nada; desactivada, los límites de Claude
    vienen del asistente de línea de estado;
  - «Contar mis sesiones de Claude Code en la nube»: los totales de tokens y coste de las sesiones
    de Claude Code en la nube de Anthropic (claude.ai/code, GitHub, la app de Claude), cada 10
    minutos, desde la API de sesiones no oficial con el mismo inicio de sesión y el mismo host.
    Nunca se leen títulos ni conversaciones.

  Las demás funciones de red están desactivadas hasta que las actives y aceptes un diálogo de
  consentimiento:
  - el servidor de lenguaje local de Antigravity en `127.0.0.1`;
  - el proxy de Ollama y LM Studio en `127.0.0.1` (solo números, nunca prompts);
  - la vista en el móvil en tu red local (enlace QR de un solo uso, solo dispositivos de la red);
  - «Contar mis tareas de Codex en la nube»: el número de tareas de Codex cloud, cada 30 minutos,
    desde chatgpt.com con el inicio de sesión de ChatGPT de Codex CLI (solo ids, horas y estado);
  - «Buscar versiones nuevas»: una vez al día, la API pública de versiones de GitHub. Solo
    muestra un enlace a la página de la versión; no descarga ni instala nada.
- **Solo lectura de tus herramientas.** Los archivos y bases de datos de otras herramientas se
  abren solo para lectura. Las excepciones son el asistente de línea de estado y la instalación
  de MCP, y ambas ocurren solo cuando pulsas «Instalar» después de ver el cambio. Antes se hace
  una copia de seguridad, y «Desinstalar» la restaura exactamente.
- **Ningún texto de peticiones ni respuestas.** Los analizadores guardan solo números, ids de
  modelos, marcas de tiempo, ids de sesión y rutas de proyectos, además de nombres de herramientas,
  rutas de archivos leídos o editados, y nombres y tamaños de archivos de instrucciones, servidores
  MCP y skills cargados (nunca su contenido).
- **No se guardan tokens de inicio de sesión.** La consulta de límites de Claude lee el token de
  Claude Code en el momento de la petición, lo mantiene solo en memoria y nunca lo renueva ni lo
  escribe.

## Herramientas compatibles

| Herramienta | Estado | De dónde vienen los datos |
| --- | --- | --- |
| Claude Code | estable | `~/.claude/projects/**/*.jsonl` (`CLAUDE_CONFIG_DIR`) |
| Codex CLI | estable | `~/.codex/sessions/**/rollout-*.jsonl` (`CODEX_HOME`) |
| Gemini CLI | estable | `~/.gemini/tmp/*/chats/*.json` |
| Google Antigravity | beta | `~/.gemini/antigravity*/conversations/**/*.db` |
| Sesiones de Claude Code en la nube | beta | API de sesiones de Anthropic con el inicio de sesión de Claude Code (activado por defecto) |
| Tareas de Codex en la nube | beta | número de tareas desde chatgpt.com con el inicio de sesión de Codex (opcional) |
| Ollama, LM Studio | beta | sin registros: un proxy en 127.0.0.1 (opcional) |
| Cursor | estable | exportación CSV desde cursor.com (Settings → Usage) |
| GitHub Copilot | estable | `~/.copilot/session-store.db`, exportación OTEL |
| Cline / Roo Code / Kilo Code | estable | VS Code `globalStorage/<extensión>/tasks/` |
| Cline CLI, Kilo CLI | estable | `~/.cline/data/sessions/`, `~/.local/share/kilo/kilo.db` |
| OpenCode | estable | `~/.local/share/opencode/` |
| Zed Agent, Qwen CLI, Droid, Goose, Kimi | estable | consulta [docs/data-sources.md](docs/data-sources.md) |
| Grok Build, Amp | beta | consulta [docs/data-sources.md](docs/data-sources.md) |
| Cualquier otra | | importación CSV / JSON, archivos de ccusage y Tokscale o un [plugin](docs/plugins.md) |

En Windows también se analizan las distribuciones de WSL que estén en ejecución.

## Instalación

Descarga el archivo para tu sistema desde la página de
[Releases](https://github.com/the-thomas-studios/myaistats/releases):

- **Windows:** `…-windows-x64-setup.exe` (instalador) o `…-windows-x64-portable.zip`.
  Descomprímelo donde quieras; todos los datos se quedan en `.\data`.
- **Linux:** `…-linux-x86_64.AppImage` (`chmod +x` y ejecútalo; con `--portable` los datos se
  guardan junto al archivo) o `…-linux-amd64.deb`.
- **macOS:** `…-macos.dmg`. La compilación aún no está firmada: la primera vez, haz clic derecho
  → «Abrir».

### Compilar desde el código fuente

Necesitas Rust (stable), Node.js 22, pnpm y los
[requisitos de Tauri](https://tauri.app/start/prerequisites/) para tu sistema operativo.

```bash
pnpm install
```

```bash
node scripts/build-sidecar.mjs
```

```bash
pnpm tauri build
```

Para desarrollar: `pnpm tauri dev`. Para trabajar en la interfaz en un navegador normal con datos
sintéticos, inicia primero el puente de demostración:

```bash
cargo run -p myaistats-core --example serve -- --demo
```

```bash
pnpm --dir ui dev
```

## Documentación (en inglés)

- [Fuentes de datos](docs/data-sources.md): todas las rutas y formatos
- [Precios](docs/pricing.md): lista de precios, asignación de modelos, ajustes manuales, tramos
- [Límites y avisos](docs/limits-and-alerts.md): asistente de línea de estado,
  presupuestos, previsión, anomalías
- [Código y ahorro](docs/code-and-savings.md): enlace con git, ahorro, etiquetas, búsqueda,
  comparación
- [Agentes y modelos](docs/agents-and-models.md): gasto por acción, bucles, archivos pesados,
  errores, velocidad de modelos, coste por línea, elección de plan
- [Eficiencia](docs/efficiency.md): salud de las sesiones, pérdidas, peso del contexto,
  compactaciones, permisos, servidores MCP y skills sin uso, árbol de subagentes
- [Tiempo y ritmo](docs/time-and-pace.md): tiempo de espera, velocidad por día, mejor hora de
  inicio, aviso antes del límite
- [Código y proyectos](docs/code-and-projects.md): tipo de trabajo, supervivencia del código,
  coste por carpeta, lenguajes y stack
- [Cuentas](docs/accounts.md): detección, filtro, nombres, límites por cuenta
- [Modelos locales](docs/local-models.md): el proxy de Ollama / LM Studio y el equivalente en la nube
- [Vista en el móvil](docs/phone.md): conexión, qué ve el móvil, seguridad
- [Wrapped y datos](docs/wrapped-and-data.md): resumen, logros, exportación, copias de seguridad
- [Informes y compartir](docs/reports-and-sharing.md): informe semanal, tarjeta para el README,
  ciudad 3D, ccusage/Tokscale
- [Servidor MCP](docs/mcp.md)
- [Plugins de fuentes](docs/plugins.md)
- [Modo portátil y paquetes](docs/portable.md)

## Licencia

MIT, consulta [LICENSE](LICENSE). Partes del código proceden de
[ccusage](https://github.com/ryoppippi/ccusage) y [Tokscale](https://github.com/junhoyeo/tokscale)
(ambos MIT); consulta [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
