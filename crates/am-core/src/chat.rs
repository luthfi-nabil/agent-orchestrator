//! The shared chat (milestone 7, plan-m7.md sections 2.2 to 2.4 and 2.9).
//!
//! Formats only, no processes: the post and the two other line types of `chat\posts.jsonl`, the
//! tag taken from an act, which box shows a post, the thread rule, loading (a torn last line is
//! skipped), appending, read markers, unread counts and paging. The app is the only writer of the
//! `chat\` folder; agents post through their `outbox\`.

use crate::attachment::Attachment;
use crate::error::Result;
use crate::fsutil::{append_line, atomic_write_json, read_json};
use crate::layout::FloorLayout;
use crate::message::Act;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// Names an agent cannot have (and `user` and `inbox` are addresses in `to`).
pub const RESERVED_NAMES: [&str; 9] = [
    "user",
    "inbox",
    "all",
    "broadcast",
    "lead",
    "orchestrator",
    "app",
    "chat",
    // the address of the live meeting assistant (milestone 11)
    "meeting",
];

/// Whether a name, as the registry would make an id from it, is reserved.
pub fn is_reserved_name(name: &str) -> bool {
    let slug = crate::registry::slugify(name);
    RESERVED_NAMES.contains(&slug.as_str())
}

/// The address of the user in a message `to`; `inbox` is an alias.
pub const USER: &str = "user";

/// Whether a message `to` means the user (`user` or `inbox`).
pub fn is_user_address(to: &str) -> bool {
    let t = to.trim();
    t.eq_ignore_ascii_case("user") || t.eq_ignore_ascii_case("inbox")
}

/// What a post is, for the chips and the filters. Taken from the act (R7.2), never typed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tag {
    /// A post by the user.
    Post,
    Report,
    Question,
    Done,
}

impl Tag {
    /// A user post is `post`; an agent `done` is `done`; `query` and `request` to the user are
    /// questions; any other act is a report.
    pub fn for_act(from_user: bool, act: Act) -> Tag {
        if from_user {
            return Tag::Post;
        }
        match act {
            Act::Done => Tag::Done,
            Act::Query | Act::Request => Tag::Question,
            _ => Tag::Report,
        }
    }
}

/// The two lists of the Chat screen (plan-m7.md 2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatBox {
    /// The user's posts, posts addressed to the user and questions for the user.
    You,
    /// Every `done` message of every agent and temp.
    Reports,
}

/// The card question a post stands for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskRef {
    pub card: String,
    pub asked_at: String,
}

/// The message one addressed agent got from a user post.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveryRef {
    pub agent: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Post {
    pub id: String,
    pub time: String,
    /// `user`, an agent id or `app`.
    pub from: String,
    /// The sender's name at post time, so the post reads well after the agent is removed.
    #[serde(default)]
    pub from_name: String,
    /// Agent ids, `["all"]` for the whole floor, `["user"]` for an agent's post.
    #[serde(default)]
    pub to: Vec<String>,
    pub tag: Tag,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_reply_to: Option<String>,
    /// Id of the first post of the thread; left out for a first post.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    /// Only on a user post.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deliveries: Vec<DeliveryRef>,
    /// Only on a mirrored agent message: its id, so a message is never mirrored twice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Only on a question that lives on a card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<AskRef>,
    /// Optional PRD target when posted in PRD Development Mode (M25).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prd_id: Option<String>,
}

impl Post {
    /// A post with the required fields; the rest is empty.
    pub fn new(from: &str, from_name: &str, to: Vec<String>, tag: Tag, body: &str) -> Post {
        Post {
            id: crate::message::new_id(),
            time: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            from: from.to_owned(),
            from_name: from_name.to_owned(),
            to,
            tag,
            subject: String::new(),
            body: body.to_owned(),
            work: None,
            in_reply_to: None,
            thread: None,
            attachments: vec![],
            deliveries: vec![],
            message: None,
            ask: None,
            prd_id: None,
        }
    }

    pub fn from_user(&self) -> bool {
        self.from == USER
    }

    /// Whether the post is in the You box: the user's posts and every post to the user.
    pub fn in_you(&self) -> bool {
        self.from_user() || self.to.iter().any(|t| t == USER)
    }

