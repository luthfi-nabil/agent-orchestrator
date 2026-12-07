//! Windows Job Objects.
//!
//! * One app-wide job (`assign_app`) with KILL_ON_JOB_CLOSE: every agent process is in it, so an
//!   app exit or crash takes the agents down.
//! * One job per session (`SessionJob`), nested under the app-wide one: stopping an agent
//!   terminates its whole process tree (review M1), not only the top process.
//!
//! No-ops on other platforms, where `SessionJob::for_pid` returns `None`.

#[cfg(windows)]
mod imp {
    use std::sync::OnceLock;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicAccountingInformation,
        JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
        TerminateJobObject, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
    };

    struct Handle(HANDLE);
    unsafe impl Send for Handle {}
    unsafe impl Sync for Handle {}

    fn new_kill_on_close_job() -> Option<Handle> {
        unsafe {
            let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if h.is_null() {
                return None;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(
                h,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if ok == 0 {
                CloseHandle(h);
                return None;
            }
            Some(Handle(h))
        }
    }

    fn assign_to(job: &Handle, pid: u32) -> bool {
        unsafe {
            let p = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid);
            if p.is_null() {
                return false;
            }
            let ok = AssignProcessToJobObject(job.0, p);
            CloseHandle(p);
            ok != 0
        }
    }

    static APP_JOB: OnceLock<Option<Handle>> = OnceLock::new();

    /// Put a process (and its future children) in the app-wide job.
    pub fn assign_app(pid: u32) -> bool {
        match APP_JOB.get_or_init(new_kill_on_close_job) {
            Some(j) => assign_to(j, pid),
            None => false,
        }
    }

    /// A job holding one session's process tree.
    pub struct SessionJob(Handle);

    impl SessionJob {
        /// Create a job and put `pid` in it. `None` when either step fails.
        pub fn for_pid(pid: u32) -> Option<Self> {
            let h = new_kill_on_close_job()?;
            if assign_to(&h, pid) {
                Some(SessionJob(h))
            } else {
                None
            }
        }

        /// Kill every process in the job.
        pub fn terminate(&self) -> bool {
            unsafe { TerminateJobObject(self.0 .0, 1) != 0 }
        }

        /// Processes still running in the job.
        pub fn active_processes(&self) -> u32 {
            unsafe {
                let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = std::mem::zeroed();
                let ok = QueryInformationJobObject(
                    self.0 .0,
                    JobObjectBasicAccountingInformation,
                    &mut info as *mut _ as *mut _,
                    std::mem::size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                    std::ptr::null_mut(),
                );
                if ok == 0 {
                    0
                } else {
                    info.ActiveProcesses
                }
            }
        }
    }

    impl Drop for SessionJob {
        fn drop(&mut self) {
            // KILL_ON_JOB_CLOSE: closing the last handle ends anything still inside.
            unsafe {
                CloseHandle(self.0 .0);
            }
        }
    }
}

#[cfg(windows)]
pub use imp::{assign_app, SessionJob};

#[cfg(not(windows))]
pub fn assign_app(_pid: u32) -> bool {
    false
}

/// POSIX: the PTY child is a session leader (portable-pty calls `setsid`), so its pid is also its
/// process-group id. Stopping the agent sends SIGKILL to the whole group (M20-B1).
#[cfg(unix)]
pub struct SessionJob {
    pgid: i32,
}

#[cfg(unix)]
impl SessionJob {
    pub fn for_pid(pid: u32) -> Option<Self> {
        let pgid = pid as i32;
        // Only own the group when the child really leads it; never signal a shared group.
        if unsafe { libc::getpgid(pgid) } == pgid {
            Some(SessionJob { pgid })
        } else {
            None
        }
    }

    /// SIGKILL every process in the group.
    pub fn terminate(&self) -> bool {
        unsafe { libc::killpg(self.pgid, libc::SIGKILL) == 0 }
    }

    /// 1 while the group still has a member, else 0 (a count is not available).
    pub fn active_processes(&self) -> u32 {
        u32::from(unsafe { libc::killpg(self.pgid, 0) } == 0)
    }
}

#[cfg(all(not(windows), not(unix)))]
pub struct SessionJob;

#[cfg(all(not(windows), not(unix)))]
impl SessionJob {
    pub fn for_pid(_pid: u32) -> Option<Self> {
        None
    }
    pub fn terminate(&self) -> bool {
        false
    }
    pub fn active_processes(&self) -> u32 {
        0
    }
}
