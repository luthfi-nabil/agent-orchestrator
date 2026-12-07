//! Brief-delivery check (M2-B10, F15.4).
//!
//! The start brief (and a temp's objective) carries a one-time code. The agent is `ready` only
//! after proof that it received the brief:
//! * **hook**: the prompt text seen by a `UserPromptSubmit`-style hook holds the code;
//! * **screen**: the code is in the terminal history, above the input box;
//! * **ack**: the agent wrote the code into `agents\<id>\.ack`.
//!
//! No proof within 60 s: one retry, then `brief unconfirmed`. This is the check the reference
//! floor's Antigravity path lacked (an `agy` temp got a start text of 627 characters and no task).

use am_core::FloorLayout;
use std::time::{Duration, Instant};

/// A brief longer than this goes to `brief.md` (launch lines are limited; shims break newlines).
pub const MAX_INLINE_BRIEF: usize = 1500;

/// Time the engine waits for proof before the retry, and again before giving up.
pub const PROOF_TIMEOUT: Duration = Duration::from_secs(60);

/// A fresh one-time code such as `BR-1A2B3C4D`.
pub fn new_code() -> String {
    let u = uuid::Uuid::new_v4().simple().to_string();
    format!("BR-{}", u[..8].to_ascii_uppercase())
}

/// The brief as it is handed to a provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BriefPlan {
    pub code: String,
    /// Full text (body plus the receipt instruction). Typed through the queue when the CLI cannot
    /// take a first prompt at launch.
    pub full_text: String,
    /// One-line text for the launch line: the code, plus either the whole brief or a pointer to
    /// `brief.md`. No newlines, no double quotes, so a `cmd.exe` shim passes it through.
    pub launch_prompt: String,
    /// True when `brief.md` was written.
    pub uses_file: bool,
}

fn receipt_instruction(code: &str, ack: &std::path::Path) -> String {
    format!(
        "Receipt: before anything else write the code {code} into the file {} (replace its content with just the code), then continue with the work below.",
        ack.display()
    )
}

/// One line, no double quotes, no cmd.exe metacharacters.
fn one_line(s: &str) -> String {
    let flat: String = s
        .chars()
        .map(|c| match c {
            '\r' | '\n' | '\t' => ' ',
            '"' => '\'',
            '&' | '|' | '<' | '>' | '^' | '%' => ' ',
            c => c,
        })
        .collect();
    flat.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Build the brief for `agent_id` with the given `code`. Writes `brief.md` and removes any stale
/// `.ack` so an old code cannot count as proof.
pub fn prepare(
    layout: &FloorLayout,
    agent_id: &str,
    body: &str,
    code: &str,
) -> std::io::Result<BriefPlan> {
    let a = layout.agent(agent_id);
    let ack = a.ack();
    // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
    let _ = std::fs::remove_file(&ack);
    let receipt = receipt_instruction(code, &ack);
    let full_text = format!("{receipt}\n\n{}", body.trim());
    let inline = one_line(&full_text);
    let (launch_prompt, uses_file) = if inline.chars().count() <= MAX_INLINE_BRIEF {
        (inline, false)
    } else {
        am_core::fsutil::atomic_write(&a.brief(), full_text.as_bytes())
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        (
            one_line(&format!(
                "Your start brief is too long for this line. First read the file {} and follow it. Its first step: write the code {code} into the file {}.",
                a.brief().display(),
                ack.display()
            )),
            true,
        )
    };
    Ok(BriefPlan {
        code: code.to_owned(),
        full_text,
        launch_prompt,
        uses_file,
    })
}

/// Which proof confirmed the brief.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Proof {
    Hook,
    Screen,
    Ack,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BriefState {
    /// Brief not sent yet.
    NotSent,
    /// Sent, waiting for proof.
    Pending,
    /// Proof seen: the agent is `ready`.
    Ready(Proof),
    /// No proof after the retry: show `brief unconfirmed`, report to the orchestrator.
    Unconfirmed,
}

/// What the engine must do after [`BriefTracker::tick`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BriefAction {
    None,
    /// Send the brief again (then call [`BriefTracker::mark_sent`]).
    Retry,
    /// Give up: set `brief unconfirmed`.
    Failed,
}

#[derive(Debug, Clone)]
pub struct BriefTracker {
    code: String,
    state: BriefState,
    sent_at: Option<Instant>,
    attempts: u8,
    timeout: Duration,
}

impl BriefTracker {
    pub fn new(code: impl Into<String>) -> Self {
        Self::with_timeout(code, PROOF_TIMEOUT)
    }