    /// Whether the post is in the Done reports box: every `done`, whoever it was sent to.
    pub fn in_reports(&self) -> bool {
        self.tag == Tag::Done
    }

    pub fn in_box(&self, b: ChatBox) -> bool {
        match b {
            ChatBox::You => self.in_you(),
            ChatBox::Reports => self.in_reports(),
        }
    }

    /// The id of the thread this post belongs to: its own for a first post.
    pub fn thread_id(&self) -> &str {
        self.thread.as_deref().unwrap_or(&self.id)
    }
}

/// One line of `posts.jsonl`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
// `Post` is the common case in the file; boxing it would only add an allocation per line.
#[allow(clippy::large_enum_variant)]
pub enum Line {
    Post(Post),
    /// Ends a question that has no card (answered by a reply, or dismissed).
    Close(Close),
    /// The post's attachment copies were removed.
    Expire(Expire),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Close {
    pub post: String,
    /// The reply post that answered it; `null` when it was dismissed.
    pub by: Option<String>,
    pub time: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Expire {
    pub post: String,
    pub time: String,
}

/// `chat\state.json`: how far each box has been read (post ids; ids sort by time).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChatState {
    pub schema: u32,
    pub last_read: ReadMarkers,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReadMarkers {
    pub you: Option<String>,
    pub reports: Option<String>,
}

impl Default for ChatState {
    fn default() -> Self {
        Self {
            schema: 1,
            last_read: ReadMarkers::default(),
        }
    }
}

/// Unread numbers of the sidebar and the tab bar (plan-m7.md 2.9).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Unread {
    pub you: usize,
    pub reports: usize,
}

/// One page of a box: the rows, oldest first, and whether older ones exist.
#[derive(Debug, Clone, PartialEq)]
pub struct Page<'a> {
    pub rows: Vec<&'a Post>,
    pub has_older: bool,
}

/// All posts of a floor, in file order, with the lines that change them.
#[derive(Debug, Default)]
pub struct ChatStore {
    posts: Vec<Post>,
    index: HashMap<String, usize>,
    closed: HashMap<String, Close>,
    expired: HashSet<String>,
    state: ChatState,
    /// Lines that could not be read (a torn last line after a crash, or garbage).
    pub skipped: usize,
}

impl ChatStore {
    /// Read `posts.jsonl` and `state.json`. A missing file gives an empty chat; a line that does
    /// not parse is skipped and counted, the rest loads.
    pub fn load(layout: &FloorLayout) -> ChatStore {
        let mut s = ChatStore::default();
        if let Ok(text) = std::fs::read_to_string(layout.chat_posts()) {
            for line in text.lines() {
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                match serde_json::from_str::<Line>(line) {
                    Ok(l) => s.apply(l),
                    Err(_) => s.skipped += 1,
                }
            }
        }
        if let Ok(st) = read_json::<ChatState>(&layout.chat_state()) {
            s.state = st;
        }
        s
    }

    fn apply(&mut self, l: Line) {
        match l {
            Line::Post(p) => {
                // A post id seen twice (a replayed append) is kept once.
                if self.index.contains_key(&p.id) {
                    return;
                }
                self.index.insert(p.id.clone(), self.posts.len());
                self.posts.push(p);
            }
            Line::Close(c) => {
                self.closed.insert(c.post.clone(), c);
            }
            Line::Expire(e) => {
                self.expired.insert(e.post);
            }
        }
    }

    pub fn len(&self) -> usize {
        self.posts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.posts.is_empty()
    }

    pub fn posts(&self) -> &[Post] {
        &self.posts
    }

    pub fn get(&self, id: &str) -> Option<&Post> {
        self.index.get(id).map(|i| &self.posts[*i])
    }

    /// Append a post to the file and to memory. The file is written first, so a failed write
    /// leaves the store as it was.
    pub fn append_post(&mut self, layout: &FloorLayout, post: Post) -> Result<()> {
        write_line(layout, &Line::Post(post.clone()))?;
        self.apply(Line::Post(post));
        Ok(())
    }

