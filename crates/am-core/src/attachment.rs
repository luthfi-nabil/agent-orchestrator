//! Attachments of a composer message or an agent's message (milestone 6, plan 3.10, F16.3-F16.6):
//! the record, the kind from the extension, name cleaning, limits and the prompt lines.
//! Pure rules; copying files is `am-engine`'s `composer.rs`.

use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AttachmentKind {
    Image,
    File,
    Folder,
    /// A voice input kept for the user (milestone 10, F16.8e). Never listed in the prompt lines:
    /// no agent can use sound.
    Audio,
}

impl AttachmentKind {
    pub fn as_str(self) -> &'static str {
        match self {
            AttachmentKind::Image => "image",
            AttachmentKind::File => "file",
            AttachmentKind::Folder => "folder",
            AttachmentKind::Audio => "audio",
        }
    }
}

/// One attachment, the same in a queue item and in a delivered message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attachment {
    pub kind: AttachmentKind,
    pub name: String,
    /// Absolute path the agent reads (the copy in the floor; the folder itself for a folder).
    pub path: String,
    /// Bytes; `None` for a folder.
    #[serde(default)]
    pub size: Option<u64>,
    /// Original path; `None` when pasted.
    #[serde(default)]
    pub source: Option<String>,
}

/// What a composer or an agent asks to attach: a path and an optional display name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AttachmentRef {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl AttachmentRef {
    pub fn new(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            name: None,
        }
    }
}

/// Limits per message (settings `attachmentLimits`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AttachmentLimits {
    pub max_count: usize,
    pub max_file_bytes: u64,
    pub max_message_bytes: u64,
}

impl Default for AttachmentLimits {
    fn default() -> Self {
        Self {
            max_count: 10,
            max_file_bytes: 25 * 1024 * 1024,
            max_message_bytes: 100 * 1024 * 1024,
        }
    }
}

const IMAGE_EXT: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp"];

/// `image` for a known picture extension, `audio` for a voice input draft (`voice-<time>.wav`), else
/// `file`. (A folder is told by the file system.)
pub fn kind_of_file(path: &Path) -> AttachmentKind {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if ext == "wav" && name.starts_with("voice-") {
        AttachmentKind::Audio
    } else if IMAGE_EXT.contains(&ext.as_str()) {
        AttachmentKind::Image
    } else {
        AttachmentKind::File
    }
}

const RESERVED: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// A file name that is safe on Windows: no separators or forbidden characters, no reserved
/// device name, not empty, no trailing dot or space.
pub fn clean_name(raw: &str) -> String {
    // Only the last path component counts.
    let last = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let mut s: String = last
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    s = s.trim_end_matches(['.', ' ']).trim_start().to_owned();
    if s.is_empty() || s == ".." {
        return "attachment".to_owned();
    }
    let stem = s.split('.').next().unwrap_or("").to_ascii_lowercase();
    if RESERVED.contains(&stem.as_str()) {
        s = format!("_{s}");
    }
    s
}

/// `name`, or `2-name`, `3-name`... until `exists` says the name is free.
pub fn unique_name(name: &str, exists: impl Fn(&str) -> bool) -> String {
    if !exists(name) {
        return name.to_owned();
    }
    let mut n = 2;
    loop {
        let cand = format!("{n}-{name}");
        if !exists(&cand) {
            return cand;
        }
        n += 1;
    }
}

/// A short size for display and prompt lines: `182 B`, `1.4 KB`, `2.0 MB`.
pub fn human_size(bytes: u64) -> String {
    const K: f64 = 1024.0;
    let b = bytes as f64;
    if b < K {
        format!("{bytes} B")
    } else if b < K * K {
        format!("{:.1} KB", b / K)
    } else if b < K * K * K {
        format!("{:.1} MB", b / (K * K))
    } else {
        format!("{:.1} GB", b / (K * K * K))
    }
}

