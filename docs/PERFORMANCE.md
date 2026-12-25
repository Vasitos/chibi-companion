# Rendimiento y Optimizaciones — Chibi Companion

Chibi Companion está diseñado para acompañarte todo el día en el escritorio con un consumo mínimo de memoria RAM, CPU y energía. Este documento detalla los pilares de optimización implementados en el motor y los **resultados medidos de forma reproducible** en compilación `--release`.

---

## Resumen de resultados medidos (`--release`)

Todos los valores siguientes provienen del benchmark reproducible incluido en el repositorio (`cargo run --release --example render_demos` en Linux x86_64):

| Métrica | Antes / Línea base | Después (actual) | Mejora |
| --- | --- | --- | --- |
| **RAM de sprites al inicio** (`idle` cargado) | `54.00 MiB` (`56,623,104 B`, 54 pixmaps `512×512`) | **`0.33 MiB`** (`341,056 B`, 1 sprite) | **-99.4%** |
| **RAM de sprites tras 12 poses distintas** | `54.00 MiB` (`56,623,104 B`) | **`2.93 MiB`** (`3,069,504 B`, `idle` + 8 LRU) | **-94.6%** |
| **Latencia de render** (`347×323 RGBA`, burbuja + HUD) | `828.8 µs/frame` (pasada fría, mediana de 20) | **`720.9 µs/frame`** (caché de glyphs, prom. 400) | **1.15× más rápido** |
| **Redibujos en reposo / estudio / música / gaming** | `60 FPS` (`16 ms`) | **`~20 FPS`** (`50 ms`) | **-66.7% redibujos** |
| **Redibujos en siesta (`Sleep`)** | `60 FPS` (`16 ms`) | **`~15 FPS`** (`66 ms`) | **-75.0% redibujos** |
| **Redibujos cuando está oculta** | `60 FPS` (`16 ms`) | **`0 FPS`** (tick lógico `250 ms` / 4 Hz) | **-100% redibujos** |
| **Despertares de hilos en segundo plano** | Bucles `thread::sleep(120–400 ms)` | `Condvar::wait_timeout_while` | **0 wakeups intermedios, cierre < 200 ms** |

---

## Los 4 pilares de optimización

### 1. Caché LRU bajo demanda y escalado adaptativo (`src/character.rs`)

Anteriormente, al cargar un personaje completo se precargaban en RAM hasta **54 pixmaps** de `512×512` (27 normales + 27 volteados horizontalmente) junto con una copia a resolución completa para el ícono de bandeja (~54 MiB por personaje).

Ahora `LoadedCharacter` implementa:
- **Carga diferida (lazy)**: al cargar un pack solo se descubren las rutas en disco (`sprite_paths`) y se decodifica únicamente `SpriteKey::Idle`.
- **Caché LRU acotado (`SpriteCache`)**: mantiene `Idle` siempre residente más un máximo de **8 poses recientes** (`max_entries = 8`, es decir, un techo de 9 pixmaps simultáneos). Cuando se solicita una pose nueva, se desaloja la menos usada recientemente.
- **Reescalado adaptativo al tamaño de pantalla (`target_decode_px`)**: decodifica cada sprite a `((display_size * 3) / 2).clamp(256, 512)` píxeles. Para el tamaño por defecto (`195 px`), esto equivale a `292×292` en lugar de `512×512`, reduciendo el consumo de memoria por sprite en casi un 67% manteniendo nitidez en pantallas HiDPI. Si el usuario redimensiona el personaje, la caché actualiza `target_decode_px` y redecodifica automáticamente.
- **Ícono de bandeja pre-escalado (Windows)**: `tray_rgba_64` se genera una sola vez a `64×64` (`Lanczos3`) al cargar el personaje, eliminando el buffer `idle_rgba_cache` a resolución completa.

### 2. Volteo por `Transform` y caché de glyphs `fontdue` (`src/renderer.rs`)

- **Cero duplicación de sprites volteados**: se eliminó `flip_horizontal` y el mapa de sprites invertidos. El volteo cuando el personaje camina o mira a la izquierda se aplica directamente en la matriz afín de `tiny-skia` (`flip_sign = -1.0` dentro de `post_scale`).
- **Caché acotado de rasterización de fuentes**: rasterizar texto en cada frame (burbujas de diálogo y contador Pomodoro/Cronómetro) repetía trabajo de `fontdue`. Ahora `Renderer` mantiene un `GlyphCache` (`HashMap<(char, u32), (fontdue::Metrics, Vec<u8>)>`) limitado a `MAX_GLYPH_CACHE = 256` entradas. Con 28 glyphs cacheados en escena (burbuja + HUD Pomodoro), el tiempo medio por frame baja de **`828.8 µs`** a **`720.9 µs`** (**1.15× más rápido**).

### 3. Cadencia de FPS adaptativa y omisión de frames en blanco (`src/state.rs`, `src/window.rs`, `src/window_unix.rs`)

No todos los estados necesitan 60 fotogramas por segundo. `CompanionModel::recommended_frame_interval_ms()` ajusta dinámicamente el intervalo entre ticks:

