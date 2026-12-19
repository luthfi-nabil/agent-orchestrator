# Review — M21 Desktop UI & Terminal Fixes (AMN-53)

Reviewer: m21-review (Opus 5.5), 2026-12-16. Read-only review of the uncommitted tree.
Scope: M21.1 composer narrow-width layout, M21.2 instant clipboard paste, M21.3 Claude Code wheel scrolling.
Files: `am-app/src/screens/composer.rs`, `screens/chat.rs`, `attach.rs`, `am-app/Cargo.toml`, `am-term/src/snapshot.rs`,
`am-term/src/lib.rs`, `am-app/src/term.rs`, `engine_backend.rs` (term snapshot part), `fake/term.rs`.
Not judged: M11 changes in the same tree (`EngineEvent::Assist`, `CoreKind::Meeting`, `media_tests.rs`, am-core, am-engine).

## Verdict: **MERGE-READY**

No must-fix items. All three requirements are met in code. Should-fix items below are edge cases; none blocks.
Live behaviour (Claude Code under ConPTY, real image paste, visual narrow layout) is not verified by this review.
The Tester (AMN-52) must check it.

Build check: `cargo clippy -p am-term -p am-app --all-targets` (GNU toolchain, `CARGO_TARGET_DIR=app\target-m21-review`) exits 0.
No warnings come from the M21 files. The remaining warnings were already there: am-term `stream.rs` result_unit_err,
am-app `providers.rs` dead code, `state.rs` and `model/providers.rs` large_enum_variant, and `composer.rs` field_reassign
in tests.

## What was checked and is correct

