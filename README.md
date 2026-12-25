# Chibi Companion ✨ (Rust Desktop Companion)

Una compañera de escritorio ligera, nativa para **Windows 10/11**, escrita **100% en Rust** con soporte para **personajes personalizados**, transparencia real de 32 bits, animaciones a 60 FPS y detección automática de música.

[![Windows CI](https://img.shields.io/badge/platform-Windows%2010%2F11-blue)](#)
[![Rust](https://img.shields.io/badge/built%20with-Rust-orange)](#)
[![License: MIT](https://img.shields.io/badge/license-MIT-green)](LICENSE)

---

## Características

- **Nativo y ultraligero (~3 MB, ~15 MB RAM)**: construido directamente sobre Win32 `UpdateLayeredWindow` + `tiny-skia` + `fontdue`, sin Electron, sin Python y sin dependencias externas.
- **Personajes 100% personalizables**: agrega cualquier personaje en `characters/<nombre>/` con su propio `character.toml`, frases y sprites PNG, y cámbialo en caliente desde el menú sin reiniciar.
- **Saludo y despedida animados**: saluda agitando la mano al abrir y se despide antes de cerrarse.
- **Detección inteligente de actividad**:
  - **Música 🎧**: detecta apps dedicadas (YouTube Music / `ytm-rs`, Spotify, Apple Music, Tidal, Deezer, etc.) y sitios de música en navegador para ponerse audífonos en silencio al ritmo del audio.
  - **Series, videos y WhatsApp 🍿**: si estás viendo series/anime/videos en Chrome o mirando estados en WhatsApp, **no** activa música: se sienta a comer palomitas contigo.
  - **Chats (WhatsApp, Discord, Telegram, etc.) 👀**: si estás chateando, se asoma de forma torpe y tierna espiando la conversación (`peek.png`); si la haces clic mientras espía, se sobresalta adorablemente.
  - **Trabajo y estudio 📖**: si detecta editores de código, documentos, PDFs o pestañas de estudio, alterna entre sus poses de estudio y curiosidad.
- **Modo estudio y reloj (Pomodoro personalizable + Temporizador + Cronómetro) 🍅⏳⏱**:
  - Actívalo desde el menú clic derecho → **`📚 Estudio y reloj`**:
    - **Pomodoro**: presets rápidos (`15/3`, `25/5`, `50/10 min`) + diálogo nativo **`⚙ Personalizar tiempos...`** para elegir tus propios minutos de enfoque y descanso (guardados en `settings.json`).
    - **Temporizador**: cuenta regresiva con presets (`5`, `10`, `15`, `30 min`) o tiempo personalizado (`minutos` o `MM:SS`, con aviso sonoro y celebración al terminar).
    - **Cronómetro**: cuenta progresiva con dial de manecilla animada a 60 FPS.
  - **1 clic sobre ella**: pausa o reanuda. **Doble clic**: alterna entre Pomodoro, Temporizador y Cronómetro.
- **Inicio automático con Windows 🚀**: activa **`🚀 Iniciar con Windows`** desde el menú clic derecho (sin permisos de administrador, vía `HKCU\...\Run`).
- **Física elástica e interactiva**: caminata autónoma sobre la barra de tareas, parpadeo natural, salto feliz al hacer clic, bailecito con doble clic, corazones al acariciar su cabecita y efecto péndulo con gravedad al arrastrarla.
- **Limpiador de sprites integrado**: convierte dibujos con fondo blanco en sprites `512x512` transparentes y alineados con un solo comando.

---

## Inicio rápido

### Opción A: Usar el ejecutable compilado
1. Descarga `ChibiCompanion-Windows-x64.zip` desde **Releases** (o compila con `cargo build --release`).
2. Descomprime la carpeta (debe contener `ChibiCompanion.exe` y la carpeta `characters/`).
3. Haz doble clic en `ChibiCompanion.exe`.

### Opción B: Compilar desde código fuente
Requiere [Rust](https://rustup.rs/) en Windows:

```powershell
cargo build --release
Copy-Item .\target\release\ChibiCompanion.exe .\ChibiCompanion.exe -Force
.\ChibiCompanion.exe
```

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
├── .github/workflows/ci-release.yml   # CI + empaquetado automático de releases
├── characters/
│   ├── mochi-cat/                     # Personaje inicial incluido #1
│   ├── sunny-star/                    # Personaje inicial incluido #2
│   └── _template/                     # Plantilla lista para crear nuevos personajes
├── src/
│   ├── main.rs                        # Punto de entrada + comandos CLI (--prepare-sprites, --test-music)
│   ├── character.rs                   # Carga dinámica de packs, manifiestos TOML e ícono de bandeja
│   ├── config.rs                      # Preferencias persistentes (settings.json)
│   ├── music.rs                       # Detección de música en Windows (WinRT GSMTC + Core Audio)
│   ├── renderer.rs                    # Renderizado premultiplicado RGBA (tiny-skia + fontdue)
│   ├── sprite_prep.rs                 # Eliminación de fondo blanco y normalización de sprites
│   ├── state.rs                       # Máquina de estados, física elástica y partículas
│   └── window.rs                      # Ventana Win32 transparente, bandeja y menú nativo
├── Cargo.toml
├── CONTRIBUTING.md
└── LICENSE
```

## Licencia
Distribuido bajo licencia [MIT](LICENSE). ¡Los Pull Requests y nuevos paquetes de personajes originales son bienvenidos!
