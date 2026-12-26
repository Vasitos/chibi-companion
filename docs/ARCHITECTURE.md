# Arquitectura Técnica — Chibi Companion

Este documento describe la arquitectura interna de **Chibi Companion**, su organización de módulos en Rust, el flujo de datos entre el estado, el renderizador y los backends de ventana por sistema operativo, y los hilos de monitoreo en segundo plano.

---

## Visión general

Chibi Companion sigue una arquitectura **nativa, modular y sin frameworks pesados** (sin Electron, sin WebView y sin runtimes externos). La lógica central se expone como biblioteca (`src/lib.rs`) para permitir pruebas unitarias, benchmarks reproducibles y generación de demos directamente sobre el motor real, mientras que `src/main.rs` ensambla el binario `ChibiCompanion` con los módulos específicos de plataforma y comandos CLI.

Hay un solo ejecutable y dos tipos de proceso: sin argumentos (o con `--studio`) abre **Chibi Studio** (`src/studio/`, egui + OpenGL) con la bandeja, y este lanza el chibi en otro proceso con `--companion`. Así el chibi nunca inicializa OpenGL. `src/process.rs` detecta y reemplaza al chibi en ejecución mediante un archivo bloqueado por proceso (`.chibi-companion.<pid>.lock`).

```text
                        ┌──────────────────────────────────────────┐
                        │               src/main.rs                │
                        │  CLI (--prepare-sprites, --test-music)   │
                        │  + inicialización HiDPI + window::run_app│
                        └────────────────────┬─────────────────────┘
                                             │
                 ┌───────────────────────────┴───────────────────────────┐
                 │                                                       │
     [Windows: src/window.rs]                             [macOS / Linux: src/window_unix.rs]
     Win32 UpdateLayeredWindow                            winit 0.30 + softbuffer 0.4
     + Bandeja + themed_menu.rs + dialogs.rs              + Ventana transparente sin bordes
                 │                                                       │
                 └───────────────────────────┬───────────────────────────┘
                                             │ tick(dt) / eventos / render
                                             ▼
┌────────────────────────────────────────────────────────────────────────────────────────┐
│                              Núcleo multiplataforma (src/lib.rs)                       │
│                                                                                        │
│  ┌──────────────────────┐    ┌──────────────────────┐    ┌──────────────────────────┐  │
│  │  CompanionModel      │───▶│  Renderer            │◀───│  LoadedCharacter         │  │
│  │  (src/state.rs)      │    │  (src/renderer.rs)   │    │  (src/character.rs)      │  │
│  │  • Máquina de estados│    │  • tiny-skia RGBA    │    │  • Manifiesto TOML       │  │
│  │  • Física elástica   │    │  • Flip por Transform│    │  • Caché LRU lazy (1+8)  │  │
│  │  • Pomodoro/Reloj    │    │  • fontdue + caché   │    │  • Fallback semántico    │  │
│  │  • Partículas        │    │    de glyphs (≤256)  │    │  • Escalado adaptativo   │  │
│  │  • FPS adaptativo    │    │  • Temas (theme.rs)  │    └──────────────────────────┘  │
│  └──────────▲───────────┘    └──────────────────────┘                                  │
│             │ señales asíncronas (sin bloquear el hilo UI)                             │
│  ┌──────────┴───────────────────────────────────────────────────────────────────────┐  │
│  │                       Hilos en segundo plano (Condvar)                           │  │
│  │  • music.rs       (WindowsActivityDetector: música, juegos, estudio, chats)      │  │
│  │  • calendar.rs    (CalendarMonitor: feeds .ics remotos/locales + fechas)         │  │
│  │  • chibi_link.rs  (ChibiLinkClient: canal E2EE ChaCha20-Poly1305 entre PCs)      │  │
│  └──────────────────────────────────────────────────────────────────────────────────┘  │
└────────────────────────────────────────────────────────────────────────────────────────┘
```

---

## Mapa de módulos

### Biblioteca central (`src/lib.rs`)

