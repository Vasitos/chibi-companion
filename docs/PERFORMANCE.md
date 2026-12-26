# Rendimiento y Optimizaciones — Chibi Companion

Chibi Companion está diseñado para acompañarte todo el día en el escritorio con un consumo mínimo de memoria RAM, CPU y energía. Este documento detalla los pilares de optimización implementados en el motor y los **resultados medidos de forma reproducible** en compilación `--release`.

---

## Memoria del proceso

En la barra lateral de Studio, **Rendimiento** muestra el consumo de Studio y del conjunto de mascotas de esta instalación. La RAM residente incluye páginas compartidas, así que el total puede contarlas más de una vez. El porcentaje de CPU se calcula a partir de la diferencia de tiempo de procesador entre dos muestras, dividida por el tiempo transcurrido y el número de procesadores lógicos disponibles. La primera lectura tarda unos dos segundos. El monitor se detiene al pausar, minimizar o salir de la sección.

Para comparar modos, selecciona uno y pulsa **Guardar configuración**. Espera unos segundos para que la mascota reciba los cambios y se complete el siguiente intervalo de medición.

Para medir en Windows consulta [la guía y el script de PowerShell](WINDOWS_RAM.md). La estimación de Studio incluye solo los píxeles de sprites en caché. El proceso también necesita superficies, fuentes, código y bibliotecas.

| Perfil a 190 px | Lado máximo en caché | Poses además de la inicial | Techo de píxeles RGBA |
| --- | ---: | ---: | ---: |
| Balanceado | 285 px | 8 | 2,79 MiB |
| Optimizado | 224 px | 4 | 0,96 MiB |
| Eco | 256 px | 4 | 1,25 MiB |
| Ultra Eco | 192 px | 3 | 0,56 MiB |

Optimizado mantiene las animaciones y los FPS de Balanceado. Eco y Ultra Eco reducen los FPS y desactivan partículas y animaciones de varios cuadros. Las poses adicionales se descartan tras 30 segundos seguidos en la pose estática de reposo.

## Resultados históricos de renderizado (`--release` con fontdue)

Todos los valores siguientes provienen del benchmark reproducible incluido en el repositorio (`cargo run --release --example render_demos` en Linux x86_64). La línea base de RAM (`54.00 MiB`) corresponde a la fórmula analítica del modelo eager previo (`54 × 512 × 512 × 4 B` por 27 poses normales + 27 volteadas), mientras que `0.33 MiB`, `2.93 MiB`, las latencias de render y los intervalos adaptativos tras `model.tick()` son valores medidos directamente en `--release`:

| Métrica | Antes / Línea base | Después (medido en `--release`) | Mejora |
| --- | --- | --- | --- |
| **RAM de sprites al inicio** (`idle` cargado) | `54.00 MiB` *(fórmula analítica: `54 × 512×512 RGBA`)* | **`0.33 MiB`** (`341,056 B`, 1 sprite) | **-99.4%** |
| **RAM de sprites tras 12 poses distintas** | `54.00 MiB` *(fórmula analítica eager)* | **`2.93 MiB`** (`3,069,504 B`, `idle` + 8 LRU) | **-94.6%** |
| **Latencia de render** (`347×323 RGBA`, burbuja + HUD) | `740.2 µs/frame` (pasada fría, mediana de 20) | **`645.0 µs/frame`** (caché de glyphs, prom. 400) | **1.15× más rápido** |
| **Redibujos en reposo / estudio / calma** | `60 FPS` (`16 ms`) | **`~20 FPS`** (`50 ms` tras `tick()`) | **-66.7% redibujos** |
| **Redibujos en siesta (`Sleep` con `Zzz`)** | `60 FPS` (`16 ms`) | **`~15 FPS`** (`66 ms` tras `tick()`) | **-75.0% redibujos** |
| **Redibujos cuando está oculta** | `60 FPS` (`16 ms`) | **`0 FPS`** (tick lógico `250 ms` / 4 Hz) | **-100% redibujos** |
| **Despertares de hilos en segundo plano** | Bucles `thread::sleep(120–400 ms)` | `Condvar::wait_timeout_while` | **0 wakeups intermedios, cierre < 200 ms** |

---

## Los 4 pilares de optimización

### 1. Caché LRU bajo demanda y escalado adaptativo (`src/character.rs`)

Anteriormente, al cargar un personaje completo se precargaban en RAM hasta **54 pixmaps** de `512×512` (27 normales + 27 volteados horizontalmente) junto con una copia a resolución completa para el ícono de bandeja (~54 MiB por personaje).

