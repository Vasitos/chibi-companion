//! Lightweight zero-dependency alarm & notification sound engine.
//! - Built-in studio-pleasant synthesized WAV chimes (Campanita, Cristal, Campana Zen, 8-bit Chibi).
//! - Custom user audio files (.wav, .mp3, .wma) via Windows WinMM (PlaySoundW + MCI) on Windows,
//!   `afplay` on macOS, and `pw-play`/`paplay`/`aplay` on Linux.
//! - 0.00% idle CPU, zero extra crates, zero UI blocking.

use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;
use std::path::Path;

use crate::i18n::tr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AlarmSoundPreset {
    #[default]
    Chime,
    Crystal,
    ZenBell,
    Retro,
    Custom,
    Silent,
}

impl AlarmSoundPreset {
    pub const ALL: [AlarmSoundPreset; 6] = [
        AlarmSoundPreset::Chime,
        AlarmSoundPreset::Crystal,
        AlarmSoundPreset::ZenBell,
        AlarmSoundPreset::Retro,
        AlarmSoundPreset::Custom,
        AlarmSoundPreset::Silent,
    ];

    pub fn display_name(self) -> &'static str {
        match self {
            AlarmSoundPreset::Chime => tr("Campanita dulce"),
            AlarmSoundPreset::Crystal => tr("Cristal kawaii"),
            AlarmSoundPreset::ZenBell => tr("Campana zen (suave)"),
            AlarmSoundPreset::Retro => tr("Melodía chibi 8-bit"),
            AlarmSoundPreset::Custom => tr("Sonido personalizado"),
            AlarmSoundPreset::Silent => tr("Silencio (solo visual)"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundEvent {
    TimerDone,
    CalendarReminder,
    LinkMessage,
    Wellness,
    ToyCatch,
}

/// Plays the configured sound using an active `.chibisound` pack if installed,
/// falling back cleanly to `AlarmSoundPreset`.
pub fn play_event_sound_with_pack(
    sound_pack_id: Option<&str>,
    preset: AlarmSoundPreset,
    custom_path: &str,
    volume_pct: u8,
    event: SoundEvent,
) {
    if preset == AlarmSoundPreset::Silent || volume_pct == 0 {
        return;
    }
    if let Some(id) = sound_pack_id.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(installed) =
            crate::sound_packs::load_sound_pack(&crate::sound_packs::sound_packs_dir(), id)
        {
            play_installed_sound_pack(&installed, volume_pct, event);
            return;
        }
        if let Some(builtin) = crate::sound_packs::builtin_catalog()
            .into_iter()
            .find(|p| p.id == id)
        {
            play_sound_pack_manifest(&builtin, volume_pct, event);
            return;
        }
    }
    play_event_sound(preset, custom_path, volume_pct, event);
}

pub fn play_installed_sound_pack(
    pack: &crate::sound_packs::InstalledSoundPack,
    volume_pct: u8,
    event: SoundEvent,
) {
    if volume_pct == 0 {
        return;
    }
    let is_ping = matches!(
        event,
        SoundEvent::LinkMessage | SoundEvent::Wellness | SoundEvent::ToyCatch
    );
    let wav_path = if is_ping {
        pack.ping_wav_path().or_else(|| pack.timer_wav_path())
    } else {
        pack.timer_wav_path()
    };
    if let Some(path) = wav_path {
        spawn_play_custom_file(path.to_string_lossy().to_string(), volume_pct.min(100));
        return;
    }
    play_sound_pack_manifest(&pack.manifest, volume_pct, event);
}

pub fn play_sound_pack_manifest(
    manifest: &crate::sound_packs::SoundPackManifest,
    volume_pct: u8,
    event: SoundEvent,
) {
    if volume_pct == 0 {
        return;
    }
    let is_ping = matches!(
        event,
        SoundEvent::LinkMessage | SoundEvent::Wellness | SoundEvent::ToyCatch
    );
    let notes = if is_ping && !manifest.ping_notes.is_empty() {
        &manifest.ping_notes
    } else {
        &manifest.timer_notes
    };
    if notes.is_empty() {
        return;
    }
    let total_secs = notes
        .iter()
        .map(|n| n.start_s + n.dur_s)
        .fold(0.4_f32, f32::max)
        .clamp(0.25, 4.0)
        + 0.06;
    let tuple_notes: Vec<(f32, f32, f32, f32, WaveKind)> = notes
        .iter()
        .map(|n| {
            let wk = match n.wave {
                crate::sound_packs::SynthWave::Bell => WaveKind::Bell,
                crate::sound_packs::SynthWave::Crystal => WaveKind::Crystal,
                crate::sound_packs::SynthWave::Zen => WaveKind::Zen,
                crate::sound_packs::SynthWave::SoftSquare => WaveKind::SoftSquare,
                crate::sound_packs::SynthWave::WarmPad => WaveKind::WarmPad,
            };
            (n.start_s, n.dur_s, n.freq_hz, n.gain, wk)
        })
        .collect();
    let vol = (volume_pct.min(100) as f32 / 100.0) * if is_ping { 0.80 } else { 1.0 };
    let wav = synthesize_notes(&tuple_notes, total_secs, vol);
    spawn_play_wav_bytes(wav);
}

/// Plays the configured alarm or notification sound asynchronously without blocking the UI.
pub fn play_event_sound(
    preset: AlarmSoundPreset,
    custom_path: &str,
    volume_pct: u8,
    event: SoundEvent,
) {
    if preset == AlarmSoundPreset::Silent || volume_pct == 0 {
        return;
    }

    // Short gentle ping for chat, wellness, and toy catch events unless Silent.
    if matches!(
        event,
        SoundEvent::LinkMessage | SoundEvent::Wellness | SoundEvent::ToyCatch
    ) {
        let vol = (volume_pct.min(100) as f32 / 100.0) * 0.72;
        let wav = synthesize_chat_ping(vol);
        spawn_play_wav_bytes(wav);
        return;
    }

    if preset == AlarmSoundPreset::Custom {
        let trimmed = custom_path.trim().to_string();
        if !trimmed.is_empty() && Path::new(&trimmed).exists() {
            let vol = volume_pct.min(100);
            spawn_play_custom_file(trimmed, vol);
            return;
        }
        // Graceful fallback to Chime if custom file was moved/deleted
    }

    let vol = volume_pct.min(100) as f32 / 100.0;
    let effective = if preset == AlarmSoundPreset::Custom {
        AlarmSoundPreset::Chime
    } else {
        preset
    };
    let wav = synthesize_preset_wav(effective, vol);
    spawn_play_wav_bytes(wav);
}

fn synthesize_preset_wav(preset: AlarmSoundPreset, vol: f32) -> Vec<u8> {
    match preset {
        AlarmSoundPreset::Chime | AlarmSoundPreset::Custom | AlarmSoundPreset::Silent => {
            // Warm major triad bell: C5 (523.25), E5 (659.25), G5 (783.99), C6 (1046.5)
            synthesize_notes(
                &[
                    (0.00, 0.55, 523.25, 0.55, WaveKind::Bell),
                    (0.14, 0.55, 659.25, 0.55, WaveKind::Bell),
                    (0.28, 0.75, 783.99, 0.60, WaveKind::Bell),
                    (0.44, 0.90, 1046.50, 0.50, WaveKind::Bell),
                ],
                1.40,
                vol,
            )
        }
        AlarmSoundPreset::Crystal => {
            // Sparkling kawaii harp arpeggio
            synthesize_notes(
                &[
                    (0.00, 0.45, 587.33, 0.45, WaveKind::Crystal), // D5
                    (0.09, 0.45, 739.99, 0.45, WaveKind::Crystal), // F#5
                    (0.18, 0.50, 880.00, 0.50, WaveKind::Crystal), // A5
                    (0.27, 0.55, 1174.66, 0.55, WaveKind::Crystal), // D6
                    (0.38, 0.75, 1479.98, 0.45, WaveKind::Crystal), // F#6
                ],
                1.20,
                vol,
            )
        }
        AlarmSoundPreset::ZenBell => {
            // Deep calming Tibetan bowl bell (ideal for Pomodoro transitions!)
            synthesize_notes(
                &[
                    (0.00, 1.55, 392.00, 0.65, WaveKind::Zen),
                    (0.02, 1.40, 784.00, 0.22, WaveKind::Zen),
                    (0.55, 1.15, 523.25, 0.40, WaveKind::Zen),
                ],
                1.75,
                vol,
            )
        }
        AlarmSoundPreset::Retro => {
            // Cute upbeat 8-bit chibi fanfare
            synthesize_notes(
                &[
                    (0.00, 0.11, 523.25, 0.36, WaveKind::SoftSquare),
                    (0.11, 0.11, 659.25, 0.36, WaveKind::SoftSquare),
                    (0.22, 0.11, 783.99, 0.36, WaveKind::SoftSquare),
                    (0.35, 0.38, 1046.50, 0.42, WaveKind::SoftSquare),
                ],
                0.80,
                vol,
            )
        }
    }
}

fn synthesize_chat_ping(vol: f32) -> Vec<u8> {
    synthesize_notes(
        &[
            (0.00, 0.22, 659.25, 0.45, WaveKind::Crystal),
            (0.09, 0.34, 987.77, 0.45, WaveKind::Crystal),
        ],
        0.46,
        vol,
    )
}

#[derive(Clone, Copy)]
enum WaveKind {
    Bell,
    Crystal,
    Zen,
    SoftSquare,
    WarmPad,
}

fn synthesize_notes(notes: &[(f32, f32, f32, f32, WaveKind)], total_secs: f32, vol: f32) -> Vec<u8> {
    const SAMPLE_RATE: u32 = 22_050;
    let total_samples = (total_secs * SAMPLE_RATE as f32).ceil() as usize;
    let mut mix = vec![0.0f32; total_samples];

    for &(start_s, dur_s, freq, gain, kind) in notes {
        let i0 = (start_s * SAMPLE_RATE as f32) as usize;
        let len = (dur_s * SAMPLE_RATE as f32) as usize;
        for k in 0..len {
            let idx = i0 + k;
            if idx >= total_samples {
                break;
            }
            let t = k as f32 / SAMPLE_RATE as f32;
            let attack = (t / 0.010).min(1.0);
            let env = match kind {
                WaveKind::Bell => attack * (-t * 4.2).exp(),
                WaveKind::Crystal => attack * (-t * 5.6).exp(),
                WaveKind::Zen => (t / 0.030).min(1.0) * (-t * 2.1).exp(),
                WaveKind::SoftSquare => {
                    let tail = if t > dur_s - 0.025 {
                        ((dur_s - t) / 0.025).max(0.0)
                    } else {
                        1.0
                    };
                    attack * tail
                }
                WaveKind::WarmPad => (t / 0.045).min(1.0) * (-t * 2.4).exp(),
            };
            let phase = TAU * freq * t;
            let s = match kind {
                WaveKind::Bell => {
                    phase.sin() * 0.72 + (phase * 2.0).sin() * 0.22 + (phase * 3.0).sin() * 0.06
                }
                WaveKind::Crystal => {
                    phase.sin() * 0.65
                        + (phase * 2.0).sin() * 0.20
                        + (phase * 4.0).sin() * 0.10
                }
                WaveKind::Zen => {
                    phase.sin() * 0.78 + (phase * 2.756).sin() * 0.14 + (phase * 0.5).sin() * 0.08
                }
                WaveKind::SoftSquare => {
                    // Warm band-limited square (1st + 3rd + 5th harmonics)
                    phase.sin() * 0.75 + (phase * 3.0).sin() * 0.20 + (phase * 5.0).sin() * 0.08
                }
                WaveKind::WarmPad => {
                    phase.sin() * 0.80 + (phase * 2.0).sin() * 0.15 + (phase * 3.0).sin() * 0.05
                }
            };
            mix[idx] += s * env * gain * vol;
        }
    }

    encode_pcm16_wav(&mix, SAMPLE_RATE)
}

fn encode_pcm16_wav(samples: &[f32], sample_rate: u32) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM format
    out.extend_from_slice(&1u16.to_le_bytes()); // Mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes()); // Byte rate
    out.extend_from_slice(&2u16.to_le_bytes()); // Block align
    out.extend_from_slice(&16u16.to_le_bytes()); // Bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for &s in samples {
        let clamped = s.clamp(-0.96, 0.96);
        let v = (clamped * 32767.0) as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

#[cfg(target_os = "windows")]
mod imp {
    use std::ffi::c_void;
    use std::thread;

    const SND_SYNC: u32 = 0x0000;
    const SND_NODEFAULT: u32 = 0x0002;
    const SND_MEMORY: u32 = 0x0004;

    #[link(name = "winmm")]
    extern "system" {
        fn PlaySoundW(psz_sound: *const c_void, hmod: *mut c_void, fdw_sound: u32) -> i32;
        fn mciSendStringW(
            lpsz_command: *const u16,
            lpsz_return_string: *mut u16,
            cch_return: u32,
            hwnd_callback: *mut c_void,
        ) -> u32;
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn spawn_play_wav_bytes(wav: Vec<u8>) {
        let _ = thread::Builder::new()
            .name("chibi-sound".to_string())
            .spawn(move || unsafe {
                let _ = PlaySoundW(
                    wav.as_ptr() as *const c_void,
                    std::ptr::null_mut(),
                    SND_MEMORY | SND_SYNC | SND_NODEFAULT,
                );
            });
    }

    pub fn spawn_play_custom_file(path: String, volume_pct: u8) {
        let _ = thread::Builder::new()
            .name("chibi-sound-custom".to_string())
            .spawn(move || unsafe {
                // Sanitize path against quotes so MCI command string is strictly safe
                let safe_path = path.replace('"', "");
                let alias = "chibialarm";
                let close_cmd = to_wide(&format!("close {alias}"));
                let _ = mciSendStringW(close_cmd.as_ptr(), std::ptr::null_mut(), 0, std::ptr::null_mut());

                let open_cmd = to_wide(&format!("open \"{safe_path}\" alias {alias}"));
                if mciSendStringW(open_cmd.as_ptr(), std::ptr::null_mut(), 0, std::ptr::null_mut())
                    == 0
                {
                    let vol_mci = (volume_pct.min(100) as u32) * 10;
                    let vol_cmd = to_wide(&format!("setaudio {alias} volume to {vol_mci}"));
                    let _ = mciSendStringW(
                        vol_cmd.as_ptr(),
                        std::ptr::null_mut(),
                        0,
                        std::ptr::null_mut(),
                    );
                    let play_cmd = to_wide(&format!("play {alias} wait"));
                    let _ = mciSendStringW(
                        play_cmd.as_ptr(),
                        std::ptr::null_mut(),
                        0,
                        std::ptr::null_mut(),
                    );
                    let _ = mciSendStringW(
                        close_cmd.as_ptr(),
                        std::ptr::null_mut(),
                        0,
                        std::ptr::null_mut(),
                    );
                }
            });
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use std::process::Command;
    use std::thread;

    pub fn spawn_play_wav_bytes(wav: Vec<u8>) {
        let _ = thread::Builder::new()
            .name("chibi-sound".to_string())
            .spawn(move || {
                let tmp = std::env::temp_dir().join("chibi_companion_chime.wav");
                if std::fs::write(&tmp, &wav).is_ok() {
                    play_path_unix(tmp.to_string_lossy().as_ref(), 100);
                }
            });
    }

    pub fn spawn_play_custom_file(path: String, volume_pct: u8) {
        let _ = thread::Builder::new()
            .name("chibi-sound-custom".to_string())
            .spawn(move || {
                play_path_unix(&path, volume_pct);
            });
    }

    /// `volume_pct` is extra attenuation; built-in sounds already carry theirs.
    fn play_path_unix(path: &str, volume_pct: u8) {
        let volume = f32::from(volume_pct.min(100)) / 100.0;
        #[cfg(target_os = "macos")]
        {
            let volume = volume.to_string();
            if Command::new("afplay")
                .args(["-v", &volume, path])
                .status()
                .is_ok()
            {
                return;
            }
        }
        #[cfg(target_os = "linux")]
        {
            // aplay has no volume option; it is only the last resort.
            for (cmd, option) in [
                ("pw-play", Some(format!("--volume={volume}"))),
                ("paplay", Some(format!("--volume={}", (volume * 65536.0) as u32))),
                ("aplay", None),
            ] {
                // pw-play would read "0.5" as 0 where decimals use a comma.
                let mut player = Command::new(cmd);
                player.env("LC_ALL", "C").args(option).arg(path);
                if player.status().is_ok() {
                    return;
                }
            }
        }
        eprint!("\x07");
    }
}

use imp::{spawn_play_custom_file, spawn_play_wav_bytes};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthesizes_valid_pcm16_wav_headers_for_all_presets() {
        for preset in [
            AlarmSoundPreset::Chime,
            AlarmSoundPreset::Crystal,
            AlarmSoundPreset::ZenBell,
            AlarmSoundPreset::Retro,
        ] {
            let wav = synthesize_preset_wav(preset, 0.75);
            assert!(wav.len() > 1000);
            assert_eq!(&wav[0..4], b"RIFF");
            assert_eq!(&wav[8..12], b"WAVE");
            assert_eq!(&wav[36..40], b"data");
        }
    }
}
