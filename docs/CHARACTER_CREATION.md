# Guía de Creación de Personajes — Chibi Companion

Cualquier persona puede crear e instalar su propio personaje en **Chibi Companion** sin recompilar la aplicación ni escribir código Rust. Basta con crear una carpeta en `characters/<id>/` con un archivo `character.toml` y tus sprites PNG transparentes.

---

## Inicio rápido en 4 pasos

1. **Abre la carpeta de personajes**: haz clic derecho sobre tu chibi (o en el ícono de la bandeja) → **`🎭 Cambiar personaje`** → **`📂 Abrir carpeta characters/`**.
2. **Duplica la plantilla**: copia `characters/_template/` y renómbrala con un identificador en minúsculas sin guion bajo al inicio (por ejemplo, `characters/mi-chibi/`).
3. **Edita `character.toml`**: configura el nombre, autor, tamaño por defecto, frases y rutas de sprites.
4. **Coloca tus PNG en `sprites/` y recarga**: añade al menos `sprites/idle.png` y pulsa **`🎭 Cambiar personaje`** → **`🔄 Recargar personajes`**.

> **Regla de oro:** solo `sprites/idle.png` es obligatorio. Cualquier pose que omitas usará automáticamente su cadena de **fallback semántico** (por ejemplo, `fall` → `drag` → `idle`, o `jump` → `happy` → `idle`), por lo que tu personaje siempre funcionará sin errores incluso con 1, 8, 14 o 27 sprites.

---

## Estructura de un pack de personaje

```text
characters/mi-chibi/
├── character.toml              # Metadatos, mapa de sprites y frases
└── sprites/
    ├── idle.png                # Obligatorio (pose base)
    ├── blink.png               # Recomendado (parpadeo natural)
    ├── wave.png                # Saludo / despedida
    ├── walk.png                # Caminata (el motor la voltea automáticamente)
    ├── happy.png               # Clic alegre / logros
    ├── drag.png                # Al arrastrar
    └── ...                     # Hasta los 28 estados documentados en SPRITE_STANDARD.md
```

---

## Configuración de `character.toml`

