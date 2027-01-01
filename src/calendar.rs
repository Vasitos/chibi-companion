//! Universal, read-only, privacy-first Calendar & Important Dates monitor.
//! Supports ANY calendar provider via standard RFC 5545 iCalendar (`.ics`) HTTPS feeds
//! (Google Calendar, Outlook/Microsoft 365, Apple iCloud, Nextcloud, Proton, Canvas, etc.),
//! local `.ics` files, and local manual important dates.
//!
//! Security & efficiency guarantees:
//! - Strictly read-only (never asks for passwords or OAuth write tokens).
//! - Remote feeds MUST use `https://` and block localhost/private-network SSRF targets.
//! - Response size strictly capped at 4 MB with 10-second timeout.
//! - Polls remote feeds only every 15 minutes (0.00% idle CPU).
//! - Zero external date-library dependencies (pure Rust civil-date calendar math).

use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::i18n::{tr, trf};

const MAX_ICS_BYTES: u64 = 4 * 1024 * 1024;
const REMOTE_POLL_INTERVAL: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SimpleDate {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl SimpleDate {
    pub fn from_ymd(year: i32, month: u32, day: u32) -> Option<Self> {
        if !(1..=12).contains(&month) || day == 0 {
            return None;
        }
        let max_d = days_in_month(year, month);
        if day > max_d {
            return None;
        }
        Some(Self { year, month, day })
    }

    pub fn to_epoch_days(self) -> i64 {
        days_from_civil(self.year, self.month, self.day)
    }

    pub fn days_until(self, other: Self) -> i64 {
        other.to_epoch_days() - self.to_epoch_days()
    }
}

fn is_leap_year(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0)
}

pub fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(y) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Howard Hinnant's exact civil-to-days algorithm (days since 1970-01-01).
fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let y = (year as i64) - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = month as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + (day as u64) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + (doe as i64) - 719468
}

/// Exact inverse of `days_from_civil`.
fn civil_from_days(z: i64) -> SimpleDate {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = (y + if m <= 2 { 1 } else { 0 }) as i32;
    SimpleDate {
        year,
        month: m as u32,
        day: d as u32,
    }
}

