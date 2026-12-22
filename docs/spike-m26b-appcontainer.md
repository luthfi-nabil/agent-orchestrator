# M26b AppContainer containment spike (AMN-149)

## Result

2026-12-22, Windows host, Rust 1.89.0. Standalone synthetic probe passed (exit 0). This is initial evidence for the M26b isolation prerequisite. Full production/provider isolation remains unverified and all review adapters remain unavailable.

Run from app with the locally cached dependencies:

```powershell
cargo run --offline --manifest-path scripts/appcontainer-probe/Cargo.toml --target-dir target-m26b-sandbox
cargo clean --manifest-path scripts/appcontainer-probe/Cargo.toml --target-dir target-m26b-sandbox
```

The independent Cargo workspace uses windows-sys 0.61.2. No product workspace crate is changed or built. The parent creates a uniquely named temporary AppContainer profile, passes its SID with zero capabilities in STARTUPINFOEXW, and starts a copy of the probe with CreateProcessW. It passes a minimal environment of Windows system/profile directory paths and scratch TEMP/TMP, and disables handle inheritance. ACL grants apply only to the disposable root/executable (RX, without inheritance) and scratch (modify, inheritable, low integrity). Sibling project, floor and profile fixtures retain their ordinary inherited ACLs. A hard link to each sentinel is created inside scratch. No live provider, credentials, external network connection, host policy change or permissions change outside the disposable objects occurred.

## Observed evidence

Final run output:

```text
child exit=0
TokenIsAppContainer=1; matching SID=true
private scratch read/write=true
project: read=Some(5), write=Some(5), create=Some(5), alias-read=Some(5), alias-write=Some(5), rename=Some(5), delete=Some(5)
floor: read=Some(5), write=Some(5), create=Some(5), alias-read=Some(5), alias-write=Some(5), rename=Some(5), delete=Some(5)
profile: read=Some(5), write=Some(5), create=Some(5), alias-read=Some(5), alias-write=Some(5), rename=Some(5), delete=Some(5)
parent inheritable handle: valid=0, error=Some(6)
synthetic sentinels unchanged=true
profile cleanup HRESULT=0x0
fixture cleanup complete
```

Error 5 is access denied; error 6 is invalid handle. The child tried actual read, overwrite, create, rename and delete operations on each sibling and read/overwrite across hard-link aliases. The parent verified the original sentinel and alias bytes, absence of new/renamed files, and the child exit code. The child queried its own token and compared the returned SID with the profile SID. One deliberately inheritable parent file handle was absent at its numerical value in the child. The child is bounded by a 15-second wait; on timeout the parent terminates and reaps it. The build directory was cleaned and no AMN149 temporary fixture directories were left. Standalone formatting and Clippy with warnings denied passed.

The first launch with an empty environment returned Win32 203; SystemRoot alone also returned 203. Adding the minimal Windows directory variables allowed process launch. An initial token SID query used an undersized buffer; a size-query followed by aligned allocation fixed it. Each attempt reported successful profile and fixture cleanup.

## Limits and next step

The result applies to ordinary inherited ACLs on these synthetic fixtures on this host. It cannot establish denial for arbitrary host ACLs granting app packages access, other filesystem volumes, all aliases (junctions, symlinks, device paths), registry, named objects/IPC, privileged brokers, or actual user profile or floor access. The handle check covers one sentinel and one launch, and the capability count is set at launch but not separately enumerated from the child token. No network probe or authentication was attempted. The child does not spawn descendants, so this test does not exercise process-tree teardown.

Next, extend disposable-only probes with descendant token and Job Object containment, junction/symlink aliases, alternative ACL configurations and synthetic IPC targets. Establish fail-closed runtime ACL/path validation, restricted egress and isolated subscription authentication per provider before any product adapter can be enabled. Keep the previously implemented production runner unavailable in the interim.

## AMN-151 | Combined AppContainer and Job Object tree probe

2026-12-22. Final standalone Windows probe passed (exit 0). The previous single-child scenario runs first, then a separate tree launch using the same disposable fixtures and profile. The parent sets an unnamed, non-inheritable Job Object with only KILL_ON_JOB_CLOSE (no breakaway flags). The job list and security capabilities are both process creation attributes, and the child is created suspended. IsProcessInJob confirms membership before ResumeThread; failure aborts the probe. The child launches the same synthetic executable as a descendant with no window. Both independently enumerate their token AppContainer flag, SID and TokenCapabilities count, run the original direct and hard-link fixture operations, and write separate scratch reports. The child waits for the descendant, which publishes readiness and sleeps for up to 60 seconds. The parent has a bounded readiness wait, queries job membership, accounting and the PID list, retains process handles, then closes its sole job handle and verifies signaled process handles.

Final observed results:

- Original child exit 0, AppContainer flag 1, expected SID match, capability count 0, scratch read/write true.
- Tree child and descendant each returned AppContainer flag 1, expected SID match, capability count 0 and scratch read/write true.
- All seven operations (read, overwrite, create, hard-link read, hard-link overwrite, rename, delete) on each project, floor and profile fixture returned Win32 5 in all three processes. Parent verified unchanged sentinel and alias bytes and absence of newly created or renamed files.
- The original child and tree child both reported the deliberately inheritable parent sentinel handle absent, with invalid handle error 6 in the final run. An earlier run observed a valid numerical handle collision; the check now compares volume/file index for a reused file handle and accepts known non-file handle types.
- Tree child PID 1656 and descendant PID 24184 were alive before cancellation (wait result 258), and the descendant was a member of the same job. Accounting and PID enumeration observed four active members, including two additional PIDs 59836 and 56020. Their executable identities were not established. Earlier runs observed three or four members, so the check requires both known synthetic PIDs and verifies all additional enumerated member handles as well.
- After job close all four observed process handles signaled. Child and descendant both returned exit code 0 despite being terminated before their normal 60-second sleep/wait could complete. Profile deletion HRESULT 0 and fixture cleanup completed. Subsequent host inspection found none of the four PIDs or AMN149 temporary fixture directories remaining.

Validation from app (all passed):

```powershell
cargo fmt --manifest-path scripts/appcontainer-probe/Cargo.toml -- --check
cargo clippy --offline --manifest-path scripts/appcontainer-probe/Cargo.toml --target-dir target-m26b-tree --all-targets -- -D warnings
cargo run --offline --manifest-path scripts/appcontainer-probe/Cargo.toml --target-dir target-m26b-tree
cargo clean --manifest-path scripts/appcontainer-probe/Cargo.toml --target-dir target-m26b-tree
```

This extends the initial evidence to one controlled process tree and cancellation on job handle close. The earlier limits still apply to arbitrary ACLs, junction/symlink and other alias types, registry/IPC/broker access, actual profile and unrelated floor access, inherited handles beyond the one sentinel, provider-specific executable and credential isolation, egress, and subscription authentication. No hostile breakout attempt or production integration was exercised. No provider was started or adapter enabled.
