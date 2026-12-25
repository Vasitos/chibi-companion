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

Ejemplo basado en [`characters/drx-akali-elite/character.toml`](../characters/drx-akali-elite/character.toml) y [`characters/_template/character.toml`](../characters/_template/character.toml):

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
```

### Campos principales
- `name`: nombre visible en el menú **`Cambiar personaje`**.
- `author`, `version`, `description`: metadatos del creador.
- `default_size`: tamaño inicial en píxeles (recomendado entre `180` y `210`).
- `music_silent`: si es `true`, el personaje escucha música con audífonos en silencio sin mostrar burbujas distractivas.
- `[sprites]`: mapa `clave = "ruta/relativa.png"`. Puedes reutilizar un mismo PNG en varias claves o dejar que actúe el fallback automático.
- `[phrases]`: listas de frases en español (o el idioma que prefieras) que se eligen aleatoriamente según el evento.

---

## Estándar de los 28 estados y fallbacks

Consulta la tabla completa con los 28 estados oficiales, sus alias y su cadena de fallback en:
- [`SPRITE_STANDARD.md`](../SPRITE_STANDARD.md)
- [`characters/_template/sprite_manifest_standard.json`](../characters/_template/sprite_manifest_standard.json)

### Packs de referencia incluidos
- **Pack completo (27 sprites)**: `characters/rias/` — ejemplo de cobertura casi total del estándar.
- **Pack compacto expresivo (14 sprites + fallback semántico)**: `characters/drx-akali-elite/` — demuestra cómo lograr gran expresividad con 14 poses clave (`idle`, `blink`, `sitting_idle`, `wave`, `walk`, `run`, `happy`, `jump`, `wink`, `shy`, `surprised`, `drinking`, `drag`, `climb`) y mapeo inteligente en `character.toml`.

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
