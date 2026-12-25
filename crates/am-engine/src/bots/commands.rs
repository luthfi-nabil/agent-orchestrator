//! M28 section 2. Resolve permissions before parsing any command arguments.
use super::api::{BotVerb::*, *};
use unicode_segmentation::UnicodeSegmentation;
const FORMS: &[(BotVerb, &str)] = &[
    (Projects, "/projects"),
    (Use, "/use <number or name>"),
    (Agents, "/agents"),
    (Agent, "/agent <name>"),
    (Board, "/board"),
    (Limits, "/limits"),
    (Usage, "/usage"),
    (Queue, "/queue <agent>"),
    (Send, "/send <agent> <text>"),
    (Ask, "/ask <text>"),
    (Summary, "/summary"),
    (Cancel, "/cancel <item>"),
    (Help, "/help"),
];
pub(super) fn help(operator: bool) -> String {
    std::iter::once("Commands")
        .chain(
            FORMS
                .iter()
                .filter(|(v, _)| operator || !write(*v))
                .map(|(_, s)| *s),
        )
        .collect::<Vec<_>>()
        .join("\n")
}
fn write(v: BotVerb) -> bool {
    v.submits_prompt() || v == Cancel
}
pub(super) struct Command<'a> {
    pub verb: BotVerb,
    pub arg: &'a str,
    pub body: &'a str,
}
pub(super) fn verb(line: &str) -> BotVerb {
    let first = line.split_whitespace().next().unwrap_or_default();
    FORMS
        .iter()
        .find(|(_, s)| {
            s.split_whitespace()
                .next()
                .unwrap()
                .eq_ignore_ascii_case(first)
        })
        .map_or(Unknown, |x| x.0)
}
pub(super) fn parse(line: &str, operator: bool) -> Result<Command<'_>, String> {
    let v = verb(line);
    if line.len() > 16384 || line.chars().any(|c| c != '\n' && unsafe_char(c)) {
        return Err("Invalid prompt.".into());
    }
    if !operator && write(v) {
        return Err(super::auth::OP.into());
    }
    let Some((_, sig)) = FORMS.iter().find(|x| x.0 == v) else {
        return Err("Unknown command. Use /help.".into());
    };
    let usage = || format!("Usage: {sig}");
    let args = line
        .trim()
        .split_once(char::is_whitespace)
        .map_or("", |(_, s)| s.trim_start());
    let (arg, body) = match v {
        Send => {
            let (name, text) = if let Some(q) = args.strip_prefix('"') {
                let (n, t) = q.split_once('"').ok_or_else(usage)?;
                if !t.starts_with(char::is_whitespace) {
                    return Err(usage());
                }
                (n, t.trim_start())
            } else {
                args.split_once(char::is_whitespace).ok_or_else(usage)?
            };
            (name, text.trim_start())
        }
        Use | Agent | Cancel | Queue => (args, ""),
        Ask => ("", args),
        Summary if args.is_empty() => ("", SUMMARY_PROMPT),
        _ if args.is_empty() => ("", ""),
        _ => return Err(usage()),
    };
    if sig.contains('<') && arg.is_empty() && !matches!(v, Ask)
        || v.submits_prompt() && body.trim().is_empty()
        || arg.contains('"')
    {
        return Err(usage());
    }
    if body.len() > 4000 {
        return Err("Prompt limit is 4000 UTF-8 bytes.".into());
    }
    if body.chars().any(|x| x != '\n' && unsafe_char(x))
        || body.lines().any(|s| s.trim_start().starts_with('/'))
        || am_core::eventlog::mask_text(body) != body
    {
        return Err("Invalid prompt.".into());
    }
    Ok(Command { verb: v, arg, body })
}
fn unsafe_char(c: char) -> bool {
    c.is_control()
        || matches!(c,'\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{feff}')
}
pub(super) const HIDDEN: &str = "[withheld for privacy]";
pub(super) fn field(s: &str) -> String {
    sanitize(s, 150, false)
}
fn has_common_secret_or_unsafe(s: &str, min_env_len: usize) -> bool {
    let masked = am_core::eventlog::mask_text(s);
    let compact = s
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_lowercase();
    if [
        "bearer",
        "sk-",
        "xoxb-",
        "xapp-",
        "ghp_",
        "github_pat",
        "apikey",
        "authorization",
        "passwd",
        "pwd:",
        "accesskey",
        "akia",
    ]
    .iter()
    .any(|needle| compact.contains(needle))
        || s.split_whitespace().any(|v| {
            v.len() > 27
                && v.bytes().any(|b| b.is_ascii_digit())
                && v.bytes().any(|b| b.is_ascii_alphabetic())
                && !v.starts_with("q-bot-")
        })
    {
        return true;
    }
    let lower = s.to_lowercase();
    masked != s
        || s.chars().any(unsafe_char)
        || [
            "token",
            "password",
            "secret",
            "bearer ",
            "xox",
            "sk-",
            "www.",
            "api_key",
            "private key",
            "authorization:",
            "http:",
            "https:",
            "data:",
            "file:",
            "discord.gg",
            "://",
        ]
        .iter()
        .any(|v| lower.contains(v))
        || std::env::vars_os().any(|(_, v)| {
            v.to_str()
                .is_some_and(|v| v.len() >= min_env_len && s.contains(v))
        })
}
fn has_local_path(s: &str) -> bool {
    if s.contains("\\\\") || s.contains("~/") || s.contains("~\\") {
        return true;
    }
    let bytes = s.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        let boundary = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        if boundary
            && b.is_ascii_alphabetic()
            && bytes.get(i + 1) == Some(&b':')
            && matches!(bytes.get(i + 2), Some(b'\\' | b'/'))
        {
            return true;
        }
        if boundary && b == b'/' {
            let rest = &s[i + 1..];
            let token = rest
                .split(|c: char| {
                    c.is_whitespace() || matches!(c, '\'' | '"' | '`' | ')' | ']' | '>')
                })
                .next()
                .unwrap_or("");
            let seg = token.split('/').next().unwrap_or("");
            let seg_lower = seg.to_ascii_lowercase();
            if matches!(
                seg_lower.as_str(),
                "users"
                    | "home"
                    | "etc"
                    | "var"
                    | "tmp"
                    | "opt"
                    | "usr"
                    | "bin"
                    | "sbin"
                    | "proc"
                    | "sys"
                    | "dev"
                    | "mnt"
                    | "root"
                    | "library"
                    | "applications"
                    | "system"
                    | "volumes"
                    | "private"
                    | "run"
                    | "srv"
                    | "boot"
                    | "lib"
                    | "lib64"
                    | "media"
            ) {
                return true;
            }
            if !seg.is_empty()
                && seg.bytes().any(|c| c.is_ascii_alphabetic())
                && token.contains('/')
            {
                return true;
            }
        }
    }
    false
}
fn sanitize(s: &str, limit: usize, filename: bool) -> String {
    if s.is_empty() {
        return "n/a".into();
    }
    if has_common_secret_or_unsafe(s, 5)
        || s.contains(['/', '\\', '@', '<', '>', '`', '=', '~', '$', '%', '&', '|'])
        || s.split_whitespace().any(|word| {
            word.len() > 44
                || !filename
                    && word.contains('.')
                    && word
                        .split('.')
                        .next_back()
                        .is_some_and(|t| t.len() >= 2 && t.bytes().all(|c| c.is_ascii_alphabetic()))
        })
    {
        return HIDDEN.into();
    }
    let mut out = String::new();
    for g in s.graphemes(true) {
        if out.len() + g.len() > limit {
            out.push('…');
            break;
        }
        out.push_str(g)
    }
    out
}
pub(super) fn pages(text: &str) -> Vec<String> {
    let mut pages = Vec::new();
    let mut page = String::new();
    let mut units = 0;
    for row in text.lines() {
        let n = row.encode_utf16().count();
        let row = if n > 1770 { HIDDEN } else { row };
        let len = row.encode_utf16().count();
        let sep = usize::from(!page.is_empty());
        if units + len + sep > 1770 {
            pages.push(std::mem::take(&mut page));
            units = 0
        }
        if !page.is_empty() {
            page.push('\n');
            units += 1
        }
        page.push_str(row);
        units += len;
    }
    if pages.is_empty() {
        return vec![page];
    }
    pages.push(page);
    let n = pages.len();
    for (i, s) in pages.iter_mut().enumerate() {
        *s = format!("({}/{n})\n{s}", i + 1)
    }
    pages
}

