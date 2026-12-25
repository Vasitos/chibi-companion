# Chibi Companion ✨ (Cross-Platform Rust Desktop Companion)

Una compañera de escritorio ligera y nativa para **Windows, macOS y Linux (Ubuntu, Fedora y Arch Linux)**, escrita **100% en Rust** con soporte para **personajes personalizados**, transparencia real de 32 bits, animaciones a 60 FPS y detección inteligente de música/actividad.

[![Platforms](https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-blue)](#)
[![Rust](https://img.shields.io/badge/built%20with-Rust-orange)](#)
[![License: MIT](https://img.shields.io/badge/license-MIT-green)](LICENSE)

---

## Características

- **Nativo y ultraligero (~3 MB, ~15 MB RAM)**: construido directamente sobre Win32 `UpdateLayeredWindow` + `tiny-skia` + `fontdue`, sin Electron, sin Python y sin dependencias externas.
- **Personajes 100% personalizables**: agrega cualquier personaje en `characters/<nombre>/` con su propio `character.toml`, frases y sprites PNG, y cámbialo en caliente desde el menú sin reiniciar.
- **Saludo y despedida animados**: saluda agitando la mano al abrir y se despide antes de cerrarse.
- **Detección inteligente de actividad**:
  - **Modo Gamer 🎮**: detecta juegos conocidos y juegos en pantalla completa Direct3D (de forma 100% pasiva y segura con anti-cheats, sin inyección ni lectura de memoria) para ponerse audífonos y control.
  - **Música 🎧**: detecta apps dedicadas (YouTube Music / `ytm-rs`, Spotify, Apple Music, Tidal, Deezer, etc.) y sitios de música en navegador para ponerse audífonos en silencio al ritmo del audio.
  - **Series, videos y WhatsApp 🍿**: si estás viendo series/anime/videos en Chrome o mirando estados en WhatsApp, **no** activa música: se sienta a comer palomitas contigo.
  - **Chats (WhatsApp, Discord, Telegram, etc.) 👀**: si estás chateando, se asoma de forma torpe y tierna espiando la conversación (`peek.png`); si le haces clic mientras espía, se sobresalta adorablemente.
  - **Trabajo y estudio 📖**: si detecta editores de código, documentos, PDFs o pestañas de estudio, alterna entre sus poses de estudio y curiosidad.
- **Modo estudio, reloj y No Molestar automático (Pomodoro + Temporizador + Cronómetro) 🍅🔕⏳⏱**:
  - Actívalo desde el menú clic derecho → **`📚 Estudio y reloj`**:
    - **Pomodoro + No Molestar**: al iniciar enfoque se activa automáticamente el **Modo No Molestar** del sistema (sin permisos de admin, restaurando tu configuración exacta al descansar, detener o cerrar la app). Incluye presets (`15/3`, `25/5`, `50/10`) y diálogo **`⚙ Personalizar tiempos...`**.
    - **Temporizador**: cuenta regresiva con presets (`5`, `10`, `15`, `30 min`) o tiempo personalizado (`minutos` o `MM:SS`, con aviso sonoro y celebración al terminar).
    - **Cronómetro**: cuenta progresiva con dial de manecilla animada a 60 FPS.
- **Menús y diálogos modernos con paletas de color 🎨**: 6 temas seleccionables al instante desde **`Tema y paleta de color`** (*Oscuro Midnight, Claro Porcelana, Sakura, Lavanda, Menta Matcha y Océano*), aplicados a menús contextuales, diálogos nativos con esquinas redondeadas y burbujas de texto.
- **Calendario universal con asistente para Google Calendar y Outlook (`.ics`) 📅**:
  - Asistente guiado para vincular **Google Calendar**, **Outlook / iCloud / Nextcloud / Proton** (soporta `https://` y `webcal://`), selector nativo de archivos `.ics` locales y fechas importantes manuales. 100% solo lectura, anti-SSRF y ~0% CPU en reposo.
- **Chibi Link — Conexión entre PCs y mensajes privados 🌐🔐**:
  - Conecta dos o más computadores gratis, sin cuentas y sin abrir puertos, con popup explicativo de seguridad integrado (*ChaCha20-Poly1305* extremo a extremo, código aleatorio de 160 bits, anti-replay, solo estados generales y 0 tráfico al estar desconectado).
- **4 personajes incluidos + estándar documentado**: `mochi-cat`, `sunny-star`, **Reizon** y **Rias** (con 27 sprites expresivos: timidez, puchero, enfado, salto, carrera, té, galleta, caída, música, palomitas, estudio, espía y gamer). Consulta [`SPRITE_STANDARD.md`](SPRITE_STANDARD.md) y `characters/_template/sprite_manifest_standard.json` para crear nuevos chibis.
- **Inicio automático con Windows 🚀**: activa **`🚀 Iniciar con Windows`** desde el menú clic derecho (sin permisos de administrador, vía `HKCU\...\Run`).
- **Física elástica e interactiva**: caminata autónoma sobre la barra de tareas, parpadeo natural, salto feliz al hacer clic, bailecito con doble clic, corazones al acariciar su cabecita y efecto péndulo con gravedad al arrastrarla.
- **Limpiador de sprites integrado**: convierte dibujos con fondo blanco en sprites `512x512` transparentes y alineados con un solo comando.

---

## Inicio rápido e instalación

Descarga el paquete correspondiente desde [**Releases**](https://github.com/Vasitos/chibi-companion/releases):

| Plataforma | Archivo de Release | Instalación |
| --- | --- | --- |
| **Windows (x86_64)** | `ChibiCompanion-vX.Y.Z-windows-x86_64.exe` y `.zip` | Ejecutar el `.exe` directamente o descomprimir el `.zip` con los packs iniciales |
| **macOS (Apple Silicon & Intel)** | `ChibiCompanion-vX.Y.Z-macos-universal.zip` | Descomprimir y abrir `ChibiCompanion.app` |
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
El workflow `.github/workflows/release.yml` genera un tag SemVer + Release multiplataforma (Windows, macOS Universal2, Ubuntu `.deb`, Fedora `.rpm` y Arch `.pkg.tar.zst`).
- Ejecútalo desde **Actions → Release (Windows, macOS & Linux) → Run workflow** indicando la versión (por ejemplo `v3.4.0`), o haciendo `git push origin v3.4.0`.
- **Soporte de rollback automático**: si cualquiera de los 5 builds, pruebas, verificación de artefactos o publicación falla (o se cancela), el job `rollback` elimina automáticamente el **Draft Release** y el **tag Git** creados para evitar tags o versiones huérfanas. Las releases ya publicadas previamente están protegidas y nunca se modifican ni borran.

---

## Cómo agregar tus propios personajes

1. Haz clic derecho sobre el personaje (o sobre su ícono en la bandeja del sistema) → **`🎭 Cambiar personaje`** → **`📂 Abrir carpeta characters/`**.
2. Duplica la carpeta `characters/_template/` con un nuevo nombre (sin guion bajo al inicio), por ejemplo `characters/mi-chibi/`.
3. Edita `character.toml` con el nombre, autor y frases de tu personaje.
4. Coloca tus PNG transparentes dentro de `characters/mi-chibi/sprites/`:
   - `idle.png` **(único obligatorio)**
   - Opcionales: `blink.png`, `wave.png`, `walk.png`, `happy.png`, `sleep.png`, `wink.png`, `drag.png`, `music.png`, `music_hype.png`, `popcorn.png`, `study.png`, `curious.png`, `peek.png`
5. Haz clic derecho → **`🎭 Cambiar personaje`** → **`🔄 Recargar personajes`** y selecciónalo.

### Preparar sprites automáticamente (quitar fondo blanco)
Si tus ilustraciones tienen fondo blanco sólido (`#FFFFFF`), puedes limpiarlas y normalizarlas automáticamente a `512x512` transparentes:

```powershell
.\ChibiCompanion.exe --prepare-sprites .\mis_imagenes_raw .\characters\mi-chibi\sprites
```

---

## Controles

| Acción | Resultado |
| --- | --- |
| **Clic izquierdo** | Gesto alegre con partículas (en modo estudio/reloj: pausa o reanuda el Pomodoro, Temporizador o Cronómetro) |
| **Doble clic izquierdo** | Bailecito con notas musicales (en modo estudio/reloj: alterna Pomodoro → Temporizador → Cronómetro) |
| **Acariciar la cabeza** | Lanza corazones / despierta de la siesta |
| **Arrastrar y soltar** | Efecto péndulo sorprendida y caída con rebote elástico |
| **Clic derecho** | Menú completo: cambiar personaje, gestos, audífonos, tamaño, gravedad y cerrar |

---

## Estructura del repositorio

```text
chibi-companion/
├── .github/workflows/ci.yml           # CI multiplataforma (Windows, macOS, Ubuntu)
├── .github/workflows/release.yml      # Tag Release multi-OS (Win/Mac/Ubuntu/Fedora/Arch) con rollback
├── SPRITE_STANDARD.md                 # Guía estándar de los 28 estados y sprites para creadores
├── characters/
│   ├── mochi-cat/                     # Personaje inicial incluido #1
│   ├── reizon/                        # Personaje incluido #2 (lobo chibi)
│   ├── rias/                          # Personaje incluido #3 (27 sprites expresivos)
│   ├── sunny-star/                    # Personaje inicial incluido #4
│   └── _template/                     # Plantilla TOML + sprite_manifest_standard.json
├── src/
│   ├── main.rs                        # Punto de entrada + comandos CLI (--prepare-sprites, --test-music)
│   ├── calendar.rs                    # Monitor universal .ics (Google/Outlook/iCloud) + fechas locales
│   ├── character.rs                   # Carga dinámica de packs, manifiestos TOML e ícono de bandeja
│   ├── chibi_link.rs                  # Conexión entre PCs E2EE (ChaCha20-Poly1305) + mensajes
│   ├── config.rs                      # Preferencias persistentes multiplataforma (settings.json)
│   ├── dialogs.rs                     # Diálogos nativos Win32 (Pomodoro, Calendario, Chibi Link)
│   ├── dnd.rs                         # Modo No Molestar automático y reversible sin admin
│   ├── http_client.rs                 # Cliente HTTPS (WinHTTP nativo en Windows, rustls en macOS/Linux)
│   ├── music.rs                       # Detección de música/juegos/actividad (anti-cheat safe)
│   ├── renderer.rs                    # Renderizado premultiplicado RGBA (tiny-skia + fontdue)
│   ├── sprite_prep.rs                 # Eliminación de fondo blanco y normalización de sprites
│   ├── startup.rs                     # Autostart nativo (Registry, LaunchAgent, XDG .desktop)
│   ├── state.rs                       # Máquina de estados, física elástica, Pomodoro/Timer y partículas
│   ├── window.rs                      # Ventana Win32 transparente, bandeja y menú nativo (Windows)
│   └── window_unix.rs                 # Ventana transparente winit + softbuffer (macOS & Linux)
├── Cargo.toml
├── CONTRIBUTING.md
└── LICENSE
```

## Licencia
Distribuido bajo licencia [MIT](LICENSE). ¡Los Pull Requests y nuevos paquetes de personajes originales son bienvenidos!
