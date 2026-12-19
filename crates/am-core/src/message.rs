//! Message schema, validation, stamping and the `.sent` / `.failed` handling (Feature 3).

use crate::attachment::{Attachment, AttachmentRef};
use crate::error::{Error, Result};
use crate::fsutil::{atomic_write, atomic_write_json};
use crate::layout::FloorLayout;
use crate::queue::Delivery;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Act {
    Request,
    Inform,
    Note,
    Propose,
    Query,
    Agree,
    Refuse,
    Done,
}

impl Act {
    /// Acts that wake the receiver. A `note` only rides the next wake.
    pub fn wakes(self) -> bool {
        self != Act::Note
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Act::Request => "request",
            Act::Inform => "inform",
            Act::Note => "note",
            Act::Propose => "propose",
            Act::Query => "query",
            Act::Agree => "agree",
            Act::Refuse => "refuse",
            Act::Done => "done",
        }
    }
}

/// What an agent writes into its outbox.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MessageDraft {
    pub to: String,
    pub act: Act,
    pub subject: String,
    #[serde(default)]
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_reply_to: Option<String>,
    /// Files, images and folders to send along (milestone 6). The app copies and describes them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<AttachmentRef>,
    /// `idle` (default) or `now`; `now` is honoured for the orchestrator only.
    #[serde(default, skip_serializing_if = "is_idle")]
    pub delivery: Delivery,
}

fn is_idle(d: &Delivery) -> bool {
    *d == Delivery::Idle
}

impl MessageDraft {
    pub fn validate(&self) -> Result<()> {
        if self.to.trim().is_empty() {
            return Err(Error::Invalid("`to` is empty".into()));
        }
        if self.subject.trim().is_empty() {
            return Err(Error::Invalid("`subject` is empty".into()));
        }
        Ok(())
    }

    /// Parse and validate JSON text. Unknown `act` values and missing fields give a clear reason.
    pub fn parse(text: &str) -> Result<Self> {
        let d: MessageDraft = from_str_tolerant(text.trim_start_matches('\u{feff}'))
            .map_err(|e| Error::Invalid(format!("bad message JSON: {e}")))?;
        d.validate()?;
        Ok(d)
    }
}

/// Strict `serde_json::from_str` first; on failure retry once on a copy where invalid `\X`
/// escapes inside string literals (typically unescaped Windows paths) are doubled. Valid JSON
/// never reaches the repair.
pub fn from_str_tolerant<T: serde::de::DeserializeOwned>(
    text: &str,
) -> std::result::Result<T, serde_json::Error> {
    match serde_json::from_str::<T>(text) {
        Ok(v) => Ok(v),
        Err(e) => {
            let fixed = repair_invalid_json_escapes(text);
            if fixed == text {
                return Err(e);
            }
            serde_json::from_str::<T>(&fixed).map_err(|_| e)
        }
    }
}

