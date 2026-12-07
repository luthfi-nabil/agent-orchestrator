//! Screen-based state detection for providers without hooks (M2-B11, F15.3, review L7).
//!
//! The engine feeds the visible terminal text (`PtySession::text()`) to [`classify`]. Only the
//! bottom rows are examined, so a long answer that happens to contain "(y/n)" does not look like
//! a prompt. Text is injected only when the state is [`ScreenState::Ready`].
//!
//! Marker verification (see `docs/spike-providers.md`): the *idle* and *busy* screens of
//! `agy` and `opencode`, the *trust* dialog of `agy` and the *sign-in failure* of `gemini` were
//! seen on this PC. Permission markers (and everything for `gemini`, `codex`, `cursor`) are
//! best guesses.

/// What the screen of an agent's terminal says right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenState {
    /// Nothing recognised (still starting, or an unknown screen).
    Unknown,
    /// Input box is ready for a prompt.
    Ready,
    /// A turn is running.
    Busy,
    /// Waiting for the user to approve a tool call or command.
    PermissionPrompt,
    /// Waiting for an answer to "do you trust this folder?".
    TrustPrompt,
    /// The CLI shows a sign-in screen or sign-in failure.
    LoginRequired,
}

impl ScreenState {
    /// Only a ready input box may receive injected text.
    pub fn can_inject(self) -> bool {
        self == ScreenState::Ready
    }
}

/// Marker strings per provider. Matching is case-insensitive "contains" on the bottom rows.
#[derive(Debug, Clone, Copy)]
pub struct ScreenMarkers {
    pub trust: &'static [&'static str],
    pub login: &'static [&'static str],
    pub permission: &'static [&'static str],
    pub busy: &'static [&'static str],
    pub ready: &'static [&'static str],
    /// True when `ready` has at least one marker (custom CLIs have none: use quiet time).
    pub verified: bool,
}

/// Canonical provider key: lower case, aliases folded (`agy` -> `antigravity`).
pub fn canonical(provider: &str) -> String {
    let k = provider.trim().to_ascii_lowercase();
    match k.as_str() {
        "agy" | "antigravity" => "antigravity".into(),
        "cursor-agent" | "cursor" => "cursor".into(),
        "claude-code" | "claude" => "claude".into(),
        "gemini-cli" | "gemini" => "gemini".into(),
        "opencode-go" | "opencode_go" | "opencode go" => "opencode-go".into(),
        _ => k,
    }
}

const GENERIC_PERMISSION: &[&str] = &["(y/n)", "[y/n]", "allow once", "do you want to proceed"];

/// Markers for a provider.
pub fn markers_for(provider: &str) -> ScreenMarkers {
    match canonical(provider).as_str() {
        "claude" => ScreenMarkers {
            trust: &[
                "do you trust the files in this folder",
                "do you trust the contents",
            ],
            login: &["select login method", "please run /login"],
            permission: &[
                "do you want to proceed",
                "do you want to make this edit",
                "yes, and don't ask again",
            ],
            busy: &["esc to interrupt"],
            ready: &["? for shortcuts"],
            verified: false,
        },
        // Idle and trust screens seen on this PC (spike). Busy and permission: unverified.
        "antigravity" => ScreenMarkers {
            trust: &["do you trust the contents of this project"],
            login: &["sign in to continue", "please sign in", "not signed in"],
            permission: &[
                "allow this action",
                "approve this action",
                "(y/n)",
                "allow once",
                "always allow",
            ],
            busy: &[
                "esc to interrupt",
                "esc to cancel",
                "working...",
                "thinking...",
                "sending to agent...",
                // Spike M6: a held message replaces `esc to cancel` while a turn runs.
                "press up to edit queued messages",
                "generating...",
                "running command...",
            ],
            ready: &["? for shortcuts"],
            verified: true,
        },
        // Sign-in failure seen on this PC. Others: unverified (documented Gemini CLI UI text).
        "gemini" => ScreenMarkers {
            trust: &["do you trust this folder", "trust folder"],
            login: &[
                "how would you like to authenticate",
                "failed to sign in",
                "waiting for authentication",
            ],
            permission: &[
                "allow once",
                "allow for this session",
                "apply this change?",
                "waiting for user confirmation",
                "do you want to proceed",
            ],
            busy: &["esc to cancel", "(esc to cancel"],
            ready: &["type your message"],
            verified: false,
        },
        // Idle screens seen on this PC for `opencode`; [U] `opencode mini` assumed to share markers.
        // Busy and permission: unverified.
        "opencode" | "opencode-go" => ScreenMarkers {
            trust: &[],
            login: &[],
            permission: &["permission required", "allow once", "allow always"],
            busy: &["esc interrupt", "esc to interrupt"],
            ready: &["ctrl+p commands"],
            verified: true,
        },
        // Unverified: CLI not installed here.
        "codex" => ScreenMarkers {
            trust: &["do you trust the contents of this directory"],
            login: &["sign in with chatgpt", "welcome to codex"],
            permission: &[
                "would you like to run the following command",
                "yes, proceed",
                "allow command",
                "press enter to confirm",
            ],
            busy: &["esc to interrupt"],
            ready: &["? for shortcuts", "send"],
            verified: false,
        },
        // Unverified: CLI not installed here.
        "cursor" => ScreenMarkers {
            trust: &["workspace trust required", "trust this workspace"],
            login: &["not logged in", "log in to continue"],
            permission: &["run this command?", "allow (y)", "run (once)", "(y/n)"],
            busy: &["ctrl+c to stop", "esc to stop"],
            ready: &["add a follow-up", "plan, search, build anything"],
            verified: false,
        },
        // Custom CLIs: no input-box marker, so the engine falls back to quiet time.
        _ => ScreenMarkers {
            trust: &[],
            login: &[],
            permission: GENERIC_PERMISSION,
            busy: &[],
            ready: &[],
            verified: false,
        },
    }
}

