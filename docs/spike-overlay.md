# Spike M11-F01: the overlay window (second window on Iced 0.14)

Frontend Developer temp (worker-m11-overlay-spike), 2026-11-18, card AMN-27. Task M11-F01 of `plan-m11.md`. Throw-away code: `spikes\overlay\` (a standalone crate, outside the workspace, so `am-app`, `am-core`, `am-engine` and `am-media` are unchanged). Built with `CARGO_TARGET_DIR=target-m11fe`, release profile.

**Verdict: the overlay is feasible as planned. Every claim marked *(unverified)* in section 2.11 that could be run here is now yes. Hiding from capture and see-through combine on this PC, so the "solid background" fallback is not needed. Four things in the plan change (section 5).**

## 1. Test PC and method

- Windows 11 Home 10.0.26200.9974; three screens: DISPLAY2 2560x1440 (primary, at 0,0), DISPLAY3 1600x900 (at 2560,905), DISPLAY1 1080x1920 portrait (at -1080,0). All three are at 100 % scaling (Windows reports 96 DPI for the overlay on each), so **mixed scaling was not tested** (NOT RUN).
- Iced 0.14.0 `daemon`: main window (700x500 at 100,100, solid blue) plus an overlay (320x200 at 300,300): `transparent`, no decorations, `Level::AlwaysOnTop`, `skip_taskbar`, resizable. The overlay body is red at a chosen alpha; a solid yellow bar with black text sits on it.
- A second copy of the program (`--plain`) is the stand-in "other app" for focus tests. Mouse input is injected with `SendInput` and `SetCursorPos`.
- Pixel colours are read from real screen captures, not by eye: GDI `GetPixel` on the screen, plus the picture files listed in section 3.
- Raw log of the scripted run: `docs\spike-overlay\run-auto.txt` (debug-free release build). Re-run: `spikes\overlay\target-m11fe\release\spike-overlay.exe --auto`; capture test: `spikes\overlay\capture-test.ps1`.

## 2. Claims of plan-m11.md section 2.11 and the result

| # | Claim | Result | Evidence |
|---|-------|--------|----------|
| 1 | `iced::daemon` opens a second window with `window::open`; the view gets the window id | **YES** | Two windows ran; `view(state, id)` picks the overlay or the main view by id. |
| 2 | See-through window with solid text and marks | **YES** | Overlay at alpha 0.5 over the blue main window reads `#802766` (red 50 % over `#1933b2`); the yellow bar reads `#ffe519` (not mixed); levels 0.2 / 0.5 / 0.85 read `#422e93` / `#802766` / `#c71e31`; solid reads `#e51919`. Picture: `docs\spike-overlay\capture-visible.png`. |
| 3 | No border, always on top | **YES** | `visible=true`, no title bar; stays above the main window and above a **borderless full-screen** main window (pixels at the overlay read the overlay mix, not the full-screen content). Exclusive full screen: NOT RUN (the plan already says it does not show above those). |
| 4 | Not in the taskbar | **YES (indirect)** | Windows UI Automation on the taskbar: one button "spike-overlay.exe - 2 running windows" while 3 windows of the program existed (main, other app, overlay). The window still carries `WS_EX_APPWINDOW`; winit hides the button with the taskbar interface. Eye check on the taskbar: NOT RUN. |
| 5 | Drag by the body | **YES** | `mouse_area(...).on_press(window::drag)`: asked +120,+80, moved from (300,300) to (420,380). Also works after a Lock/unlock cycle. |
| 6 | Size by a corner grip | **YES** | `window::drag_resize(id, Direction::SouthEast)` on a 24x24 grip: asked +100,+60, size 320x200 became 420x260. |
| 7 | See-through level (slider) | **YES** | The alpha of the root container's background is the level; nothing else needed. |
| 8 | Lock: clicks pass through | **YES** | `window::enable_mouse_passthrough` adds `WS_EX_TRANSPARENT`+`WS_EX_LAYERED` (`0xc0138`); `WindowFromPoint` returns the main window; a real click at the overlay's body reached the main window (+2 events = press and release) and the overlay received none. `disable_mouse_passthrough` restores `0x40118` and drag works again. |
| 9 | A redraw does not take the focus | **YES** | With the "other app" in front: 1 s of redraws every frame at 144 per second, the other app stayed in front. |
| 10 | A new window does not take the focus | **YES, but only with the steps in section 4** | Plain open while the app is not in front: Windows kept the focus with the other app (it blocks stealing). Open right after the user clicked "Detach" in our own window (we were in front): the overlay took the focus. A click on a plain overlay also takes the focus from the other app. |
| 11 | `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)` works on the see-through overlay | **YES** | Returned ok, read-back `0x11`, no error. |
| 12 | Hidden from the app's own recorder | **YES** | See section 3: windows-capture 2.0.1 (the library of `am-media`), both its Windows Graphics Capture and DXGI Desktop Duplication paths. |
| 13 | **Hiding and see-through combine** | **YES** | Hidden + alpha 0.5: the capture shows only the main window at the overlay's place (`#1933b2` everywhere, picture `docs\spike-overlay\capture-hidden.png`). Same for hidden + solid. Not hidden: the overlay shows. Switching the affinity on and off at run time takes effect within the next frame (checked 1 s after). |
| 14 | Hiding from a Teams or Google Meet share | **NOT RUN** | No meeting app was run here. Four independent capture paths all exclude the window (section 3), which is what Microsoft documents for this flag; what Teams or Meet use is still for the user's manual test (M11-T03). |
| 15 | Two screens, different scaling | **PARTLY** | Overlay moved to screen 3 (1600x900) and screen 1 (portrait): still 320x200 at 96 DPI, drawn correctly (bar `#ffe519`). All screens here are 100 %, so different scaling: NOT RUN. |
| 16 | Cost per frame | **MEASURED** | Section 6. |

