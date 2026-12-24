// Set a process limit as a last line of defence in addition to operation budgets.
const LIMIT: usize = 16_000_000_000;
#[cfg(target_os = "linux")]
pub fn install() -> bool {
    let mut lim = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: the pointer refers to a live rlimit, and neither limit is raised.
    unsafe {
        if libc::getrlimit(libc::RLIMIT_AS, &mut lim) != 0 {
            return false;
        }
        lim.rlim_cur = lim.rlim_cur.min(LIMIT as libc::rlim_t);
        libc::setrlimit(libc::RLIMIT_AS, &lim) == 0
    }
}
#[cfg(windows)]
pub fn install() -> bool {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::{JobObjects::*, Threading::GetCurrentProcess},
    };
    // SAFETY: use our own process and a fresh unnamed job. The OS keeps the
    // limits on the assigned process after the last user handle is closed.
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return false;
        }
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_PROCESS_MEMORY;
        info.ProcessMemoryLimit = LIMIT;
        let ok = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of_val(&info) as u32,
        ) != 0
            && AssignProcessToJobObject(job, GetCurrentProcess()) != 0;
        CloseHandle(job);
        ok
    }
}
#[cfg(not(any(windows, target_os = "linux")))]
pub fn install() -> bool {
    false
}
