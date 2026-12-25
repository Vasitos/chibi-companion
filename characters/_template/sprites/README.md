# Guía rápida de sprites

Coloca tus archivos PNG transparentes (recomendado `512x512`, personaje centrado con los pies cerca del borde inferior) en esta carpeta:

- `idle.png` **(obligatorio)** — Pose principal en reposo.
- `blink.png` — Parpadeo suave (ojos cerrados).
- `wave.png` — Saludando con la mano (usado al abrir, saludar y despedirse).
- `walk.png` — Caminando hacia la derecha (el programa la invierte automáticamente para caminar a la izquierda).
- `happy.png` — Saltando feliz / celebrando.
- `sleep.png` — Durmiendo / descansando.
- `wink.png` — Guiño / gesto simpático.
- `drag.png` — Levantada al ser arrastrada con el ratón.
- `music.png` — Con audífonos disfrutando música.
- `music_hype.png` — Momento animado con audífonos (opcional; si falta usa `music.png`).
- `popcorn.png` — Sentada comiendo palomitas mientras ves series o estados.
- `study.png` — Sentada estudiando con libreta y lápiz.
- `curious.png` — Mirada curiosa cuando trabajas o estudias.
- `peek.png` — Espiando de manera torpe y tierna cuando chateas en WhatsApp/Discord/etc.

## ¿Tus dibujos tienen fondo blanco?
Usa el limpiador integrado en Rust para quitar el fondo blanco y normalizar automáticamente tus imágenes:

```powershell
.\ChibiCompanion.exe --prepare-sprites .\carpeta_con_fondo_blanco .\characters\mi-personaje\sprites
```