- **Clipboard (M21.2)**: the PowerShell subprocess is gone. `paste_image` first checks formats with `IsClipboardFormatAvailable`,
  which needs no open and costs microseconds. Plain text returns `None` before any disk or subprocess work, then
  `iced::clipboard::read()` pastes the text as before.
  - Priority is PNG (registered `"PNG"`), then `CF_DIB` or `CF_DIBV5`, then text.
  - Reading `CF_DIB` when only `CF_DIBV5` or `CF_BITMAP` is native is correct: Windows synthesizes `CF_DIB`.
  - The synthesized 32-bit `BI_BITFIELDS` header with 3 trailing masks is handled (`attach.rs:122`).
  - Bottom-up and top-down DIBs are handled, and so is row stride padding.
  - Size is capped at 16384² and checked against the data present before allocating, so a bad header cannot cause a huge allocation.
  - `get_clipboard` opens with `new_attempts(10)` (10 × 5 ms retry, Chrome's value) and closes on drop. A clipboard held by
    another app falls back to a text paste.
  - Windows gating is right: `clipboard-win` is a `cfg(windows)` dependency, and the non-Windows stubs return `false`.
    `png` is cross-platform.
- **Terminal paste**: `Ctrl+Shift+V` already used `iced::clipboard::read` and is unchanged (no subprocess).
- **Mouse protocol exposure (M21.3)**:
  - `Snapshot.mouse_mode` and `mouse_encoding` are mapped one to one from vt100 and re-exported.
  - `TermSnapshot.mouse_report` is true only for 1000, 1002 and 1003, which is right because mode 9 has no wheel.
  - Mode survives the alt-screen switch, and a test covers it.
  - Every `Snapshot` and `TermSnapshot` struct literal in the workspace is updated. web-app does not construct them.
- **Wheel encoding**:
  - SGR `ESC[<64|65;col;rowM` with 1-based cells, no coordinate limit.
  - Normal encoding: `ESC[M` + (b+32, x+32, y+32), clamped to 255.
  - UTF-8 (1005): values ≥ 128 are 2-byte, capped at 2047.
  - Button 64 is wheel up and 65 is wheel down. The sign convention matches local scrollback (positive y = up).
- **Delta handling**: line deltas give one event per notch, fractional high-res wheel deltas accumulate, and pixel
  deltas add up per `CELL_H`. At most 10 events go out per movement.
- **Modes**:
  - Mouse reporting off: local scrollback is kept.
  - Alt screen without reporting: the wheel sends arrows, and the `max == 0` guard is rightly dropped.
  - Shift+wheel always scrolls local history.
- **Layout (M21.1)**: the Send/Steer/Send group is `Shrink`, so it is laid out first and never compressed. The tools
  wrap inside a `Fill` container. The status line has its own row. The Chat composer got the same treatment.

## Must-fix

None.

## Should-fix (ranked)

**S1. Wheel sent to the CLI while the view is scrolled into local history: nothing visibly happens.**
`am-app/src/term.rs:463` (mouse reporting branch) and `term.rs:484` (alt-screen arrows branch) publish `TermKey` but leave
`state.scroll` unchanged. A typed key resets it (`term.rs:553`). Scenario: the user scrolls history up, then the CLI
enables mouse reporting or the alt screen. Every wheel event then goes to the CLI while the pane keeps showing old history.
The pointer row is also computed for the live screen, not for the shown lines.
Fix: in both branches set `state.scroll = 0; state.sel = None;` before publishing, as the key path does. Alternatively,
while `state.scroll > 0`, first use the wheel to scroll local history back to 0. Add a test with `st.scroll = 5` and
mouse reporting on.

**S2. Normal (X10) mouse encoding sends raw bytes ≥ 0x80 that ConPTY reads as invalid UTF-8.**
`term.rs:82` `wheel_mouse_bytes`, `MouseEnc::Normal` branch. On Windows the PTY input is ConPTY, which decodes input as
UTF-8. A column or row ≥ 96 gives a byte ≥ 128 that is not valid UTF-8 on its own, so the sequence is garbled. A pane
wider than 95 columns is common. This matters only for programs that enable 1000 without 1006 or 1005; Claude Code and
modern TUIs use SGR.
Fix: for `Normal`, clamp `col` and `row` to 95 so every byte stays ASCII. For a wheel the exact cell rarely matters, and
xterm also degrades past its limit. Alternatively, emit the UTF-8 form on Windows. Update the test at `term.rs` that
expects `255` for col 500.

**S3. Composer toolbar can still overlap at very narrow panes.**
`screens/composer.rs:459` and `screens/chat.rs:1291`: the controls group (about 240 px: two mode buttons and a 100 px
Send) takes its width first. When the space left is narrower than the widest tool button ("＋ File or image",
about 120 px), the wrapping row lays out its items at their natural width and they overflow under the controls.
The floor is a `pane_grid` with no `min_size`, so a pane can be dragged below about 400 px. Popouts (min 520 px) are fine.
Fix: make the outer row a wrapping row (`row![tools…, controls].wrap()`), so the controls drop to their own line instead
of overlapping. Alternatively, use `responsive(|size| …)` to stack the tools above the controls under a width threshold.

**S4. No layout test for narrow width (requirement M21.1, "add layout/unit tests where applicable").**
Only `attach::tests` were added for M21.1 and M21.2. Fix: a headless test that builds `composer::view` in a narrow
`Limits`, for example via `iced_test`/`Simulator` at 360 px and 600 px. It should check that the Send button's bounds do
not intersect any tool button and lie inside the composer. If that is too costly, record the manual check in the test
report.

**S5. Terminal hint bar still clips at narrow widths, and its text is now incomplete.**
`screens/floor.rs:871-889`: four labels sit in a non-wrapping row in a fixed 28 px bar. The requirement asked to check
the hint bar. "Scroll for history" (`floor.rs:884`) is no longer true when the CLI takes the mouse.
Fix: drop the secondary labels below a width threshold, or clip the row with `.clip(true)` and put the most useful hint
first. Change the text to "Scroll for history (Shift+wheel when the CLI uses the mouse)".

## Nits

- `attach.rs:106` `dib_to_png`:
  - `BI_BITFIELDS` masks are skipped, not read, and BGRA order is assumed. A 32-bit DIB with RGBA masks would swap red
    and blue. This is rare: Windows' synthesized DIBs are BGRA.
  - Alpha is dropped. This is documented, and PNG-format sources keep alpha.
  - `clr_used * 4` at `attach.rs:123` can overflow on a 32-bit target. Use `checked_mul`.
- `attach.rs:56` `paste_image` does synchronous clipboard work, and for big DIBs a PNG encode, inside an async fn polled
  on a tokio worker. It does not block the UI thread, but `tokio::task::spawn_blocking` would be cleaner for 4K+ images.
- `term.rs:448`: the Shift state is only updated by `ModifiersChanged`. If the window loses focus with Shift held, the
  wheel keeps scrolling locally until the next modifier change. Clear `shift` on `window::Event::Unfocused`.
- Ctrl and Alt modifiers are not encoded into the wheel button (+16 and +8). Xterm does encode them. This is optional.
- Pre-existing: the alt-screen arrow fallback sends `ESC[A`/`ESC[B` even when DECCKM (`application_cursor`) is set;
  `ESC O A` would be correct there.
- Excel and some Office copies put a bitmap next to text, so `Ctrl+V` attaches an image. This is the same as before
  (PowerShell `GetImage`), but worth a note in the user docs. `Ctrl+Shift+V` in the terminal always pastes text.

## Live checks for the Tester (not code findings)

1. Run Claude Code in an agent pane and check whether `mouse_report` turns on. This depends on ConPTY passing DECSET
   1000 and 1006 through, and on the CLI requesting them.
   - If it turns on: the wheel and touchpad scroll the CLI, and prompt history does not cycle.
   - If it stays off: the wheel scrolls local scrollback.
2. Paste plain text with Ctrl+V: it must be instant. Paste a Snipping Tool screenshot (PNG format) and an image copied
   from Paint (DIB only): each must create a `pasted-*.png` chip that opens correctly and is upright.
3. Narrow the agent pane to about 450 px and 350 px, and check the Send button and the Chat Post button.

## Fixes (AMN-54, 2026-12-16)

S1-S5 are fixed by m21-fix; details and tests are in `test-report-m21.md`, section "Fix pass". Nits are untouched. Needs a re-check by the Tester or Reviewer, and a live narrow-pane look.
