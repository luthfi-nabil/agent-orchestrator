//! Queue submit-proof evaluation (`M14.1`, AC-1, AC-2).
//!
//! Extracted from `runtime.rs` to keep `runtime.rs` under the 1,000-line ceiling and to provide
//! pure, testable proof evaluation for screen-based CLIs (collapsed/wrapped pastes, busy
//! transitions, transcript expansion, steer-join) alongside generic/plain-shell CLIs.

use crate::provider_screen::{self, ScreenState};
use crate::runtime::InFlight;
use am_term::PtySession;

/// Pure inputs to [`evaluate_screen_proof`].
#[derive(Debug, Clone)]
pub(crate) struct ScreenProofCtx<'a> {
    pub screen_detection: bool,
    pub output_bytes: u64,
    pub baseline_bytes: u64,
    pub paste_baseline_bytes: u64,
    pub was_busy_before: bool,
    pub had_steer_hold_before: bool,
    pub snippet: &'a str,
    pub snippet_seen: bool,
    pub history_before: usize,
    pub history_now: usize,
    pub screen_state: ScreenState,
    pub has_steer_hold_now: bool,
    pub input_area: &'a str,
}

/// Pure evaluator of screen submit-proof.
///
/// Four proof paths:
/// 1. **Busy-transition** (`screen_detection && !was_busy_before`): output grew since paste and CLI
///    transitioned to `ScreenState::Busy`. Disabled for `was_busy_before == true` (Steer `join`).
/// 2. **Transcript-history appearance** (`screen_detection`): output grew since paste and the
///    prompt snippet appeared above the input box (`history_now > history_before`). Handles
///    collapsed `[Pasted text #1]` and horizontally scrolled inputs.
/// 3. **Steer-join** (`screen_detection && was_busy_before`): output grew since paste and either a
///    new steer-hold marker appeared (`!had_steer_hold_before && has_steer_hold_now`) or the
///    snippet expanded into transcript history.
/// 4. **Classic input-cleared** (generic/non-screen CLIs and fallback): output grew and the
///    snippet was seen before Enter and is no longer inside `input_area`.
pub(crate) fn evaluate_screen_proof(ctx: &ScreenProofCtx<'_>) -> bool {
    if ctx.screen_detection && ctx.output_bytes > ctx.paste_baseline_bytes {
        // 1. Busy-transition proof (never fires on Steer `join` where `was_busy_before == true`).
        if !ctx.was_busy_before && ctx.screen_state == ScreenState::Busy {
            return true;
        }
        // 2. Transcript-history expansion proof (handles collapsed/scrolled pastes).
        if !ctx.snippet.is_empty() && ctx.history_now > ctx.history_before {
            return true;
        }
        // 3. Steer-join proof (busy turn already running before paste).
        if ctx.was_busy_before && !ctx.had_steer_hold_before && ctx.has_steer_hold_now {
            return true;
        }
    }

    // 4. Classic input-cleared proof.
    let bytes_grew = ctx.output_bytes > ctx.baseline_bytes
        || (!ctx.screen_detection && ctx.output_bytes > ctx.paste_baseline_bytes);
    bytes_grew && screen_proof(ctx.snippet_seen, ctx.snippet, ctx.input_area)
}

/// Screen proof of a submit (CLIs without hooks).
pub(crate) fn screen_shows_submit(
    session: &PtySession,
    provider_name: &str,
    screen_detection: bool,
    screen_state: ScreenState,
    f: &InFlight,
) -> bool {
    let output_bytes = session.output_bytes();
    if output_bytes <= f.paste_baseline_bytes && output_bytes <= f.baseline_bytes {
        return false;
    }
    let snap = session.snapshot();
    let screen = snap.text();
    let full = session.full_text();
    let transcript_above = provider_screen::transcript_above_input(provider_name, &full);
    let history_now = snippet_count(&transcript_above, &f.snippet);
    let has_steer_hold_now = provider_screen::has_steer_hold_marker(&screen);
    let input_area = if screen_detection {
        let rows: Vec<&str> = screen
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        let start = rows.len().saturating_sub(provider_screen::INPUT_BOX_ROWS);
        rows[start..].join("\n")
    } else {
        snap.row_text(snap.cursor_row)
    };
    evaluate_screen_proof(&ScreenProofCtx {
        screen_detection,
        output_bytes,
        baseline_bytes: f.baseline_bytes,
        paste_baseline_bytes: f.paste_baseline_bytes,
        was_busy_before: f.was_busy_before,
        had_steer_hold_before: f.had_steer_hold_before,
        snippet: &f.snippet,
        snippet_seen: f.snippet_seen,
        history_before: f.history_before,
        history_now,
        screen_state,
        has_steer_hold_now,
        input_area: &input_area,
    })
}

/// How often the first line of the prompt occurs in the terminal text. Whitespace is ignored,
/// because long prompts or paths wrap. Counted before the paste and again before Enter, so text
/// that scrolled away (a plain shell runs each pasted line at once) still counts as seen.
pub(crate) fn snippet_count(text: &str, snippet: &str) -> usize {
    let squash = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    let snip = squash(snippet);
    if snip.is_empty() {
        return 0;
    }
    squash(text).matches(&snip).count()
}

