//! Non-blocking Windows music & media playback detector in pure Rust.
//! Combines:
//!  1. WinRT GlobalSystemMediaTransportControls (GSMTC) — works across all audio output devices.
//!  2. Multi-device Windows Core Audio (IAudioMeterInformation) for real-time audio peak energy.

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{
    eRender, IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
};

#[derive(Debug, Clone, Default)]
pub struct MusicStatus {
    pub is_playing: bool,
    pub peak: f32,
    pub source: String,
    pub title: String,
    pub sessions_found: u32,
}

pub struct WindowsMusicDetector {
    status: Arc<Mutex<MusicStatus>>,
    stop_flag: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl WindowsMusicDetector {
    pub fn start(poll_interval: Duration, stop_grace: Duration) -> Self {
        let status = Arc::new(Mutex::new(MusicStatus::default()));
        let stop_flag = Arc::new(AtomicBool::new(false));

        let status_bg = Arc::clone(&status);
        let stop_bg = Arc::clone(&stop_flag);

        let handle = thread::Builder::new()
            .name("music-detector".to_string())
            .spawn(move || {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }

                let mut last_active: Option<Instant> = None;

                while !stop_bg.load(Ordering::Relaxed) {
                    let (gsmtc_playing, source, title, sessions_found) = probe_gsmtc();
                    let peak = probe_all_render_peaks();

                    let now = Instant::now();
                    let effective_playing = if gsmtc_playing {
                        last_active = Some(now);
                        true
                    } else if let Some(prev) = last_active {
                        now.duration_since(prev) < stop_grace
                    } else {
                        false
                    };

                    let next = MusicStatus {
                        is_playing: effective_playing,
                        peak: if effective_playing {
                            if peak > 0.01 {
                                peak
                            } else {
                                0.55
                            }
                        } else {
                            0.0
                        },
                        source: if effective_playing { source } else { String::new() },
                        title: if effective_playing { title } else { String::new() },
                        sessions_found,
                    };

                    if let Ok(mut guard) = status_bg.lock() {
                        *guard = next;
                    }

                    let mut waited = Duration::ZERO;
                    let step = Duration::from_millis(120);
                    while waited < poll_interval && !stop_bg.load(Ordering::Relaxed) {
                        thread::sleep(step.min(poll_interval - waited));
                        waited += step;
                    }
                }

                unsafe {
                    CoUninitialize();
                }
            })
            .ok();

        Self {
            status,
            stop_flag,
            handle,
        }
    }

    pub fn get_status(&self) -> MusicStatus {
        self.status
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for WindowsMusicDetector {
    fn drop(&mut self) {
        self.stop();
    }
}

fn probe_gsmtc() -> (bool, String, String, u32) {
    let mgr_op = match GlobalSystemMediaTransportControlsSessionManager::RequestAsync() {
        Ok(op) => op,
        Err(_) => return (false, String::new(), String::new(), 0),
    };
    let manager = match mgr_op.get() {
        Ok(m) => m,
        Err(_) => return (false, String::new(), String::new(), 0),
    };

    let count = manager
        .GetSessions()
        .ok()
        .and_then(|s| s.Size().ok())
        .unwrap_or(0);

    if let Ok(cur) = manager.GetCurrentSession() {
        if let Some((src, title)) = check_session(&cur) {
            return (true, src, title, count.max(1));
        }
    }

    if let Ok(sessions) = manager.GetSessions() {
        for i in 0..count {
            if let Ok(session) = sessions.GetAt(i) {
                if let Some((src, title)) = check_session(&session) {
                    return (true, src, title, count);
                }
            }
        }
    }

    (false, String::new(), String::new(), count)
}

fn check_session(
    session: &windows::Media::Control::GlobalSystemMediaTransportControlsSession,
) -> Option<(String, String)> {
    let info = session.GetPlaybackInfo().ok()?;
    let status = info.PlaybackStatus().ok()?;
    if status != GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing {
        return None;
    }
    let src = session
        .SourceAppUserModelId()
        .map(|s| s.to_string())
        .unwrap_or_default();
    let title = session
        .TryGetMediaPropertiesAsync()
        .ok()
        .and_then(|op| op.get().ok())
        .and_then(|props| props.Title().ok())
        .map(|s| s.to_string())
        .unwrap_or_default();
    Some((src, title))
}

fn probe_all_render_peaks() -> f32 {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            match CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) {
                Ok(e) => e,
                Err(_) => return 0.0,
            };
        let collection = match enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) {
            Ok(c) => c,
            Err(_) => return 0.0,
        };
        let count = match collection.GetCount() {
            Ok(n) => n,
            Err(_) => return 0.0,
        };

        let mut max_peak: f32 = 0.0;
        for i in 0..count {
            if let Ok(device) = collection.Item(i) {
                if let Ok(meter) = device.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None) {
                    if let Ok(p) = meter.GetPeakValue() {
                        if p > max_peak {
                            max_peak = p;
                        }
                    }
                }
            }
        }
        max_peak
    }
}
