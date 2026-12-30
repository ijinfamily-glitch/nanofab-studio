use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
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
#[cfg(target_os = "linux")]
fn sample() -> Option<u64> {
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
    Some(kb * 1024)
}
#[cfg(windows)]
fn sample() -> Option<u64> {
    use windows_sys::Win32::System::{ProcessStatus::*, Threading::*};
    let mut m = PROCESS_MEMORY_COUNTERS::default();
    m.cb = std::mem::size_of_val(&m) as u32;
    // SAFETY: all outputs point to local structs of the requested sizes.
    unsafe {
        let h = GetCurrentProcess();
        if GetProcessMemoryInfo(h, &mut m, m.cb) == 0 {
            return None;
        }
    }
    Some(m.WorkingSetSize as u64)
}
#[cfg(not(any(target_os = "linux", windows)))]
fn sample() -> Option<u64> {
    None
}

pub fn resident() -> usize {
    sample().map_or(0, |n| n as usize)
}
