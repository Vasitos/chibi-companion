# Guía de Funcionalidades — Chibi Companion

Esta guía reúne todas las funciones de **Chibi Companion** y explica cómo aprovecharlas en el día a día.

---

## 1. Detección inteligente de actividad

El monitor de actividad (`src/music.rs`) observa de forma **100% pasiva** qué estás haciendo para adaptar la pose y las reacciones del personaje sin interrumpir tu flujo de trabajo:

- **Modo Gamer 🎮**: detecta juegos conocidos y sesiones en pantalla completa Direct3D para equipar audífonos y control (`gaming`). No inyecta DLLs, no lee memoria de procesos y es completamente seguro con sistemas anti-cheat.
- **Música 🎧**: detecta reproductores dedicados (YouTube Music / `ytm-rs`, Spotify, Apple Music, Tidal, Deezer, etc.) y pestañas musicales en navegador para ponerse audífonos (`music` / `music_hype`) siguiendo el pulso del audio sin distraerte con burbujas innecesarias (`music_silent = true`).
- **Series, videos y estados 🍿**: cuando detecta plataformas de video, anime, series en el navegador o estados de WhatsApp, evita activar el modo música y se sienta a ver contigo comiendo palomitas (`popcorn`).
- **Chats 👀**: al detectar apps de mensajería como WhatsApp, Discord o Telegram, se asoma curiosa espiando la ventana (`peek`). Si haces clic sobre ella mientras espía, se sobresalta con una reacción especial (`surprised`).
- **Trabajo y estudio 📖**: al detectar editores de código, IDEs, PDFs o documentos de estudio, alterna entre poses de concentración (`study`) y curiosidad (`curious`).

> **Diagnóstico rápido en CLI:** puedes comprobar qué está detectando el monitor ejecutando `ChibiCompanion --test-music`, que genera un reporte `music_test_result.txt` junto al ejecutable.

---

## 2. Modo Estudio, Reloj y No Molestar automático

Accesible desde el menú clic derecho → **`📚 Estudio y reloj`**:

- **Pomodoro + No Molestar automático 🍅🔕**:
  - Incluye presets listos para usar (`15/3`, `25/5`, `50/10`) y el diálogo **`⚙ Personalizar tiempos...`** para definir tus propios bloques de enfoque y descanso.
  - Al iniciar un bloque de enfoque, activa automáticamente el **Modo No Molestar** del sistema (`src/dnd.rs`) **sin requerir permisos de administrador**.
  - Al pasar a descanso, pausar, detener o cerrar la aplicación, restaura exactamente tu configuración previa de notificaciones.
- **Temporizador ⏳**: cuenta regresiva con presets (`5`, `10`, `15`, `30 min`) o entrada manual (`minutos` o `MM:SS`), con aviso sonoro y celebración animada al finalizar.
- **Cronómetro ⏱**: contador progresivo con dial de manecilla animada a 60 FPS para medir sesiones abiertas.

**Atajos en Modo Estudio / Reloj:**
- **Clic izquierdo**: pausa o reanuda el temporizador activo.
- **Doble clic izquierdo**: cambia rápidamente entre **Pomodoro → Temporizador → Cronómetro**.

---

## 3. Paletas de color y temas visuales 🎨

Desde el menú clic derecho → **`Tema y paleta de color`** puedes alternar al instante entre **6 temas** definidos en `src/theme.rs`. El tema elegido se aplica de manera uniforme a menús contextuales, diálogos nativos con esquinas redondeadas, burbujas de diálogo y HUD:

| Tema (`ThemeId`) | Nombre en la app | Estilo |
| --- | --- | --- |
| `dark` | **Oscuro (Midnight)** | Fondo nocturno profundo con acento rosa neón (predeterminado) |
| `light` | **Claro (Porcelana)** | Superficie luminosa porcelana con acento frambuesa |
| `sakura` | **Sakura (Rosa pastel)** | Tonos florales suaves con acento cerezo |
| `lavender` | **Lavanda (Cyber Violet)** | Violeta oscuro con acento lavanda brillante |
| `matcha` | **Menta (Matcha)** | Verde bosque oscuro con acento menta |
| `ocean` | **Océano (Azul profundo)** | Azul abisal con acento cian |

---

## 4. Calendario universal (`.ics`) y fechas importantes 📅

El monitor de calendario (`src/calendar.rs`) te recuerda tus eventos próximos directamente mediante la burbuja de tu chibi:

- **Asistente guiado**: configuración paso a paso para **Google Calendar**, **Outlook**, **iCloud**, **Nextcloud** y **Proton Calendar** (admite enlaces `https://` y `webcal://`).
- **Calendarios locales**: selector nativo para cargar archivos `.ics` locales sin conexión a internet.
- **Fechas importantes manuales**: agrega cumpleaños, exámenes o entregas directamente desde el diálogo.
- **Privacidad y eficiencia**: funciona en modo **100% solo lectura**, incluye protección **anti-SSRF** para URLs remotas y permanece en espera sobre `Condvar` con ~0% de CPU en reposo.

---

## 5. Chibi Link — Conexión entre PCs y mensajes privados 🌐🔐

**Chibi Link** (`src/chibi_link.rs`) permite conectar dos o más computadores para compartir estados generales (por ejemplo, si tu compañero está estudiando, escuchando música o jugando) y enviar mensajes privados entre chibis:

- **Sin cuentas y sin abrir puertos**: se enlaza mediante un código de sala aleatorio de **160 bits**.
- **Cifrado de extremo a extremo (E2EE)**: todos los mensajes y eventos se cifran localmente con **`ChaCha20-Poly1305`** e incluyen protección **anti-replay**.
- **Privacidad por diseño**: únicamente transmite estados generales (nunca títulos de ventanas, archivos ni capturas) y genera **0 tráfico de red** cuando está desconectado.
- **Transparencia**: incluye un popup explicativo de seguridad integrado en el diálogo de configuración.

---

## 6. Física elástica, interacciones y gestos

- **Clic izquierdo**: saludo alegre con partículas (o pausa/reanuda en Modo Estudio).
- **Doble clic izquierdo**: bailecito con notas musicales (o cambia de modo en Modo Estudio).
- **Acariciar la cabeza (headpat)**: pasa el cursor repetidamente por la parte superior del personaje para activar corazones y pose tímida (`shy`), o despertarlo suavemente si está durmiendo (`sleep`).
- **Arrastrar y soltar**: levanta al personaje con efecto péndulo según la velocidad del mouse (`drag`); al soltarlo en el aire, cae con gravedad (`fall`) y aterriza con rebote elástico sobre la barra de tareas.
- **Caminata autónoma y descanso**: pasea sobre la barra de tareas, parpadea de forma natural, toma té (`drinking`), come snacks (`snack`) o toma una siesta tras periodos largos de inactividad.
- **Inicio automático**: activa **`🚀 Iniciar con Windows`** (o su equivalente en macOS/Linux vía `src/startup.rs`) sin permisos de administrador.

---

## Documentación relacionada

- [Volver al README](../README.md)
- [Rendimiento y optimizaciones](./PERFORMANCE.md)
- [Creación de personajes](./CHARACTER_CREATION.md)
- [Arquitectura técnica](./ARCHITECTURE.md)