/// How many non-empty bottom rows are examined for busy, permission and ready markers.
const TAIL_ROWS: usize = 14;

fn lower_rows(screen: &str) -> Vec<String> {
    screen
        .lines()
        .map(|l| l.trim_end().to_lowercase())
        .filter(|l| !l.trim().is_empty())
        .collect()
}

fn any_marker(hay: &str, markers: &[&str]) -> bool {
    markers.iter().any(|m| hay.contains(m))
}

/// Classify a terminal screen for a provider.
///
/// Order: login, trust, permission, busy, ready. A permission prompt beats "busy" because the
/// CLI also shows its busy line while it waits for approval.
pub fn classify(provider: &str, screen: &str) -> ScreenState {
    let m = markers_for(provider);
    let rows = lower_rows(screen);
    if rows.is_empty() {
        return ScreenState::Unknown;
    }
    let whole = rows.join("\n");
    let tail = rows[rows.len().saturating_sub(TAIL_ROWS)..].join("\n");
    // Dialogs are full-screen on the CLIs seen so far, so the whole screen is searched.
    if any_marker(&whole, m.login) {
        return ScreenState::LoginRequired;
    }
    // The trust question is searched in the tail only: a chat that quotes it is not a dialog.
    if any_marker(&tail, m.trust) || startup_prompt(provider, screen).is_some() {
        return ScreenState::TrustPrompt;
    }
    if any_marker(&tail, m.permission) {
        return ScreenState::PermissionPrompt;
    }
    if any_marker(&tail, m.busy) {
        return ScreenState::Busy;
    }
    if any_marker(&tail, m.ready) {
        return ScreenState::Ready;
    }
    ScreenState::Unknown
}

/// How a startup dialog is answered (all seen as full-screen option lists).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupKeys {
    /// The accept option is already selected: Enter.
    Enter,
    /// The default is "No, exit": Down, then Enter in a separate write (one chunk is ignored).
    DownThenEnter,
}

/// A startup dialog that can be answered with "yes".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartupAnswer {
    /// `trust-folder`, `add-dir` or `bypass-accept` (goes to the event log).
    pub kind: &'static str,
    pub keys: StartupKeys,
}

