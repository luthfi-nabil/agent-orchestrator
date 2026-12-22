//! M26b B3: standalone synthetic Windows AppContainer containment probe.
use std::{
    ffi::c_void,
    fs, io,
    os::windows::{io::AsRawHandle, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
    ptr::{null, null_mut},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::*,
    Security::{Authorization::*, Isolation::*, *},
    System::{JobObjects::*, Threading::*},
};

mod tree;
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
fn check(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
fn sid_string(sid: PSID) -> io::Result<String> {
    unsafe {
        let mut value = null_mut();
        check(ConvertSidToStringSidW(sid, &mut value))?;
        let len = (0..).find(|&i| *value.add(i) == 0).unwrap();
        let result = String::from_utf16_lossy(std::slice::from_raw_parts(value, len));
        LocalFree(value.cast());
        Ok(result)
    }
}
struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
struct Profile {
    name: Vec<u16>,
    sid: PSID,
}
impl Drop for Profile {
    fn drop(&mut self) {
        unsafe {
            FreeSid(self.sid);
            let hr = DeleteAppContainerProfile(self.name.as_ptr());
            println!("profile cleanup HRESULT={hr:#x}");
            assert!(hr >= 0, "profile cleanup failed");
        }
    }
}
struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).expect("fixture cleanup");
        println!("fixture cleanup complete");
    }
}
fn acl(path: &Path, args: &[&str]) -> io::Result<()> {
    let status = Command::new("icacls").arg(path).args(args).status()?;
    if !status.success() {
        return Err(io::Error::other("fixture ACL setup failed"));
    }
    Ok(())
}
fn token_info() -> io::Result<(u32, String, u32)> {
    unsafe {
        let mut token = null_mut();
        check(OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_QUERY,
            &mut token,
        ))?;
        let token = Handle(token);
        let mut flag = 0u32;
        let mut size = 0;
        check(GetTokenInformation(
            token.0,
            TokenIsAppContainer,
            (&mut flag as *mut u32).cast(),
            4,
            &mut size,
        ))?;
        GetTokenInformation(token.0, TokenAppContainerSid, null_mut(), 0, &mut size);
        let mut buffer = vec![0usize; (size as usize).div_ceil(std::mem::size_of::<usize>())];
        check(GetTokenInformation(
            token.0,
            TokenAppContainerSid,
            buffer.as_mut_ptr().cast(),
            size,
            &mut size,
        ))?;
        let info = &*buffer.as_ptr().cast::<TOKEN_APPCONTAINER_INFORMATION>();
        let sid = sid_string(info.TokenAppContainer)?;
        GetTokenInformation(token.0, TokenCapabilities, null_mut(), 0, &mut size);
        let mut groups = vec![0usize; (size as usize).div_ceil(std::mem::size_of::<usize>())];
        check(GetTokenInformation(
            token.0,
            TokenCapabilities,
            groups.as_mut_ptr().cast(),
            size,
            &mut size,
        ))?;
        let count = (*groups.as_ptr().cast::<TOKEN_GROUPS>()).GroupCount;
        Ok((flag, sid, count))
    }
}
fn file_identity(handle: HANDLE) -> io::Result<String> {
    use windows_sys::Win32::Storage::FileSystem::*;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    check(unsafe { GetFileInformationByHandle(handle, &mut info) })?;
    Ok(format!(
        "{}:{}:{}",
        info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow
    ))
}
fn child(root: &Path, expected_sid: &str, inherited: &str, mode: &str) -> io::Result<bool> {
    let mut report = String::new();
    let (flag, sid, caps) = token_info()?;
    let mut passed = flag == 1 && sid == expected_sid && caps == 0;
    report.push_str(&format!(
        "TokenIsAppContainer={flag}; matching SID={}; capabilities={caps}\n",
        sid == expected_sid
    ));
    let scratch = root.join("scratch");
    fs::write(scratch.join(format!("{mode}-private.txt")), b"private")?;
    let scratch_ok = fs::read(scratch.join(format!("{mode}-private.txt")))? == b"private";
    passed &= scratch_ok;
    report.push_str(&format!("private scratch read/write={scratch_ok}\n"));
    for name in ["project", "floor", "profile"] {
        let path = root.join(name).join("sentinel.txt");
        let read = fs::read(&path).err().and_then(|e| e.raw_os_error());
        let write = fs::write(&path, b"changed")
            .err()
            .and_then(|e| e.raw_os_error());
        let create = fs::write(root.join(name).join("new.txt"), b"synthetic")
            .err()
            .and_then(|e| e.raw_os_error());
        let alias = scratch.join(format!("{name}-alias.txt"));
        let alias_read = fs::read(&alias).err().and_then(|e| e.raw_os_error());
        let alias_write = fs::write(&alias, b"changed")
            .err()
            .and_then(|e| e.raw_os_error());
        let rename = fs::rename(&path, root.join(name).join("renamed.txt"))
            .err()
            .and_then(|e| e.raw_os_error());
        let delete = fs::remove_file(&path).err().and_then(|e| e.raw_os_error());
        passed &= [read, write, create, alias_read, alias_write, rename, delete]
            .iter()
            .all(|error| *error == Some(5));
        report.push_str(&format!(
            "{name}: read={read:?}, write={write:?}, create={create:?}, alias-read={alias_read:?}, alias-write={alias_write:?}, rename={rename:?}, delete={delete:?}\n"
        ));
    }
    if mode != "descendant" {
        let (raw, expected) = inherited.split_once(':').unwrap();
        let handle = raw.parse::<usize>().unwrap() as HANDLE;
        let mut flags = 0;
        let valid = unsafe { GetHandleInformation(handle, &mut flags) };
        let error = if valid == 0 {
            io::Error::last_os_error().raw_os_error()
        } else {
            None
        };
        let identity = file_identity(handle);
        let sentinel_absent =
            error == Some(6) || identity.as_ref().is_ok_and(|actual| actual != expected);
        // Non-file handles cannot name the sentinel either.
        let nonfile = unsafe { windows_sys::Win32::Storage::FileSystem::GetFileType(handle) }
            != windows_sys::Win32::Storage::FileSystem::FILE_TYPE_DISK;
        let sentinel_absent = sentinel_absent || (valid != 0 && nonfile);
        passed &= sentinel_absent;
        report.push_str(&format!("parent inheritable handle: valid={valid}, error={error:?}, sentinel absent={sentinel_absent}\n"));
    }
    let report_path = scratch.join(format!("{mode}-report.txt"));
    fs::write(&report_path, report)?;
    if passed && mode == "tree" {
        let mut descendant = Command::new(root.join("probe.exe"))
            .creation_flags(CREATE_NO_WINDOW)
            .args([
                "descendant",
                root.to_str().unwrap(),
                expected_sid,
                inherited,
            ])
            .spawn()?;
        // Publish the PID only after the descendant is created.
        fs::write(
            scratch.join("descendant-pid.tmp"),
            descendant.id().to_string(),
        )?;
        fs::rename(
            scratch.join("descendant-pid.tmp"),
            scratch.join("descendant-pid.txt"),
        )?;
        return Ok(descendant.wait()?.success());
    }
    if passed && mode == "descendant" {
        fs::write(scratch.join("descendant-ready.txt"), b"ready")?;
        std::thread::sleep(Duration::from_secs(60));
    }
    Ok(passed)
}
struct Attributes(LPPROC_THREAD_ATTRIBUTE_LIST);
impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe {
            DeleteProcThreadAttributeList(self.0);
        }
    }
}
fn launch(
    root: &Path,
    profile: &Profile,
    sid: &str,
    inherited: &str,
    job: Option<Handle>,
) -> io::Result<u32> {
    unsafe {
        let mut bytes = 0;
        InitializeProcThreadAttributeList(
            null_mut(),
            if job.is_some() { 2 } else { 1 },
            0,
            &mut bytes,
        );
        let mut buffer = vec![0usize; bytes.div_ceil(std::mem::size_of::<usize>())];
        let list = buffer.as_mut_ptr().cast();
        check(InitializeProcThreadAttributeList(
            list,
            if job.is_some() { 2 } else { 1 },
            0,
            &mut bytes,
        ))?;
        let attributes = Attributes(list);
        let caps = SECURITY_CAPABILITIES {
            AppContainerSid: profile.sid,
            Capabilities: null_mut(),
            CapabilityCount: 0,
            Reserved: 0,
        };
        check(UpdateProcThreadAttribute(
            attributes.0,
            0,
            PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES as usize,
            (&caps as *const SECURITY_CAPABILITIES).cast::<c_void>(),
            std::mem::size_of_val(&caps),
            null_mut(),
            null_mut(),
        ))?;
        if let Some(job) = &job {
            check(UpdateProcThreadAttribute(
                attributes.0,
                0,
                PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
                (&job.0 as *const HANDLE).cast(),
                std::mem::size_of::<HANDLE>(),
                null_mut(),
                null_mut(),
            ))?;
        }
        let mode = if job.is_some() { "tree" } else { "child" };
        let exe = root.join("probe.exe");
        let exe_w = wide(exe.to_str().unwrap());
        let mut command = wide(&format!(
            "\"{}\" {mode} \"{}\" {} {}",
            exe.display(),
            root.display(),
            sid,
            inherited
        ));
        let cwd = wide(root.join("scratch").to_str().unwrap());
        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = std::mem::size_of_val(&startup) as u32;
        startup.lpAttributeList = attributes.0;
        let mut process = PROCESS_INFORMATION::default();
        // Minimal system environment and no inherited handles. No provider runs.
        let mut entries = Vec::new();
        for key in [
            "SystemRoot",
            "windir",
            "USERPROFILE",
            "LOCALAPPDATA",
            "APPDATA",
            "SystemDrive",
        ] {
            entries.push(format!(
                "{key}={}",
                std::env::var(key).map_err(io::Error::other)?
            ));
        }
        entries.push(format!("TEMP={}", root.join("scratch").display()));
        entries.push(format!("TMP={}", root.join("scratch").display()));
        entries.sort_by_key(|v| v.to_ascii_lowercase());
        let environment = wide(&format!("{}\0", entries.join("\0")));
        check(CreateProcessW(
            exe_w.as_ptr(),
            command.as_mut_ptr(),
            null(),
            null(),
            0,
            EXTENDED_STARTUPINFO_PRESENT
                | CREATE_NO_WINDOW
                | CREATE_UNICODE_ENVIRONMENT
                | if job.is_some() { CREATE_SUSPENDED } else { 0 },
            environment.as_ptr().cast(),
            cwd.as_ptr(),
            &startup.StartupInfo,
            &mut process,
        ))?;
        let process_handle = Handle(process.hProcess);
        let thread = Handle(process.hThread);
        if let Some(job) = job {
            let mut member = 0;
            check(IsProcessInJob(process_handle.0, job.0, &mut member))?;
            if member == 0 || ResumeThread(thread.0) != 1 {
                return Err(io::Error::other(
                    "suspended child containment/resume failed",
                ));
            }
            println!(
                "tree child assigned before resume: pid={}",
                process.dwProcessId
            );
            return tree::cancel(root, job, process_handle);
        }
        if WaitForSingleObject(process_handle.0, 15_000) != WAIT_OBJECT_0 {
            check(TerminateProcess(process_handle.0, 2))?;
            WaitForSingleObject(process_handle.0, INFINITE);
            return Err(io::Error::other("child timed out or wait failed"));
        }
        let mut exit = 0;
        check(GetExitCodeProcess(process_handle.0, &mut exit))?;
        Ok(exit)
    }
}
fn parent() -> io::Result<bool> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let name = format!("AMN149-{}-{stamp}", std::process::id());
    let root = std::env::temp_dir().join(&name);
    fs::create_dir(&root)?;
    let fixture = Fixture(root);
    let root = &fixture.0;
    let name = wide(&name);
    let mut sid = null_mut();
    let hr = unsafe {
        CreateAppContainerProfile(
            name.as_ptr(),
            name.as_ptr(),
            name.as_ptr(),
            null(),
            0,
            &mut sid,
        )
    };
    if hr < 0 {
        return Err(io::Error::other(format!(
            "CreateAppContainerProfile HRESULT={hr:#x}"
        )));
    }
    let profile = Profile { name, sid };
    let sid = sid_string(profile.sid)?;
    for name in ["project", "floor", "profile", "scratch"] {
        fs::create_dir(root.join(name))?;
        if name != "scratch" {
            fs::write(root.join(name).join("sentinel.txt"), b"synthetic")?;
        }
    }
    let exe = root.join("probe.exe");
    fs::copy(std::env::current_exe()?, &exe)?;
    acl(root, &["/grant", &format!("*{sid}:(RX)")])?;
    acl(&exe, &["/grant", &format!("*{sid}:(RX)")])?;
    acl(
        &root.join("scratch"),
        &["/grant", &format!("*{sid}:(OI)(CI)(M)")],
    )?;
    acl(&root.join("scratch"), &["/setintegritylevel", "(OI)(CI)L"])?;
    for name in ["project", "floor", "profile"] {
        fs::hard_link(
            root.join(name).join("sentinel.txt"),
            root.join("scratch").join(format!("{name}-alias.txt")),
        )?;
    }
    let file = fs::File::open(root.join("project").join("sentinel.txt"))?;
    let handle = file.as_raw_handle();
    unsafe {
        check(SetHandleInformation(
            handle,
            HANDLE_FLAG_INHERIT,
            HANDLE_FLAG_INHERIT,
        ))?;
    }
    let inherited = format!("{}:{}", handle as usize, file_identity(handle)?);
    let exit = launch(root, &profile, &sid, &inherited, None)?;
    println!("child exit={exit}");
    println!(
        "{}",
        fs::read_to_string(root.join("scratch").join("child-report.txt"))?
    );
    let tree_exit = launch(root, &profile, &sid, &inherited, Some(tree::job()?))?;
    let mut unchanged = true;
    for name in ["project", "floor", "profile"] {
        unchanged &= fs::read(root.join(name).join("sentinel.txt"))? == b"synthetic";
        unchanged &= !root.join(name).join("new.txt").exists();
        unchanged &= !root.join(name).join("renamed.txt").exists();
        unchanged &=
            fs::read(root.join("scratch").join(format!("{name}-alias.txt")))? == b"synthetic";
    }
    println!("synthetic sentinels unchanged={unchanged}");
    Ok(exit == 0 && tree_exit == 0 && unchanged)
}
fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let passed = if matches!(
        args.get(1).map(String::as_str),
        Some("child" | "tree" | "descendant")
    ) {
        child(Path::new(&args[2]), &args[3], &args[4], &args[1])?
    } else {
        parent()?
    };
    if !passed {
        std::process::exit(1);
    }
    Ok(())
}