    /// Close a question that has no card; `by` is the reply that answered it.
    pub fn append_close(
        &mut self,
        layout: &FloorLayout,
        post: &str,
        by: Option<&str>,
    ) -> Result<()> {
        let c = Close {
            post: post.to_owned(),
            by: by.map(str::to_owned),
            time: now(),
        };
        write_line(layout, &Line::Close(c.clone()))?;
        self.apply(Line::Close(c));
        Ok(())
    }

    /// Record that a post's attachment copies were removed.
    pub fn append_expire(&mut self, layout: &FloorLayout, post: &str) -> Result<()> {
        let e = Expire {
            post: post.to_owned(),
            time: now(),
        };
        write_line(layout, &Line::Expire(e.clone()))?;
        self.apply(Line::Expire(e));
        Ok(())
    }

    pub fn is_closed(&self, post: &str) -> bool {
        self.closed.contains_key(post)
    }

    pub fn closed(&self, post: &str) -> Option<&Close> {
        self.closed.get(post)
    }

    pub fn is_expired(&self, post: &str) -> bool {
        self.expired.contains(post)
    }

    /// A question that has no card and is not closed. (A card question is open while the card
    /// says so; the engine decides that.)
    pub fn is_open_question(&self, p: &Post) -> bool {
        p.tag == Tag::Question && p.ask.is_none() && p.in_you() && !self.is_closed(&p.id)
    }

    /// Open questions without a card, oldest first.
    pub fn open_questions(&self) -> Vec<&Post> {
        self.posts
            .iter()
            .filter(|p| self.is_open_question(p))
            .collect()
    }

    /// The thread a reply to `target` joins. `target` is a post id; a reply to a reply joins the
    /// same thread (one level deep). `None` when the post is unknown.
    pub fn thread_for_reply(&self, target: &str) -> Option<String> {
        self.get(target).map(|p| p.thread_id().to_owned())
    }

    /// The post of a thread's first line and every reply, oldest first.
    pub fn thread(&self, thread: &str) -> Vec<&Post> {
        self.posts
            .iter()
            .filter(|p| p.id == thread || p.thread.as_deref() == Some(thread))
            .collect()
    }

    /// Number of replies a thread has.
    pub fn replies(&self, thread: &str) -> usize {
        self.posts
            .iter()
            .filter(|p| p.thread.as_deref() == Some(thread))
            .count()
    }

    /// The post that carries the id of this routed message (`message` or a delivery).
    pub fn find_by_message(&self, message: &str) -> Option<&Post> {
        self.posts.iter().find(|p| {
            p.message.as_deref() == Some(message)
                || p.deliveries.iter().any(|d| d.message == message)
        })
    }

    /// Whether a routed message was already mirrored (never twice).
    pub fn is_mirrored(&self, message: &str) -> bool {
        self.posts
            .iter()
            .any(|p| p.message.as_deref() == Some(message))
    }