/// A limit as the chips show it: `25 MB`, `100 MB`, `512 KB`, else bytes.
pub fn limit_text(bytes: u64) -> String {
    const K: u64 = 1024;
    if bytes >= K * K && bytes % (K * K) == 0 {
        format!("{} MB", bytes / (K * K))
    } else if bytes >= K && bytes % K == 0 {
        format!("{} KB", bytes / K)
    } else {
        format!("{bytes} B")
    }
}

/// Why a set of attachments is refused, or `None` when it fits the limits. `items` is
/// `(is_folder, size_in_bytes)` per attachment; a folder counts once and has no size.
pub fn check_limits(limits: &AttachmentLimits, items: &[(bool, u64)]) -> Option<String> {
    if items.len() > limits.max_count {
        return Some(format!("more than {} attachments", limits.max_count));
    }
    let mut total = 0u64;
    for (folder, size) in items {
        if *folder {
            continue;
        }
        if *size > limits.max_file_bytes {
            return Some(format!("over {}", limit_text(limits.max_file_bytes)));
        }
        total += size;
    }
    if total > limits.max_message_bytes {
        return Some(format!(
            "message over {}",
            limit_text(limits.max_message_bytes)
        ));
    }
    None
}

/// Heading line of the attachment block in a typed prompt.
pub const PROMPT_HEADING: &str = "Attachments (read them from these paths):";

/// One line: `- image: C:\...\shot.png (178.1 KB)`; a folder reads `(folder, not copied)`.
pub fn prompt_line(a: &Attachment) -> String {
    let tail = match (a.kind, a.size) {
        (AttachmentKind::Folder, _) | (_, None) => "folder, not copied".to_owned(),
        (_, Some(s)) => human_size(s),
    };
    format!("- {}: {} ({tail})", a.kind.as_str(), a.path)
}