/// Pure rule of the classic screen proof: the snippet must have been seen before Enter and must be
/// gone from the input area now. A snippet never seen (collapsed paste placeholder) proves nothing
/// on the classic path alone.
pub(crate) fn screen_proof(snippet_seen: bool, snippet: &str, input_area: &str) -> bool {
    snippet_seen && !snippet.is_empty() && snippet_count(input_area, snippet) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_ctx<'a>(snippet: &'a str, input_area: &'a str) -> ScreenProofCtx<'a> {
        ScreenProofCtx {
            screen_detection: true,
            output_bytes: 200,
            baseline_bytes: 150,
            paste_baseline_bytes: 100,
            was_busy_before: false,
            had_steer_hold_before: false,
            snippet,
            snippet_seen: false,
            history_before: 0,
            history_now: 0,
            screen_state: ScreenState::Ready,
            has_steer_hold_now: false,
            input_area,
        }
    }

    #[test]
    fn screen_proof_collapsed_paste_is_not_proof() {
        // The CLI showed "[Pasted text #1]" instead of the text: never seen, so a repaint
        // (snippet absent from the row) must not count as submitted.
        let screen = "> [Pasted text #1 +3 lines]";
        assert_eq!(snippet_count(screen, "Please review the"), 0);
        assert!(!screen_proof(
            false,
            "Please review the",
            "> [Pasted text #1 +3 lines]"
        ));
        assert!(!screen_proof(false, "Please review the", ""));

        // R1 safety invariant: unsent collapsed paste sitting in Ready input box returns false.
        let ctx = base_ctx(
            "Please review the",
            "────\n> [Pasted text #1 +3 lines]\n────\n? for shortcuts",
        );
        assert!(!evaluate_screen_proof(&ctx));
    }

    #[test]
    fn collapsed_paste_proves_on_busy_transition_or_history_expansion() {
        // Collapsed paste -> CLI transitions from Ready to Busy: proven!
        let mut ctx = base_ctx("Please review the", "────\n>\n────\nesc to cancel");
        ctx.screen_state = ScreenState::Busy;
        assert!(evaluate_screen_proof(&ctx));

        // Collapsed paste -> prompt expands into transcript history above the input box: proven!
        let mut ctx2 = base_ctx("Please review the", "────\n>\n────\n? for shortcuts");
        ctx2.history_now = 1;
        assert!(evaluate_screen_proof(&ctx2));
    }

    #[test]
    fn horizontal_scroll_proves_when_busy_or_in_history() {
        // Input box scrolled horizontally before Enter so snippet wasn't visible (`snippet_seen=false`).
        let mut ctx = base_ctx("Very long prompt first ", "> ...tail of line");
        assert!(
            !evaluate_screen_proof(&ctx),
            "still Ready and not in history"
        );
        ctx.screen_state = ScreenState::Busy;
        assert!(evaluate_screen_proof(&ctx), "busy proves horizontal scroll");
    }

    #[test]
    fn steer_join_never_self_proves_on_preexisting_busy_and_proves_on_hold_or_history() {
        // Steer join: was_busy_before == true, screen_state is still Busy -> must NOT self-prove!
        let mut ctx = base_ctx(
            "Please stop and check",
            "────\n> [Pasted text #1]\n────\nesc to cancel",
        );
        ctx.was_busy_before = true;
        ctx.screen_state = ScreenState::Busy;
        assert!(
            !evaluate_screen_proof(&ctx),
            "pre-existing Busy must not prove a Steer join"
        );

        // New steer-hold marker appeared -> proves!
        ctx.has_steer_hold_now = true;
        assert!(evaluate_screen_proof(&ctx));

        // Pre-existing steer-hold marker does NOT prove by itself until history grows.
        ctx.had_steer_hold_before = true;
        assert!(!evaluate_screen_proof(&ctx));
        ctx.history_now = 1;
        assert!(evaluate_screen_proof(&ctx));
    }

    #[test]
    fn generic_shell_uses_classic_input_cleared_proof_and_paste_baseline() {
        // Plain shell: non-bracketed multiline paste executes line 1 before send_enter updates
        // baseline_bytes, so output_bytes == baseline_bytes but output_bytes > paste_baseline_bytes.
        let mut ctx = base_ctx("echo hello", "C:\\proj>");
        ctx.screen_detection = false;
        ctx.snippet_seen = true;
        ctx.baseline_bytes = 200;
        ctx.output_bytes = 200;
        ctx.paste_baseline_bytes = 100;
        assert!(evaluate_screen_proof(&ctx));
    }

    #[test]
    fn snippet_seen_across_a_wrapped_line() {
        assert_eq!(
            snippet_count("C:\\long>Please re\nview the diff", "Please review the"),
            1
        );
    }

    #[test]
    fn screen_proof_repaint_with_nothing_submitted() {
        // Snippet was seen and is still on the input row after a repaint: not submitted.
        assert_eq!(
            snippet_count("> Please review the diff", "Please review the"),
            1
        );
        assert!(!screen_proof(
            true,
            "Please review the",
            "> Please review the diff"
        ));
    }

    #[test]
    fn screen_proof_accepts_seen_then_gone() {
        assert!(screen_proof(true, "Please review the", "> "));
        assert!(!screen_proof(true, "", "> "));
    }
}