/// Current local `(date, hour, minute)` and local UTC offset in seconds.
pub(crate) fn local_now_and_offset() -> (SimpleDate, u32, u32, i64) {
    let utc_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    #[cfg(target_os = "windows")]
    {
        use windows::Win32::System::SystemInformation::GetLocalTime;
        let st = unsafe { GetLocalTime() };
        let local_date = SimpleDate {
            year: st.wYear as i32,
            month: st.wMonth as u32,
            day: st.wDay as u32,
        };
        let local_secs = local_date.to_epoch_days() * 86400
            + (st.wHour as i64) * 3600
            + (st.wMinute as i64) * 60
            + (st.wSecond as i64);
        // Round offset to nearest 15 minutes to avoid sub-second jitter
        let raw_off = local_secs - utc_secs;
        let rounded_off = ((raw_off + if raw_off >= 0 { 450 } else { -450 }) / 900) * 900;
        return (local_date, st.wHour as u32, st.wMinute as u32, rounded_off);
    }

    #[cfg(not(target_os = "windows"))]
    {
        let t = utc_secs as libc::time_t;
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        // On failure `tm` stays zeroed: offset 0, i.e. plain UTC.
        unsafe { libc::localtime_r(&t, &mut tm) };
        let offset = tm.tm_gmtoff as i64;
        let local = utc_secs + offset;
        let rem = local.rem_euclid(86400) as u32;
        (
            civil_from_days(local.div_euclid(86400)),
            rem / 3600,
            (rem % 3600) / 60,
            offset,
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CustomImportantDate {
    /// Format `YYYY-MM-DD` (or `MM-DD` for yearly events).
    pub date: String,
    pub title: String,
    #[serde(default = "default_true")]
    pub yearly: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone)]
pub struct CalendarEvent {
    pub title: String,
    pub date: SimpleDate,
    /// `Some((hour, min))` in local time for timed events, `None` for all-day events.
    pub time_hm: Option<(u32, u32)>,
    pub yearly: bool,
}

impl CalendarEvent {
    /// Returns the next occurrence date on or after `today`.
    pub fn next_occurrence_date(&self, today: SimpleDate) -> Option<SimpleDate> {
        if !self.yearly {
            return if self.date >= today {
                Some(self.date)
            } else {
                None
            };
        }
        let m = self.date.month;
        let d = self.date.day;
        let this_year = SimpleDate::from_ymd(today.year, m, d)
            .or_else(|| SimpleDate::from_ymd(today.year, 2, 28))?;
        if this_year >= today {
            Some(this_year)
        } else {
            SimpleDate::from_ymd(today.year + 1, m, d)
                .or_else(|| SimpleDate::from_ymd(today.year + 1, 2, 28))
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct CalendarConfig {
    pub ics_sources: Vec<String>,
    pub custom_dates: Vec<CustomImportantDate>,
    pub enabled: bool,
}

pub struct CalendarMonitor {
    config: Arc<Mutex<CalendarConfig>>,
    events: Arc<Mutex<Vec<CalendarEvent>>>,
    reminders: Arc<Mutex<VecDeque<String>>>,
    /// `(stopped, force_refresh)` signaled via `Condvar` for zero-wakeup idle sleep.
    wake: Arc<(Mutex<(bool, bool)>, Condvar)>,
    handle: Option<JoinHandle<()>>,
}

impl CalendarMonitor {
    pub fn start(initial: CalendarConfig) -> Self {
        let config = Arc::new(Mutex::new(initial));
        let events = Arc::new(Mutex::new(Vec::<CalendarEvent>::new()));
        let reminders = Arc::new(Mutex::new(VecDeque::<String>::new()));
        let wake = Arc::new((Mutex::new((false, true)), Condvar::new()));

        let cfg_bg = Arc::clone(&config);
        let ev_bg = Arc::clone(&events);
        let rem_bg = Arc::clone(&reminders);
        let wake_bg = Arc::clone(&wake);

        let handle = thread::Builder::new()
            .name("calendar-monitor".to_string())
            .spawn(move || {
                let mut last_fetch: Option<Instant> = None;
                let mut fired_keys: HashSet<String> = HashSet::new();

                loop {
                    let (stopped, force_refresh) = {
                        let Ok(mut state) = wake_bg.0.lock() else {
                            break;
                        };
                        let stopped = state.0;
                        let force = state.1;
                        state.1 = false;
                        (stopped, force)
                    };
                    if stopped {
                        break;
                    }

                    let cfg = cfg_bg.lock().map(|g| g.clone()).unwrap_or_default();

                    if cfg.enabled {
                        let need_fetch = force_refresh
                            || last_fetch
                                .map(|t| t.elapsed() >= REMOTE_POLL_INTERVAL)
                                .unwrap_or(true);

                        if need_fetch {
                            let loaded = load_all_events(&cfg);
                            if let Ok(mut g) = ev_bg.lock() {
                                *g = loaded;
                            }
                            last_fetch = Some(Instant::now());
                        }

                        if let Ok(list) = ev_bg.lock() {
                            let due = collect_due_reminders(&list, &mut fired_keys);
                            if !due.is_empty() {
                                if let Ok(mut q) = rem_bg.lock() {
                                    for msg in due {
                                        if q.len() < 8 {
                                            q.push_back(msg);
                                        }
                                    }
                                }
                            }
                        }
                    }

                    let (lock, cvar) = &*wake_bg;
                    let Ok(guard) = lock.lock() else {
                        break;
                    };
                    let Ok((state_guard, _)) = cvar.wait_timeout_while(
                        guard,
                        Duration::from_secs(20),
                        |state| !state.0 && !state.1,
                    ) else {
                        break;
                    };
                    if state_guard.0 {
                        break;
                    }
                }
            })
            .ok();

        Self {
            config,
            events,
            reminders,
            wake,
            handle,
        }
    }

    #[allow(dead_code)]
    pub fn update_config(&self, next: CalendarConfig) {
        if let Ok(mut g) = self.config.lock() {
            *g = next;
        }
        let (lock, cvar) = &*self.wake;
        if let Ok(mut state) = lock.lock() {
            state.1 = true;
        }
        cvar.notify_all();
    }

    pub fn pop_reminder(&self) -> Option<String> {
        self.reminders.lock().ok()?.pop_front()
    }

    #[allow(dead_code)]
    pub fn upcoming_summary(&self, max_items: usize) -> String {
        let (today, _, _, _) = local_now_and_offset();
        let list = self.events.lock().map(|g| g.clone()).unwrap_or_default();

        let mut upcoming: Vec<(SimpleDate, Option<(u32, u32)>, String)> = list
            .into_iter()
            .filter_map(|ev| {
                let d = ev.next_occurrence_date(today)?;
                if today.days_until(d) <= 60 {
                    Some((d, ev.time_hm, ev.title))
                } else {
                    None
                }
            })
            .collect();

        upcoming.sort_by_key(|(d, hm, _)| (*d, hm.unwrap_or((0, 0))));
        if upcoming.is_empty() {
            return tr("No hay eventos próximos en los siguientes 60 días.\n\nAgrega una URL .ics (Google Calendar, Outlook, iCloud, Nextcloud) o una fecha importante desde el menú.").to_string();
        }

        let mut out = String::from(tr("Próximos eventos y fechas importantes:\n\n"));
        for (d, hm, title) in upcoming.into_iter().take(max_items) {
            let days = today.days_until(d);
            let when = match days {
                0 => tr("HOY").to_string(),
                1 => tr("MAÑANA").to_string(),
                n => trf("En {0} días ({1}/{2})", &[&n, &format!("{:02}", d.day), &format!("{:02}", d.month)]),
            };
            if let Some((h, m)) = hm {
                out.push_str(&trf("• {0} a las {1} — {2}\n", &[&when, &format!("{h:02}:{m:02}"), &title]));
            } else {
                out.push_str(&format!("• {} — {}\n", when, title));
            }
        }
        out
    }

    pub fn stop(&mut self) {
        let (lock, cvar) = &*self.wake;
        if let Ok(mut state) = lock.lock() {
            state.0 = true;
        }
        cvar.notify_all();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for CalendarMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Validates that a remote calendar URL uses HTTPS (auto-converting `webcal://` -> `https://`)
/// and does not target private/loopback hosts.
pub fn validate_safe_https_url(url: &str) -> Result<String, &'static str> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err(tr("La URL está vacía."));
    }
    let normalized = if trimmed.get(..9).is_some_and(|prefix| prefix.eq_ignore_ascii_case("webcal://")) {
        format!("https://{}", &trimmed[9..])
    } else {
        trimmed.to_string()
    };
    let lower = normalized.to_ascii_lowercase();
    if !lower.starts_with("https://") {
        return Err(tr("Por seguridad, las URLs deben empezar con https:// (o webcal://)"));
    }
    let rest = &lower["https://".len()..];
    let host_port = rest.split('/').next().unwrap_or("");
    let host = host_port
        .split('@')
        .next_back()
        .unwrap_or("")
        .trim_start_matches('[')
        .split(']')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("");

    if host.is_empty()
        || host == "localhost"
        || host.ends_with(".local")
        || host == "127.0.0.1"
        || host == "::1"
        || host == "0.0.0.0"
        || host.starts_with("10.")
        || host.starts_with("192.168.")
        || host.starts_with("169.254.")
        || host.starts_with("172.16.")
        || host.starts_with("172.17.")
        || host.starts_with("172.18.")
        || host.starts_with("172.19.")
        || host.starts_with("172.2")
        || host.starts_with("172.30.")
        || host.starts_with("172.31.")
    {
        return Err(tr("Host no permitido por seguridad (red local/privada bloqueada)."));
    }
    Ok(normalized)
}

fn load_all_events(cfg: &CalendarConfig) -> Vec<CalendarEvent> {
    let mut out = Vec::new();
    let (_, _, _, tz_offset) = local_now_and_offset();

    for item in &cfg.custom_dates {
        if let Some(ev) = parse_custom_date(item) {
            out.push(ev);
        }
    }

    for src in &cfg.ics_sources {
        let trimmed = src.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.to_ascii_lowercase().starts_with("https://") {
            if validate_safe_https_url(trimmed).is_ok() {
                if let Some(body) = fetch_https_ics(trimmed) {
                    out.extend(parse_ics_with_offset(&body, tz_offset));
                }
            }
        } else {
            let p = Path::new(trimmed);
            if p.is_file() {
                if let Ok(meta) = std::fs::metadata(p) {
                    if meta.len() <= MAX_ICS_BYTES {
                        if let Ok(body) = std::fs::read_to_string(p) {
                            out.extend(parse_ics_with_offset(&body, tz_offset));
                        }
                    }
                }
            }
        }
    }

    out
}

fn fetch_https_ics(url: &str) -> Option<String> {
    crate::http_client::get_text(
        url,
        "ChibiCompanion/3.5 (ReadOnly-iCal)",
        MAX_ICS_BYTES as usize,
        10_000,
    )
}

pub fn parse_custom_date(item: &CustomImportantDate) -> Option<CalendarEvent> {
    let title = sanitize_title(&item.title);
    if title.is_empty() {
        return None;
    }
    let d_str = item.date.trim();
    let parts: Vec<&str> = d_str.split('-').collect();
    let date = match parts.as_slice() {
        [y, m, d] => {
            SimpleDate::from_ymd(y.parse().ok()?, m.parse().ok()?, d.parse().ok()?)?
        }
        [m, d] => {
            let (today, _, _, _) = local_now_and_offset();
            SimpleDate::from_ymd(today.year, m.parse().ok()?, d.parse().ok()?)?
        }
        _ => return None,
    };

    Some(CalendarEvent {
        title,
        date,
        time_hm: None,
        yearly: item.yearly,
    })
}

/// Pure-Rust RFC 5545 iCalendar (`.ics`) parser (Google, Outlook, Apple, Nextcloud, etc.).
#[allow(dead_code)]
pub fn parse_ics(raw: &str) -> Vec<CalendarEvent> {
    let (_, _, _, tz_offset) = local_now_and_offset();
    parse_ics_with_offset(raw, tz_offset)
}

pub fn parse_ics_with_offset(raw: &str, tz_offset_secs: i64) -> Vec<CalendarEvent> {
    // Unfold one logical line at a time. Most lines can borrow the input.
    let mut input = raw.lines().peekable();
    let lines = std::iter::from_fn(|| {
        let first = input.find(|line| !line.starts_with([' ', '\t']))?;
        let mut line = std::borrow::Cow::Borrowed(first);
        while let Some(more) = input.next_if(|s| s.starts_with([' ', '\t'])) {
            line.to_mut().push_str(&more[1..]);
        }
        Some(line)
    });

    let mut events = Vec::new();
    let mut in_event = false;
    let mut summary = String::new();
    let mut dtstart_date: Option<SimpleDate> = None;
    let mut dtstart_hm: Option<(u32, u32)> = None;
    let mut yearly = false;

    for line in lines {
        let upper = line.to_ascii_uppercase();
        if upper == "BEGIN:VEVENT" {
            in_event = true;
            summary.clear();
            dtstart_date = None;
            dtstart_hm = None;
            yearly = false;
            continue;
        }
        if upper == "END:VEVENT" {
            if in_event {
                if let Some(date) = dtstart_date {
                    let clean_title = sanitize_title(&summary);
                    if !clean_title.is_empty() {
                        events.push(CalendarEvent {
                            title: clean_title,
                            date,
                            time_hm: dtstart_hm,
                            yearly,
                        });
                    }
                }
            }
            in_event = false;
            continue;
        }
        if !in_event {
            continue;
        }

        if let Some((key_part, val)) = line.split_once(':') {
            let key_name = key_part
                .split(';')
                .next()
                .unwrap_or("")
                .to_ascii_uppercase();
            match key_name.as_str() {
                "SUMMARY" => {
                    summary = unescape_ics_text(val);
                }
                "DTSTART" => {
                    if let Some((d, hm)) = parse_ics_dtstart(val.trim(), tz_offset_secs) {
                        dtstart_date = Some(d);
                        dtstart_hm = hm;
                    }
                }
                "RRULE" => {
                    if val.to_ascii_uppercase().contains("FREQ=YEARLY") {
                        yearly = true;
                    }
                }
                _ => {}
            }
        }
    }

    events
}

fn parse_ymd_compact(s: &str) -> Option<SimpleDate> {
    if s.len() < 8 {
        return None;
    }
    let y: i32 = s[0..4].parse().ok()?;
    let m: u32 = s[4..6].parse().ok()?;
    let d: u32 = s[6..8].parse().ok()?;
    SimpleDate::from_ymd(y, m, d)
}

fn parse_ics_dtstart(val: &str, tz_offset_secs: i64) -> Option<(SimpleDate, Option<(u32, u32)>)> {
    // All-day: YYYYMMDD
    if val.len() == 8 && val.chars().all(|c| c.is_ascii_digit()) {
        return Some((parse_ymd_compact(val)?, None));
    }
    // Datetime: YYYYMMDDTHHMMSS[Z]
    if val.len() >= 15 && val.as_bytes().get(8) == Some(&b'T') {
        let base_date = parse_ymd_compact(&val[0..8])?;
        let hh: u32 = val[9..11].parse().ok()?;
        let mm: u32 = val[11..13].parse().ok()?;
        let ss: u32 = val[13..15].parse().ok()?;
        if hh > 23 || mm > 59 || ss > 59 {
            return None;
        }
        if val.ends_with('Z') {
            let utc_secs = base_date.to_epoch_days() * 86400
                + (hh as i64) * 3600
                + (mm as i64) * 60
                + (ss as i64);
            let local_secs = utc_secs + tz_offset_secs;
            let days = local_secs.div_euclid(86400);
            let rem = local_secs.rem_euclid(86400) as u32;
            return Some((civil_from_days(days), Some((rem / 3600, (rem % 3600) / 60))));
        }
        return Some((base_date, Some((hh, mm))));
    }
    None
}

fn unescape_ics_text(s: &str) -> String {
    s.replace("\\n", " ")
        .replace("\\N", " ")
        .replace("\\,", ",")
        .replace("\\;", ";")
        .replace("\\\\", "\\")
}

fn sanitize_title(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_string();
    if cleaned.chars().count() > 54 {
        let mut short: String = cleaned.chars().take(51).collect();
        short.push_str("...");
        short
    } else {
        cleaned
    }
}

fn collect_due_reminders(events: &[CalendarEvent], fired: &mut HashSet<String>) -> Vec<String> {
    let (today, cur_h, cur_m, _) = local_now_and_offset();
    let now_mins = (cur_h * 60 + cur_m) as i32;
    let mut out = Vec::new();

    for ev in events {
        let Some(occ_date) = ev.next_occurrence_date(today) else {
            continue;
        };
        if occ_date != today {
            continue;
        }
        match ev.time_hm {
            None => {
                let key = format!("day:{}-{}-{}:{}", today.year, today.month, today.day, ev.title);
                if fired.insert(key) {
                    out.push(trf("Hoy: {0}", &[&ev.title]));
                }
            }
            Some((h, m)) => {
                let ev_mins = (h * 60 + m) as i32;
                let diff = ev_mins - now_mins;
                if (1..=15).contains(&diff) {
                    let key = format!("pre:{}-{}-{}:{:02}{:02}:{}", today.year, today.month, today.day, h, m, ev.title);
                    if fired.insert(key) {
                        out.push(trf("En {0} min: {1}", &[&diff, &ev.title]));
                    }
                } else if (-2..=0).contains(&diff) {
                    let key = format!("now:{}-{}-{}:{:02}{:02}:{}", today.year, today.month, today.day, h, m, ev.title);
                    if fired.insert(key) {
                        out.push(trf("¡Ahora! {0}", &[&ev.title]));
                    }
                }
            }
        }
    }

    if fired.len() > 256 {
        fired.clear();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unfolds_multiline_titles_without_merging_events() {
        let raw = "BEGIN:VEVENT\r\nSUMMARY:Una\r\n  reu\r\n\tnión\r\nDTSTART:20260101\r\nEND:VEVENT";
        let events = parse_ics_with_offset(raw, 0);
        assert_eq!(events[0].title, "Una reunión");
    }

    #[test]
    fn parses_google_and_outlook_ics_events() {
        let sample = concat!(
            "BEGIN:VCALENDAR\r\n",
            "VERSION:2.0\r\n",
            "BEGIN:VEVENT\r\n",
            "DTSTART;VALUE=DATE:20260514\r\n",
            "RRULE:FREQ=YEARLY\r\n",
            "SUMMARY:Cumplea\\,ños de Ana\r\n",
            "END:VEVENT\r\n",
            "BEGIN:VEVENT\r\n",
            "DTSTART;TZID=America/Bogota:20261225T143000\r\n",
            "SUMMARY:Entrega proyecto\r\n",
            "  final\r\n",
            "END:VEVENT\r\n",
            "BEGIN:VEVENT\r\n",
            "DTSTART:20261225T200000Z\r\n",
            "SUMMARY:Reunión UTC\r\n",
            "END:VEVENT\r\n",
            "END:VCALENDAR\r\n"
        );

        let evs = parse_ics_with_offset(sample, -5 * 3600);
        assert_eq!(evs.len(), 3);
        assert_eq!(evs[0].title, "Cumplea,ños de Ana");
        assert!(evs[0].yearly);
        assert_eq!(evs[0].time_hm, None);

        assert_eq!(evs[1].title, "Entrega proyecto final");
        assert_eq!(evs[1].time_hm, Some((14, 30)));

        // 20:00 UTC at UTC-5 = 15:00 local
        assert_eq!(evs[2].title, "Reunión UTC");
        assert_eq!(evs[2].time_hm, Some((15, 0)));
    }

    #[test]
    fn blocks_non_https_and_private_ssrf_urls() {
        assert!(validate_safe_https_url("https://calendar.google.com/calendar/ical/test/basic.ics").is_ok());
        assert_eq!(
            validate_safe_https_url("webcal://p01-caldav.icloud.com/published/2/test").unwrap(),
            "https://p01-caldav.icloud.com/published/2/test"
        );
        assert!(validate_safe_https_url("http://calendar.google.com/basic.ics").is_err());
        assert!(validate_safe_https_url("https://localhost/secret.ics").is_err());
        assert!(validate_safe_https_url("https://127.0.0.1/secret.ics").is_err());
        assert!(validate_safe_https_url("https://192.168.1.10/cal.ics").is_err());
        assert!(validate_safe_https_url("https://169.254.169.254/latest/meta-data").is_err());
    }

    #[test]
    fn stop_wakes_sleeping_calendar_immediately() {
        let mut monitor = CalendarMonitor::start(CalendarConfig::default());
        thread::sleep(Duration::from_millis(30));
        let start = Instant::now();
        monitor.stop();
        let elapsed = start.elapsed();
        assert!(
            elapsed < Duration::from_millis(200),
            "stop() took {:?}, expected < 200ms",
            elapsed
        );
    }

    #[test]
    fn stop_wakes_sleeping_enabled_calendar_immediately() {
        let cfg = CalendarConfig {
            enabled: true,
            ..CalendarConfig::default()
        };
        let mut monitor = CalendarMonitor::start(cfg);
        thread::sleep(Duration::from_millis(30));
        let start = Instant::now();
        monitor.stop();
        let elapsed = start.elapsed();
        assert!(
            elapsed < Duration::from_millis(200),
            "stop() took {:?}, expected < 200ms",
            elapsed
        );
    }

    #[test]
    fn update_config_wakes_sleeping_calendar_immediately() {
        let mut monitor = CalendarMonitor::start(CalendarConfig::default());
        thread::sleep(Duration::from_millis(30));

        let (today, _, _, _) = local_now_and_offset();
        let next_cfg = CalendarConfig {
            ics_sources: Vec::new(),
            custom_dates: vec![CustomImportantDate {
                date: format!("{:04}-{:02}-{:02}", today.year, today.month, today.day),
                title: "Condvar Wake Test".to_string(),
                yearly: false,
            }],
            enabled: true,
        };

        let start = Instant::now();
        monitor.update_config(next_cfg);
        let mut found = false;
        while start.elapsed() < Duration::from_millis(200) {
            if monitor.upcoming_summary(5).contains("Condvar Wake Test") {
                found = true;
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        monitor.stop();
        assert!(
            found,
            "update_config() did not wake calendar monitor within 200ms"
        );
    }
}
