# Estándar de Sprites y Estados para Personajes (`Chibi Companion`)

Esta guía documenta **todos los estados, etiquetas estándar y archivos recomendados** para crear e integrar nuevos chibis en `characters/<id>/`.

> **Regla de oro:** **solo `idle.png` es obligatorio**. Cualquier sprite que falte hace fallback automático y limpio a un estado equivalente o a `idle.png`, sin romper nunca la app.

---

## Tabla completa de estados estándar

| # | Clave en `character.toml` | Archivo recomendado | Alias / Etiquetas | Estado / Evento en el motor | Fallback automático |
|---|---|---|---|---|---|
| 1 | `idle` | `sprites/idle.png` | `idle`, `sitting` | Reposo principal sobre la barra de tareas | *(obligatorio)* |
| 2 | `blink` | `sprites/blink.png` | `blink` | Parpadeo natural automático en `Idle` | `idle` |
| 3 | `sitting_idle` | `sprites/sitting_idle.png` | `sitting_idle`, `waiting` | Sentada atenta esperando / descanso suave | `idle` |
| 4 | `wave` | `sprites/wave.png` | `wave`, `hello`, `greeting` | Saludo al iniciar, despedida y gesto manual | `idle` |
| 5 | `walk` | `sprites/walk.png` | `walk`, `walking`, `stroll` | Caminata normal autónoma (se voltea según dirección) | `idle` |
| 6 | `run` | `sprites/run.png` | `run`, `running`, `dash` | Carrera rápida al hacer recorridos largos o perseguir | `walk` → `idle` |
| 7 | `happy` | `sprites/happy.png` | `happy`, `excited` | Clic alegre, logros de Pomodoro, cumplidos | `idle` |
| 8 | `jump` | `sprites/jump.png` | `jump`, `celebrate`, `cheer` | Celebraciones grandes (fin de Pomodoro/Temporizador, baile) | `happy` → `idle` |
| 9 | `wink` | `sprites/wink.png` | `wink`, `peace` | Pose coqueta guiñando / señal V en clics y gestos | `happy` → `idle` |
| 10 | `shy` | `sprites/shy.png` | `shy`, `blush` | Al acariciar su cabeza (headpat) o recibir un halago | `happy` → `idle` |
| 11 | `pout` | `sprites/pout.png` | `pout`, `tsundere`, `sulking` | Cuando la ignoras un rato o la molestas ligeramente | `idle` |
| 12 | `angry` | `sprites/angry.png` | `angry`, `mad`, `annoyed` | Cuando haces demasiados clics seguidos o la agitas al arrastrarla | `pout` → `idle` |
| 13 | `surprised` | `sprites/surprised.png` | `surprised`, `shock` | Clic repentino mientras espía, alertas inesperadas | `drag` → `idle` |
| 14 | `cry` | `sprites/cry.png` | `cry`, `crying`, `sad` | Despedida emotiva, errores o gesto manual triste | `pout` → `idle` |
| 15 | `sleep` | `sprites/sleep.png` | `sleep`, `sleeping`, `nap` | Siestita autónoma o inactividad prolongada | `idle` |
| 16 | `relax` | `sprites/relax.png` | `relax`, `lying_down`, `relaxing` | Acostada boca abajo relajada en descansos largos | `sitting_idle` → `idle` |
| 17 | `drinking` | `sprites/drinking.png` | `drinking`, `tea` | Pausa relajada tomando té / café (descanso Pomodoro o idle) | `sitting_idle` → `idle` |
| 18 | `snack` | `sprites/snack.png` | `snack`, `eating` | Merienda comiendo galleta (idle positivo o menú manual) | `happy` → `idle` |
| 19 | `drag` | `sprites/drag.png` | `drag`, `dragged`, `hanging` | Colgada / levantada mientras la arrastras con el cursor | `surprised` → `idle` |
| 20 | `fall` | `sprites/fall.png` | `fall`, `falling`, `startled` | Cayendo asustada con gravedad al soltarla en el aire | `drag` → `idle` |
| 21 | `climb` | `sprites/climb.png` | `climb`, `climbing`, `pushing` | *(Registrado y listo para escalar bordes / empujar ventanas)* | `walk` → `idle` |
| 22 | `music` | `sprites/music.png` | `music`, `headphones` | Escuchando música (audífonos en silencio al ritmo) | `idle` |
| 23 | `music_hype` | `sprites/music_hype.png` | `music_hype` | Clímax animado mientras escucha música | `music` → `idle` |
| 24 | `popcorn` | `sprites/popcorn.png` | `popcorn`, `watching` | Viendo series, anime, videos o estados de WhatsApp | `snack` → `idle` |
| 25 | `study` | `sprites/study.png` | `study`, `studying` | Modo estudio / Pomodoro / IDEs y documentos | `idle` |
| 26 | `curious` | `sprites/curious.png` | `curious`, `thinking` | Pensando / dudando / curiosidad durante estudio o espera | `study` → `idle` |
| 27 | `peek` | `sprites/peek.png` | `peek`, `peeking` | Espiando conversaciones de chat (WhatsApp, Discord, Telegram) | `curious` → `idle` |
| 28 | `gaming` | `sprites/gaming.png` | `gaming`, `gamer` | Jugando videojuegos (audífonos + control) | `music` → `idle` |

---

## Recomendaciones técnicas para sprites

- **Formato:** PNG transparente (`RGBA`), preferiblemente `512x512` px.
- **Alineación:** personaje centrado horizontalmente con los pies/base apoyados cerca del borde inferior (~12–16 px de margen) para que no "flote" ni salte al cambiar de pose.
- **Limpieza automática:** si tus dibujos tienen fondo blanco `#FFFFFF`, usa el limpiador integrado:
  ```powershell
  .\ChibiCompanion.exe --prepare-sprites .\carpeta_raw .\characters\mi-chibi\sprites
  ```
- **Referencia estructurada en JSON:** consulta también [characters/_template/sprite_manifest_standard.json](characters/_template/sprite_manifest_standard.json) y [characters/_template/character.toml](characters/_template/character.toml).
