//! Optional desktop Weather & Air Quality monitor powered by keyless Open-Meteo HTTPS APIs.
//! Sleeps on a `Condvar` (zero polling, zero CPU when disabled or waiting between 30-min checks).
//! Alerts the user via speech bubble when UV/sun, rain/storm, or air pollution (AQI) is notable.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::http_client;
use crate::i18n::{tr, trf};

const USER_AGENT: &str = "ChibiCompanion-Weather/1.0";
const REFRESH_INTERVAL: Duration = Duration::from_secs(30 * 60);
const MAX_JSON_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WeatherConfig {
    pub enabled: bool,
    /// Optional city name (e.g. "Bogotá", "Madrid", "Tokyo"). Empty = approximate IP location.
    pub city: String,
    pub alert_sun: bool,
    pub alert_rain: bool,
    pub alert_pollution: bool,
    pub particles_enabled: bool,
}

impl Default for WeatherConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            city: String::new(),
            alert_sun: true,
            alert_rain: true,
            alert_pollution: true,
            particles_enabled: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WeatherKind {
    #[default]
    Clear,
    Cloudy,
    Rain,
    Storm,
    Snow,
}

impl WeatherKind {
    pub fn from_wmo(code: i32) -> Self {
        match code {
            0 | 1 => WeatherKind::Clear,
            2 | 3 | 45 | 48 => WeatherKind::Cloudy,
            51..=67 | 80..=82 => WeatherKind::Rain,
            71..=77 | 85 | 86 => WeatherKind::Snow,
            95..=99 => WeatherKind::Storm,
            _ => WeatherKind::Cloudy,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            WeatherKind::Clear => tr("Despejado"),
            WeatherKind::Cloudy => tr("Nublado"),
            WeatherKind::Rain => tr("Lluvia"),
            WeatherKind::Storm => tr("Tormenta"),
            WeatherKind::Snow => tr("Nieve"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct WeatherSnapshot {
    pub city_label: String,
    pub temp_c: f32,
    pub uv_index: f32,
    pub us_aqi: Option<u32>,
    pub pm2_5: Option<f32>,
    pub kind: WeatherKind,
    pub is_day: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeatherAlertKind {
    Pollution,
    Rain,
    Sun,
    Cold,
}

/// Evaluates whether the current weather/air-quality snapshot warrants a friendly advisory.
pub fn weather_advisory(
    snap: &WeatherSnapshot,
    cfg: &WeatherConfig,
) -> Option<(WeatherAlertKind, String)> {
    let temp_round = snap.temp_c.round() as i32;

    if cfg.alert_pollution {
        if let Some(aqi) = snap.us_aqi {
            if aqi >= 101 {
                return Some((
                    WeatherAlertKind::Pollution,
                    trf(
                        "Hay contaminación en el aire hoy (AQI {0}) — evita esfuerzo afuera y cierra ventanas.",
                        &[&aqi],
                    ),
                ));
            }
        } else if let Some(pm) = snap.pm2_5 {
            if pm >= 35.5 {
                let pm_i = pm.round() as i32;
                return Some((
                    WeatherAlertKind::Pollution,
                    trf(
                        "Calidad del aire baja hoy (PM2.5 {0}) — mejor ventilar poco y evitar ejercicio afuera.",
                        &[&pm_i],
                    ),
                ));
            }
        }
    }

    if cfg.alert_rain && matches!(snap.kind, WeatherKind::Rain | WeatherKind::Storm) {
        return Some((
            WeatherAlertKind::Rain,
            trf(
                "Está lloviendo afuera ({0}°C) — si vas a salir, lleva paraguas.",
                &[&temp_round],
            ),
        ));
    }

    if cfg.alert_sun
        && (snap.uv_index >= 6.0 || (snap.kind == WeatherKind::Clear && snap.is_day && snap.temp_c >= 30.0))
    {
        let uv_i = snap.uv_index.round() as i32;
        return Some((
            WeatherAlertKind::Sun,
            trf(
                "Hace mucho sol hoy (UV {0}, {1}°C) — ponte bloqueador y toma agua.",
                &[&uv_i, &temp_round],
            ),
        ));
    }

    if snap.kind == WeatherKind::Snow || snap.temp_c <= 8.0 {
        return Some((
            WeatherAlertKind::Cold,
            trf(
                "Hace frío afuera ({0}°C) — abrígate bien si vas a salir.",
                &[&temp_round],
            ),
        ));
    }

    None
}

/// Fetches a live snapshot synchronously (called from background thread or Studio test button).
pub fn fetch_weather_snapshot(city_query: &str) -> Result<WeatherSnapshot, String> {
    let (lat, lon, city_label) = resolve_coordinates(city_query)?;

    let weather_url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat:.4}&longitude={lon:.4}&current=temperature_2m,weather_code,is_day,uv_index"
    );
    let weather_raw = http_client::get_text(&weather_url, USER_AGENT, MAX_JSON_BYTES, 10_000)
        .ok_or_else(|| tr("No se pudo consultar el clima").to_string())?;
    let wjson: serde_json::Value =
        serde_json::from_str(&weather_raw).map_err(|e| e.to_string())?;
    let cur = &wjson["current"];
    let temp_c = cur["temperature_2m"].as_f64().unwrap_or(20.0) as f32;
    let wmo = cur["weather_code"].as_i64().unwrap_or(0) as i32;
    let is_day = cur["is_day"].as_i64().unwrap_or(1) != 0;
    let uv_index = cur["uv_index"].as_f64().unwrap_or(0.0) as f32;

    // Air Quality (best effort: never fail weather if AQI endpoint is temporarily unavailable)
    let aqi_url = format!(
        "https://air-quality-api.open-meteo.com/v1/air-quality?latitude={lat:.4}&longitude={lon:.4}&current=us_aqi,pm2_5"
    );
    let (us_aqi, pm2_5) = http_client::get_text(&aqi_url, USER_AGENT, MAX_JSON_BYTES, 8_000)
        .and_then(|txt| serde_json::from_str::<serde_json::Value>(&txt).ok())
        .map(|val| {
            let ac = &val["current"];
            let aqi = ac["us_aqi"].as_u64().map(|v| v as u32);
            let pm = ac["pm2_5"].as_f64().map(|v| v as f32);
            (aqi, pm)
        })
        .unwrap_or((None, None));

    Ok(WeatherSnapshot {
        city_label,
        temp_c,
        uv_index,
        us_aqi,
        pm2_5,
        kind: WeatherKind::from_wmo(wmo),
        is_day,
    })
}

fn resolve_coordinates(city_query: &str) -> Result<(f64, f64, String), String> {
    let trimmed = city_query.trim();
    if !trimmed.is_empty() {
        let encoded = url_encode_simple(trimmed);
        let url = format!(
            "https://geocoding-api.open-meteo.com/v1/search?name={encoded}&count=1&format=json"
        );
        let raw = http_client::get_text(&url, USER_AGENT, MAX_JSON_BYTES, 10_000)
            .ok_or_else(|| tr("No se pudo buscar la ciudad").to_string())?;
        let json: serde_json::Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        let first = json["results"]
            .as_array()
            .and_then(|arr| arr.first())
            .ok_or_else(|| tr("Ciudad no encontrada").to_string())?;
        let lat = first["latitude"]
            .as_f64()
            .ok_or_else(|| tr("Coordenadas no válidas").to_string())?;
        let lon = first["longitude"]
            .as_f64()
            .ok_or_else(|| tr("Coordenadas no válidas").to_string())?;
        let name = first["name"].as_str().unwrap_or(trimmed).to_string();
        return Ok((lat, lon, name));
    }

    // Approximate IP-based location when city is left blank
    let raw = http_client::get_text("https://get.geojs.io/v1/ip/geo.json", USER_AGENT, 64 * 1024, 8_000)
        .ok_or_else(|| tr("Indica tu ciudad para consultar el clima").to_string())?;
    let json: serde_json::Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let lat = json["latitude"]
        .as_str()
        .and_then(|s| s.parse::<f64>().ok())
        .or_else(|| json["latitude"].as_f64())
        .ok_or_else(|| tr("Indica tu ciudad para consultar el clima").to_string())?;
    let lon = json["longitude"]
        .as_str()
        .and_then(|s| s.parse::<f64>().ok())
        .or_else(|| json["longitude"].as_f64())
        .ok_or_else(|| tr("Indica tu ciudad para consultar el clima").to_string())?;
    let city = json["city"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("Local")
        .to_string();
    Ok((lat, lon, city))
}

fn url_encode_simple(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else if b == b' ' {
            out.push_str("%20");
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

struct SharedWeather {
    config: WeatherConfig,
    latest: Option<WeatherSnapshot>,
    pending_alert: Option<(WeatherAlertKind, String)>,
    last_alert_kind: Option<WeatherAlertKind>,
    wake_seq: u64,
}

/// Condvar-backed background weather monitor (0 CPU while sleeping).
pub struct WeatherMonitor {
    shared: Arc<(Mutex<SharedWeather>, Condvar)>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl WeatherMonitor {
    pub fn start(initial: WeatherConfig) -> Self {
        let shared = Arc::new((
            Mutex::new(SharedWeather {
                config: initial,
                latest: None,
                pending_alert: None,
                last_alert_kind: None,
                wake_seq: 0,
            }),
            Condvar::new(),
        ));
        let stop = Arc::new(AtomicBool::new(false));

        let s_clone = Arc::clone(&shared);
        let stop_clone = Arc::clone(&stop);
        let handle = thread::Builder::new()
            .name("chibi-weather".into())
            .spawn(move || {
                let mut seen_seq = u64::MAX;
                while !stop_clone.load(Ordering::Relaxed) {
                    let (cfg, cur_seq) = {
                        let (lock, cvar) = &*s_clone;
                        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                        if !guard.config.enabled {
                            // Sleep indefinitely until enabled or stopped
                            let target = guard.wake_seq;
                            guard = cvar
                                .wait_while(guard, |st| {
                                    !stop_clone.load(Ordering::Relaxed)
                                        && (!st.config.enabled && st.wake_seq == target)
                                })
                                .unwrap_or_else(|e| e.into_inner());
                            if stop_clone.load(Ordering::Relaxed) {
                                break;
                            }
                        }
                        (guard.config.clone(), guard.wake_seq)
                    };

                    if cfg.enabled {
                        if let Ok(snap) = fetch_weather_snapshot(&cfg.city) {
                            let advisory = weather_advisory(&snap, &cfg);
                            let (lock, _) = &*s_clone;
                            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                            guard.latest = Some(snap);
                            if let Some((kind, msg)) = advisory {
                                if guard.last_alert_kind != Some(kind) || seen_seq != cur_seq {
                                    guard.last_alert_kind = Some(kind);
                                    guard.pending_alert = Some((kind, msg));
                                }
                            }
                        }
                        seen_seq = cur_seq;
                    }

                    let (lock, cvar) = &*s_clone;
                    let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                    let _ = cvar.wait_timeout_while(guard, REFRESH_INTERVAL, |st| {
                        !stop_clone.load(Ordering::Relaxed) && st.wake_seq == cur_seq
                    });
                }
            })
            .ok();

        Self {
            shared,
            stop,
            handle,
        }
    }

    pub fn update_config(&self, cfg: WeatherConfig) {
        let (lock, cvar) = &*self.shared;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let changed = guard.config != cfg;
        if changed {
            if !cfg.enabled {
                guard.latest = None;
                guard.pending_alert = None;
                guard.last_alert_kind = None;
            }
            guard.config = cfg;
            guard.wake_seq = guard.wake_seq.wrapping_add(1);
            cvar.notify_all();
        }
    }

    pub fn latest(&self) -> Option<WeatherSnapshot> {
        let (lock, _) = &*self.shared;
        lock.lock().unwrap_or_else(|e| e.into_inner()).latest.clone()
    }

    pub fn take_pending_alert(&self) -> Option<(WeatherAlertKind, String)> {
        let (lock, _) = &*self.shared;
        lock.lock()
            .unwrap_or_else(|e| e.into_inner())
            .pending_alert
            .take()
    }
}

impl Drop for WeatherMonitor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let (lock, cvar) = &*self.shared;
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        cvar.notify_all();
        drop(_guard);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prioritizes_pollution_then_rain_then_sun() {
        let cfg = WeatherConfig {
            enabled: true,
            ..Default::default()
        };
        let polluted = WeatherSnapshot {
            city_label: "Test".into(),
            temp_c: 32.0,
            uv_index: 9.0,
            us_aqi: Some(140),
            pm2_5: Some(55.0),
            kind: WeatherKind::Rain,
            is_day: true,
        };
        assert_eq!(
            weather_advisory(&polluted, &cfg).map(|(k, _)| k),
            Some(WeatherAlertKind::Pollution)
        );

        let rainy = WeatherSnapshot {
            us_aqi: Some(35),
            pm2_5: Some(8.0),
            ..polluted.clone()
        };
        assert_eq!(
            weather_advisory(&rainy, &cfg).map(|(k, _)| k),
            Some(WeatherAlertKind::Rain)
        );

        let sunny = WeatherSnapshot {
            kind: WeatherKind::Clear,
            ..rainy
        };
        assert_eq!(
            weather_advisory(&sunny, &cfg).map(|(k, _)| k),
            Some(WeatherAlertKind::Sun)
        );
    }
}