/// Known startup dialogs that stop a CLI before its first prompt and have a safe "yes": the
/// folder trust dialog, Claude Code's "Adding a new directory" (an `--add-dir` folder that is not
/// trusted as text; default answer "No, exit", spike 2026-11-19 on 2.1.328) and Claude Code's
/// bypass-permissions warning (the user switched skip-permissions on). Only the bottom rows are
/// searched and the option lines must be there too, so a chat that quotes the question is not
/// answered. Trust-dialog wording of Claude Code is [U]: not shown on this PC (it skips the dialog).
pub fn startup_prompt(provider: &str, screen: &str) -> Option<StartupAnswer> {
    let rows = lower_rows(screen);
    if rows.is_empty() {
        return None;
    }
    let tail_rows = &rows[rows.len().saturating_sub(TAIL_ROWS)..];
    let tail = tail_rows.join("\n");
    let has = |s: &str| tail.contains(s);
    let options = option_rows(tail_rows);
    let has_cursor = options.iter().any(|o| o.cursor);
    // An option row (not just the words somewhere) and a cursor marker must be there.
    let option = |s: &str| has_cursor && options.iter().any(|o| o.text.starts_with(s));
    let m = markers_for(provider);
    if canonical(provider) == "claude" {
        if has("adding a new directory") && has("one you trust") && option("yes, add it") {
            return Some(StartupAnswer {
                kind: "add-dir",
                keys: StartupKeys::DownThenEnter,
            });
        }
        if has("you created or one you trust")
            && (option("yes, i trust this folder") || option("yes, proceed"))
        {
            return Some(StartupAnswer {
                kind: "trust-folder",
                keys: StartupKeys::Enter,
            });
        }
        if has("bypass permissions mode") && option("yes, i accept") {
            return Some(StartupAnswer {
                kind: "bypass-accept",
                keys: StartupKeys::DownThenEnter,
            });
        }
    }
    // The CLIs whose trust dialog selects "yes" at first. Like the Claude branch: only the tail
    // rows are searched and the option rows must be there too (a "yes" option and a cursor
    // marker), so a chat that quotes the question is not answered.
    if any_marker(&tail, m.trust) && option("yes") {
        return Some(StartupAnswer {
            kind: "trust-folder",
            keys: StartupKeys::Enter,
        });
    }
    None
}

/// One row of an option list: `❯ 1. Yes, add it` (text lower case, marker and number removed).
struct OptionRow {
    cursor: bool,
    text: String,
}

/// The option rows (`yes...` / `no...`, with an optional cursor marker and number) of rows.
fn option_rows(rows: &[String]) -> Vec<OptionRow> {
    rows.iter()
        .filter_map(|r| {
            let t = r.trim();
            let (cursor, t) = match t.strip_prefix(['❯', '>', '›']) {
                Some(rest) => (true, rest.trim_start()),
                None => (false, t),
            };
            let digits = t.bytes().take_while(u8::is_ascii_digit).count();
            let t = if digits > 0 && t[digits..].starts_with('.') {
                t[digits + 1..].trim_start()
            } else {
                t
            };
            let word = |w: &str| {
                t == w || t.starts_with(&format!("{w},")) || t.starts_with(&format!("{w} "))
            };
            (word("yes") || word("no")).then(|| OptionRow {
                cursor,
                text: t.to_owned(),
            })
        })
        .collect()
}

/// The option the cursor of a startup dialog is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorRow {
    /// The accept row: `yes, add it`, `yes, i accept`, `yes, i trust this folder`, `yes, proceed`.
    Accept,
    /// Another row (`No, exit`).
    Other,
    /// No option row carries a cursor marker (the dialog is still being drawn).
    Unknown,
}

/// Where the cursor of the dialog on screen is, read from the bottom rows. The auto-answer sends
/// Enter only on [`CursorRow::Accept`], so it can never confirm "No, exit".
pub fn startup_cursor(screen: &str) -> CursorRow {
    let rows = lower_rows(screen);
    let options = option_rows(&rows[rows.len().saturating_sub(TAIL_ROWS)..]);
    match options.iter().rev().find(|o| o.cursor) {
        None => CursorRow::Unknown,
        Some(o) => {
            const ACCEPT: [&str; 4] = [
                "yes, add it",
                "yes, i accept",
                "yes, i trust this folder",
                "yes, proceed",
            ];
            if ACCEPT.iter().any(|a| o.text.starts_with(a)) {
                CursorRow::Accept
            } else {
                CursorRow::Other
            }
        }
    }
}

