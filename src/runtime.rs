use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::Instant,
};
pub type Ticket = Arc<AtomicU64>;
thread_local! { static JOB:std::cell::RefCell<Option<(Ticket,u64)>>=const{std::cell::RefCell::new(None)}; }
pub fn begin(ticket: Ticket, n: u64) {
    JOB.with(|j| j.replace(Some((ticket, n))));
}
pub fn check() -> Result<(), String> {
    if JOB.with(|j| {
        j.borrow()
            .as_ref()
            .is_some_and(|(t, n)| t.load(Ordering::Relaxed) != *n)
    }) {
        Err("공정 계산 취소".into())
    } else {
        Ok(())
    }
}
#[derive(Default)]
pub struct Monitor {
    previous: Option<(Instant, f64)>,
    pub label: String,
}
impl Monitor {
    pub fn refresh(&mut self) {
        if self
            .previous
            .is_some_and(|(t, _)| t.elapsed().as_millis() < 850)
        {
            return;
        }
        if let Some((seconds, bytes)) = sample() {
            let rate = self
                .previous
                .map_or(0., |(t, s)| (seconds - s) / t.elapsed().as_secs_f64());
            self.label = format!(
                "CPU {:.0}% · {:.0} MiB",
                rate * 100.,
                bytes as f64 / 1048576.
            );
            self.previous = Some((Instant::now(), seconds));
        }
    }
}
#[cfg(target_os = "linux")]
fn cpu_seconds() -> Option<f64> {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: process clock writes to a valid timespec.
    if unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut time) } != 0 {
        return None;
    }
    Some(time.tv_sec as f64 + time.tv_nsec as f64 / 1e9)
}
pub fn cpu_ms() -> f64 {
    #[cfg(target_os = "linux")]
    let t = cpu_seconds();
    #[cfg(not(target_os = "linux"))]
    let t = sample().map(|(t, _)| t);
    t.unwrap_or_default() * 1000.
}
#[cfg(target_os = "linux")]
fn sample() -> Option<(f64, u64)> {
    let kb = std::fs::read_to_string("/proc/self/status")
        .ok()?
        .lines()
        .find_map(|l| {
            l.strip_prefix("VmRSS:")?
                .split_whitespace()
                .next()?
                .parse::<u64>()
                .ok()
        })?;
    Some((cpu_seconds()?, kb * 1024))
}
#[cfg(windows)]
fn sample() -> Option<(f64, u64)> {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::{ProcessStatus::*, Threading::*},
    };
    let [mut c, mut e, mut k, mut u] = [FILETIME::default(); 4];
    let mut m = PROCESS_MEMORY_COUNTERS::default();
    m.cb = std::mem::size_of_val(&m) as u32;
    // SAFETY: all outputs point to local structs of the requested sizes.
    unsafe {
        let h = GetCurrentProcess();
        if GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u) == 0
            || GetProcessMemoryInfo(h, &mut m, m.cb) == 0
        {
            return None;
        }
    }
    let ticks = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) + f.dwLowDateTime as u64;
    Some(((ticks(k) + ticks(u)) as f64 / 1e7, m.WorkingSetSize as u64))
}
#[cfg(not(any(target_os = "linux", windows)))]
fn sample() -> Option<(f64, u64)> {
    None
}

pub fn resident() -> usize {
    sample().map_or(0, |(_, n)| n as usize)
}
