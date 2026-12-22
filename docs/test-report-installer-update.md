# Test report: installer update/reinstall (AMN-157, HFI-1..HFI-6), v0.2.1

Tester: hfi-test, 2026-12-22. Script under test: `app/installer/agent-monitor.iss` (hfi-dev, AMN-156). No product file edited.

## Safety
Compiled with ISCC into `app\target-hfi-test\out`. Only the `/DTestMode=1` identity (AppId `{5C7A1D3E-...}`, `am-installer-test.exe`) was installed, per-user (`/CURRENTUSER`), with `/LOG`. Stages were fake (copies of `ping.exe` as the app exe). The real `agent-monitor.exe` (pid 54284) was never touched; the real AppId key never existed during the run; no cargo build.

## Default build (no TestMode)
Compiled to scratch only (not run). Preprocessed output: `AppId={{8E3F6B4A-2C91-4E5D-A7C2-9F1B4D8E3A6C}`, `AppName=Agent Monitor`, `DefaultDirName={autopf}\Agent Monitor`, `agent-monitor.exe`, `LicenseFile=...\LICENSE.txt`, `AppCopyright=Copyright (c) 2026 luthfi-nabil. MIT License.`, `LICENSE.txt` in [Files]. Uninstall key constant matches the real AppId. PASS.

## Results
| Crit | Result | Evidence (my own runs) |
|---|---|---|
| HFI-1 fresh install | PASS | `/VERYSILENT /DIR=scratch`: exit 0, DisplayVersion `0.2.0-test`, files + `docs\old-only-doc.md` present |
| HFI-2 update, data kept | PASS | 0.2.0 -> 0.2.1 `/VERYSILENT` with no `/DIR`: reused the registry folder, `UPDATE ... (no prompt)`; `old-only-doc.md` removed, `new-doc.md` added; sentinel file in `{app}` kept; fake `%APPDATA%` settings hash identical |
| HFI-3 same version | PASS (silent run; dialog by code + wait) | `/SILENT`: `REINSTALL (silent, no prompt)`, exit 0. Interactive: setup waits at the dialog (log stops after "found install"); my UI Automation could not read the dialog text, so the wording and Cancel were taken from the developer's log and the code |
| HFI-4 downgrade | PASS (silent); interactive same note | silent 0.2.0 over 0.2.1: exit 1, refused, version unchanged; with `/ALLOWDOWNGRADE`: installs (0.2.10 -> 0.2.1 ok) |
| HFI-5 running app closed | PASS | `/SILENT` and `/VERYSILENT` with a running `am-installer-test.exe`: `RestartManager found an application using one of our files`, process gone afterwards, exit 0 |
| HFI-6 silent update | PASS | `/SILENT` and `/VERYSILENT`, no dialogs, exit 0 |
| Version compare edges | PASS | 0.2.9 over 0.2.1 updates; 0.2.10 over 0.2.9 updates (numeric, not text); 0.2.9 over 0.2.10 refused |
| Uninstall | PASS | `unins000.exe /VERYSILENT` exit 0: key, exe, Start-menu and desktop shortcuts gone. The install folder stayed only because my own sentinel file lived in it (Inno never deletes unknown files); scratch removed afterwards |

## Code review (read critically)
No blocking defect. Notes, lowest severity first:
1. (Low) `[InstallDelete] {app}\docs` runs whenever the mode is not fresh. If a script passes `/DIR=<other>` together with an update, `{app}` is that folder and its `docs` subfolder is cleared. User data under `%APPDATA%` / `.agentmonitor` is outside `{app}`, so it is safe. Suggest keeping `/DIR` out of in-app update calls.
2. (Low) `CompareVersions`: pre-release suffixes compare as plain text (`beta.10` < `beta.9`); a leading `v` or a suffix without a dash (`1.0rc1`) is read as 0 or ignored. Release builds use plain `X.Y.Z`, so it does not matter today.
3. (Low) Missing `DisplayVersion` is treated as older (update), which is the safe choice. An HKLM install found by a per-user setup relies on `UsePreviousPrivileges=yes`; an admin/HKLM update was NOT tested (no elevation).
4. (Info) `/SUPPRESSMSGBOXES` does not hide the reinstall/downgrade task dialogs; scripted updates must use `/SILENT` or `/VERYSILENT`.
5. (Info) The Welcome page is skipped on fresh installs (as before) and shown only for update, reinstall and downgrade.
Not tested: a real update of the real exe, all-users update, SmartScreen, `package.ps1` full build.

## Verdict: PASS. No defects that block v0.2.1.