/// Inside double-quoted strings, turn every invalid escape (a backslash followed by anything
/// but `" \ / b f n r t`, or `\u` without 4 hex digits) into an escaped backslash plus that char.
pub fn repair_invalid_json_escapes(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len() + 8);
    let mut in_str = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if !in_str {
            if c == '"' {
                in_str = true;
            }
            out.push(c);
            i += 1;
            continue;
        }
        match c {
            '"' => {
                in_str = false;
                out.push(c);
                i += 1;
            }
            '\\' => {
                let next = chars.get(i + 1).copied();
                let valid = match next {
                    // `\bin`, `\target`, `\new`... inside a path-like token are path parts
                    Some('b' | 'f' | 'n' | 'r' | 't')
                        if chars.get(i + 2).is_some_and(|c| c.is_ascii_alphanumeric())
                            && path_like_token(&out) =>
                    {
                        false
                    }
                    Some('"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't') => true,
                    Some('u') => {
                        (2..6).all(|k| chars.get(i + k).is_some_and(|h| h.is_ascii_hexdigit()))
                    }
                    _ => false,
                };
                if let (true, Some(n)) = (valid, next) {
                    out.push('\\');
                    out.push(n);
                    i += 2;
                } else {
                    out.push_str("\\\\");
                    i += 1;
                }
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

/// The text since the last space or quote already holds a Windows drive (`C:`) or a doubled
/// backslash: the next `\b`, `\t`... is part of that path, not an escape.
fn path_like_token(out: &str) -> bool {
    let tok = out
        .rsplit(|c: char| c.is_whitespace() || c == '"')
        .next()
        .unwrap_or("");
    let b = tok.as_bytes();
    tok.contains("\\\\")
        || (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\')
}

/// A delivered message: the draft plus fields the app adds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub id: String,
    pub from: String,
    pub time: String,
    pub hops: u32,
    pub to: String,
    pub act: Act,
    pub subject: String,
    #[serde(default)]
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_reply_to: Option<String>,
    /// Full records of the attachments (copies in the recipient's folder).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    #[serde(default, skip_serializing_if = "is_idle")]
    pub delivery: Delivery,
    /// The id of the chat post this message was made from (milestone 7); rebuilds the post after
    /// a crash and ties a reply to its thread.
    #[serde(default, rename = "chatPost", skip_serializing_if = "Option::is_none")]
    pub chat_post: Option<String>,
}

/// A new message id: `2026-11-12T06-06-56-151Z-9916c9a1b2c3` (time then 12 hex chars; L3).
pub fn new_id() -> String {
    let t = chrono::Utc::now()
        .format("%Y-%m-%dT%H-%M-%S-%3fZ")
        .to_string();
    let u = uuid::Uuid::new_v4().simple().to_string();
    format!("{t}-{}", &u[..12])
}

/// Stamp a draft: add id, sender, time and hop count. `to` is the resolved recipient id
/// (so `broadcast` is stamped once per recipient by the router).
pub fn stamp(draft: &MessageDraft, from: &str, to: &str, hops: u32) -> Message {
    Message {
        id: new_id(),
        from: from.to_owned(),
        time: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        hops,
        to: to.to_owned(),
        act: draft.act,
        subject: draft.subject.clone(),
        body: draft.body.clone(),
        work: draft.work.clone(),
        in_reply_to: draft.in_reply_to.clone(),
        attachments: vec![],
        delivery: draft.delivery,
        chat_post: None,
    }
}

/// Write a stamped message into `agents\<to>\inbox\<id>.json`. Never replaces an existing
/// file: when the id is taken a fresh id is drawn and `msg.id` is updated (L3).
pub fn write_inbox(layout: &FloorLayout, msg: &mut Message) -> Result<PathBuf> {
    let dir = layout.agent(&msg.to).inbox();
    fs::create_dir_all(&dir).map_err(|e| Error::io(&dir, e))?;
    for _ in 0..8 {
        let p = dir.join(format!("{}.json", msg.id));
        // `create_new` claims the name atomically; a reader skips the empty file until the
        // real content is renamed over it.
        match fs::OpenOptions::new().write(true).create_new(true).open(&p) {
            Ok(_) => {
                atomic_write_json(&p, msg)?;
                return Ok(p);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => msg.id = new_id(),
            Err(e) => return Err(Error::io(&p, e)),
        }
    }
    Err(Error::Exists(format!("message id {}", msg.id)))
}

pub fn read_message(path: &Path) -> Result<Message> {
    let s = fs::read_to_string(path).map_err(|e| Error::io(path, e))?;
    serde_json::from_str(&s).map_err(|e| Error::json(path, e))
}

/// Messages waiting in an agent's inbox (not `.done`), oldest first by id.
pub fn list_inbox(layout: &FloorLayout, agent: &str) -> Result<Vec<Message>> {
    list_dir(&layout.agent(agent).inbox())
}

/// Messages already handled (`inbox\.done`), oldest first.
pub fn list_inbox_done(layout: &FloorLayout, agent: &str) -> Result<Vec<Message>> {
    list_dir(&layout.agent(agent).inbox_done())
}

/// What the agent has sent (`outbox\.sent`), oldest first.
pub fn list_sent(layout: &FloorLayout, agent: &str) -> Result<Vec<Message>> {
    list_dir(&layout.agent(agent).outbox_sent())
}

fn list_dir(dir: &Path) -> Result<Vec<Message>> {
    let mut out = Vec::new();
    let rd = match fs::read_dir(dir) {
        Ok(r) => r,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(Error::io(dir, e)),
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "json") && p.is_file() {
            if let Ok(m) = read_message(&p) {
                out.push(m);
            }
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(out)
}

/// Move a handled inbox file to `inbox\.done`.
pub fn mark_inbox_done(layout: &FloorLayout, agent: &str, msg_id: &str) -> Result<()> {
    let a = layout.agent(agent);
    let from = a.inbox().join(format!("{msg_id}.json"));
    move_file(&from, &a.inbox_done().join(format!("{msg_id}.json")))
}

/// Move a message the user cancelled to `inbox\.cancelled`.
pub fn mark_inbox_cancelled(layout: &FloorLayout, agent: &str, msg_id: &str) -> Result<()> {
    let a = layout.agent(agent);
    let from = a.inbox().join(format!("{msg_id}.json"));
    move_file(&from, &a.inbox_cancelled().join(format!("{msg_id}.json")))
}

/// Restore a previously cancelled inbox file from `inbox\.cancelled` back to `inbox`.
pub fn restore_cancelled_to_inbox(layout: &FloorLayout, agent: &str, msg_id: &str) -> Result<()> {
    let a = layout.agent(agent);
    let from = a.inbox_cancelled().join(format!("{msg_id}.json"));
    move_file(&from, &a.inbox().join(format!("{msg_id}.json")))
}

/// Outbox files waiting to be sent (ignores dot folders and non-json files).
pub fn pending_outbox(layout: &FloorLayout, agent: &str) -> Vec<PathBuf> {
    json_files(&layout.agent(agent).outbox())
}

pub fn json_files(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = match fs::read_dir(dir) {
        Ok(rd) => rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file() && p.extension().is_some_and(|x| x == "json"))
            .filter(|p| {
                !p.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with('.'))
            })
            .collect(),
        Err(_) => vec![],
    };
    v.sort();
    v
}

/// After a successful delivery: store the stamped message in `.sent` and remove the outbox file.
pub fn mark_sent(
    layout: &FloorLayout,
    agent: &str,
    outbox_file: &Path,
    stamped: &Message,
) -> Result<()> {
    let sent = layout
        .agent(agent)
        .outbox_sent()
        .join(format!("{}.json", stamped.id));
    atomic_write_json(&sent, stamped)?;
    fs::remove_file(outbox_file).map_err(|e| Error::io(outbox_file, e))
}

/// A bad outbox file: move it to `.failed` and write `<name>.reason.txt` beside it.
pub fn mark_failed(
    layout: &FloorLayout,
    agent: &str,
    outbox_file: &Path,
    reason: &str,
) -> Result<()> {
    let failed = layout.agent(agent).outbox_failed();
    let name = outbox_file
        .file_name()
        .map(|n| n.to_owned())
        .unwrap_or_default();
    let dest = failed.join(&name);
    move_file(outbox_file, &dest)?;
    let mut reason_name = name.to_string_lossy().into_owned();
    reason_name.push_str(".reason.txt");
    atomic_write(&failed.join(reason_name), reason.as_bytes())
}

/// Move a file, replacing the destination; creates the destination folder.
pub fn move_file(from: &Path, to: &Path) -> Result<()> {
    if let Some(p) = to.parent() {
        fs::create_dir_all(p).map_err(|e| Error::io(p, e))?;
    }
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    fs::copy(from, to).map_err(|e| Error::io(from, e))?;
    fs::remove_file(from).map_err(|e| Error::io(from, e))
}

/// Text shown to an agent when it is woken: every message in full.
pub fn render_for_wake(msgs: &[Message]) -> String {
    let mut s = format!("You have {} new message(s).\n", msgs.len());
    for (i, m) in msgs.iter().enumerate() {
        s.push_str(&format!(
            "\n[{} of {}]\nid: {}\nfrom: {}\ntype: {}\n",
            i + 1,
            msgs.len(),
            m.id,
            m.from,
            m.act.as_str()
        ));
        if let Some(w) = &m.work {
            s.push_str(&format!("work: {w}\n"));
        }
        if let Some(r) = &m.in_reply_to {
            s.push_str(&format!("in_reply_to: {r}\n"));
        }
        if m.chat_post.is_some() {
            s.push_str(&format!(
                "reply: to answer the user, send \"to\": \"user\" with \"in_reply_to\": \"{}\"\n",
                m.id
            ));
        }
        s.push_str(&format!("subject: {}\nbody:\n{}\n", m.subject, m.body));
        if !m.attachments.is_empty() {
            s.push_str(&crate::attachment::prompt_block(&m.attachments));
            s.push('\n');
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::tempdir;

    fn draft() -> MessageDraft {
        MessageDraft::parse(
            r#"{"to":"lead","act":"request","subject":"hi","body":"b","work":"AMN-1","in_reply_to":"x"}"#,
        )
        .unwrap()
    }

    #[test]
    fn parse_all_fields_and_defaults() {
        let d = draft();
        assert_eq!(d.act, Act::Request);
        assert_eq!(d.work.as_deref(), Some("AMN-1"));
        let min = MessageDraft::parse(r#"{"to":"a","act":"note","subject":"s"}"#).unwrap();
        assert_eq!(min.body, "");
        assert!(min.work.is_none());
    }

    #[test]
    fn repair_keeps_newline_after_a_word_ending_in_a_colon() {
        let raw = r#"{"to":"lead","act":"inform","subject":"s","body":"Result:\nAll pass, see C:\msys64"}"#;
        let d = MessageDraft::parse(raw).unwrap();
        assert_eq!(d.body, "Result:\nAll pass, see C:\\msys64");
    }

    #[test]
    fn rejects_bad_input() {
        assert!(MessageDraft::parse("not json").is_err());
        assert!(MessageDraft::parse(r#"{"to":"a","act":"shout","subject":"s"}"#).is_err());
        assert!(MessageDraft::parse(r#"{"to":" ","act":"note","subject":"s"}"#).is_err());
        assert!(MessageDraft::parse(r#"{"to":"a","act":"note","subject":""}"#).is_err());
        assert!(MessageDraft::parse(r#"{"act":"note","subject":"s"}"#).is_err());
    }

    #[test]
    fn accepts_bom() {
        assert!(
            MessageDraft::parse("\u{feff}{\"to\":\"a\",\"act\":\"note\",\"subject\":\"s\"}")
                .is_ok()
        );
    }

    #[test]
    fn stamp_adds_id_sender_time() {
        let m = stamp(&draft(), "bob", "lead", 1);
        assert_eq!(m.from, "bob");
        assert_eq!(m.to, "lead");
        assert_eq!(m.hops, 1);
        // id shape: 2026-11-12T06-06-56-151Z-9916c9a1b2c3
        assert_eq!(m.id.len(), "2026-11-12T06-06-56-151Z-9916c9a1b2c3".len());
        assert!(m.id.contains("Z-"));
        assert!(chrono::DateTime::parse_from_rfc3339(&m.time).is_ok());
        assert_ne!(stamp(&draft(), "bob", "lead", 1).id, m.id);
        assert!(!Act::Note.wakes() && Act::Request.wakes());
    }

    #[test]
    fn inbox_round_trip_and_done() {
        let proj = tempdir();
        let l = FloorLayout::new(&proj);
        let mut m = stamp(&draft(), "bob", "lead", 1);
        write_inbox(&l, &mut m).unwrap();
        assert_eq!(list_inbox(&l, "lead").unwrap(), vec![m.clone()]);
        mark_inbox_done(&l, "lead", &m.id).unwrap();
        assert!(list_inbox(&l, "lead").unwrap().is_empty());
        assert_eq!(list_inbox_done(&l, "lead").unwrap(), vec![m]);
    }

    #[test]
    fn write_inbox_never_overwrites_an_existing_message() {
        let proj = tempdir();
        let l = FloorLayout::new(&proj);
        let mut a = stamp(&draft(), "bob", "lead", 1);
        let mut b = a.clone();
        b.subject = "second".into();
        write_inbox(&l, &mut a).unwrap();
        let first_id = a.id.clone();
        write_inbox(&l, &mut b).unwrap(); // same id: must get a fresh one
        assert_ne!(b.id, first_id);
        let all = list_inbox(&l, "lead").unwrap();
        assert_eq!(all.len(), 2);
        assert!(all.iter().any(|m| m.id == first_id && m.subject == "hi"));
    }

    #[test]
    fn cancelled_messages_move_to_cancelled_folder_and_restore() {
        let proj = tempdir();
        let l = FloorLayout::new(&proj);
        let mut m = stamp(&draft(), "bob", "lead", 1);
        write_inbox(&l, &mut m).unwrap();
        mark_inbox_cancelled(&l, "lead", &m.id).unwrap();
        assert!(list_inbox(&l, "lead").unwrap().is_empty());
        assert!(l
            .agent("lead")
            .inbox_cancelled()
            .join(format!("{}.json", m.id))
            .exists());
        restore_cancelled_to_inbox(&l, "lead", &m.id).unwrap();
        assert_eq!(list_inbox(&l, "lead").unwrap(), vec![m]);
    }

    #[test]
    fn sent_and_failed_handling() {
        let proj = tempdir();
        let l = FloorLayout::new(&proj);
        let ob = l.agent("bob").outbox();
        fs::create_dir_all(&ob).unwrap();
        let good = ob.join("a.json");
        fs::write(&good, "{}").unwrap();
        let bad = ob.join("b.json");
        fs::write(&bad, "nope").unwrap();
        fs::write(ob.join("c.txt"), "ignored").unwrap();
        assert_eq!(pending_outbox(&l, "bob").len(), 2);

        let m = stamp(&draft(), "bob", "lead", 1);
        mark_sent(&l, "bob", &good, &m).unwrap();
        assert!(!good.exists());
        assert_eq!(list_sent(&l, "bob").unwrap(), vec![m]);

        mark_failed(&l, "bob", &bad, "bad json").unwrap();
        assert!(!bad.exists());
        let f = l.agent("bob").outbox_failed();
        assert!(f.join("b.json").exists());
        assert_eq!(
            fs::read_to_string(f.join("b.json.reason.txt")).unwrap(),
            "bad json"
        );
        assert!(pending_outbox(&l, "bob").is_empty());
    }

    #[test]
    fn wake_text_lists_messages_in_full() {
        let m = stamp(&draft(), "bob", "lead", 1);
        let t = render_for_wake(&[m.clone(), m]);
        assert!(t.contains("[2 of 2]"));
        assert!(t.contains("from: bob"));
        assert!(t.contains("body:\nb"));
    }

    #[test]
    fn tolerant_parse_repairs_windows_paths() {
        let j = r#"{"to":"lead","act":"inform","subject":"s","body":"C:\msys64\mingw64\bin and D:\Koding\AgentMonitor\app\target-m18-be"}"#;
        let d = MessageDraft::parse(j).unwrap();
        assert_eq!(
            d.body,
            r"C:\msys64\mingw64\bin and D:\Koding\AgentMonitor\app\target-m18-be"
        );
    }

    #[test]
    fn tolerant_parse_keeps_valid_escapes() {
        let j = r#"{"to":"lead","act":"inform","subject":"s","body":"a\nb \"q\" \\ \u0041 \/"}"#;
        let d = MessageDraft::parse(j).unwrap();
        assert_eq!(d.body, "a\nb \"q\" \\ A /");
        assert_eq!(repair_invalid_json_escapes(j), j);
    }

    #[test]
    fn tolerant_parse_still_rejects_malformed() {
        assert!(
            MessageDraft::parse(r#"{"to":"lead","act":"inform","subject":"s","body":"C:\x"#)
                .is_err()
        );
        assert!(MessageDraft::parse(r#"{"to":"lead""#).is_err());
    }
}
