<div align="center">

<img src="assets/app-icon.png" width="96" alt="Chibi Companion icon">

# Chibi Companion

**A chibi that lives on your desktop and keeps up with what you do.**

[![Version](https://img.shields.io/github/v/release/Vasitos/chibi-companion?label=version&color=ef7fb0)](https://github.com/Vasitos/chibi-companion/releases/latest)
[![Platforms](https://img.shields.io/badge/platforms-Windows%20%7C%20Linux-b98cf0)](#download)
[![Built with Rust](https://img.shields.io/badge/built%20with-Rust-ffc46b)](#build-from-source)
[![License: MIT](https://img.shields.io/badge/license-MIT-7fd4b4)](LICENSE)

**English** · [Español](README.es.md)

[Website](https://vasitos.github.io/chibi-companion/) · [Downloads](https://github.com/Vasitos/chibi-companion/releases/latest) · [Report a bug](https://github.com/Vasitos/chibi-companion/issues/new)

</div>

Chibi Companion is a free, native app for Windows and Linux. Your character walks along the taskbar, reacts to your music, games and videos, and keeps you company while you study. It is written in Rust, with no Electron.

<div align="center">
<img src="assets/demos/kiku-hero-en.webp" width="960" alt="Kiku runs onto the desktop, waves, studies with a laptop, dances to music, plays with a controller and eats popcorn">
</div>

<table>
<tr>
<td width="33%"><img src="assets/demos/kiku-physics.webp" alt="Kiku is lifted with the mouse, falls, lands annoyed and blushes when petted"></td>
<td width="33%"><img src="assets/demos/kiku-focus-en.webp" alt="Kiku works on a laptop under a focus timer and celebrates when the break starts"></td>
<td width="33%"><img src="assets/demos/kiku-link.webp" alt="Kiku plays catch with Reizon, the chibi of a linked friend"></td>
</tr>
<tr>
<td align="center"><b>Lift, drop and pet</b><br>She swings, falls, and has opinions about it.</td>
<td align="center"><b>Study together</b><br>Pomodoro, timer and stopwatch, with Do Not Disturb.</td>
<td align="center"><b>Play with friends</b><br>Their chibi visits your screen, and yours visits theirs.</td>
</tr>
</table>

<sub>Kiku's frames come from the app's own engine. The desktop and the windows around her are drawn for the demo, and the Pomodoro is sped up. Her lines are in Spanish, and you can rewrite them in the editor.</sub>

## Download

Get the latest version from [**Releases**](https://github.com/Vasitos/chibi-companion/releases/latest).

| System | File | How to install |
| --- | --- | --- |
| **Windows** | `ChibiCompanion-Setup-…-windows-x86_64.exe` | Open it. It does not ask for administrator rights. |
| **Windows portable** | `ChibiCompanion-Portable-…-windows-x86_64.exe` | A single file that runs without installing. |
| **Ubuntu / Debian** | `chibi-companion_…_ubuntu_amd64.deb` | `sudo apt install ./chibi-companion_*_ubuntu_amd64.deb` |
| **Arch Linux** | `chibi-companion-…-arch-x86_64.pkg.tar.zst` | `sudo pacman -U ./chibi-companion-*-arch-x86_64.pkg.tar.zst` |

There are also `.tar.gz` and `.zip` archives, and `SHA256SUMS.txt` to check your download. Fedora and macOS packages are paused for now, but you can [build the app](#build-from-source) there.

## Make it yours

<div align="center">
<img src="assets/demos/kiku-studio-en.webp" width="960" alt="In Chibi Studio, Kiku changes to her Casual Tokio outfit and the app switches to the Cozy Café theme">
</div>

**Chibi Studio** is the window where you manage everything:

- **Gallery:** choose your main chibi, change her outfit and keep up to four more on screen.
- **Extensions:** install free characters, themes, sound packs and plugins.
- **Editor:** rewrite phrases, replace poses and add animations.
- **Create character:** turn a folder of drawings into a character, and clean up white backgrounds.
- **Performance:** see the RAM and CPU in use and choose between six modes.

### Characters

| Included | Sprites | |
| --- | :---: | --- |
| **Rias** | 27 | Shy, pouty, angry, sipping tea or gaming |
| **Reizon** | 28 | Silver wolf with a purple tuft and a gamer spirit |
| **Mochi Cat** | 15 | Soft kitten with a dark hoodie |
| **Sunny Star** | 15 | Cheerful little star |

**Kiku**, the elf in the demos, is a free download in **Extensions**, along with DRX Akali and Endercito.

You can export any character as a `.chibipack` file and send it to a friend. The app checks the images, the paths and the SHA-256 of each pack, and never replaces a character you already have.

## What she does

- **Notices what you are doing.** Headphones for your music, a controller for your games, popcorn for your videos and a laptop when you open documents or code. In your chats, she peeks.
- **Helps you focus.** Study mode turns on Do Not Disturb and restores your settings when you finish.
- **Remembers your dates.** Read-only reminders from Google Calendar, Outlook, iCloud, Nextcloud, Proton or any `.ics` file.
- **Connects PCs with Chibi Link.** Up to four friends, with no accounts and no open ports. Messages use end-to-end encryption (`ChaCha20-Poly1305`). Your chibis play catch, tag, and rock paper scissors.
- **Talks through AI, if you want.** Connect Ollama, LM Studio or any OpenAI-compatible service. The app works without it.
- **Stays up to date.** The app downloads and verifies new versions and uses them the next time it starts. You can turn this off. With `.deb` and `pacman`, you update through your package manager.

The app speaks English, Spanish and Japanese.

## Controls

| Action | Result |
| --- | --- |
| **Click** | A happy gesture. In study mode, pauses or resumes the clock. |
| **Double click** | A little dance. In study mode, switches between Pomodoro, timer and stopwatch. |
| **Pet her head** | Hearts, a shy pose, or waking up from a nap. |
| **Drag and drop** | She swings, falls and bounces. |
| **Right click** | The full menu. |

## Light on your PC

The engine loads only the poses it needs and slows down when nothing is moving.

| Mode | FPS active / idle / asleep | Sprites | Poses in memory |
| --- | :---: | :---: | :---: |
| **Eco, no particles or animations** | 30 / 12 / 8 | 256 px | 4 |
| **Balanced (default)** | 60 / 20 / 15 | 512 px | 8 |
| **Smooth** | 60 / 30 / 15 | 512 px | 12 |

There are lighter modes too. The measurements and how to repeat them are in [docs/PERFORMANCE.md](docs/PERFORMANCE.md) (in Spanish).

## Build from source

You need [Rust](https://rustup.rs/). On Linux, also `pkg-config`, X11/XCB, Wayland and `libxkbcommon`.

```bash
cargo build --release
cargo test
```

| Command | What it opens |
| --- | --- |
| `ChibiCompanion` or `--studio` | Chibi Studio, the tray icon and your chibi |
| `ChibiCompanion file.chibipack` | The same, and imports that character |
| `ChibiCompanion --companion` | Only the chibi, as when the system starts |
| `ChibiCompanion --prepare-sprites <in> <out>` | Nothing: cleans and centers a folder of drawings |

Add `--character <id>` to choose the character.

## Documentation

These guides are in Spanish.

- [Features](docs/FEATURES.md)
- [Create a character](docs/CHARACTER_CREATION.md) and the [sprite standard](SPRITE_STANDARD.md)
- [Architecture](docs/ARCHITECTURE.md)
- [Performance](docs/PERFORMANCE.md) and [measuring RAM on Windows](docs/WINDOWS_RAM.md)
- [Contributing](CONTRIBUTING.md)

Extensions live in [Vasitos/chibi-extensions](https://github.com/Vasitos/chibi-extensions).

## License

The code is under the [MIT](LICENSE) license. Characters can have their own: Kiku may only be used inside official Vasitos apps.
