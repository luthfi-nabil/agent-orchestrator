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
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob,
        JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
        QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
        JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, OpenThread, ResumeThread, CREATE_SUSPENDED, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_SET_QUOTA, PROCESS_TERMINATE, THREAD_SUSPEND_RESUME,
    };

    /// Windows creation flags of a gated launch: no console window, and the first thread held
    /// until the process is a confirmed member of its job.
    pub fn gate_prepare(cmd: &mut std::process::Command) {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
    }

    /// Let the held first thread of a process created with `CREATE_SUSPENDED` run.
    pub fn gate_release(pid: u32) -> bool {
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            if snap == INVALID_HANDLE_VALUE || snap.is_null() {
                return false;
            }
            let mut e: THREADENTRY32 = std::mem::zeroed();
            e.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
            let mut resumed = false;
            if Thread32First(snap, &mut e) != 0 {
                loop {
                    if e.th32OwnerProcessID == pid {
                        let t = OpenThread(THREAD_SUSPEND_RESUME, 0, e.th32ThreadID);
                        if !t.is_null() {
                            if ResumeThread(t) != u32::MAX {
                                resumed = true;
                            }
                            CloseHandle(t);
                        }
                    }
                    if Thread32Next(snap, &mut e) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);
            resumed
        }
    }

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

        /// Whether `pid` is a member of this job (asked of the OS, not assumed).
        pub fn contains(&self, pid: u32) -> bool {
            unsafe {
                let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                if p.is_null() {
                    return false;
                }
                let mut inside = 0;
                let ok = IsProcessInJob(p, self.0 .0, &mut inside);
                CloseHandle(p);
                ok != 0 && inside != 0
            }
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

/// A child that started inside its session job (see [`spawn_gated`]).
pub struct Gated {
    pub child: std::process::Child,
    pub job: SessionJob,
}

/// Start `cmd` so that it is a confirmed member of an app job and of its own session job before
/// it runs its first instruction (review v0.2.1 S5). Assigning a job after a plain spawn leaves a
/// window in which the child starts descendants that no job ever sees, and a failed assignment
/// would be silent. Here the process is created held (Windows: suspended first thread; POSIX: its
/// own process group), is put in the job, and membership is checked with the OS; only then does it
/// run. When any step fails the child is killed unrun and an error is returned, so a caller never
/// holds a child whose descendants it cannot end.
///
/// On Windows this replaces the command's creation flags (no console window is kept).
pub fn spawn_gated(cmd: &mut std::process::Command) -> std::io::Result<Gated> {
    spawn_gated_with(cmd, SessionJob::for_pid)
}

/// [`spawn_gated`] with the job assignment passed in (tests make it fail).
pub fn spawn_gated_with(
    cmd: &mut std::process::Command,
    assign: impl FnOnce(u32) -> Option<SessionJob>,
) -> std::io::Result<Gated> {
    #[cfg(windows)]
    imp::gate_prepare(cmd);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd.spawn()?;
    let pid = child.id();
    // The app-wide job is only a safety net for an app crash; the session job is the guarantee.
    assign_app(pid);
    let fail = |child: &mut std::process::Child, why: &str| {
        // already gone is fine: the child never ran, there is nothing else to report
        let _ = child.kill();
        let _ = child.wait();
        std::io::Error::other(format!("could not start the command: {why}"))
    };
    let job = match assign(pid) {
        Some(j) if j.contains(pid) => j,
        _ => return Err(fail(&mut child, "job assignment failed")),
    };
    #[cfg(windows)]
    {
        if !imp::gate_release(pid) {
            job.terminate();
            return Err(fail(&mut child, "job release failed"));
        }
    }
    Ok(Gated { child, job })
}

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

    /// Whether `pid` is in this group.
    pub fn contains(&self, pid: u32) -> bool {
        unsafe { libc::getpgid(pid as i32) == self.pgid }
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
    pub fn contains(&self, _pid: u32) -> bool {
        false
    }
    pub fn active_processes(&self) -> u32 {
        0
    }
}

#[cfg(all(test, windows))]
mod gate_tests {
    use super::*;
    use std::process::Command;
    use std::time::{Duration, Instant};

    fn scratch(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("am-gate-{name}-{}", std::process::id()));
        // harmless: cleanup of a folder of ours
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn marker_cmd(marker: &std::path::Path) -> Command {
        let mut c = Command::new("cmd");
        c.args(["/C", &format!("echo ran> {}", marker.display())]);
        c
    }

    /// A failed assignment kills the held child before its first instruction.
    #[test]
    fn a_failed_job_assignment_never_lets_the_child_run() {
        let d = scratch("fail");
        let marker = d.join("ran.txt");
        let mut c = marker_cmd(&marker);
        let err = spawn_gated_with(&mut c, |_| None).err().expect("must fail");
        assert!(err.to_string().contains("job assignment"), "{err}");
        std::thread::sleep(Duration::from_millis(700));
        assert!(!marker.exists(), "the child ran without a job");
        // harmless: cleanup of a folder of ours
        let _ = std::fs::remove_dir_all(&d);
    }

    /// An assignment that reports success for a job the child is not in is refused too.
    #[test]
    fn a_job_that_does_not_hold_the_child_is_refused() {
        let d = scratch("wrongjob");
        let marker = d.join("ran.txt");
        let mut c = marker_cmd(&marker);
        // a job that holds some other process, not the child
        let mut helper = Command::new("ping");
        helper.args(["-n", "30", "127.0.0.1"]);
        helper.stdout(std::process::Stdio::null());
        let mut helper = helper.spawn().unwrap();
        let other = SessionJob::for_pid(helper.id());
        assert!(other.is_some());
        let r = spawn_gated_with(&mut c, |_| other);
        assert!(r.is_err());
        std::thread::sleep(Duration::from_millis(700));
        assert!(!marker.exists(), "the child ran outside its job");
        let _ = helper.kill(); // the helper may already be gone with its job
        let _ = helper.wait();
        // harmless: cleanup of a folder of ours
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The child runs once it is a member, and the job ends its whole tree.
    #[test]
    fn a_gated_child_runs_inside_its_job_and_the_job_ends_the_tree() {
        let d = scratch("ok");
        let marker = d.join("ran.txt");
        let mut c = marker_cmd(&marker);
        let mut g = spawn_gated(&mut c).unwrap();
        assert!(g.job.contains(g.child.id()));
        g.child.wait().unwrap();
        assert!(marker.exists(), "the released child did not run");
        // a tree: cmd starts a long ping in the background
        let mut tree = Command::new("cmd");
        tree.args([
            "/C",
            "start /b ping -n 40 127.0.0.1 > nul & ping -n 40 127.0.0.1 > nul",
        ]);
        let mut g = spawn_gated(&mut tree).unwrap();
        let t = Instant::now();
        while g.job.active_processes() < 2 && t.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(g.job.active_processes() >= 2, "no descendant in the job");
        assert!(g.job.terminate());
        let _ = g.child.wait();
        let t = Instant::now();
        while g.job.active_processes() > 0 && t.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(g.job.active_processes(), 0);
        // harmless: cleanup of a folder of ours
        let _ = std::fs::remove_dir_all(&d);
    }
}