| Módulo | Responsabilidad principal |
| --- | --- |
| `src/state.rs` | `CompanionModel`, `CompanionState` (27 estados/gestos; `SpriteKey` define 28 claves incluyendo `Climb`), física elástica (gravedad, rebote, péndulo al arrastrar, squash & stretch), sistema de partículas, Modo Estudio (Pomodoro / Temporizador / Cronómetro) y cálculo de cadencia adaptativa (`recommended_frame_interval_ms`, `is_visually_hidden`). |
| `src/character.rs` | Descubrimiento dinámico de packs en `characters/`, lectura de `character.toml`, resolución de fallbacks semánticos (`resolve_key`), caché LRU bajo demanda (`SpriteCache`: `Idle` fijo + hasta 8 poses recientes) y reescalado adaptativo según el tamaño en pantalla (`target_decode_px`). |
| `src/renderer.rs` | Pipeline de renderizado 2D en CPU sobre `tiny-skia` (`Pixmap` RGBA premultiplicado) + tipografía `fontdue` con caché acotado de glyphs (`MAX_GLYPH_CACHE = 256`). Expone `render_rgba_frame`, compartido por Windows, macOS/Linux y `examples/render_demos.rs`. |
| `src/theme.rs` | Definición unificada de las 6 paletas de color (`ThemeId`: `Dark`, `Light`, `Sakura`, `Lavender`, `Matcha`, `Ocean`) y `ThemePalette` para menús, diálogos, burbujas y HUD. |
| `src/config.rs` | Serialización y persistencia de `settings.json` en la ruta de configuración estándar de cada sistema operativo. |
| `src/music.rs` | `WindowsActivityDetector`: detección pasiva de audio, reproductores de música, videojuegos (seguro con anti-cheats), streaming/video, chats y apps de estudio. |
| `src/calendar.rs` | `CalendarMonitor`: descarga y parseo de calendarios `.ics` (solo lectura, con validación anti-SSRF) y recordatorios de fechas locales. |
| `src/chibi_link.rs` | `ChibiLinkClient`: sincronización de estados generales y mensajes privados cifrados extremo a extremo con `ChaCha20-Poly1305` y protección anti-replay. |
| `src/http_client.rs` | Cliente HTTPS unificado: `WinHTTP` nativo en Windows y `ureq` + `rustls` en macOS y Linux. |

### Módulos del binario (`src/main.rs`)

| Módulo | Plataforma | Responsabilidad principal |
| --- | --- | --- |
| `src/window.rs` | Windows | Ventana layered de 32 bits (`UpdateLayeredWindow`), ícono en la bandeja del sistema (`tray_rgba_64`), bucle `WM_TIMER` con intervalo dinámico (`SetTimer`) y omisión de frames en blanco. |
| `src/window_unix.rs` | macOS / Linux | Bucle de eventos `winit 0.30` con `ControlFlow::WaitUntil` adaptativo y presentación en memoria con `softbuffer 0.4`. |
| `src/themed_menu.rs` | Windows | Menú contextual owner-drawn estilizado con la paleta activa de `theme.rs`. |
| `src/dialogs.rs` | Windows | Diálogos nativos con esquinas redondeadas (Pomodoro personalizado, asistente de Calendario `.ics`, configuración y seguridad de Chibi Link). |
| `src/dnd.rs` | Multiplataforma | Activación y restauración automática del Modo No Molestar del sistema sin requerir permisos de administrador. |
| `src/sprite_prep.rs` | Multiplataforma | Herramienta CLI `--prepare-sprites` para eliminar fondo blanco, recortar, centrar y normalizar PNGs a `512×512`. |
| `src/startup.rs` | Multiplataforma | Registro de inicio automático con el sistema (`HKCU\...\Run` en Windows, `LaunchAgent` en macOS, XDG `.desktop` en Linux). |

---

## Máquina de estados (`CompanionModel`)

`CompanionModel` en `src/state.rs` concentra toda la simulación de forma determinista y desacoplada del sistema de ventanas:

1. **Estados autónomos y reactivos (`CompanionState`)**: cubre desde saludo inicial (`IntroWave`) y despedida (`OutroWave`), hasta reposo (`Idle`, `SittingIdle`, `Relax`), locomoción (`Walk`, `Run`), emociones (`Happy`, `Jump`, `Wink`, `Shy`, `Pout`, `Angry`, `Surprised`, `Cry`, `Dance`), descanso (`Sleep`, `Drinking`, `Snack`), interacción física (`Drag`, `Fall`) y actividades detectadas (`Music`, `Watching`, `Studying`, `Peeking`, `Gaming`).
2. **Física elástica**:
   - **Squash & stretch**: amortiguación de resortes en escala X/Y al hacer clic, aterrizar o saltar.
   - **Péndulo al arrastrar**: calcula inclinación angular (`tilt`) a partir de la velocidad horizontal del cursor.
   - **Gravedad y rebote**: al soltar al personaje por encima de la barra de tareas, cae con aceleración gravitatoria y rebota con compresión elástica.
