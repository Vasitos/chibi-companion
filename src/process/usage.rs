//! Read only the app's PIDs. No system-wide process enumeration or background sampler.

use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy)]
struct Counters {
    resident: u64,
    cpu_seconds: f64,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Usage {
    pub resident_bytes: Option<u64>,
    pub cpu_percent: Option<f64>,
}

impl Usage {
    pub fn total(self, other: Self) -> Self {
        Self {
            resident_bytes: self
                .resident_bytes
                .zip(other.resident_bytes)
                .map(|(a, b)| a + b),
            cpu_percent: self.cpu_percent.zip(other.cpu_percent).map(|(a, b)| a + b),
        }
    }
}

#[derive(Default)]
pub struct Monitor {
    runtime_dir: Option<std::path::PathBuf>,
    previous: Option<(Instant, Vec<(u32, Counters)>)>,
    pub studio: Usage,
    pub companions: Option<Usage>,
}

impl Monitor {
    /// Returns the time until the next sample. CPU needs two consecutive readings.
    pub fn refresh(&mut self) -> Duration {
        const INTERVAL: Duration = Duration::from_secs(2);
        let now = Instant::now();
        if let Some((last, _)) = &self.previous {
            if let Some(remaining) = INTERVAL.checked_sub(now.duration_since(*last)) {
                return remaining;
            }
        }
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        let mut next = Vec::new();
        let mut read = |pid| {
            let Some(current) = counters(pid) else {
                return Usage::default();
            };
            next.push((pid, current));
            let cpu_percent = self.previous.as_ref().and_then(|(time, samples)| {
                let (_, prior) = samples.iter().find(|(id, _)| *id == pid)?;
                cpu_share(
                    current.cpu_seconds - prior.cpu_seconds,
                    now.duration_since(*time),
                    cores,
                )
            });
            Usage {
                resident_bytes: Some(current.resident),
                cpu_percent,
            }
        };
        self.studio = read(std::process::id());
        let dir = self.runtime_dir.get_or_insert_with(super::runtime_dir);
        self.companions = super::running_companions(dir)
            .into_iter()
            .map(read)
            .reduce(Usage::total);
        self.previous = Some((now, next));
        INTERVAL
    }
}

fn cpu_share(delta: f64, elapsed: Duration, cores: usize) -> Option<f64> {
    if delta < 0.0 || elapsed.is_zero() || cores == 0 {
        return None;
    }
    Some((100.0 * delta / elapsed.as_secs_f64() / cores as f64).min(100.0))
}

#[cfg(target_os = "linux")]
fn counters(pid: u32) -> Option<Counters> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // SAFETY: these sysconf queries take no pointers.
    let (ticks, page) = unsafe {
        (
            libc::sysconf(libc::_SC_CLK_TCK),
            libc::sysconf(libc::_SC_PAGESIZE),
        )
    };
    if ticks <= 0 || page <= 0 {
        return None;
    }
    parse_stat(&stat, ticks as u64, page as u64)
}

#[cfg(target_os = "linux")]
fn parse_stat(stat: &str, ticks: u64, page: u64) -> Option<Counters> {
    // The comm field can contain spaces and parentheses. State is field 3.
    let mut fields = stat.rsplit_once(')')?.1.split_whitespace();
    let user = fields.nth(11)?.parse::<u64>().ok()?; // 14
    let kernel = fields.next()?.parse::<u64>().ok()?; // 15
    let resident = fields.nth(8)?.parse::<u64>().ok()?; // 24
    Some(Counters {
        resident: resident * page,
        cpu_seconds: (user + kernel) as f64 / ticks as f64,
    })
}

#[cfg(windows)]
fn counters(pid: u32) -> Option<Counters> {
    use windows::Win32::Foundation::{CloseHandle, FILETIME};
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ,
    };
    let mut memory = PROCESS_MEMORY_COUNTERS::default();
    let size = std::mem::size_of_val(&memory) as u32;
    memory.cb = size;
    let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: both queries use live output structs and the handle is closed on either result.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid).ok()?;
        let result = GetProcessMemoryInfo(handle, &mut memory, size)
            .and_then(|_| GetProcessTimes(handle, &mut start, &mut end, &mut kernel, &mut user));
        let _ = CloseHandle(handle);
        result.ok()?;
    }
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    Some(Counters {
        resident: memory.WorkingSetSize as u64,
        cpu_seconds: (ticks(user) + ticks(kernel)) as f64 / 10_000_000.0,
    })
}

#[cfg(target_os = "macos")]
fn counters(pid: u32) -> Option<Counters> {
    let mut task = std::mem::MaybeUninit::<libc::proc_taskinfo>::uninit();
    let size = std::mem::size_of::<libc::proc_taskinfo>() as i32;
    let mut scale = libc::mach_timebase_info { numer: 0, denom: 0 };
    // SAFETY: only read the task info on a full-size successful response.
    let info = unsafe {
        if libc::proc_pidinfo(
            pid as i32,
            libc::PROC_PIDTASKINFO,
            0,
            task.as_mut_ptr().cast(),
            size,
        ) != size
            || libc::mach_timebase_info(&mut scale) != 0
            || scale.denom == 0
        {
            return None;
        }
        task.assume_init()
    };
    Some(Counters {
        resident: info.pti_resident_size,
        cpu_seconds: (info.pti_total_user + info.pti_total_system) as f64 * scale.numer as f64
            / scale.denom as f64
            / 1e9,
    })
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn counters(_: u32) -> Option<Counters> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn share_is_normalized_and_invalid_deltas_are_unknown() {
        let interval = Duration::from_secs(2);
        assert_eq!(cpu_share(1.0, interval, 4), Some(12.5));
        assert_eq!(cpu_share(-0.5, interval, 4), None);
        assert_eq!(cpu_share(0.0, interval, 4), Some(0.0));
        let sample = Usage {
            resident_bytes: Some(42),
            cpu_percent: None,
        };
        assert_eq!(sample.total(sample).resident_bytes, Some(84));
        assert!(sample.total(Usage::default()).resident_bytes.is_none());
        assert!(sample.total(sample).cpu_percent.is_none());
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn sampler_waits_for_two_measurements_and_handles_stopped_companions() {
        let dir = tempfile::tempdir().unwrap();
        let lock = super::super::mark_running(dir.path(), std::process::id()).unwrap();
        let mut monitor = Monitor {
            runtime_dir: Some(dir.path().to_owned()),
            ..Monitor::default()
        };
        monitor.refresh();
        assert!(monitor.studio.cpu_percent.is_none());
        assert!(monitor.companions.unwrap().resident_bytes.is_some());
        drop(lock);
        monitor.refresh();
        assert!(monitor.companions.is_some(), "refresh is rate limited");
        monitor.previous.as_mut().unwrap().0 -= Duration::from_secs(3);
        monitor.refresh();
        assert!(monitor.companions.is_none());
        assert!(monitor.studio.cpu_percent.is_some());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn reads_cpu_and_rss_after_parenthesized_process_name() {
        let stat = "12 (name ) here) R 1 2 3 4 5 6 7 8 9 10 75 25 0 0 0 0 0 0 0 0 9";
        let sample = parse_stat(stat, 100, 4096).unwrap();
        assert_eq!(sample.resident, 9 * 4096);
        assert_eq!(sample.cpu_seconds, 1.0);
        assert!(parse_stat("incomplete", 100, 4096).is_none());
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn reads_the_current_process() {
        let sample = counters(std::process::id()).unwrap();
        assert!(sample.resident > 0 && sample.cpu_seconds >= 0.0);
    }
}
