# Test report M21 (Desktop UI & Terminal Fixes), 2026-12-16, card AMN-52

Tester: m21-test. Shared uncommitted tree, build dir `target-m21-test` (deleted). Builds were not blocked by M11 edits.

## Result: PASS (with manual checks listed below)

| Req | Criterion | Result | Evidence |
|---|---|---|---|
| M21.1 | Composer Send/Steer never crushed/overlapped at narrow width | PASS | `composer.rs`: tools in `Fill` wrapping row, Send/Steer group in `Shrink` container, Send fixed 100 px, status line on its own row; same structure in `chat.rs`. New test `m21_1_send_controls_are_never_crushed_or_overlapped_at_narrow_widths` (null-renderer layout at widths 240/260/320/480/900: controls keep full width, stay inside right edge, tools never overlap them). Caveat: the test mirrors the toolbar structure (real `view` needs the GPU renderer); below ~230 px the controls alone cannot fit (unavoidable). |
| M21.1 | Chat composer checked | PASS (code review) | `screens/chat.rs` uses the same wrap/Shrink layout; not layout-tested. |
| M21.2 | Plain-text paste spawns no subprocess | PASS | grep: no `powershell`/`Command` in `attach.rs`, `update/composer.rs`, `term.rs`. `paste_image` checks formats in-process (`clipboard-win`) and returns `None` before creating any folder/file; text then goes via `iced::clipboard::read()`. Tests `text_only_is_not_an_image`, `png_beats_dib_and_dib_beats_text`. |
| M21.2 | Image paste still saves `pasted-<time>.png` and attaches | PASS (logic) | `paste_image` writes `pasted-%H%M%S.png`; PNG bytes saved as is, DIB decoded (`dib_decodes_to_png`, `bad_dib_is_rejected`); `PastedImage(Some)` -> `add_pasted`. Real clipboard read not unit-tested. |
| M21.2 | Terminal Ctrl+Shift+V | PASS (code) | already `iced::clipboard::read`, unchanged. |
| M21.3 | am-term exposes mouse mode and encoding | PASS | am-term tests `decset_modes_are_detected`, `encodings_are_detected`, `mouse_mode_survives_the_alternate_screen_switch`, `mouse_reporting_is_off_by_default`. |
| M21.3 | SGR and normal wheel encoding, up/down, 1-based coords | PASS | `wheel_mouse_bytes_sgr_and_normal` (`ESC[<64;5;3M`, `ESC[<65;..M`, normal `ESC[M`+bytes, col/row 0 -> 1, UTF-8), `with_mouse_reporting_the_wheel_goes_to_the_cli_at_the_pointer_cell`. |
| M21.3 | Touchpad pixel accumulation | PASS | `touchpad_pixels_add_up_to_line_steps_with_mouse_reporting`, `wheel_steps_keep_the_remainder`. |
| M21.3 | Fallback to local scrollback when reporting off; alt screen arrows | PASS | `without_mouse_reporting_history_scrolls_locally_and_alt_screen_uses_arrows`, `on_the_alternate_screen_the_wheel_goes_to_the_cli_as_arrow_keys`. |
| M21.3 | Shift+Wheel local | PASS | `shift_wheel_scrolls_local_history_even_with_mouse_reporting`. |

## Runs
- `cargo test -p am-term`: 21 passed, 0 failed.
- `cargo test -p am-app`: 398 passed, 0 failed (397 + 1 new layout test).
- `cargo clippy -p am-app -p am-term --all-targets`: no warnings in M21 files (attach.rs, term.rs, screens/composer.rs, screens/chat.rs, snapshot.rs, fake/term.rs). Remaining warnings are pre-existing/other work: am-term `stream.rs` result_unit_err (2), `engine_backend/providers.rs` unused fn, `app/state.rs` and `model/providers.rs` large variants, `composer.rs:526/564` field assignment, am-engine `submit_proof.rs`.
- Added test: `screens/composer.rs` (test module only).

## Needs a manual check in the running app
1. Narrow the agent pane: Send/Steer fully visible and clickable; tool buttons wrap; status line readable (also in the Chat composer).
2. Ctrl+V of plain text is instant; Ctrl+V of a screenshot (Win+Shift+S, Snipping Tool, browser "copy image") attaches a `pasted-*.png` chip; image from apps that put only CF_DIBV5 on the clipboard.
3. Claude Code: mouse wheel and touchpad scroll its view without cycling prompt history; Shift+Wheel scrolls local history; a plain shell still scrolls local scrollback.

## Fix pass (AMN-54, 2026-12-16, m21-fix)

Review should-fix items S1-S5 fixed. `cargo test -p am-term -p am-app`: am-term 21, am-app 399 passed, 0 failed. Clippy: no warnings in the changed files.

- S1: wheel sent to the CLI (mouse reporting and alt-screen arrows) now sets `scroll = 0` and clears the selection. Test `sending_the_wheel_to_the_cli_returns_the_view_to_the_live_screen` (both branches, `scroll = 5`).
- S2: normal/X10 encoding clamps col/row to 95, so bytes stay < 0x80. SGR and UTF-8 are not clamped. Test `wheel_mouse_bytes_sgr_and_normal` updated (col 500 gives byte 127, all bytes ASCII, SGR keeps 500/300).
- S3: outer toolbar row in composer and chat is a wrapping row (`.wrap()`), so the controls drop to their own line. Send/Steer/Post stay full size.
- S4: headless layout test `m21_1_send_controls_are_never_crushed_or_overlapped_at_narrow_widths` at widths 250, 400, 800, for both the composer and the chat toolbar. It checks that the controls are not crushed, nothing overflows, and tools and controls do not intersect. It mirrors the widget structure with the null renderer; the real `view` still needs the manual check.
- S5: `term_foot` hints wrap (no fixed 28 px height). The scroll hint reads "Scroll for history (Shift+wheel when the CLI uses the mouse)".
- Not verified live (needs the GUI): visual check of narrow panes and the hint bar.