3. **Sistema de partículas y burbujas**: emite corazones, notas musicales, chispas y `Zzz` con vida útil independiente, además de burbujas de diálogo con desvanecimiento suave (`bubble_timer`).
4. **Cadencia adaptativa**: `recommended_frame_interval_ms()` evalúa el estado actual, partículas activas, física en movimiento, temporizadores y opacidad visual para decidir si el bucle debe ejecutarse a **60 FPS** (`16 ms`), **20 FPS** (`50 ms`), **15 FPS** (`66 ms`) o **4 Hz** (`250 ms` cuando está oculta).

---

## Pipeline de renderizado (`Renderer`)

Cada frame visible pasa por `Renderer::render_rgba_frame(&mut self, model, character)` en `src/renderer.rs`:

1. **Comprobación de visibilidad**: si la opacidad visual es `<= 0.002`, evita renderizar contenido y permite al backend omitir redibujos redundantes (`last_frame_blank`).
2. **Obtención lazy del sprite**: solicita el sprite resuelto mediante `character.with_sprite(key, model.settings.size, |src| ...)`. Si el sprite no está en la caché LRU, se decodifica al tamaño óptimo `target_decode_px(display_size)` y se inserta desalojando el menos usado recientemente si se supera el límite de 8 entradas adicionales a `Idle`.
3. **Transformación afín en una sola pasada**: aplica escala, squash & stretch, rotación por péndulo y **volteo horizontal por `Transform`** (`flip_sign = -1.0`), eliminando la necesidad de duplicar pixmaps volteados en RAM.
4. **Overlays y HUD**: dibuja sombras suaves, partículas vectoriales, burbuja de diálogo con la paleta activa (`ThemePalette`) y el HUD de Modo Estudio (anillo de progreso Pomodoro, cuenta regresiva o dial de cronómetro).
5. **Tipografía con caché de glyphs**: rasteriza caracteres con `fontdue` reutilizando un caché acotado (`MAX_GLYPH_CACHE = 256`) indexado por `(char, tamaño_px_cuantizado)`.
6. **Presentación por plataforma**:
   - **Windows (`src/window.rs`)**: convierte RGBA premultiplicado a BGRA premultiplicado y actualiza la ventana layered con `UpdateLayeredWindow`.
   - **macOS / Linux (`src/window_unix.rs`)**: empaqueta cada píxel en `u32` (`0xAARRGGBB`) y lo presenta en el buffer de `softbuffer`.

---

## Hilos en segundo plano

Los monitores de actividad, calendario y red corren en hilos dedicados para mantener la interfaz fluida incluso cuando hay operaciones de red o consultas al sistema operativo:

- **Sincronización sin busy-wait**: `music.rs`, `calendar.rs` y `chibi_link.rs` utilizan `Arc<(Mutex<...>, Condvar)>` con `Condvar::wait_timeout_while`. Esto garantiza **0 despertares intermedios** durante la espera y un **cierre instantáneo (`< 200 ms`)** cuando el usuario cambia la configuración o cierra la aplicación.
- **Aislamiento de fallos**: los errores de red, parseo `.ics` o locks envenenados degradan de forma silenciosa sin interrumpir el hilo principal de renderizado.

---

## Documentación relacionada

- [Rendimiento y optimizaciones](./PERFORMANCE.md) — detalle técnico y benchmarks reproducibles de RAM, CPU y latencia.
- [Guía de funcionalidades](./FEATURES.md) — uso detallado de detección de actividad, Modo Estudio, temas, Calendario `.ics` y Chibi Link.
- [Creación de personajes](./CHARACTER_CREATION.md) — guía práctica para diseñar y empaquetar nuevos chibis.
- [Estándar de sprites](../SPRITE_STANDARD.md) — tabla de los 28 estados estándar y su cadena de fallbacks.