Ahora `LoadedCharacter` implementa:
- **Carga diferida (lazy)**: al cargar un pack solo se descubren las rutas en disco (`sprite_paths`) y se decodifica únicamente `SpriteKey::Idle`.
- **Caché LRU acotada**. Conserva la pose inicial y tantas poses recientes como permita el perfil. Elimina primero la menos usada.
- **Resolución adaptable**. El lado máximo es el menor entre `((display_size * 3) / 2).clamp(256, 512)` y el límite del perfil. El primer sprite ya se carga al tamaño efectivo.
- **Icono de bandeja en Windows**. Se reutiliza la imagen oficial de la aplicación a 64 × 64 px.

### 2. Volteo por `Transform` y caché de glifos `ab_glyph` (`src/renderer.rs`)

- **Cero duplicación de sprites volteados**: se eliminó `flip_horizontal` y el mapa de sprites invertidos. El volteo cuando el personaje camina o mira a la izquierda se aplica directamente en la matriz afín de `tiny-skia` (`flip_sign = -1.0` dentro de `post_scale`).
- **Texto bajo demanda**. Los renderizadores comparten la fuente. Cada uno conserva hasta 256 glifos tras dibujar. El respaldo japonés se carga cuando se necesita.
- **Ventanas**. El chibi remoto reserva su superficie y su renderizador mientras se muestra. La mascota conserva la bandeja al cerrar Studio, lo que permite liberar la interfaz gráfica y volver a abrirla.

### 3. Cadencia de FPS adaptativa y omisión de frames en blanco (`src/state.rs`, `src/window.rs`, `src/window_unix.rs`)

No todos los estados necesitan 60 fotogramas por segundo. `CompanionModel::recommended_frame_interval_ms()` ajusta dinámicamente el intervalo entre ticks:

| Nivel de actividad | Estados / condiciones | Intervalo | Frecuencia | Ahorro de redibujos |
| --- | --- | --- | --- | --- |
| **Alta fluidez** | `Music`, `Gaming`, `IntroWave`, `OutroWave`, `Walk`, `Run`, `Drag`, `Fall`, `Jump`, `Dance`, gestos expresivos (`Wave`, `Happy`, `Wink`, `Shy`, `Pout`, `Angry`, `Surprised`, `Cry`), squash/slide sin asentar, partículas activas (fuera de `Zzz` en siesta), burbuja desvaneciéndose o Cronómetro en marcha | `16 ms` | ~60 FPS | Línea base |
| **Calma / actividad tranquila** | `Idle`, `SittingIdle`, `Relax`, `Drinking`, `Snack`, `Watching`, `Peeking`, `Studying` (asentados y sin partículas, conservando su balanceo suave) | `50 ms` | ~20 FPS | **-66.7%** |
| **Siesta** | `Sleep` (visible y asentado, incluyendo su respiración suave y partículas `Zzz`) | `66 ms` | ~15 FPS | **-75.0%** |
| **Oculta** | `is_visually_hidden()` (`visual_opacity <= 0.002` y fuera de `IntroWave`) | `250 ms` | 4 Hz lógico / **0 FPS** render | **-100%** |

Además:
- En `CompanionModel::tick()`, el delta de tiempo se separa en `clock_dt = dt.clamp(0.0, 1.0)` (para relojes Pomodoro, Temporizador, Cronómetro y duraciones de estado, garantizando precisión exacta incluso a `66 ms` o `250 ms`) y `phys_dt = dt.clamp(0.0, 0.05)` (para integración estable de resortes y gravedad).
- En **Windows** (`src/window.rs`), `sync_timer()` solo reprograma `SetTimer` cuando cambia `current_timer_ms` y despierta de inmediato a `16 ms` ante interacciones del usuario (clics, arrastre, menú o cierre).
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
  Cold glyph pass (median of 20)     :    740.2 us/frame  (glyph_cache_len = 28)
  Cached glyph pass (avg of 400)     :    645.0 us/frame  (glyph_cache_len = 28, 1.15x faster)

[3] Adaptive Frame Pacing (real ticked CompanionModel::recommended_frame_interval_ms)
  Active / Music / Gaming / VFX      :  16 ms (~60 FPS, baseline)
  Calm Idle / Studying (ticked)      :  50 ms / 50 ms (~20 FPS, -66.7% redraws vs 60 FPS)
  Calm Sleep (ticked + Zzz)          :  66 ms (~15 FPS, -75.0% redraws vs 60 FPS)
  Visually hidden (opacity <= 0.002) : 250 ms (poll 4 Hz, rendered=false -> 0 FPS / -100% redraws)
```

Consulta el código fuente del benchmark en [`examples/render_demos.rs`](../examples/render_demos.rs).

---

## Documentación relacionada

- [Arquitectura técnica](./ARCHITECTURE.md)
- [Guía de funcionalidades](./FEATURES.md)
- [Creación de personajes](./CHARACTER_CREATION.md)