/// Keep the copied display name only. Reject paths, bidi controls and arbitrary URL suffixes.
pub(super) fn copied_name(name: &str) -> String {
    if name.contains(['/', '\\', ':']) || name.starts_with('.') || name.trim() != name {
        return HIDDEN.into();
    }
    let Some((_, extension)) = name.rsplit_once('.') else {
        return field(name);
    };
    if !matches!(
        extension.to_ascii_lowercase().as_str(),
        "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "webp"
            | "txt"
            | "md"
            | "pdf"
            | "csv"
            | "json"
            | "docx"
            | "xlsx"
            | "pptx"
            | "wav"
            | "mp3"
            | "mp4"
            | "zip"
    ) {
        return HIDDEN.into();
    }
    sanitize(name, 150, true)
}

/// Screen the complete text before wrapping so a secret cannot straddle pages.
pub(super) fn prose(text: &str) -> String {
    let normalized = text.replace("\r\n", "\n");
    let check = normalized.replace('\n', " ");
    if has_common_secret_or_unsafe(&check, 8) || has_local_path(&check) {
        return HIDDEN.into();
    }
    let mut result = String::new();
    for (index, row) in normalized.lines().enumerate() {
        if index > 0 {
            result.push('\n');
        }
        let mut units = 0;
        for g in row.graphemes(true) {
            let n = g.encode_utf16().count();
            if n > 1770 {
                return HIDDEN.into();
            }
            if units + n > 1770 {
                result.push('\n');
                units = 0;
            }
            result.push_str(g);
            units += n;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s6_prose_allows_benign_text_and_withholds_paths_urls_secrets_and_unsafe() {
        let benign = [
            "Progress is 50% complete (1/2 tasks done).",
            "Released v0.2.3 after updating main.rs.",
            "Check `foo` where a = b and 2/3 passed.",
            "Line one\nLine two with 100% pass rate.",
        ];
        for text in benign {
            assert_eq!(prose(text), text, "benign text withheld: {text}");
        }

        // field() and copied_name() remain strict.
        assert_eq!(field("50%"), HIDDEN);
        assert_eq!(field("main.rs"), HIDDEN);
        assert_eq!(copied_name("bad/name.txt"), HIDDEN);

        // Privacy/security redlines must still be withheld in prose().
        let redlines = [
            r"Look at C:\Users\alice\secret.txt",
            "Look at D:/Projects/repo/src/lib.rs",
            r"Extended path \\?\D:\Koding\AgentMonitor",
            r"UNC path \\server\share\file",
            "Unix path /Users/alice/.ssh/id",
            "Unix path /home/bob/notes",
            "Unix path /etc/passwd",
            "Unix path /var/log/syslog",
            "Unix path /tmp/out.txt",
            "Home path ~/my-notes.md",
            "URL http://example.com",
            "URL https://example.com/a",
            "URL file:///tmp/a",
            "URL data:text/plain,hi",
            "URL www.example.com",
            "Invite discord.gg/abc",
            "Here is my token: abc",
            "My password is 123",
            "A secret value",
            "Authorization: basic",
            "Bearer abcdef",
            "xoxb-12345",
            "sk-1234567890",
            "api_key=123",
            "private key below",
            "LongMixedAlnum12345678901234567890",
            "bidi \u{202e} override",
            "ctrl \x07 bell",
        ];
        for bad in redlines {
            assert_eq!(prose(bad), HIDDEN, "redline leaked: {bad}");
        }

        // Env value leak is withheld.
        if let Some((_, val)) = std::env::vars_os()
            .filter_map(|(k, v)| v.into_string().ok().map(|v| (k, v)))
            .find(|(_, v)| v.len() >= 8 && !v.contains('\n'))
        {
            assert_eq!(prose(&format!("env is {val}")), HIDDEN);
        }
    }
}