    /// One page of a box, newest at the end. A row is the first post of a thread; a reply is a row
    /// only when its thread's first post is not in this box (so it still shows up). `before` is a
    /// post id: only rows older than it; `limit` rows at most (the newest ones).
    pub fn page(&self, b: ChatBox, before: Option<&str>, limit: usize) -> Page<'_> {
        let rows: Vec<&Post> = self
            .posts
            .iter()
            .filter(|p| self.is_row(b, p))
            .filter(|p| before.is_none_or(|id| p.id.as_str() < id))
            .collect();
        let has_older = rows.len() > limit;
        let skip = rows.len().saturating_sub(limit);
        Page {
            rows: rows.into_iter().skip(skip).collect(),
            has_older,
        }
    }

    fn is_row(&self, b: ChatBox, p: &Post) -> bool {
        if !p.in_box(b) {
            return false;
        }
        match &p.thread {
            None => true,
            Some(t) => self.get(t).is_none_or(|root| !root.in_box(b)),
        }
    }

    // ---- read markers and unread counts

    pub fn marker(&self, b: ChatBox) -> Option<&str> {
        match b {
            ChatBox::You => self.state.last_read.you.as_deref(),
            ChatBox::Reports => self.state.last_read.reports.as_deref(),
        }
    }

    /// Move a box's read marker forward to `upto` (never back) and save `state.json`. Returns
    /// whether it moved.
    pub fn mark_read(&mut self, layout: &FloorLayout, b: ChatBox, upto: &str) -> Result<bool> {
        let slot = match b {
            ChatBox::You => &mut self.state.last_read.you,
            ChatBox::Reports => &mut self.state.last_read.reports,
        };
        if slot.as_deref().is_some_and(|cur| cur >= upto) {
            return Ok(false);
        }
        *slot = Some(upto.to_owned());
        atomic_write_json(&layout.chat_state(), &self.state)?;
        Ok(true)
    }

    /// You: posts and thread replies in the You box not written by the user, newer than the
    /// marker. Done reports: `done` posts newer than the marker that are not also in You.
    pub fn unread(&self) -> Unread {
        let you_mark = self.marker(ChatBox::You);
        let rep_mark = self.marker(ChatBox::Reports);
        let newer = |id: &str, mark: Option<&str>| mark.is_none_or(|m| id > m);
        let mut u = Unread::default();
        for p in &self.posts {
            if p.in_you() && !p.from_user() && newer(&p.id, you_mark) {
                u.you += 1;
            } else if p.in_reports() && !p.in_you() && newer(&p.id, rep_mark) {
                u.reports += 1;
            }
        }
        u
    }

    /// Unread replies per thread in the You box (the dot on a row).
    pub fn unread_in_thread(&self, thread: &str) -> usize {
        let mark = self.marker(ChatBox::You);
        self.posts
            .iter()
            .filter(|p| {
                p.thread.as_deref() == Some(thread)
                    && p.in_you()
                    && !p.from_user()
                    && mark.is_none_or(|m| p.id.as_str() > m)
            })
            .count()
    }
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn write_line(layout: &FloorLayout, l: &Line) -> Result<()> {
    let text =
        serde_json::to_string(l).map_err(|e| crate::error::Error::json(layout.chat_posts(), e))?;
    append_line(&layout.chat_posts(), &text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::tempdir;

    fn layout() -> FloorLayout {
        FloorLayout::new(tempdir())
    }

    fn user_post(to: &[&str], body: &str) -> Post {
        Post::new(
            "user",
            "You",
            to.iter().map(|s| s.to_string()).collect(),
            Tag::Post,
            body,
        )
    }

    fn agent_post(from: &str, act: Act, to: &str, body: &str) -> Post {
        Post::new(
            from,
            from,
            vec![to.to_string()],
            Tag::for_act(false, act),
            body,
        )
    }

    #[test]
    fn tag_comes_from_the_act() {
        assert_eq!(Tag::for_act(true, Act::Request), Tag::Post);
        assert_eq!(Tag::for_act(false, Act::Done), Tag::Done);
        assert_eq!(Tag::for_act(false, Act::Query), Tag::Question);
        assert_eq!(Tag::for_act(false, Act::Request), Tag::Question);
        for a in [
            Act::Inform,
            Act::Note,
            Act::Propose,
            Act::Agree,
            Act::Refuse,
        ] {
            assert_eq!(Tag::for_act(false, a), Tag::Report, "{a:?}");
        }
    }

    #[test]
    fn which_box() {
        let mine = user_post(&["lead"], "hi");
        assert!(mine.in_you() && !mine.in_reports());
        let to_user = agent_post("ann", Act::Inform, "user", "fyi");
        assert!(to_user.in_you() && !to_user.in_reports());
        // A done to another agent: Done reports only.
        let done = agent_post("ann", Act::Done, "lead", "done");
        assert!(!done.in_you() && done.in_reports());
        // A done to the user: both boxes.
        let both = agent_post("ann", Act::Done, "user", "done");
        assert!(both.in_you() && both.in_reports());
        // Agent to agent, not a done: neither.
        let chatter = agent_post("ann", Act::Request, "bob", "q");
        assert!(!chatter.in_you() && !chatter.in_reports());
    }

    #[test]
    fn user_address_and_alias() {
        assert!(is_user_address("user") && is_user_address("INBOX"));
        assert!(!is_user_address("lead"));
    }

    #[test]
    fn reserved_names() {
        for n in [
            "user",
            "Inbox",
            "ALL",
            "broadcast",
            "lead",
            "Orchestrator",
            "app",
            "chat",
            "Meeting",
        ] {
            assert!(is_reserved_name(n), "{n}");
        }
        assert!(!is_reserved_name("ann") && !is_reserved_name("user-2"));
    }

    #[test]
    fn append_and_load_round_trip_with_close_and_expire() {
        let l = layout();
        let mut s = ChatStore::load(&l);
        assert!(s.is_empty());
        let q = agent_post("ann", Act::Query, "user", "which db?");
        let qid = q.id.clone();
        s.append_post(&l, q).unwrap();
        let mut reply = user_post(&["ann"], "postgres");
        reply.in_reply_to = Some(qid.clone());
        reply.thread = s.thread_for_reply(&qid);
        let rid = reply.id.clone();
        s.append_post(&l, reply).unwrap();
        assert!(s.is_open_question(s.get(&qid).unwrap()));
        s.append_close(&l, &qid, Some(&rid)).unwrap();
        s.append_expire(&l, &rid).unwrap();
        let again = ChatStore::load(&l);
        assert_eq!(again.len(), 2);
        assert!(again.is_closed(&qid) && !again.is_open_question(again.get(&qid).unwrap()));
        assert_eq!(
            again.closed(&qid).unwrap().by.as_deref(),
            Some(rid.as_str())
        );
        assert!(again.is_expired(&rid));
        assert_eq!(again.skipped, 0);
    }

    #[test]
    fn the_line_formats_match_the_plan() {
        let mut p = user_post(&["lead"], "hello");
        p.attachments = vec![];
        let v: serde_json::Value = serde_json::to_value(Line::Post(p)).unwrap();
        assert_eq!(v["type"], "post");
        assert_eq!(v["tag"], "post");
        assert_eq!(v["fromName"], "You");
        assert!(v.get("thread").is_none() && v.get("inReplyTo").is_none());
        let c = serde_json::to_value(Line::Close(Close {
            post: "p".into(),
            by: None,
            time: "t".into(),
        }))
        .unwrap();
        assert_eq!(c["type"], "close");
        assert!(c["by"].is_null());
        let e = serde_json::to_value(Line::Expire(Expire {
            post: "p".into(),
            time: "t".into(),
        }))
        .unwrap();
        assert_eq!(e["type"], "expire");
    }

    #[test]
    fn a_torn_last_line_is_skipped_and_the_rest_loads() {
        let l = layout();
        let mut s = ChatStore::load(&l);
        s.append_post(&l, user_post(&["lead"], "one")).unwrap();
        s.append_post(&l, user_post(&["lead"], "two")).unwrap();
        // A crash in the middle of an append.
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(l.chat_posts())
            .unwrap();
        use std::io::Write;
        f.write_all(b"{\"type\":\"post\",\"id\":\"2026-").unwrap();
        drop(f);
        let again = ChatStore::load(&l);
        assert_eq!(again.len(), 2);
        assert_eq!(again.skipped, 1);
    }

    #[test]
    fn a_floor_with_no_chat_folder_has_two_empty_boxes() {
        let l = layout();
        let s = ChatStore::load(&l);
        assert!(s.page(ChatBox::You, None, 100).rows.is_empty());
        assert!(s.page(ChatBox::Reports, None, 100).rows.is_empty());
        assert_eq!(s.unread(), Unread::default());
    }

    #[test]
    fn a_reply_to_a_reply_joins_the_first_thread() {
        let l = layout();
        let mut s = ChatStore::load(&l);
        let first = agent_post("ann", Act::Inform, "user", "report");
        let fid = first.id.clone();
        s.append_post(&l, first).unwrap();
        let mut r1 = user_post(&["ann"], "r1");
        r1.in_reply_to = Some(fid.clone());
        r1.thread = s.thread_for_reply(&fid);
        let r1id = r1.id.clone();
        s.append_post(&l, r1).unwrap();
        assert_eq!(s.thread_for_reply(&r1id).as_deref(), Some(fid.as_str()));
        let mut r2 = agent_post("ann", Act::Inform, "user", "r2");
        r2.in_reply_to = Some(r1id.clone());
        r2.thread = s.thread_for_reply(&r1id);
        s.append_post(&l, r2).unwrap();
        assert_eq!(s.replies(&fid), 2);
        assert_eq!(s.thread(&fid).len(), 3);
        assert!(s.thread_for_reply("nope").is_none());
        // In the box only the first post of the thread is a row.
        let rows = s.page(ChatBox::You, None, 100).rows;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, fid);
    }

    #[test]
    fn paging_gives_the_newest_and_older_on_request() {
        let l = layout();
        let mut s = ChatStore::load(&l);
        let mut ids = vec![];
        for i in 0..250 {
            let mut p = user_post(&["lead"], &format!("m{i}"));
            // Ids are time first; make them strictly increasing for the test.
            p.id = format!("2026-11-16T07-00-00-{i:03}Z-aaaaaaaaaaaa");
            ids.push(p.id.clone());
            s.append_post(&l, p).unwrap();
        }
        let p1 = s.page(ChatBox::You, None, 100);
        assert_eq!(p1.rows.len(), 100);
        assert!(p1.has_older);
        assert_eq!(p1.rows[0].id, ids[150]);
        assert_eq!(p1.rows[99].id, ids[249]);
        let p2 = s.page(ChatBox::You, Some(&p1.rows[0].id), 100);
        assert_eq!(p2.rows[0].id, ids[50]);
        assert!(p2.has_older);
        let p3 = s.page(ChatBox::You, Some(&p2.rows[0].id), 100);
        assert_eq!(p3.rows.len(), 50);
        assert!(!p3.has_older);
    }

    #[test]
    fn unread_counts_and_markers_survive_a_restart() {
        let l = layout();
        let mut s = ChatStore::load(&l);
        let mk = |from: &str, act: Act, to: &str, n: u32| {
            let mut p = agent_post(from, act, to, "x");
            p.id = format!("2026-11-16T07-00-0{n}-000Z-aaaaaaaaaaaa");
            p
        };
        s.append_post(&l, user_post(&["lead"], "mine")).unwrap();
        let a = mk("ann", Act::Inform, "user", 1);
        let b = mk("bob", Act::Done, "lead", 2);
        let c = mk("cy", Act::Done, "user", 3);
        let (aid, bid, cid) = (a.id.clone(), b.id.clone(), c.id.clone());
        for p in [a, b, c] {
            s.append_post(&l, p).unwrap();
        }
        // You: the report and the done to the user (not the user's own post).
        // Reports: only bob's done; cy's done is counted once, in You.
        assert_eq!(s.unread(), Unread { you: 2, reports: 1 });
        assert!(s.mark_read(&l, ChatBox::You, &aid).unwrap());
        assert_eq!(s.unread(), Unread { you: 1, reports: 1 });
        // A marker never moves back.
        assert!(!s.mark_read(&l, ChatBox::You, "2026-01-01").unwrap());
        assert!(s.mark_read(&l, ChatBox::Reports, &bid).unwrap());
        assert_eq!(s.unread(), Unread { you: 1, reports: 0 });
        let again = ChatStore::load(&l);
        assert_eq!(again.unread(), Unread { you: 1, reports: 0 });
        assert_eq!(again.marker(ChatBox::You), Some(aid.as_str()));
        // harmless: test code
        let _ = cid;
    }

    #[test]
    fn unread_replies_in_a_thread_count_in_you() {
        let l = layout();
        let mut s = ChatStore::load(&l);
        let mine = user_post(&["lead"], "q");
        let mid = mine.id.clone();
        s.append_post(&l, mine).unwrap();
        let mut r = agent_post("lead", Act::Inform, "user", "answer");
        r.thread = Some(mid.clone());
        r.in_reply_to = Some(mid.clone());
        s.append_post(&l, r).unwrap();
        assert_eq!(s.unread().you, 1);
        assert_eq!(s.unread_in_thread(&mid), 1);
    }

    #[test]
    fn a_post_is_mirrored_once_and_found_by_message() {
        let l = layout();
        let mut s = ChatStore::load(&l);
        let mut p = agent_post("ann", Act::Done, "lead", "done");
        p.message = Some("m1".into());
        s.append_post(&l, p).unwrap();
        assert!(s.is_mirrored("m1") && !s.is_mirrored("m2"));
        let mut u = user_post(&["ann"], "do it");
        u.deliveries = vec![DeliveryRef {
            agent: "ann".into(),
            message: "m9".into(),
        }];
        s.append_post(&l, u).unwrap();
        assert!(s.find_by_message("m9").unwrap().from_user());
        assert!(s.find_by_message("m1").is_some());
    }

    #[test]
    fn a_replayed_post_id_is_kept_once() {
        let l = layout();
        let mut s = ChatStore::load(&l);
        let p = user_post(&["lead"], "once");
        s.append_post(&l, p.clone()).unwrap();
        s.append_post(&l, p).unwrap();
        assert_eq!(s.len(), 1);
        assert_eq!(ChatStore::load(&l).len(), 1);
    }

    #[test]
    fn open_questions_cover_posts_without_a_card_only() {
        let l = layout();
        let mut s = ChatStore::load(&l);
        let q = agent_post("ann", Act::Query, "user", "free text?");
        let mut card_q = agent_post("bob", Act::Request, "user", "card question");
        card_q.ask = Some(AskRef {
            card: "AMN-1".into(),
            asked_at: "t".into(),
        });
        s.append_post(&l, q).unwrap();
        s.append_post(&l, card_q).unwrap();
        assert_eq!(s.open_questions().len(), 1);
    }

    #[test]
    fn files_written_before_milestone_7_load_unchanged() {
        // A message, a settings file and a state file from before the chat existed.
        let m: crate::Message = serde_json::from_str(
            r#"{"id":"i","from":"a","time":"t","hops":0,"to":"b","act":"inform","subject":"s"}"#,
        )
        .unwrap();
        assert!(m.chat_post.is_none());
        let json = serde_json::to_string(&m).unwrap();
        assert!(!json.contains("chatPost"));
        let st: ChatState = serde_json::from_str("{}").unwrap();
        assert_eq!(st, ChatState::default());
        let mut m2 = m;
        m2.chat_post = Some("p".into());
        assert!(serde_json::to_string(&m2)
            .unwrap()
            .contains("\"chatPost\":\"p\""));
    }

    /// Target of plan-m7.md 2.4: 20 000 posts open in under a second.
    #[test]
    fn twenty_thousand_posts_load_in_under_a_second() {
        let l = layout();
        let mut text = String::new();
        for i in 0..20_000u32 {
            let mut p = user_post(
                &["lead"],
                &format!("message number {i} with some body text"),
            );
            p.id = format!("2026-11-16T07-00-00-{i:05}Z-aaaaaaaaaaaa");
            text.push_str(&serde_json::to_string(&Line::Post(p)).unwrap());
            text.push('\n');
        }
        std::fs::create_dir_all(l.chat_dir()).unwrap();
        std::fs::write(l.chat_posts(), text).unwrap();
        let t = std::time::Instant::now();
        let s = ChatStore::load(&l);
        let took = t.elapsed();
        assert_eq!(s.len(), 20_000);
        assert!(took < std::time::Duration::from_secs(1), "took {took:?}");
        let t = std::time::Instant::now();
        let page = s.page(ChatBox::You, None, 100);
        assert_eq!(page.rows.len(), 100);
        assert!(t.elapsed() < std::time::Duration::from_secs(1));
    }

    #[test]
    fn post_prd_id_is_backward_compatible() {
        let old_json =
            r#"{"id":"p1","time":"t","from":"user","to":["lead"],"tag":"post","body":"hi"}"#;
        let old: Post = serde_json::from_str(old_json).unwrap();
        assert_eq!(old.prd_id, None);
        assert!(!serde_json::to_string(&old).unwrap().contains("prdId"));

        let mut p = user_post(&["lead"], "hi");
        p.prd_id = Some("PRD-2".into());
        let s = serde_json::to_string(&p).unwrap();
        assert!(s.contains("\"prdId\":\"PRD-2\""));
        let round: Post = serde_json::from_str(&s).unwrap();
        assert_eq!(round.prd_id.as_deref(), Some("PRD-2"));
    }
}