| Nivel de actividad | Estados / condiciones | Intervalo | Frecuencia | Ahorro de redibujos |
| --- | --- | --- | --- | --- |
| **Alta fluidez** | `IntroWave`, `OutroWave`, `Walk`, `Run`, `Drag`, `Fall`, `Jump`, `Dance`, gestos activos, física sin asentar, partículas activas, burbuja desvaneciéndose o Cronómetro en marcha | `16 ms` | ~60 FPS | Línea base |
| **Calma / actividad** | `Idle`, `SittingIdle`, `Relax`, `Drinking`, `Snack`, `Music`, `Watching`, `Peeking`, `Studying`, `Gaming` (asentados y sin partículas) | `50 ms` | ~20 FPS | **-66.7%** |
| **Siesta** | `Sleep` (visible y asentado) | `66 ms` | ~15 FPS | **-75.0%** |
| **Oculta** | `is_visually_hidden()` (`visual_opacity <= 0.002` y fuera de `IntroWave`) | `250 ms` | 4 Hz lógico / **0 FPS** render | **-100%** |

Además:
- En **Windows** (`src/window.rs`), `SetTimer` solo se reprograma cuando cambia `current_timer_ms`.
- En **macOS / Linux** (`src/window_unix.rs`), `ControlFlow::WaitUntil` se recalcula después de cada `model.tick()` para reaccionar de inmediato a cualquier transición de estado.
- En **ambas plataformas**, la bandera `last_frame_blank` garantiza que, una vez presentado el frame transparente al ocultarse, se omiten por completo `Renderer::render_rgba_frame` y las llamadas al compositor (`UpdateLayeredWindow` / `request_redraw` + `buffer.present()`).

### 4. Hilos en segundo plano sin wakeups inútiles (`src/music.rs`, `src/calendar.rs`, `src/chibi_link.rs`)

Anteriormente, los hilos de fondo fragmentaban sus esperas en pequeños `thread::sleep(120..400 ms)` para poder comprobar banderas de parada (`AtomicBool`), generando miles de despertares de CPU por hora sin trabajo real.

Los tres monitores fueron migrados a `Arc<(Mutex<...>, Condvar)>` con `Condvar::wait_timeout_while`:
- **`src/music.rs` (`WindowsActivityDetector`)**: duerme de corrido durante `poll_interval` y despierta al instante al invocar `stop()`.
- **`src/calendar.rs` (`CalendarMonitor`)**: espera hasta `20 s` por ciclo y despierta al instante ante `update_config()` o `stop()`. También limpia `force_refresh` al inicio de cada iteración, evitando ciclos innecesarios cuando el calendario está deshabilitado.
- **`src/chibi_link.rs` (`ChibiLinkClient`)**: el backoff de reconexión usa `wait_backoff` sobre `Condvar`, interrumpiéndose inmediatamente al reconfigurar o destruir el cliente (`Drop`).

Todas las pruebas de apagado verifican que `stop()` completa en **`< 200 ms`**.

---

## Cómo reproducir el benchmark en tu equipo

Puedes ejecutar exactamente el mismo banco de pruebas (que también regenera los GIFs de demostración desde el motor real) con:

```bash
cargo run --release --example render_demos
```

Salida de referencia obtenida en compilación `--release` (Linux):

```text
=== Chibi Companion — Reproducible --release Performance Benchmark ===

[1] Sprite RAM (Lazy LRU Cache vs Eager 54 x 512x512 RGBA Baseline)
  Eager baseline (54 x 512x512 RGBA) :     56623104 B (54.00 MiB)
  DRX Akali startup (1 sprite)       :       341056 B ( 0.33 MiB)  [-99.4%]
  DRX Akali after 12 poses (9 LRU)  :      3069504 B ( 2.93 MiB)  [-94.6%]
  Rias startup (1 sprite)            :       341056 B ( 0.33 MiB)  [-99.4%]
  Rias after 12 poses (9 LRU)       :      3069504 B ( 2.93 MiB)  [-94.6%]

[2] Render Latency (Speech Bubble + Pomodoro HUD, 347x323 RGBA)
  Cold glyph pass (median of 20)     :    828.8 us/frame  (glyph_cache_len = 28)
  Cached glyph pass (avg of 400)     :    720.9 us/frame  (glyph_cache_len = 28, 1.15x faster)

[3] Adaptive Frame Pacing (CompanionModel::recommended_frame_interval_ms)
  Active / motion (Walk, Drag, VFX)  :  16 ms (~60 FPS, baseline)
  Calm Idle / Studying / Music       :  50 ms (~20 FPS, -66.7% redraws vs 60 FPS)
  Calm Sleep                         :  66 ms (~15 FPS, -75.0% redraws vs 60 FPS)
  Visually hidden (opacity <= 0.002) : 250 ms (poll 4 Hz, rendered=false -> 0 FPS / -100% redraws)
```

Consulta el código fuente del benchmark en [`examples/render_demos.rs`](../examples/render_demos.rs).

---

## Documentación relacionada

- [Arquitectura técnica](./ARCHITECTURE.md)
- [Guía de funcionalidades](./FEATURES.md)
- [Creación de personajes](./CHARACTER_CREATION.md)
