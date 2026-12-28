<div align="center">

<img src="assets/app-icon.png" width="96" alt="Icono de Chibi Companion">

# Chibi Companion

**Una chibi que vive en tu escritorio y te sigue el ritmo.**

[![Versión](https://img.shields.io/github/v/release/Vasitos/chibi-companion?label=versi%C3%B3n&color=ef7fb0)](https://github.com/Vasitos/chibi-companion/releases/latest)
[![Plataformas](https://img.shields.io/badge/plataformas-Windows%20%7C%20Linux-b98cf0)](#descargar)
[![Hecho con Rust](https://img.shields.io/badge/hecho%20con-Rust-ffc46b)](#compilar-desde-el-código)
[![Licencia: MIT](https://img.shields.io/badge/licencia-MIT-7fd4b4)](LICENSE)

[English](README.md) · **Español**

[Página web](https://vasitos.github.io/chibi-companion/) · [Descargas](https://github.com/Vasitos/chibi-companion/releases/latest) · [Avisar de un fallo](https://github.com/Vasitos/chibi-companion/issues/new)

</div>

Chibi Companion es una app gratuita y nativa para Windows y Linux. Tu personaje camina sobre la barra de tareas, reacciona a tu música, tus juegos y tus videos, y te acompaña mientras estudias. Está escrita en Rust, sin Electron.

<div align="center">
<img src="assets/demos/kiku-hero-es.webp" width="960" alt="Kiku entra corriendo al escritorio, saluda, estudia con una laptop, baila con la música, juega con un control y come palomitas">
</div>

<table>
<tr>
<td width="33%"><img src="assets/demos/kiku-physics.webp" alt="El ratón levanta a Kiku, ella cae, aterriza indignada y se sonroja con las caricias"></td>
<td width="33%"><img src="assets/demos/kiku-focus-es.webp" alt="Kiku trabaja con una laptop bajo el reloj de enfoque y celebra cuando empieza el descanso"></td>
<td width="33%"><img src="assets/demos/kiku-link.webp" alt="Kiku juega a la pelota con Reizon, el chibi de un amigo conectado"></td>
</tr>
<tr>
<td align="center"><b>Levanta, suelta y acaricia</b><br>Se balancea, se cae y tiene algo que decir.</td>
<td align="center"><b>Estudien juntos</b><br>Pomodoro, temporizador y cronómetro, con No molestar.</td>
<td align="center"><b>Juega con amigos</b><br>Su chibi aparece en tu pantalla, y la tuya en la suya.</td>
</tr>
</table>

<sub>Los fotogramas de Kiku salen del motor de la app. El escritorio y las ventanas que la rodean están dibujados para la demo, y el Pomodoro va acelerado.</sub>

## Descargar

Descarga la última versión desde [**Releases**](https://github.com/Vasitos/chibi-companion/releases/latest).

| Sistema | Archivo | Cómo se instala |
| --- | --- | --- |
| **Windows** | `ChibiCompanion-Setup-…-windows-x86_64.exe` | Ábrelo. No pide permisos de administrador. |
| **Windows portable** | `ChibiCompanion-Portable-…-windows-x86_64.exe` | Un solo archivo que funciona sin instalar. |
| **Ubuntu / Debian** | `chibi-companion_…_ubuntu_amd64.deb` | `sudo apt install ./chibi-companion_*_ubuntu_amd64.deb` |
| **Arch Linux** | `chibi-companion-…-arch-x86_64.pkg.tar.zst` | `sudo pacman -U ./chibi-companion-*-arch-x86_64.pkg.tar.zst` |

También hay archivos `.tar.gz` y `.zip`, y `SHA256SUMS.txt` para comprobar la descarga. Los paquetes de Fedora y macOS están en pausa, pero allí puedes [compilar la app](#compilar-desde-el-código).

## Hazla tuya

<div align="center">
<img src="assets/demos/kiku-studio-es.webp" width="960" alt="En Chibi Studio, Kiku se cambia al traje Casual Tokio y la app pasa al tema Cozy Café">
</div>

**Chibi Studio** es la ventana desde la que gestionas todo:

- **Galería:** elige a tu chibi principal, cámbiale el traje y ten hasta cuatro más en pantalla.
- **Extensiones:** instala gratis personajes, temas, sonidos y plugins.
- **Editor:** reescribe las frases, cambia las poses y añade animaciones.
- **Crear personaje:** convierte una carpeta de dibujos en un personaje y limpia los fondos blancos.
- **Rendimiento:** mira la RAM y la CPU que usa y elige entre seis modos.

### Personajes

| Incluidos | Sprites | |
| --- | :---: | --- |
| **Rias** | 27 | Tímida, enfadada, con puchero, tomando té o jugando |
| **Reizon** | 28 | Lobo gris plateado con mechón morado y espíritu gamer |
| **Mochi Cat** | 15 | Gatito suave con sudadera oscura |
| **Sunny Star** | 15 | Estrellita alegre |

**Kiku**, la elfa de las demos, se instala gratis desde **Extensiones**, igual que DRX Akali y Endercito.

Puedes exportar cualquier personaje como archivo `.chibipack` y enviárselo a un amigo. La app comprueba las imágenes, las rutas y el SHA-256 de cada pack, y nunca reemplaza un personaje que ya tengas.

## Qué sabe hacer

- **Se da cuenta de lo que haces.** Audífonos con tu música, control con tus juegos, palomitas con tus videos y laptop cuando abres documentos o código. En tus chats, se asoma a espiar.
- **Te ayuda a concentrarte.** El modo estudio activa No molestar y deja tus ajustes como estaban al terminar.
- **Recuerda tus fechas.** Avisos de solo lectura desde Google Calendar, Outlook, iCloud, Nextcloud, Proton o cualquier archivo `.ics`.
- **Conecta equipos con Chibi Link.** Hasta cuatro amigos, sin cuentas y sin abrir puertos. Los mensajes van cifrados de extremo a extremo (`ChaCha20-Poly1305`). Sus chibis juegan a la pelota, a perseguirse y a piedra, papel o tijera.
- **Habla con IA, si quieres.** Conecta Ollama, LM Studio o cualquier servicio compatible con OpenAI. La app funciona sin ella.
- **Se mantiene al día.** La app descarga y verifica las versiones nuevas y las usa la próxima vez que se abre. Puedes desactivarlo. Con `.deb` y `pacman`, se actualiza con tu gestor de paquetes.

La app está en español, inglés y japonés.

## Controles

| Acción | Resultado |
| --- | --- |
| **Clic** | Un gesto alegre. En modo estudio, pausa o reanuda el reloj. |
| **Doble clic** | Un bailecito. En modo estudio, cambia entre Pomodoro, temporizador y cronómetro. |
| **Acariciar la cabeza** | Corazones, una pose tímida o despertarse de la siesta. |
| **Arrastrar y soltar** | Se balancea, cae y rebota. |
| **Clic derecho** | El menú completo. |

## Ligera para tu equipo

El motor carga solo las poses que necesita y baja el ritmo cuando nada se mueve.

| Modo | FPS activa / en reposo / dormida | Sprites | Poses en memoria |
| --- | :---: | :---: | :---: |
| **Eco, sin partículas ni animaciones** | 30 / 12 / 8 | 256 px | 4 |
| **Balanceado (por defecto)** | 60 / 20 / 15 | 512 px | 8 |
| **Fluido** | 60 / 30 / 15 | 512 px | 12 |

También hay modos más ligeros. Las mediciones y cómo repetirlas están en [docs/PERFORMANCE.md](docs/PERFORMANCE.md).

## Compilar desde el código

Necesitas [Rust](https://rustup.rs/). En Linux, también `pkg-config`, X11/XCB, Wayland y `libxkbcommon`.

```bash
cargo build --release
cargo test
```

| Comando | Qué abre |
| --- | --- |
| `ChibiCompanion` o `--studio` | Chibi Studio, el icono de la bandeja y tu chibi |
| `ChibiCompanion archivo.chibipack` | Lo mismo, e importa ese personaje |
| `ChibiCompanion --companion` | Solo el chibi, como al iniciar el sistema |
| `ChibiCompanion --prepare-sprites <origen> <destino>` | Nada: limpia y centra una carpeta de dibujos |

Añade `--character <id>` para elegir el personaje.

## Documentación

- [Funcionalidades](docs/FEATURES.md)
- [Crear un personaje](docs/CHARACTER_CREATION.md) y el [estándar de sprites](SPRITE_STANDARD.md)
- [Arquitectura](docs/ARCHITECTURE.md)
- [Rendimiento](docs/PERFORMANCE.md) y [cómo medir la RAM en Windows](docs/WINDOWS_RAM.md)
- [Contribuir](CONTRIBUTING.md)

Las extensiones están en [Vasitos/chibi-extensions](https://github.com/Vasitos/chibi-extensions).

## Licencia

El código tiene licencia [MIT](LICENSE). Los personajes pueden tener la suya: Kiku solo se puede usar dentro de apps oficiales de Vasitos.