/// True when the one-time `code` appears on the screen in the history (above the input box),
/// not only in the unsent text of the input box at the bottom. This is the "screen proof" of the
/// brief-delivery check: a submitted prompt moves up into the history.
pub fn code_in_history(screen: &str, code: &str) -> bool {
    let rows: Vec<&str> = screen.lines().filter(|l| !l.trim().is_empty()).collect();
    if rows.len() <= INPUT_BOX_ROWS {
        return false;
    }
    rows[..rows.len() - INPUT_BOX_ROWS]
        .iter()
        .any(|l| l.contains(code))
}

/// Non-empty rows at the bottom that belong to the input box and footer.
pub const INPUT_BOX_ROWS: usize = 4;

fn is_horizontal_rule(line: &str) -> bool {
    !line.is_empty()
        && line.chars().all(|c| {
            matches!(
                c,
                '─' | '━' | '═' | '-' | '_' | '▀' | '▄' | '╹' | '┃' | '│' | ' '
            )
        })
}

fn is_bare_prompt(line: &str) -> bool {
    let t = line.trim();
    matches!(t, ">" | "❯" | "›" | "┃" | "$")
        || (t.starts_with('╹') && t.chars().skip(1).all(|c| matches!(c, '▀' | '▄' | '─' | ' ')))
}

fn is_chrome_line(m: &ScreenMarkers, line: &str) -> bool {
    let t = line.trim();
    if t.is_empty() {
        return true;
    }
    if is_horizontal_rule(t) || is_bare_prompt(t) {
        return true;
    }
    let lower = t.to_lowercase();
    if any_marker(&lower, m.ready) {
        return true;
    }
    if [
        "bypass permissions on",
        "shift+tab to cycle",
        "press up to edit queued messages",
        "alt+m to send immediately",
        "sending to agent...",
        "esc to cancel",
        "esc to interrupt",
        "esc interrupt",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        return true;
    }
    if t.starts_with('┃') && lower.contains("build ") {
        return true;
    }
    if (lower.contains("gemini ")
        || lower.contains("claude ")
        || lower.contains("deepseek ")
        || lower.contains("gpt-"))
        && (lower.ends_with("· low")
            || lower.ends_with("· medium")
            || lower.ends_with("· high")
            || lower.ends_with("· xhigh"))
    {
        return true;
    }
    false
}

/// Extract the transcript tail above input-box and footer chrome (`max_lines` non-empty lines).
///
/// For providers with known ready/verified UI markers, strips trailing input-box chrome and status
/// footers so idle cursor blinks / footer repaints hash identically or empty. For generic/custom
/// CLIs (`markers.ready.is_empty()`), preserves the last `max_lines` non-empty lines unchanged.
pub fn transcript_tail(provider: &str, screen: &str, max_lines: usize) -> String {
    if max_lines == 0 {
        return String::new();
    }
    let mut lines: Vec<&str> = screen
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let m = markers_for(provider);
    if m.verified || !m.ready.is_empty() {
        while let Some(&last) = lines.last() {
            if is_chrome_line(&m, last) {
                lines.pop();
            } else {
                break;
            }
        }
    }
    let start = lines.len().saturating_sub(max_lines);
    lines[start..].join("\n")
}

/// Extract transcript text strictly above the bottom input box (`INPUT_BOX_ROWS`), used by
/// submit-proof to detect when a prompt has expanded into the conversation history above the box.
pub fn transcript_above_input(provider: &str, screen: &str) -> String {
    let mut lines: Vec<&str> = screen
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let m = markers_for(provider);
    if m.verified || !m.ready.is_empty() {
        if lines.len() <= INPUT_BOX_ROWS {
            return String::new();
        }
        lines.truncate(lines.len() - INPUT_BOX_ROWS);
        while let Some(&last) = lines.last() {
            if is_chrome_line(&m, last) {
                lines.pop();
            } else {
                break;
            }
        }
    }
    lines.join("\n")
}