## 3. Capture-hiding: which capture paths were tried

The overlay was held open over the main window (stealth open, section 4) and one picture was taken per path, once with the switch off and once on. Pixels read at the overlay's body (`bg`), the yellow bar (`bar`) and just outside it.

| Capture path | Switch off: bg / bar | Switch on: bg / bar |
|--------------|---------------------|---------------------|
| windows-capture 2.0.1, Windows Graphics Capture (the app's recorder) | `#802766` / `#ffe519` | `#1933b2` / `#1933b2` (overlay absent) |
| windows-capture 2.0.1, DXGI Desktop Duplication | `#802766` / `#ffe519` | `#1933b2` / `#1933b2` |
| ffmpeg 8.1.2 `gdigrab` (GDI, one picture and a 1 s video frame) | `#802766` / `#ffe519` | `#1933b2` / `#1933b2` |
| ffmpeg `ddagrab` (DXGI Desktop Duplication) on the primary output | `#802766` / `#ffe519` | `#1933b2` / `#1933b2` |
| .NET `CopyFromScreen` (the PrintScreen path) | same as GDI | same as GDI |

The excluded window is simply absent (not black). NOT RUN: Teams, Google Meet, the Windows snipping tool, Xbox Game Bar, OBS, Remote Desktop (a remote session may not honour the flag). What the user sees on the physical screen with the switch on cannot be proven by a capture; Microsoft documents that the window stays visible to the user, and the user's manual test must confirm it.

## 4. Behaviour that is not in the documentation and changes how the overlay is built

1. **Winit rewrites the extended window styles.** `WS_EX_NOACTIVATE` (the flag that stops the window taking the focus when clicked) set with `SetWindowLongPtr` was lost after `window::set_mode(Windowed)` and after toggling pass-through; the spike had to re-apply it twice in one run. The affinity setting was not lost. So `win.rs` must (a) set `WS_EX_NOACTIVATE` after the window is shown, and (b) check `GetWindowLongPtr` on each tick or after each window operation (cheap) and set it again when the bit is missing.
2. **Open the overlay hidden.** `Settings { visible: false }`, then in order: read the handle (`window::raw_id`), set `WDA_EXCLUDEFROMCAPTURE` when the switch is on, `window::set_mode(Mode::Windowed)` to show it, then set `WS_EX_NOACTIVATE`. This leaks no frame to a capture and did not take the focus (other app stayed in front after open, after 1 s of redraws, and after a real click on the overlay: with the bit set a click on the overlay no longer takes the focus; without it a click does).
3. **The handle** comes from `window::raw_id` (a `u64` that is the HWND), simpler than `window::run`; no `raw-window-handle` import is needed.
4. **`skip_taskbar`** is a field of `window::settings::PlatformSpecific` (Windows).
5. **`iced::daemon` style:** `.style(...)` is one function for all windows (it does not get the window id), so it returns a transparent background; the main window's view must paint its own solid background in a root container (the spike did this; the plain main window with `transparent: false` was not tried without it).
6. **Click handling:** the press on the body starts `window::drag`, which runs a modal move loop on the UI thread until the button is released; ticks and subscriptions pause while the user drags (about as long as the drag). Fine for an overlay, worth knowing for the recording bar timer (do not hold anything that must not stall).
7. An injected press right after a press on another window did not reach the overlay in one run; a dedicated run (`--dragtest`) was clean. Treat as a test artefact, not an app fault.

## 5. Changes to the plan (applied to `plan-m11.md`)

- Section 2.11 "If hiding and see-through cannot be combined": they can be combined; the solid-background fallback and its settings text are removed from the plan (kept as a note: only if a meeting app is found where hiding fails, nothing in the app can fix that).
- "Not in the taskbar" and "never takes the focus" are verified, with the two build steps of section 4 (re-apply `WS_EX_NOACTIVATE`; open hidden, then show).
- "How a second window is built": handle through `window::raw_id`; `window::run` not needed; `raw-window-handle` row dropped from the dependency table; `windows-sys` needs more features than the one call (`Win32_UI_WindowsAndMessaging` for the affinity and the style bits).
- M11-F02: the `daemon` `style` is shared, the main view paints its own background.
- Risk 5 closes (works); risk 6 narrows to "the meeting app decides" (four capture paths tested, no meeting app); mixed scaling and exclusive full screen stay unchecked.

## 6. Cost

Release build, GPU renderer (wgpu), a 144 Hz screen, six-second runs, process CPU time from `GetProcessTimes` (all threads):

| Run | Frames per second | CPU of one core | ms CPU per frame |
|-----|------------------|-----------------|-------------------|
| Main + overlay, everything redrawn every frame (worst case, a subscription asks for a frame each time) | 143.5 | 23.2 % | 1.62 |
| Main only, same | 143.5 | 25.3 % | 1.76 |
| Idle (redraw only on events), main + overlay open | 0 | 1.5 % | n/a (94 ms over 6.1 s) |
| Idle, main only | 0 | 0.5 % | n/a (31 ms over 6.1 s) |

An open overlay costs nothing measurable when every frame is drawn (the difference is inside the run-to-run noise) and about 10 ms of CPU per second when idle (the spike's pass-through and style checks run on a 100 ms tick, which is part of that). GPU time and video memory were not measured. The first (debug) build gave the same picture, and 1.3 s max gap between frames in that run came from the test's own `sleep` calls on the UI thread.

## 7. What was not checked (for the user's manual test, M11-T03)

- Teams and Google Meet whole-screen share; the snipping tool; Xbox Game Bar; OBS; Remote Desktop.
- The physical screen with the switch on (that the overlay is still visible to the user).
- Mixed-DPI screens (all three here are 100 %).
- Exclusive full screen (a game or a video player in true full screen).
- A click on the overlay after it was dragged by a very quick press (see section 4, item 7).

## 8. Incident (report, not a finding)

The first run of the scripted test used the system's Notepad as the "other app" and ended with `taskkill /IM notepad.exe /F`. That also closed the user's own Notepad windows, which were open before the test. Notepad on Windows 11 restores unsaved tabs when it is opened again, but this was not verified. The test now spawns its own stand-in window and kills only that process. The first run's full-screen pictures (which showed the user's desktop) were deleted; the two pictures kept in `docs\spike-overlay\` contain only the spike's own windows.
