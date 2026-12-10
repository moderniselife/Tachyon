//! CPU, memory and disk figures for the dashboard, read from `/proc` and `statvfs`.
//! Everything degrades to `None` on platforms without `/proc`.

use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct System {
    pub cpus: usize,
    /// Whole-machine CPU use since the previous reading, 0..100.
    pub cpu_percent: Option<f64>,
    pub load: Option<[f64; 3]>,
    pub mem_total: Option<u64>,
    pub mem_used: Option<u64>,
    /// Resident memory of this process.
    pub process_rss: Option<u64>,
    pub disk: Option<Disk>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Disk {
    pub path: String,
    pub total: u64,
    pub free: u64,
}

/// (busy, total) jiffies from the first line of `/proc/stat`.
pub fn parse_cpu_line(stat: &str) -> Option<(u64, u64)> {
    let line = stat.lines().next()?;
    let mut it = line.split_whitespace();
    if it.next()? != "cpu" {
        return None;
    }
    let v: Vec<u64> = it.filter_map(|x| x.parse().ok()).collect();
    if v.len() < 4 {
        return None;
    }
    let idle = v[3] + v.get(4).copied().unwrap_or(0);
    let total: u64 = v.iter().take(8).sum();
    Some((total.saturating_sub(idle), total))
}

/// (total, used) bytes from `/proc/meminfo`; used = total - available.
pub fn parse_meminfo(s: &str) -> Option<(u64, u64)> {
    let get = |key: &str| -> Option<u64> {
        s.lines()
            .find_map(|l| {
                l.strip_prefix(key)?
                    .trim()
                    .strip_suffix("kB")?
                    .trim()
                    .parse::<u64>()
                    .ok()
            })
            .map(|kb| kb * 1024)
    };
    let total = get("MemTotal:")?;
    let avail = get("MemAvailable:").or_else(|| get("MemFree:"))?;
    Some((total, total.saturating_sub(avail)))
}

fn parse_rss(status: &str) -> Option<u64> {
    status
        .lines()
        .find_map(|l| {
            l.strip_prefix("VmRSS:")?
                .trim()
                .strip_suffix("kB")?
                .trim()
                .parse::<u64>()
                .ok()
        })
        .map(|kb| kb * 1024)
}

static LAST_CPU: Mutex<Option<(Instant, (u64, u64))>> = Mutex::new(None);

fn cpu_percent() -> Option<f64> {
    let read = || parse_cpu_line(&std::fs::read_to_string("/proc/stat").ok()?);
    let now = read()?;
    let prev = {
        let mut last = LAST_CPU.lock().ok()?;
        let prev = last
            .take()
            .filter(|(t, _)| t.elapsed() < Duration::from_secs(120));
        *last = Some((Instant::now(), now));
        prev.map(|(_, c)| c)
    };
    let (b0, t0) = match prev {
        Some(p) => p,
        None => {
            // First reading: sample over a short window.
            let first = now;
            std::thread::sleep(Duration::from_millis(120));
            let second = read()?;
            *LAST_CPU.lock().ok()? = Some((Instant::now(), second));
            return pct(first, second);
        }
    };
    pct((b0, t0), now)
}

fn pct(a: (u64, u64), b: (u64, u64)) -> Option<f64> {
    let dt = b.1.checked_sub(a.1)?;
    if dt == 0 {
        return None;
    }
    Some((b.0.saturating_sub(a.0) as f64 / dt as f64 * 100.0).clamp(0.0, 100.0))
}

/// Total and free bytes of the filesystem holding `path`.
pub fn disk(path: &Path) -> Option<Disk> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let c = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a valid NUL-terminated path and `s` a valid out-pointer for statvfs.
    let rc = unsafe { libc::statvfs(c.as_ptr(), &mut s) };
    if rc != 0 {
        return None;
    }
    let frag = s.f_frsize as u64;
    Some(Disk {
        path: path.display().to_string(),
        total: s.f_blocks as u64 * frag,
        free: s.f_bavail as u64 * frag,
    })
}

/// Blocking; call from `spawn_blocking` (the first CPU reading sleeps ~120 ms).
pub fn read(cache_dir: Option<&Path>) -> System {
    let load = std::fs::read_to_string("/proc/loadavg").ok().and_then(|s| {
        let v: Vec<f64> = s
            .split_whitespace()
            .take(3)
            .filter_map(|x| x.parse().ok())
            .collect();
        (v.len() == 3).then(|| [v[0], v[1], v[2]])
    });
    let mem = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|s| parse_meminfo(&s));
    System {
        cpus: std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1),
        cpu_percent: cpu_percent(),
        load,
        mem_total: mem.map(|m| m.0),
        mem_used: mem.map(|m| m.1),
        process_rss: std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|s| parse_rss(&s)),
        disk: cache_dir.and_then(disk),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proc_files() {
        let (busy, total) =
            parse_cpu_line("cpu  100 0 50 800 50 0 0 0 0 0\ncpu0 1 2 3 4\n").unwrap();
        assert_eq!((busy, total), (150, 1000));
        assert_eq!(parse_cpu_line("intr 1 2 3"), None);
        let m = parse_meminfo(
            "MemTotal:       16000 kB\nMemFree:  1000 kB\nMemAvailable:    4000 kB\n",
        )
        .unwrap();
        assert_eq!(m, (16_000 * 1024, 12_000 * 1024));
        assert_eq!(parse_rss("Name: x\nVmRSS:\t  2048 kB\n"), Some(2048 * 1024));
        assert_eq!(pct((10, 100), (60, 200)), Some(50.0));
        assert_eq!(pct((10, 100), (10, 100)), None);
    }

    #[test]
    fn disk_of_tmp() {
        let d = disk(Path::new("/tmp")).expect("statvfs /tmp");
        assert!(d.total > 0 && d.free <= d.total);
        assert!(disk(Path::new("/definitely/not/here")).is_none());
    }
}