    pub fn with_timeout(code: impl Into<String>, timeout: Duration) -> Self {
        Self {
            code: code.into(),
            state: BriefState::NotSent,
            sent_at: None,
            attempts: 0,
            timeout,
        }
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn state(&self) -> BriefState {
        self.state
    }

    pub fn is_ready(&self) -> bool {
        matches!(self.state, BriefState::Ready(_))
    }

    /// The brief was typed or passed at launch at `now`.
    pub fn mark_sent(&mut self, now: Instant) {
        if matches!(self.state, BriefState::NotSent | BriefState::Pending) {
            self.state = BriefState::Pending;
            self.sent_at = Some(now);
            self.attempts = self.attempts.saturating_add(1);
        }
    }

    fn confirm(&mut self, p: Proof) -> bool {
        if matches!(self.state, BriefState::Pending | BriefState::Unconfirmed) {
            self.state = BriefState::Ready(p);
            true
        } else {
            false
        }
    }

    /// Prompt text reported by a hook (`UserPromptSubmit`).
    pub fn observe_hook_prompt(&mut self, prompt: &str) -> bool {
        prompt.contains(&self.code) && self.confirm(Proof::Hook)
    }

    /// The terminal text: proof when the code is in the history above the input box.
    pub fn observe_screen(&mut self, screen: &str) -> bool {
        crate::provider_screen::code_in_history(screen, &self.code) && self.confirm(Proof::Screen)
    }

    /// Content of `agents\<id>\.ack`.
    pub fn observe_ack(&mut self, content: &str) -> bool {
        content.trim() == self.code && self.confirm(Proof::Ack)
    }

    /// Call every few seconds. One retry, then `Failed`.
    pub fn tick(&mut self, now: Instant) -> BriefAction {
        if self.state != BriefState::Pending {
            return BriefAction::None;
        }
        let Some(sent) = self.sent_at else {
            return BriefAction::None;
        };
        if now.duration_since(sent) < self.timeout {
            return BriefAction::None;
        }
        if self.attempts >= 2 {
            self.state = BriefState::Unconfirmed;
            BriefAction::Failed
        } else {
            BriefAction::Retry
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("am-brief-{name}-{}", std::process::id()));
        // harmless: cleanup of a file or folder of ours; a leftover is swept at the next start
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn codes_are_unique_and_shaped() {
        let a = new_code();
        let b = new_code();
        assert_ne!(a, b);
        assert!(a.starts_with("BR-") && a.len() == 11, "{a}");
    }

    #[test]
    fn short_brief_goes_inline_in_one_line() {
        let d = tmp("short");
        let layout = FloorLayout::new(&d);
        std::fs::create_dir_all(layout.agent("bob").dir()).unwrap();
        let p = prepare(
            &layout,
            "bob",
            "Do the \"thing\".\nSecond & third line.",
            "BR-AAAA1111",
        )
        .unwrap();
        assert!(!p.uses_file);
        assert!(p.launch_prompt.contains("BR-AAAA1111"));
        assert!(!p.launch_prompt.contains('\n'));
        assert!(!p.launch_prompt.contains('"'));
        assert!(!p.launch_prompt.contains('&'));
        assert!(p.launch_prompt.contains("Second"));
        assert!(!layout.agent("bob").brief().exists());
        assert!(p.full_text.contains('\n'));
    }

    #[test]
    fn long_brief_goes_to_a_file_and_the_prompt_points_at_it() {
        let d = tmp("long");
        let layout = FloorLayout::new(&d);
        std::fs::create_dir_all(layout.agent("bob").dir()).unwrap();
        let body = "word ".repeat(2000);
        let p = prepare(&layout, "bob", &body, "BR-BBBB2222").unwrap();
        assert!(p.uses_file);
        assert!(p.launch_prompt.chars().count() < 600);
        assert!(p.launch_prompt.contains("BR-BBBB2222"));
        let file = std::fs::read_to_string(layout.agent("bob").brief()).unwrap();
        assert!(file.contains("BR-BBBB2222") && file.len() > 9000);
    }

    #[test]
    fn prepare_removes_a_stale_ack() {
        let d = tmp("stale");
        let layout = FloorLayout::new(&d);
        std::fs::create_dir_all(layout.agent("bob").dir()).unwrap();
        std::fs::write(layout.agent("bob").ack(), "BR-OLD00000").unwrap();
        prepare(&layout, "bob", "x", "BR-CCCC3333").unwrap();
        assert!(!layout.agent("bob").ack().exists());
    }

    #[test]
    fn proof_by_hook_screen_and_ack() {
        let t0 = Instant::now();
        let mut t = BriefTracker::new("BR-1");
        assert!(!t.observe_hook_prompt("BR-1")); // not sent yet
        t.mark_sent(t0);
        assert!(!t.observe_hook_prompt("something else"));
        assert!(t.observe_hook_prompt("Receipt: write BR-1 now"));
        assert_eq!(t.state(), BriefState::Ready(Proof::Hook));

        let mut s = BriefTracker::new("BR-2");
        s.mark_sent(t0);
        assert!(!s.observe_screen("a\nb\nc\nd\n> typed BR-2\ne\nf\ng"));
        assert!(s.observe_screen("> BR-2 start\nok\nmore\n--\n>\n--\n? for shortcuts"));
        assert_eq!(s.state(), BriefState::Ready(Proof::Screen));

        let mut a = BriefTracker::new("BR-3");
        a.mark_sent(t0);
        assert!(!a.observe_ack("BR-OTHER"));
        assert!(a.observe_ack("BR-3\n"));
        assert_eq!(a.state(), BriefState::Ready(Proof::Ack));
    }

    #[test]
    fn one_retry_then_unconfirmed() {
        let t0 = Instant::now();
        let mut t = BriefTracker::with_timeout("BR-9", Duration::from_secs(60));
        t.mark_sent(t0);
        assert_eq!(t.tick(t0 + Duration::from_secs(59)), BriefAction::None);
        assert_eq!(t.tick(t0 + Duration::from_secs(61)), BriefAction::Retry);
        // the engine resends
        let t1 = t0 + Duration::from_secs(61);
        t.mark_sent(t1);
        assert_eq!(t.tick(t1 + Duration::from_secs(30)), BriefAction::None);
        assert_eq!(t.tick(t1 + Duration::from_secs(61)), BriefAction::Failed);
        assert_eq!(t.state(), BriefState::Unconfirmed);
        assert!(!t.is_ready());
        // late proof still rescues it
        assert!(t.observe_ack("BR-9"));
        assert!(t.is_ready());
    }

    #[test]
    fn ready_agent_never_times_out() {
        let t0 = Instant::now();
        let mut t = BriefTracker::new("BR-7");
        t.mark_sent(t0);
        t.observe_ack("BR-7");
        assert_eq!(t.tick(t0 + Duration::from_secs(600)), BriefAction::None);
    }
}
