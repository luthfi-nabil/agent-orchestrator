//! M26b B3: disposable process tree and kill-on-close evidence.
use super::*;

pub(super) fn job() -> io::Result<Handle> {
    unsafe {
        let raw = CreateJobObjectW(null(), null());
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = Handle(raw);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        check(SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of_val(&limits) as u32,
        ))?;
        Ok(job)
    }
}

fn observe(root: &Path, job: &Handle, child: &Handle) -> io::Result<(Handle, Vec<Handle>)> {
    let scratch = root.join("scratch");
    let deadline = Instant::now() + Duration::from_secs(15);
    while !scratch.join("descendant-ready.txt").exists()
        || !scratch.join("descendant-pid.txt").exists()
    {
        if Instant::now() >= deadline || unsafe { WaitForSingleObject(child.0, 0) } != WAIT_TIMEOUT
        {
            return Err(io::Error::other("tree did not become ready"));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    for mode in ["tree", "descendant"] {
        println!(
            "{mode} report:\n{}",
            fs::read_to_string(scratch.join(format!("{mode}-report.txt")))?
        );
    }
    let pid: u32 = fs::read_to_string(scratch.join("descendant-pid.txt"))?
        .parse()
        .map_err(io::Error::other)?;
    unsafe {
        let raw = OpenProcess(
            PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE,
            0,
            pid,
        );
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let descendant = Handle(raw);
        let mut member = 0;
        check(IsProcessInJob(descendant.0, job.0, &mut member))?;
        let mut accounting = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        check(QueryInformationJobObject(
            job.0,
            JobObjectBasicAccountingInformation,
            (&mut accounting as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
            std::mem::size_of_val(&accounting) as u32,
            null_mut(),
        ))?;
        let child_state = WaitForSingleObject(child.0, 0);
        let descendant_state = WaitForSingleObject(descendant.0, 0);
        println!(
            "job count={}, member={member}, child wait={child_state}, descendant wait={descendant_state}",
            accounting.ActiveProcesses
        );
        if member == 0
            || accounting.ActiveProcesses < 2
            || WaitForSingleObject(child.0, 0) != WAIT_TIMEOUT
            || WaitForSingleObject(descendant.0, 0) != WAIT_TIMEOUT
        {
            if descendant_state == WAIT_TIMEOUT {
                check(TerminateProcess(descendant.0, 2))?;
                WaitForSingleObject(descendant.0, 15_000);
            }
            return Err(io::Error::other(
                "expected both synthetic processes alive in job",
            ));
        }
        println!(
            "job active processes={}; descendant pid={pid}; member={member}",
            accounting.ActiveProcesses
        );
        let mut ids = [0usize; 65];
        check(QueryInformationJobObject(
            job.0,
            JobObjectBasicProcessIdList,
            ids.as_mut_ptr().cast(),
            std::mem::size_of_val(&ids) as u32,
            null_mut(),
        ))?;
        let header = &*ids.as_ptr().cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>();
        let pids = &ids[1..1 + header.NumberOfProcessIdsInList as usize];
        if !pids.contains(&(pid as usize)) || !pids.contains(&(GetProcessId(child.0) as usize)) {
            return Err(io::Error::other("job PID list missing synthetic process"));
        }
        println!("job process IDs={pids:?}");
        let mut extra = Vec::new();
        for &other in pids {
            if other == pid as usize || other == GetProcessId(child.0) as usize {
                continue;
            }
            let raw = OpenProcess(
                PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
                0,
                other as u32,
            );
            if raw.is_null() {
                return Err(io::Error::last_os_error());
            }
            let handle = Handle(raw);
            check(IsProcessInJob(handle.0, job.0, &mut member))?;
            if member == 0 {
                return Err(io::Error::other(
                    "additional job PID no longer belongs to job",
                ));
            }
            extra.push(handle);
        }
        Ok((descendant, extra))
    }
}

pub(super) fn cancel(root: &Path, job: Handle, child: Handle) -> io::Result<u32> {
    let observed = observe(root, &job, &child);
    // This is the only job handle, so closing it must cancel both processes.
    drop(job);
    unsafe {
        let child_wait = WaitForSingleObject(child.0, 15_000);
        let (descendant, extra) = observed?;
        let descendant_wait = WaitForSingleObject(descendant.0, 15_000);
        if child_wait != WAIT_OBJECT_0 || descendant_wait != WAIT_OBJECT_0 {
            return Err(io::Error::other("tree did not exit after job close"));
        }
        for handle in &extra {
            if WaitForSingleObject(handle.0, 15_000) != WAIT_OBJECT_0 {
                return Err(io::Error::other("additional job member did not exit"));
            }
        }
        println!("additional observed job members exited={}", extra.len());
        let mut child_exit = 0;
        let mut descendant_exit = 0;
        check(GetExitCodeProcess(child.0, &mut child_exit))?;
        check(GetExitCodeProcess(descendant.0, &mut descendant_exit))?;
        println!(
            "job closed; child signaled, exit={child_exit}; descendant signaled, exit={descendant_exit}"
        );
        Ok(0)
    }
}
