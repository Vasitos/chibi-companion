# Chibi Companion ✨ (Cross-Platform Rust Desktop Companion)

Una compañera de escritorio ligera y nativa para **Windows y Linux (Ubuntu, Fedora y Arch Linux)** *(compilable también en macOS)*, escrita **100% en Rust** con **Chibi Studio**, soporte para **personajes personalizados (`.chibipack`)**, transparencia real de 32 bits, animaciones fluidas con FPS adaptativo y detección inteligente de música, juegos y actividad.

🌐 **Página web oficial y descargas directas:** **[vasitos.github.io/chibi-companion](https://vasitos.github.io/chibi-companion/)** *(ES / EN / 日本語)*

[![Website](https://img.shields.io/badge/web-vasitos.github.io%2Fchibi--companion-ff6b9d)](https://vasitos.github.io/chibi-companion/)
[![Platforms](https://img.shields.io/badge/platform-Windows%20%7C%20Linux-blue)](#inicio-rápido-e-instalación)
[![Rust](https://img.shields.io/badge/built%20with-Rust-orange)](#compilar-desde-código-fuente)
[![License: MIT](https://img.shields.io/badge/license-MIT-green)](LICENSE)

---

## En acción (renderizado directo del motor)

| DRX Akali (Elite) — Showcase | Física elástica e interacciones | Modo Estudio y paletas de color |
| :---: | :---: | :---: |
| ![DRX Akali Elite Showcase](assets/demos/drx-akali-showcase.gif) | ![Física e interacciones](assets/demos/interactions-physics.gif) | ![Modo Estudio y temas](assets/demos/study-and-themes.gif) |
| Saludo, parpadeo, alegría, guiño, carrera ninja, pausa de té y siesta | Caminata, arrastre con péndulo, caída con rebote elástico y headpat | Pomodoro, Cronómetro y temas Midnight, Sakura y Océano |

---

## 4 personajes incluidos

Todos los packs se pueden cambiar en caliente desde el menú clic derecho sin reiniciar la app:

| ID | Personaje | Sprites | Descripción |
| --- | --- | :---: | --- |
| `rias` | **Rias** | **27 expresivos** | Cobertura casi completa del estándar: timidez, puchero, enfado, té, galletas, carrera, caída, música, estudio, espía y modo gamer |
| `reizon` | **Reizon** | **9** | Lobo chibi gris plateado con mechón morado, rayas azules y espíritu gamer |
| `mochi-cat` | **Mochi Cat** | **15** | Gatito chibi suave con sudadera oscura, audífonos, palomitas y cuaderno de estudio |
| `sunny-star` | **Sunny Star** | **15** | Estrellita chibi alegre con audífonos, palomitas y cuaderno de estudio |

**DRX Akali (Elite)**, Kiku y Endercito se instalan gratis desde **Extensiones** en Chibi Studio.

---

## Chibi Studio

Al abrir `ChibiCompanion` aparecen tu chibi y Chibi Studio, la ventana para gestionar tus personajes. Si la cierras, vuelve desde la bandeja o con clic derecho en el chibi (**Abrir Chibi Studio**).

| Comando | Qué abre |
| --- | --- |
| `ChibiCompanion` o `--studio` | Chibi Studio, la bandeja y tu chibi |
| `ChibiCompanion archivo.chibipack` | Lo mismo, e importa ese personaje |
| `ChibiCompanion --companion` | Solo el chibi, sin interfaz gráfica adicional (es lo que usa el inicio automático) |

Con `--character <id>` eliges el personaje activo en cualquiera de ellos.

- **Galería**: **Activar** pone al personaje en pantalla al momento, en lugar del que hubiera. También edita, importa y exporta.
- **Editor**: vista previa animada, datos, frases, imágenes por pose y animaciones de varios cuadros (`[animations]`).
- **Creador**: convierte una carpeta de dibujos (`idle.png`, `wave.png`, `dance_1.png`…) en un personaje, con limpieza opcional de fondos blancos.
- **Rendimiento** muestra cada dos segundos la RAM residente y la CPU de la mascota, Studio y el total. Compara los seis modos, ajusta los límites y pulsa **Guardar configuración**.
- **Ajustes** incluye los idiomas, las seis paletas de color, el ritmo de acciones, los sonidos y las actualizaciones.
- **Bandeja del sistema**. Al cerrar Studio se libera la memoria de su ventana. La mascota conserva la bandeja en escritorios compatibles y permite reabrir Studio desde su menú. Usa **Salir completamente** para cerrar ambos.

### Compartir personajes (`.chibipack`)
Un `.chibipack` es un ZIP con `pack_meta.json`, `character.toml`, `sprites/` y, opcionalmente, `icon.png` (máximo 192 entradas y 64 MiB). Al importarlo se comprueban las rutas, las imágenes y la firma SHA-256. Nunca reemplaza un personaje existente: si el id ya está en uso, se instala con otro número.

### Perfiles de rendimiento

| Perfil | FPS activo / reposo / siesta | Sprites | Caché | Partículas y animaciones | Actividad |
| --- | :---: | :---: | :---: | :---: | :---: |
| **Eco** | 30 / 12 / 8 | 256 px | 4 | No | 3 s |
| **Balanceado** *(por defecto)* | 60 / 20 / 15 | 512 px | 8 | Sí | 1,2 s |
| **Fluido** | 60 / 30 / 15 | 512 px | 12 | Sí | 0,8 s |

### Actualizaciones
La app consulta GitHub Releases al iniciar y cada 6 horas (configurable o desactivable). Avisa el chibi si está en pantalla; si no, una notificación del sistema. De fábrica, la nueva versión se descarga y verifica en segundo plano y se usa la próxima vez que abras la app; puedes desactivarlo en **Ajustes → Actualizaciones**. **Actualizar ahora** descarga la versión, verifica su SHA-256 con `SHA256SUMS.txt`, reemplaza el ejecutable y reinicia la app, sin tocar personajes ni ajustes. Las instalaciones con `.deb`, `.rpm` o `pacman` se actualizan con el gestor de paquetes.

Los personajes de Extensiones se revisan en ese mismo momento y se actualizan solos, salvo los que editaste; se apaga en el mismo sitio. En **Extensiones → Otra versión** puedes volver a una versión anterior: el personaje se queda ahí hasta que pulses **Actualizar**.

---

## Optimización de recursos (benchmarks reales `--release`)

En Rendimiento, **Optimizado** mantiene las animaciones con sprites de hasta 224 px. **Ultra Eco** limita los sprites a 192 px y conserva hasta tres poses además de la de reposo. Puede perder nitidez con personajes grandes. Consulta [cómo medir la RAM en Windows](docs/WINDOWS_RAM.md).

Chibi Companion está construido directamente sobre Win32 `UpdateLayeredWindow` / `winit` + `softbuffer`, `tiny-skia` y `ab_glyph` — sin Electron ni runtimes externos. Valores medidos con `cargo run --release --example render_demos` frente a la línea base analítica eager (`54 × 512×512 RGBA = 54.00 MiB`; ver metodología completa en [`docs/PERFORMANCE.md`](docs/PERFORMANCE.md)):

| Optimización | Antes / Línea base | Después (medido en `--release`) | Impacto |
| --- | --- | --- | --- |
| **RAM de sprites al inicio** *(caché LRU lazy + escalado adaptativo)* | `54.00 MiB` *(fórmula eager `54 × 512×512 RGBA`)* | **`0.33 MiB`** (`1` sprite `idle`) | **-99.4%** |
| **RAM de sprites tras 12 poses** *(tope LRU: `idle` + 8)* | `54.00 MiB` *(fórmula eager)* | **`2.93 MiB`** (`9` sprites máx.) | **-94.6%** |
| **Latencia de render** *(burbuja + HUD Pomodoro, `347×323`)* | `740.2 µs/frame` (fría) | **`645.0 µs/frame`** *(caché de glyphs)* | **1.15× más rápido** |
| **FPS adaptativo** *(calma/estudio / siesta / oculta; música/gaming/acción a 60 FPS)* | `60 FPS` constantes (`16 ms`) | **`~20 FPS`** (`50 ms`) / **`~15 FPS`** (`66 ms`) / **`0 FPS`** (`250 ms` lógico) | **-66.7% a -100% redibujos** |
| **Hilos de fondo** *(`music`, `calendar`, `chibi_link`)* | `thread::sleep(120–400 ms)` | `Condvar::wait_timeout_while` | **0 wakeups en reposo, cierre `< 200 ms`** |

---

## Características principales

- **Personajes 100% personalizables**: agrega cualquier personaje en `characters/<nombre>/` con su propio `character.toml`, frases y sprites PNG, y cámbialo en caliente sin reiniciar.
- **Detección inteligente de actividad**:
  - **Modo Gamer 🎮**: detecta juegos conocidos y juegos en pantalla completa Direct3D (100% pasivo y seguro con anti-cheats) para ponerse audífonos y control.
  - **Música 🎧**: detecta apps dedicadas (YouTube Music / `ytm-rs`, Spotify, Apple Music, Tidal, Deezer, etc.) y pestañas musicales en navegador.
  - **Series, videos y WhatsApp 🍿**: si estás viendo videos, series o estados, se sienta a comer palomitas contigo sin activar el modo música.
  - **Chats 👀**: en WhatsApp, Discord o Telegram se asoma espiando (`peek.png`); si le haces clic mientras espía, se sobresalta.
  - **Trabajo y estudio 📖**: al detectar editores de código, documentos o PDFs alterna poses de estudio y curiosidad.
- **Modo Estudio, Reloj y No Molestar automático (Pomodoro + Temporizador + Cronómetro) 🍅🔕⏳⏱**: activa automáticamente el Modo No Molestar del sistema sin permisos de administrador y restaura tu configuración exacta al terminar, descansar o cerrar la app.
- **6 paletas de color modernas 🎨**: *Oscuro Midnight, Claro Porcelana, Sakura, Lavanda, Menta Matcha y Océano*, aplicadas a menús contextuales, diálogos nativos con esquinas redondeadas, burbujas y HUD.
- **Calendario universal (`.ics`) 📅**: asistente para Google Calendar, Outlook, iCloud, Nextcloud y Proton (`https://` / `webcal://`), archivos `.ics` locales y fechas importantes manuales. Solo lectura y con protección anti-SSRF.
- **Chibi Link — Conexión entre PCs y mensajes privados 🌐🔐**: enlaza PCs gratis, sin cuentas y sin abrir puertos, con cifrado extremo a extremo **`ChaCha20-Poly1305`**, código aleatorio de 160 bits y protección anti-replay.
- **Física elástica e interactiva**: caminata autónoma sobre la barra de tareas, parpadeo natural, salto feliz al hacer clic, bailecito con doble clic, corazones al acariciar su cabeza y efecto péndulo con gravedad al arrastrarla.
- **Limpiador de sprites integrado**: convierte dibujos con fondo blanco en sprites `512×512` transparentes y alineados con `--prepare-sprites`.

---

## Documentación

| Guía | Contenido |
| --- | --- |
| [**Funcionalidades (`docs/FEATURES.md`)**](docs/FEATURES.md) | Detección de actividad, Modo Estudio + No Molestar, 6 temas, Calendario `.ics` y Chibi Link E2EE |
| [**Rendimiento (`docs/PERFORMANCE.md`)**](docs/PERFORMANCE.md) | Detalle de la caché LRU, volteo por `Transform`, FPS adaptativo, caché de glyphs, `Condvar` y cómo reproducir el benchmark |
| [**Creación de personajes (`docs/CHARACTER_CREATION.md`)**](docs/CHARACTER_CREATION.md) | Cómo crear packs, configurar `character.toml`, usar `--prepare-sprites` y consejos de consistencia |
| [**Arquitectura (`docs/ARCHITECTURE.md`)**](docs/ARCHITECTURE.md) | Mapa de módulos, `CompanionModel`, pipeline `Renderer`, backends Win32 vs `winit`+`softbuffer` e hilos de fondo |
| [**Estándar de sprites (`SPRITE_STANDARD.md`)**](SPRITE_STANDARD.md) | Referencia oficial de los 28 estados estándar, alias y cadenas de fallback automático |

---

## Inicio rápido e instalación

Descarga el paquete correspondiente desde [**Releases**](https://github.com/Vasitos/chibi-companion/releases):

| Plataforma | Archivo de Release | Instalación |
| --- | --- | --- |
| **Windows (x86_64)** | `ChibiCompanion-Setup-vX.Y.Z-windows-x86_64.exe` | Abrir el instalador (no pide permisos de administrador). También hay un `.exe` suelto y un `.zip` portable |
| **macOS (Apple Silicon & Intel)** | `ChibiCompanion-vX.Y.Z-macos-universal.dmg` | Arrastrar `ChibiCompanion.app` a Aplicaciones. También hay un `.zip` |
| **Ubuntu / Debian** | `chibi-companion_X.Y.Z_ubuntu_amd64.deb` | `sudo apt install ./chibi-companion_*_ubuntu_amd64.deb` |
| **Fedora** | `chibi-companion-X.Y.Z-1.fedora.x86_64.rpm` | `sudo dnf install ./chibi-companion-*.fedora.x86_64.rpm` |
| **Arch Linux** | `chibi-companion-X.Y.Z-1-arch-x86_64.pkg.tar.zst` | `sudo pacman -U ./chibi-companion-*-arch-x86_64.pkg.tar.zst` |

> También se publican archivos portables `.tar.gz` para las 3 distros Linux y `SHA256SUMS.txt` para verificación de integridad.

### Compilar desde código fuente
Requiere [Rust](https://rustup.rs/) (en Linux también `pkg-config`, X11/XCB, Wayland y `libxkbcommon`):

```bash
cargo build --release
```

### Releases automáticos con Rollback (GitHub Actions)
El workflow `.github/workflows/release.yml` genera un tag SemVer + Release multiplataforma (Windows (instalador y portable), macOS Universal2 `.dmg`, Ubuntu `.deb`, Fedora `.rpm` y Arch `.pkg.tar.zst`).
- Ejecútalo desde **Actions → Release (Windows, macOS & Linux) → Run workflow** indicando la versión (por ejemplo `v3.6.0`), o haciendo `git push origin v3.6.0`.
- **Soporte de rollback automático**: si cualquiera de los 5 builds, pruebas, verificación de artefactos o publicación falla (o se cancela), el job `rollback` elimina automáticamente el **Draft Release** y el **tag Git** creados para evitar tags o versiones huérfanas. Las releases ya publicadas previamente están protegidas y nunca se modifican ni borran.

---

## Controles

| Acción | Resultado |
| --- | --- |
| **Clic izquierdo** | Gesto alegre con partículas (en modo estudio/reloj: pausa o reanuda el Pomodoro, Temporizador o Cronómetro) |
| **Doble clic izquierdo** | Bailecito con notas musicales (en modo estudio/reloj: alterna Pomodoro → Temporizador → Cronómetro) |
| **Acariciar la cabeza** | Lanza corazones / pose tímida / despierta de la siesta |
| **Arrastrar y soltar** | Efecto péndulo sorprendida y caída con rebote elástico |
| **Clic derecho** | Menú completo: cambiar personaje, gestos, estudio/reloj, temas, calendario, Chibi Link, tamaño, gravedad y cerrar |

---

## Estructura del repositorio

```text
chibi-companion/
├── .github/workflows/ci.yml           # CI multiplataforma (Windows, macOS, Ubuntu)
├── .github/workflows/release.yml      # Tag Release multi-OS (Win/Mac/Ubuntu/Fedora/Arch) con rollback
├── SPRITE_STANDARD.md                 # Guía estándar de los 28 estados y sprites para creadores
├── assets/
│   └── demos/                         # GIFs de demostración renderizados desde el motor real
│       ├── drx-akali-showcase.gif
│       ├── interactions-physics.gif
│       └── study-and-themes.gif
├── docs/
│   ├── ARCHITECTURE.md                # Arquitectura de módulos, estados, renderizador y backends
│   ├── CHARACTER_CREATION.md          # Manual para creadores de packs y --prepare-sprites
│   ├── FEATURES.md                    # Guía detallada de funcionalidades
│   └── PERFORMANCE.md                 # Optimizaciones y benchmarks reproducibles (--release)
├── examples/
│   └── render_demos.rs                # Generador de GIFs de demo + benchmark reproducible
├── characters/
│   ├── mochi-cat/                     # Mochi Cat (15 sprites)
│   ├── reizon/                        # Reizon — lobo chibi (9 sprites)
│   ├── rias/                          # Rias (27 sprites expresivos)
│   ├── sunny-star/                    # Sunny Star (15 sprites)
│   └── _template/                     # Plantilla TOML + sprite_manifest_standard.json
├── src/
│   ├── lib.rs                         # Biblioteca central compartida por el binario, tests y ejemplos
│   ├── main.rs                        # Punto de entrada + comandos CLI (--companion, --studio, --prepare-sprites…)
│   ├── calendar.rs                    # Monitor universal .ics (Google/Outlook/iCloud) + fechas locales
│   ├── character.rs                   # Packs dinámicos, caché LRU lazy, escalado adaptativo e ícono de bandeja
│   ├── studio/                        # Interfaz de Chibi Studio (egui): vistas, tema y bandeja
│   ├── chibipack.rs                   # Formato .chibipack: exportación e importación validada
│   ├── process.rs                     # Detección y lanzamiento entre el chibi y Chibi Studio
│   ├── updater.rs, updater/           # Aviso de versiones nuevas y actualización verificada
│   ├── chibi_link.rs                  # Conexión entre PCs E2EE (ChaCha20-Poly1305) + mensajes
│   ├── config.rs                      # Preferencias persistentes multiplataforma (settings.json)
│   ├── dialogs.rs                     # Diálogos nativos Win32 (Pomodoro, Calendario, Chibi Link)
│   ├── dnd.rs                         # Modo No Molestar automático y reversible sin admin
│   ├── http_client.rs                 # Cliente HTTPS (WinHTTP nativo en Windows, rustls en macOS/Linux)
│   ├── music.rs                       # Detección de música/juegos/actividad (anti-cheat safe)
│   ├── renderer.rs                    # Renderizado premultiplicado RGBA (tiny-skia + ab_glyph con caché)
│   ├── sprite_prep.rs                 # Eliminación de fondo blanco y normalización de sprites
│   ├── startup.rs                     # Autostart nativo (Registry, LaunchAgent, XDG .desktop)
│   ├── state.rs                       # Máquina de estados, física elástica, Pomodoro/Timer y FPS adaptativo
│   ├── theme.rs                       # 6 paletas de color unificadas (Dark, Light, Sakura, Lavender, Matcha, Ocean)
│   ├── themed_menu.rs                 # Menú contextual estilizado (Windows)
│   ├── window.rs                      # Ventana Win32 transparente, bandeja y menú nativo (Windows)
│   └── window_unix.rs                 # Ventana transparente winit + softbuffer (macOS & Linux)
├── Cargo.toml
├── CONTRIBUTING.md
└── LICENSE
```

## Licencia
Distribuido bajo licencia [MIT](LICENSE). ¡Los Pull Requests y nuevos paquetes de personajes originales son bienvenidos!