/// The block appended after the message text; empty when there is nothing attached.
pub fn prompt_block(list: &[Attachment]) -> String {
    if !list.iter().any(|a| a.kind != AttachmentKind::Audio) {
        return String::new();
    }
    let mut s = String::from(PROMPT_HEADING);
    for a in list.iter().filter(|a| a.kind != AttachmentKind::Audio) {
        s.push('\n');
        s.push_str(&prompt_line(a));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_follow_the_extension() {
        assert_eq!(kind_of_file(Path::new("a/x.PNG")), AttachmentKind::Image);
        assert_eq!(kind_of_file(Path::new("x.webp")), AttachmentKind::Image);
        assert_eq!(kind_of_file(Path::new("x.pdf")), AttachmentKind::File);
        assert_eq!(kind_of_file(Path::new("noext")), AttachmentKind::File);
    }

    #[test]
    fn names_are_cleaned() {
        assert_eq!(clean_name("..\\..\\evil.txt"), "evil.txt");
        assert_eq!(clean_name("a/b/c.png"), "c.png");
        assert_eq!(clean_name("we:ird?.txt"), "we_ird_.txt");
        assert_eq!(clean_name("con.txt"), "_con.txt");
        assert_eq!(clean_name("NUL"), "_NUL");
        assert_eq!(clean_name(".."), "attachment");
        assert_eq!(clean_name(""), "attachment");
        assert_eq!(clean_name("name. "), "name");
    }

    #[test]
    fn a_taken_name_gets_a_number_in_front() {
        let taken = ["r.pdf", "2-r.pdf"];
        assert_eq!(unique_name("r.pdf", |n| taken.contains(&n)), "3-r.pdf");
        assert_eq!(unique_name("n.pdf", |n| taken.contains(&n)), "n.pdf");
    }

    #[test]
    fn limits_name_the_reason() {
        let l = AttachmentLimits::default();
        let mb = 1024 * 1024;
        assert_eq!(check_limits(&l, &[(false, mb)]), None);
        assert_eq!(
            check_limits(&l, &[(false, 1); 11]).unwrap(),
            "more than 10 attachments"
        );
        assert_eq!(check_limits(&l, &[(false, 26 * mb)]).unwrap(), "over 25 MB");
        let five: Vec<(bool, u64)> = vec![(false, 24 * mb); 5];
        assert_eq!(check_limits(&l, &five).unwrap(), "message over 100 MB");
        // A folder has no size and never counts toward the bytes.
        assert_eq!(check_limits(&l, &[(true, 0), (false, 1)]), None);
    }

    #[test]
    fn prompt_block_lists_kind_path_and_size() {
        let list = vec![
            Attachment {
                kind: AttachmentKind::Image,
                name: "s.png".into(),
                path: "D:\\f\\s.png".into(),
                size: Some(2048),
                source: None,
            },
            Attachment {
                kind: AttachmentKind::Folder,
                name: "src".into(),
                path: "D:\\src".into(),
                size: None,
                source: Some("D:\\src".into()),
            },
        ];
        let b = prompt_block(&list);
        assert_eq!(
            b,
            "Attachments (read them from these paths):\n- image: D:\\f\\s.png (2.0 KB)\n- folder: D:\\src (folder, not copied)"
        );
        assert_eq!(prompt_block(&[]), "");
    }

    #[test]
    fn a_record_without_size_or_source_loads() {
        let a: Attachment =
            serde_json::from_str(r#"{"kind":"file","name":"a","path":"p"}"#).unwrap();
        assert_eq!(a.size, None);
        assert_eq!(a.source, None);
    }

    #[test]
    fn files_written_before_milestone_6_load_unchanged() {
        use crate::message::{Message, MessageDraft};
        use crate::queue::{Delivery, Queue};
        let q: Queue = serde_json::from_str(
            r#"{"pauseReasons":[],"items":[{"id":"q-1","source":"user","kind":"prompt","text":"hi","state":"queued","added_at":"t"}]}"#,
        )
        .unwrap();
        assert!(q.items[0].attachments.is_empty());
        assert_eq!(q.items[0].delivery, Delivery::Idle);
        let m: Message = serde_json::from_str(
            r#"{"id":"i","from":"a","time":"t","hops":1,"to":"b","act":"inform","subject":"s","body":"x"}"#,
        )
        .unwrap();
        assert!(m.attachments.is_empty());
        assert_eq!(m.delivery, Delivery::Idle);
        let d = MessageDraft::parse(r#"{"to":"b","act":"inform","subject":"s"}"#).unwrap();
        assert!(d.attachments.is_empty());
        assert_eq!(d.delivery, Delivery::Idle);
        // New fields are written only when used, so old readers see the old shape.
        assert!(!serde_json::to_string(&d).unwrap().contains("attachments"));
    }

    #[test]
    fn items_with_attachments_survive_a_save_and_load() {
        use crate::layout::FloorLayout;
        use crate::queue::{Queue, QueueItem, QueueSource};
        let dir = crate::testutil::tempdir();
        let l = FloorLayout::new(&dir);
        let mut q = Queue::default();
        let mut it = QueueItem::prompt(QueueSource::User, "look");
        it.attachments.push(Attachment {
            kind: AttachmentKind::Image,
            name: "a.png".into(),
            path: "D:/x/a.png".into(),
            size: Some(9),
            source: None,
        });
        q.add(it).unwrap();
        q.save(&l, "a1").unwrap();
        let back = Queue::load(&l, "a1").unwrap();
        assert_eq!(back.items[0].attachments.len(), 1);
    }

    #[test]
    fn edit_can_swap_attachments_and_a_steer_cannot_be_edited() {
        use crate::queue::{Queue, QueueItem, QueueSource};
        let mut q = Queue::default();
        let mut it = QueueItem::prompt(QueueSource::User, "x");
        it.attachments.push(Attachment {
            kind: AttachmentKind::File,
            name: "a".into(),
            path: "p".into(),
            size: Some(1),
            source: None,
        });
        let id = q.add(it).unwrap();
        // empty text is fine while an attachment remains
        q.edit_with(&id, "", None).unwrap();
        // removing the last attachment with no text is refused
        assert!(q.edit_with(&id, "", Some(vec![])).is_err());
        q.edit_with(&id, "y", Some(vec![])).unwrap();
        let s = q
            .add(QueueItem::now_prompt(QueueSource::User, "now"))
            .unwrap();
        assert!(q.edit_with(&s, "z", None).is_err());
    }
}