/// True when the bottom rows show a held/queued-steer status marker (Antigravity `join`).
pub fn has_steer_hold_marker(screen: &str) -> bool {
    let rows = lower_rows(screen);
    if rows.is_empty() {
        return false;
    }
    let tail = rows[rows.len().saturating_sub(TAIL_ROWS)..].join("\n");
    any_marker(
        &tail,
        &[
            "sending to agent...",
            "press up to edit queued messages",
            "alt+m to send immediately",
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // Screens captured on this PC (spike M2-B08), shortened; the e-mail line is left out.
    const AGY_TRUST: &str = "Accessing workspace:\n\nC:\\Users\\x\\spk1\n\nDo you trust the contents of this project?\n\nAntigravity CLI requires permission to read, edit, and execute files here.\n\n> Yes, I trust this folder\n  No, exit\n\n  ↑/↓ Navigate · enter Confirm\n                                  Gemini 4 Argon · medium";
    const AGY_IDLE: &str = "      ▄▀▀▄        Antigravity CLI 1.5.6\n     ▀▀▀▀▀▀       Gemini 4 Argon (Medium)\n   ▄▀▀    ▀▀▄     ~/spk1\n────────────\n>\n────────────\n? for shortcuts                                  Gemini 4 Argon · medium";
    const AGY_AFTER_TURN: &str = "      ▄▀▀▄        Antigravity CLI 1.5.6\n   ▄▀▀    ▀▀▄     ~/spk1\n────────────\n> Reply with only the code ZX-4417 and do nothing else.\n  ZX-4417\n────────────\n>\n────────────\n? for shortcuts                                  Gemini 4 Argon · medium";
    const OPENCODE_IDLE: &str = " • OC-7733 code                    Code OC-0002                  +\n  ┃\n  ┃  Reply with only the code OC-0002.\n  ┃\n     OC-0002\n     Build · DeepSeek V4.1 Flash Free · 1.1s · 4.8 tok/s\n  ┃\n  ┃  Build auto · DeepSeek V4.1 Flash Free OpenCode · high\n  ╹▀▀▀▀▀\n  ~/spk3                              8.1K (4%)  ctrl+p commands";
    const GEMINI_LOGIN: &str = "Gemini CLI v0.46.0\n│ ? Get started\n│   How would you like to authenticate for this project?\n│   ● 1. Sign in with Google\n│   Failed to sign in. Message: This client is no longer supported";

    #[test]
    fn agy_trust_dialog_is_not_ready() {
        let s = classify("agy", AGY_TRUST);
        assert_eq!(s, ScreenState::TrustPrompt);
        assert!(!s.can_inject());
    }

    // Captured on this PC 2026-11-19 (Claude Code 2.1.328, `--add-dir \\?\...` folder), shortened.
    const CLAUDE_ADD_DIR: &str = " ────────────\n Adding a new directory:\n \\\\?\\D:\\x\\proj\\.agentmonitor\\agents\\x\n This session hasn't worked here before. Is this a directory you created or one you trust?\n Claude Code'll be able to read, edit, and execute files here. Its skills, commands, and agents load and can run\n commands, and so can the git settings of its repository.\n Security guide\n ❯ No, exit\n   Yes, add it\n Enter to confirm · Esc to cancel";
    // [U] wording of the folder dialog (Claude Code did not show it on this PC).
    const CLAUDE_TRUST: &str = " Accessing workspace:\n D:\\x\n Quick safety check: Is this a project you created or one you trust?\n ❯ 1. Yes, I trust this folder\n   2. No, exit\n Enter to confirm · Esc to cancel";
    // [U] wording of the bypass warning.
    const CLAUDE_BYPASS: &str = " WARNING: Claude Code running in Bypass Permissions mode\n In Bypass Permissions mode, Claude Code will not ask for your approval.\n ❯ 1. No, exit\n   2. Yes, I accept\n Enter to confirm · Esc to cancel";
    const CLAUDE_READY: &str = " ▐▛███▛█   Claude Code v2.1.328\n ▝▝   ▝▝   D:\\x\n────\n❯ Try \"fix lint errors\"\n────\n  ⏵⏵ bypass permissions on (shift+tab to cycle)\n  ? for shortcuts";

    #[test]
    fn claude_startup_dialogs_are_found_and_answered() {
        let a = startup_prompt("claude", CLAUDE_ADD_DIR).unwrap();
        assert_eq!((a.kind, a.keys), ("add-dir", StartupKeys::DownThenEnter));
        let t = startup_prompt("claude", CLAUDE_TRUST).unwrap();
        assert_eq!((t.kind, t.keys), ("trust-folder", StartupKeys::Enter));
        let b = startup_prompt("claude", CLAUDE_BYPASS).unwrap();
        assert_eq!(
            (b.kind, b.keys),
            ("bypass-accept", StartupKeys::DownThenEnter)
        );
        for s in [CLAUDE_ADD_DIR, CLAUDE_TRUST, CLAUDE_BYPASS] {
            assert_eq!(classify("claude", s), ScreenState::TrustPrompt);
            assert!(!classify("claude", s).can_inject());
        }
        assert_eq!(startup_prompt("claude", CLAUDE_READY), None);
        assert_eq!(classify("claude", CLAUDE_READY), ScreenState::Ready);
    }

    #[test]
    fn quoted_dialog_text_in_a_chat_is_not_answered() {
        // The words in the conversation, far above the input box, with no option lines at the end.
        let mut s = String::from("Adding a new directory: this is a directory you created or one you trust\nYes, add it\n");
        for i in 0..30 {
            s.push_str(&format!("line {i}\n"));
        }
        s.push_str("❯ Try \"x\"\n  ? for shortcuts");
        assert_eq!(startup_prompt("claude", &s), None);
        assert_ne!(classify("claude", &s), ScreenState::TrustPrompt);
        // A Claude chat that quotes the dialog in the bottom rows: the words and the answers are
        // there, but no option row carries a cursor marker.
        let quote = "some answer\nAdding a new directory: a directory you created or one you trust\nthe options were:\nYes, add it\nNo, exit\n❯ Try \"x\"\n  ? for shortcuts";
        assert_eq!(startup_prompt("claude", quote), None);
        // An agy chat that quotes its trust question, deep in the history and in the bottom rows.
        let mut agy = String::from(
            "Do you trust the contents of this project?\n> Yes, I trust this folder\n",
        );
        for i in 0..30 {
            agy.push_str(&format!("line {i}\n"));
        }
        agy.push_str("> \n? for shortcuts");
        assert_eq!(startup_prompt("agy", &agy), None);
        let agy_tail = "reply\nDo you trust the contents of this project?\nyes, I trust this folder\nno, exit\n? for shortcuts";
        assert_eq!(startup_prompt("agy", agy_tail), None);
    }

    #[test]
    fn the_cursor_row_decides_the_answer() {
        assert_eq!(startup_cursor(CLAUDE_ADD_DIR), CursorRow::Other);
        assert_eq!(startup_cursor(CLAUDE_TRUST), CursorRow::Accept);
        assert_eq!(startup_cursor(CLAUDE_BYPASS), CursorRow::Other);
        assert_eq!(startup_cursor(AGY_TRUST), CursorRow::Accept);
        assert_eq!(startup_cursor("no dialog here"), CursorRow::Unknown);
    }

    #[test]
    fn agy_trust_dialog_is_answered_with_enter() {
        let a = startup_prompt("agy", AGY_TRUST).unwrap();
        assert_eq!((a.kind, a.keys), ("trust-folder", StartupKeys::Enter));
        assert_eq!(startup_prompt("opencode", OPENCODE_IDLE), None);
    }

    #[test]
    fn agy_idle_screens_are_ready() {
        assert_eq!(classify("antigravity", AGY_IDLE), ScreenState::Ready);
        assert_eq!(classify("agy", AGY_AFTER_TURN), ScreenState::Ready);
        assert!(classify("agy", AGY_IDLE).can_inject());
    }

    #[test]
    fn opencode_idle_is_ready() {
        assert_eq!(classify("opencode", OPENCODE_IDLE), ScreenState::Ready);
        assert_eq!(classify("opencode-go", OPENCODE_IDLE), ScreenState::Ready);
    }

    #[test]
    fn gemini_signin_failure_is_login_required() {
        assert_eq!(classify("gemini", GEMINI_LOGIN), ScreenState::LoginRequired);
    }

    #[test]
    fn permission_prompt_beats_busy_and_blocks_injection() {
        let screen = "doing things\nesc to interrupt\nAllow once   Allow always   Reject\nPermission required";
        let s = classify("opencode", screen);
        assert_eq!(s, ScreenState::PermissionPrompt);
        assert!(!s.can_inject());
        let busy = "thinking\nesc interrupt\nctrl+p commands";
        assert_eq!(classify("opencode", busy), ScreenState::Busy);
    }

    #[test]
    fn old_output_far_above_does_not_count() {
        // A "(y/n)" in the answer text far above the tail must not look like a prompt.
        let mut s = String::from("The user typed (y/n) in the log\n");
        for i in 0..30 {
            s.push_str(&format!("line {i}\n"));
        }
        s.push_str("? for shortcuts");
        assert_eq!(classify("agy", &s), ScreenState::Ready);
    }

    #[test]
    fn empty_and_unknown_screens() {
        assert_eq!(classify("agy", ""), ScreenState::Unknown);
        assert_eq!(classify("custom", "anything"), ScreenState::Unknown);
        assert!(!markers_for("custom").verified);
    }

    #[test]
    fn aliases_fold() {
        assert_eq!(canonical("AGY"), "antigravity");
        assert_eq!(canonical("cursor-agent"), "cursor");
        assert_eq!(canonical("opencode-go"), "opencode-go");
        assert_eq!(canonical("opencode_go"), "opencode-go");
        assert_eq!(canonical("opencode go"), "opencode-go");
    }

    #[test]
    fn code_in_history_ignores_the_input_box() {
        let in_box =
            "history line\nmore\nmore2\nmore3\n────\n> typed BR-AB12CD34\n────\n? for shortcuts";
        assert!(!code_in_history(in_box, "BR-AB12CD34"));
        let submitted = "> BR-AB12CD34 please read\n  ok\nmore\n────\n>\n────\n? for shortcuts";
        assert!(code_in_history(submitted, "BR-AB12CD34"));
    }

    #[test]
    fn transcript_tail_strips_chrome_on_screen_providers_and_keeps_plain_shell() {
        let agy_tail = transcript_tail("agy", AGY_AFTER_TURN, 10);
        assert!(agy_tail.ends_with("ZX-4417"), "tail: {agy_tail:?}");
        assert!(!agy_tail.contains("? for shortcuts"));
        assert!(!agy_tail.contains("Gemini 4 Argon · medium"));

        // Idle repaint with footer variation produces identical transcript_tail.
        let agy_idle_2 = AGY_IDLE.replace("medium", "medium  ");
        assert_eq!(
            transcript_tail("antigravity", AGY_IDLE, 10),
            transcript_tail("antigravity", &agy_idle_2, 10)
        );

        let oc_tail = transcript_tail("opencode", OPENCODE_IDLE, 10);
        assert!(oc_tail.contains("OC-0002"), "tail: {oc_tail:?}");
        assert!(!oc_tail.contains("ctrl+p commands"));
        assert!(!oc_tail.contains("╹▀▀▀▀▀"));

        let claude_tail = transcript_tail("claude", CLAUDE_READY, 10);
        assert!(!claude_tail.contains("? for shortcuts"));
        assert!(!claude_tail.contains("bypass permissions on"));

        // Generic/plain shell keeps raw non-empty lines unchanged (guardrails_extra FIXED_SCREEN_SAMPLE).
        let plain = "C:\\proj>echo FIXED_SCREEN_SAMPLE\nFIXED_SCREEN_SAMPLE\nC:\\proj>";
        assert_eq!(
            transcript_tail("custom", plain, 6),
            "C:\\proj>echo FIXED_SCREEN_SAMPLE\nFIXED_SCREEN_SAMPLE\nC:\\proj>"
        );
        assert_eq!(
            transcript_tail("claude", plain, 10),
            "C:\\proj>echo FIXED_SCREEN_SAMPLE\nFIXED_SCREEN_SAMPLE\nC:\\proj>"
        );
    }

    #[test]
    fn antigravity_busy_and_steer_hold_markers_are_detected() {
        let thinking = "header\nThinking...\n────\n>\n────\n? for shortcuts";
        assert_eq!(classify("antigravity", thinking), ScreenState::Busy);

        let sending = "header\nSending to agent...\nPress up to edit queued messages\n? for shortcuts";
        assert_eq!(classify("agy", sending), ScreenState::Busy);
        assert!(has_steer_hold_marker(sending));
        assert!(!has_steer_hold_marker(AGY_IDLE));

        // Background daemon "1 task(s)" on an idle screen must NOT classify as Busy.
        let idle_tasks = "header\n1 task(s)\n────\n>\n────\n? for shortcuts";
        assert_eq!(classify("agy", idle_tasks), ScreenState::Ready);
    }
}