Ejemplo basado en [`drx-akali-elite`](https://github.com/Vasitos/chibi-extensions/tree/main/characters/drx-akali-elite) y [`characters/_template/character.toml`](../characters/_template/character.toml):

```toml
name = "Mi Chibi"
author = "Tu Nombre"
version = "1.0.0"
description = "Descripción breve del personaje."
default_size = 195
music_silent = true

[sprites]
idle = "sprites/idle.png"
blink = "sprites/blink.png"
sitting_idle = "sprites/sitting_idle.png"
wave = "sprites/wave.png"
walk = "sprites/walk.png"
run = "sprites/run.png"
happy = "sprites/happy.png"
jump = "sprites/jump.png"
wink = "sprites/wink.png"
shy = "sprites/shy.png"
surprised = "sprites/surprised.png"
sleep = "sprites/blink.png"       # Puedes reutilizar sprites explícitamente
relax = "sprites/sitting_idle.png"
drinking = "sprites/drinking.png"
drag = "sprites/drag.png"
fall = "sprites/drag.png"
climb = "sprites/climb.png"

[phrases]
intro = ["¡Hola! Lista para acompañarte hoy~"]
outro = ["¡Nos vemos pronto! Descansa bien~"]
wave = ["¡Ey! Aquí estoy contigo"]
happy = ["¡Yaaay!"]
wink = ["Todo bajo control~"]
dance = ["¡A celebrar!"]
pet = ["Mmm... qué cálido~"]
drag = ["¡Oye, cuidado que me mareo!"]
wake = ["Mmm... ya desperté~"]
peek_caught = ["¡N-no estaba espiando!"]
angry = ["¡Oye, deja de hacerme tantos clics!"]
pout = ["Hmph... hazme caso un poquito"]
snack = ["¡Hora de recargar energía!"]
tea = ["Una pausa para el té siempre viene bien~"]
ball_ready = ["¡Pásala para acá!"]
ball_throw = ["¡Ahí va!"]
ball_catch = ["¡La tengo!"]
ball_win = ["¡Otra ronda, porfa!"]
game_invite = ["¿Piedra, papel o tijera?"]
game_accept = ["¡Va, te voy a ganar!"]
game_win = ["¡Gané! ¡Yupi!"]
game_lose = ["Jo… ¡la revancha!"]
tag_chase = ["¡Te voy a atrapar!"]
tag_run = ["¡A que no me alcanzas!"]
dance_off = ["¡Mira este paso!"]
versus = ["¡Esta ronda es mía!"]
movie = ["¿Me das palomitas?"]
```

### Campos principales
- `name`: nombre visible en el menú **`Cambiar personaje`**.
- `author`, `version`, `description`: metadatos del creador.
- `default_size`: tamaño inicial en píxeles (recomendado entre `180` y `210`).
- `music_silent`: si es `true`, el personaje escucha música con audífonos en silencio sin mostrar burbujas distractivas.
- `[sprites]`: mapa `clave = "ruta/relativa.png"`. Puedes reutilizar un mismo PNG en varias claves o dejar que actúe el fallback automático.
- `[phrases]`: listas de frases en español (o el idioma que prefieras) que se eligen aleatoriamente según el evento. Las `ball_*` se usan al jugar a la pelota en Chibi Link: esperar, lanzar, atrapar y terminar. Las demás son de los minijuegos entre chibis: retar, aceptar, ganar, perder, perseguir y huir (`tag_*`), duelo de baile, partida juntos y película. Si no las escribes, la app usa unas predefinidas en el idioma del usuario; con una lista vacía (`[]`) el personaje juega en silencio.

---

## Estándar de los 28 estados y fallbacks

Consulta la tabla completa con los 28 estados oficiales, sus alias y su cadena de fallback en:
- [`SPRITE_STANDARD.md`](../SPRITE_STANDARD.md)
- [`characters/_template/sprite_manifest_standard.json`](../characters/_template/sprite_manifest_standard.json)

### Packs de referencia incluidos
- **Pack completo (27 sprites)**: `characters/rias/` — ejemplo de cobertura casi total del estándar.
- **Pack compacto expresivo (14 sprites + fallback semántico)**: [`drx-akali-elite`](https://github.com/Vasitos/chibi-extensions/tree/main/characters/drx-akali-elite) (en Extensiones) — demuestra cómo lograr gran expresividad con 14 poses clave (`idle`, `blink`, `sitting_idle`, `wave`, `walk`, `run`, `happy`, `jump`, `wink`, `shy`, `surprised`, `drinking`, `drag`, `climb`) y mapeo inteligente en `character.toml`.

---

## Limpiador y normalizador automático (`--prepare-sprites`)

Si dibujaste o generaste tus ilustraciones sobre fondo blanco sólido (`#FFFFFF`), el binario incluye una herramienta (`src/sprite_prep.rs`) que elimina el fondo blanco por flood-fill desde los bordes, limpia halos, centra al personaje, apoya los pies cerca del borde inferior y guarda cada imagen como `512×512` PNG transparente:

**Windows (PowerShell):**
```powershell
.\ChibiCompanion.exe --prepare-sprites .\mis_imagenes_raw .\characters\mi-chibi\sprites
```

**Linux / macOS:**
```bash
./ChibiCompanion --prepare-sprites ./mis_imagenes_raw ./characters/mi-chibi/sprites
```

Al terminar, revisa `prepare_sprites_log.txt` dentro de la carpeta de salida para confirmar cuántos sprites fueron procesados.

---

## Temas personalizados (`[theme]`), skins (`[[skins]]`) y licencias (`[license]`)

Todos los campos avanzados son **100 % opcionales y retrocompatibles**: los packs antiguos que no los incluyan siguen funcionando sin cambios.

### Estructura extendida de un `.chibipack`

```text
mi-chibi/
├── character.toml
├── sprites/                    # Sprites base 512×512 PNG/WebP
├── skins/                      # Opcional: atuendos alternativos (ej. skins/casual/)
└── theme/                      # Opcional: fuente ligera .ttf/.otf (máx. 2 MiB)
    └── font.ttf
```

### `[theme]` — Tema propio del personaje (0 consumo extra de RAM)

```toml
[theme]
name = "Todoroki Blossom"
is_dark = true                  # true = oscuro, false = claro
corner_radius = 14              # Redondeo de tarjetas/botones en px (6..=18)
icon_style = "floral"           # "default" | "floral"
font = "theme/font.ttf"         # Opcional: fuente .ttf/.otf (se libera al cambiar de tema)
motif = "petals"                # "default" | "petals" | "flowers" | "leaves" | "stars" | "hearts" | "sparkles"
animated_background = true      # false por defecto; activa el motivo animado en Studio
particle_colors = ["#FFE4EF", "#F9A8D4", "#EF7FB0", "#D8B4FE", "#FDA4AF"]

bg = "#2A1822"
surface = "#35212E"
hover = "#3F2736"
border = "#5A3A4D"
text = "#F7E9F4"
text_muted = "#D3B8D8"
accent = "#B98CF0"
accent_hover = "#EF7FB0"
accent_text = "#24122F"
bubble_bg = "#35212E"
bubble_border = "#EF7FB0"
bubble_text = "#F7E9F4"
```

### `[license]` — Licencia y permisos

```toml
[license]
id = "cc-by-nc-4.0"             # cc-by-4.0 | cc-by-nc-4.0 | mit | all-rights-reserved | vasitos-exclusive
name = "CC BY-NC 4.0"
holder = "Tu Nombre"
allow_in_app = true
allow_other_apps = true
allow_derivatives = true
allow_redistribution = true
allow_commercial = false
summary = "Permitido usar, compartir y adaptar dando crédito al autor, sin fines comerciales."
```

### Versionado y actualizaciones automáticas

Incrementa `version = "1.0.0"` usando SemVer en `character.toml` cada vez que publiques una mejora de tu pack en un catálogo `extensions.json`. Chibi Studio detecta la nueva versión al iniciar y ofrece actualizarla en 1 clic con verificación SHA-256.


---

## Consejos para packs consistentes y ligeros

1. **Resolución y encuadre**: exporta en **`512×512` px RGBA** con fondo transparente. Mantén la misma altura de cabeza y proporciones chibi entre todas las poses para evitar saltos visuales al cambiar de estado.
2. **Base alineada**: apoya los pies o base del personaje cerca del borde inferior (`~12–16 px` de margen inferior) para que se siente exactamente sobre la barra de tareas.
3. **Orientación consistente**: dibuja el personaje mirando hacia la **derecha** (o al frente) en poses como `walk` y `run`. El motor voltea automáticamente el sprite por `Transform` cuando camina hacia la izquierda — **no necesitas crear versiones espejo**.
4. **Silueta limpia**: evita sombras proyectadas grandes o fondos semitransparentes en los bordes; el motor dibuja su propia sombra sutil en pantalla.
5. **Eficiencia automática**: gracias a la caché LRU bajo demanda (`src/character.rs`), incluir 14 o 27 sprites en tu pack **no incrementa la RAM al inicio** (`~0.33 MiB` al arrancar y tope de `~2.93 MiB` tras usar muchas poses).

---

## Documentación relacionada

- [Estándar de sprites (`SPRITE_STANDARD.md`)](../SPRITE_STANDARD.md)
- [Guía de funcionalidades](./FEATURES.md)
- [Rendimiento y optimizaciones](./PERFORMANCE.md)
- [Arquitectura técnica](./ARCHITECTURE.md)
