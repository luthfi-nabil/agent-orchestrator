//! Chat state and rules (plan-m7 M7-F02 to F04, Feature 17). No Iced widgets and no engine calls:
//! `screens/chat.rs` draws it, `app/update/chat.rs` acts on it. The rows are the UI's own view of
//! a post (`PostRow`); `engine_backend.rs` and `fake_chat.rs` both build them.

use std::collections::{HashMap, HashSet};

pub use am_core::chat::{ChatBox, Tag};

use crate::model::{AttKind, FloorId};

/// Posts the engine sends per page (plan-m7 2.2).
pub const PAGE: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryState {
    Queued,
    Delivered,
    Failed,
    Cancelled,
}

impl DeliveryState {}

#[derive(Debug, Clone, PartialEq)]
pub struct DeliveryRow {
    pub agent: String,
    pub name: String,
    pub state: DeliveryState,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AttRow {
    pub name: String,
    pub size: Option<u64>,
    pub kind: AttKind,
    pub path: String,
    pub expired: bool,
}

/// The card question a post stands for (options as on Ask me).
#[derive(Debug, Clone, PartialEq)]
pub struct AskRow {
    pub card: String,
    pub index: usize,
    pub options: Vec<(String, Option<String>)>,
    pub recommended: Option<usize>,
    pub multi: bool,
}

/// Where a question stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QState {
    /// Not a question.
    None,
    Open,
    Answered,
    Dismissed,
}

/// The answer to a question, shown under it.
#[derive(Debug, Clone, PartialEq)]
pub struct AnswerRow {
    pub text: String,
    pub time: String,
    /// "queued", "delivered", "answered on the card", ...
    pub via: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PostRow {
    pub id: String,
    /// First post of the thread when this is a reply.
    pub thread: Option<String>,
    /// "Today", "16 Nov", for the day divider.
    pub day: String,
    /// "14:02".
    pub time: String,
    /// `user`, an agent id or `app`.
    pub from: String,
    pub from_name: String,
    /// The sender is no longer on the floor.
    pub gone: bool,
    pub to: Vec<String>,
    pub tag: Tag,
    pub subject: String,
    pub body: String,
    pub work: Option<String>,
    /// Optional PRD target when sent in PRD Development Mode (M25).
    pub prd_id: Option<String>,
    pub attachments: Vec<AttRow>,
    pub deliveries: Vec<DeliveryRow>,
    pub replies: usize,
    pub unread: bool,
    pub in_you: bool,
    pub in_reports: bool,
    pub q: QState,
    pub ask: Option<AskRow>,
    pub answer: Option<AnswerRow>,
    /// "dismissed", "answered on the card", "card removed", shown under a closed question.
    pub closed_note: Option<String>,
}

impl PostRow {
    #[allow(clippy::wrong_self_convention)]
    pub fn from_user(&self) -> bool {
        self.from == "user"
    }

    /// Who the post is for, as chip text: "you", a name list or "the whole floor".
    pub fn thread_id(&self) -> &str {
        self.thread.as_deref().unwrap_or(&self.id)
    }

    pub fn is_open_question(&self) -> bool {
        self.q == QState::Open
    }
}

/// The filter row of the You box (mockup `#f-tag`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TagFilter {
    #[default]
    All,
    Open,
    Question,
    Report,
    Done,
}

impl TagFilter {
    pub const ALL: [TagFilter; 5] = [
        Self::All,
        Self::Open,
        Self::Question,
        Self::Report,
        Self::Done,
    ];

    pub fn word(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Open => "Open questions",
            Self::Question => "Questions",
            Self::Report => "Reports",
            Self::Done => "Done",
        }
    }

    pub fn keeps(self, p: &PostRow) -> bool {
        match self {
            Self::All => true,
            Self::Open => p.is_open_question(),
            Self::Question => p.tag == Tag::Question,
            Self::Report => p.tag == Tag::Report,
            Self::Done => p.tag == Tag::Done,
        }
    }
}

/// A whole-floor post waiting for the user's yes (R7.3).
#[derive(Debug, Clone)]
pub struct PendingPost {
    pub key: String,
    pub count: usize,
    /// "Do not ask again" is switched on in the dialog.
    pub never: bool,
}

/// Everything the Chat screen keeps for one floor.
#[derive(Default)]
pub struct ChatFloor {
    pub you: Vec<PostRow>,
    pub reports: Vec<PostRow>,
    /// More posts exist before the first loaded one (You, Reports).
    pub older: [bool; 2],
    pub loading: [bool; 2],
    pub loaded: bool,
    /// The first pages were asked for.
    pub requested: bool,
    pub thread: Option<String>,
    /// First post and its replies, in order.
    pub thread_rows: Vec<PostRow>,
    pub tag: TagFilter,
    /// Filter by agent in the You box; empty is all.
    pub agent: String,
    pub r_agent: String,
    pub r_work: String,
    /// What the engine last said (`ChatUnread`), so a background tab's badge is right.
    pub unread: (usize, usize),
    /// "n new" pill per box while scrolled up.
    pub pill: [usize; 2],
    /// The list is at its bottom (a box is read only there).
    pub at_bottom: [bool; 2],
    /// Which box shows when the window is too narrow for both.
    pub one: Option<ChatBox>,
    /// Options toggled on a multi-choice question, by post id.
    pub picked: HashMap<String, HashSet<usize>>,
    /// Posts whose "more" was pressed.
    pub expanded: HashSet<String>,
    /// One line under the header: a refusal, a failed copy.
    pub notice: Option<String>,
    pub confirm: Option<PendingPost>,
    /// Last id sent in a `ChatMarkRead` per box, so the same marker is not sent twice.
    pub marked: [Option<String>; 2],
    /// Set when a list gained rows: the screen scrolls to the end (once).
    pub snap: [bool; 2],
    pub snap_thread: bool,
    /// Draft key of the post waiting for the engine's answer.
    pub sending: Option<String>,
}

impl ChatFloor {
    #[cfg(test)]
    pub fn new() -> Self {
        Self {
            at_bottom: [true, true],
            ..Default::default()
        }
    }

    pub fn idx(b: ChatBox) -> usize {
        match b {
            ChatBox::You => 0,
            ChatBox::Reports => 1,
        }
    }

    pub fn rows(&self, b: ChatBox) -> &Vec<PostRow> {
        match b {
            ChatBox::You => &self.you,
            ChatBox::Reports => &self.reports,
        }
    }

    fn rows_mut(&mut self, b: ChatBox) -> &mut Vec<PostRow> {
        match b {
            ChatBox::You => &mut self.you,
            ChatBox::Reports => &mut self.reports,
        }
    }

    /// The rows the box shows after its filters.
    pub fn visible(&self, b: ChatBox) -> Vec<&PostRow> {
        self.rows(b)
            .iter()
            .filter(|p| p.thread.is_none())
            .filter(|p| match b {
                ChatBox::You => {
                    self.tag.keeps(p)
                        && (self.agent.is_empty()
                            || p.from == self.agent
                            || p.to.contains(&self.agent)
                            || p.deliveries.iter().any(|d| d.agent == self.agent))
                }
                ChatBox::Reports => {
                    (self.r_agent.is_empty() || p.from == self.r_agent)
                        && (self.r_work.is_empty()
                            || p.work.as_deref() == Some(self.r_work.as_str()))
                }
            })
            .collect()
    }

    pub fn filtered(&self, b: ChatBox) -> bool {
        match b {
            ChatBox::You => self.tag != TagFilter::All || !self.agent.is_empty(),
            ChatBox::Reports => !self.r_agent.is_empty() || !self.r_work.is_empty(),
        }
    }

    pub fn clear_filters(&mut self) {
        self.tag = TagFilter::All;
        self.agent.clear();
        self.r_agent.clear();
        self.r_work.clear();
    }

    /// A page the engine sent: `before` is `None` for the newest page, otherwise older posts that
    /// go in front.
    pub fn apply_page(
        &mut self,
        b: ChatBox,
        posts: Vec<PostRow>,
        has_older: bool,
        was_older_request: bool,
    ) {
        let i = Self::idx(b);
        self.loading[i] = false;
        self.older[i] = has_older;
        self.loaded = true;
        let rows = self.rows_mut(b);
        if was_older_request {
            let have: HashSet<String> = rows.iter().map(|p| p.id.clone()).collect();
            let mut front: Vec<PostRow> = posts
                .into_iter()
                .filter(|p| !have.contains(&p.id))
                .collect();
            front.append(rows);
            *rows = front;
        } else {
            *rows = posts;
            self.snap[i] = true;
        }
    }

    /// A new or changed post (`ChatEvent::Post`). Returns the box it landed in, when it is a new
    /// top-level row, so the screen can decide between a scroll and the "n new" pill.
    pub fn apply_post(&mut self, p: PostRow) -> Option<ChatBox> {
        let mut landed = None;
        if let Some(t) = &p.thread {
            // A reply: it belongs to the open thread, and the first post counts it.
            if self.thread.as_deref() == Some(t.as_str()) {
                upsert(&mut self.thread_rows, p.clone());
                self.snap_thread = true;
            }
            for b in [ChatBox::You, ChatBox::Reports] {
                if let Some(first) = self.rows_mut(b).iter_mut().find(|r| r.id == *t) {
                    first.replies = first.replies.max(1);
                }
            }
            if let Some(first) = self.thread_rows.first() {
                let n = self.thread_rows.len().saturating_sub(1);
                let id = first.id.clone();
                for b in [ChatBox::You, ChatBox::Reports] {
                    if let Some(r) = self.rows_mut(b).iter_mut().find(|r| r.id == id) {
                        r.replies = n;
                    }
                }
            }
            // A reply in a thread the You box shows (a user reply to a done report) pulls the
            // first post into the You box.
            if p.in_you {
                landed = Some(ChatBox::You);
            }
            return landed;
        }
        if self.thread.as_deref() == Some(p.id.as_str()) {
            if let Some(f) = self.thread_rows.first_mut() {
                *f = p.clone();
            }
        }
        for (b, belongs) in [(ChatBox::You, p.in_you), (ChatBox::Reports, p.in_reports)] {
            let rows = self.rows_mut(b);
            let existed = rows.iter().any(|r| r.id == p.id);
            if belongs {
                let mut q = p.clone();
                if let Some(old) = rows.iter().find(|r| r.id == p.id) {
                    q.replies = q.replies.max(old.replies);
                }
                upsert(rows, q);
                if !existed {
                    landed = landed.or(Some(b));
                }
            } else if existed {
                rows.retain(|r| r.id != p.id);
            }
        }
        landed
    }

    /// The thread the engine sent: the first post then its replies.
    pub fn apply_thread(&mut self, thread: &str, posts: Vec<PostRow>) {
        if self.thread.as_deref() != Some(thread) {
            return;
        }
        let n = posts.len().saturating_sub(1);
        self.thread_rows = posts;
        self.snap_thread = true;
        for b in [ChatBox::You, ChatBox::Reports] {
            if let Some(r) = self.rows_mut(b).iter_mut().find(|r| r.id == thread) {
                r.replies = n;
            }
        }
    }

    /// Unread posts of a thread as the rows know them (a reply is read when its pane is open).
    pub fn mark_thread_read(&mut self, thread: &str) {
        for b in [ChatBox::You, ChatBox::Reports] {
            for r in self.rows_mut(b) {
                if r.id == thread {
                    r.unread = false;
                }
            }
        }
        for r in &mut self.thread_rows {
            r.unread = false;
        }
    }

    /// Mark every row of a box read (the screen has shown its end).
    pub fn mark_box_read(&mut self, b: ChatBox) {
        for r in self.rows_mut(b) {
            r.unread = false;
        }
        self.pill[Self::idx(b)] = 0;
    }

    /// Id of the newest row of a box, the `upto` of `ChatMarkRead`.
    pub fn last_id(&self, b: ChatBox) -> Option<String> {
        self.rows(b).last().map(|p| p.id.clone())
    }

    /// Id of the newest reply of the open thread that the user did not write (M7-3): a reply is
    /// read when its pane is open, and its id is newer than every row of the box.
    pub fn open_thread_last_id(&self) -> Option<String> {
        self.thread.as_ref()?;
        self.thread_rows
            .iter()
            .filter(|p| p.thread.is_some() && !p.from_user())
            .map(|p| p.id.clone())
            .max()
    }

    pub fn has_unread(&self, b: ChatBox) -> bool {
        self.rows(b).iter().any(|p| p.unread)
    }

    pub fn open_questions(&self) -> usize {
        self.you.iter().filter(|p| p.is_open_question()).count()
    }

    pub fn find(&self, id: &str) -> Option<&PostRow> {
        self.you
            .iter()
            .chain(self.reports.iter())
            .chain(self.thread_rows.iter())
            .find(|p| p.id == id)
    }

    pub fn agent_options(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .you
            .iter()
            .filter(|p| p.thread.is_none())
            .flat_map(|p| {
                let mut x = vec![];
                if !p.from_user() && p.from != "app" {
                    x.push(p.from.clone());
                }
                x.extend(p.to.iter().filter(|t| *t != "user" && *t != "all").cloned());
                x
            })
            .collect();
        v.sort();
        v.dedup();
        v
    }

    pub fn report_agents(&self) -> Vec<String> {
        let mut v: Vec<String> = self.reports.iter().map(|p| p.from.clone()).collect();
        v.sort();
        v.dedup();
        v
    }

    pub fn report_works(&self) -> Vec<String> {
        let mut v: Vec<String> = self.reports.iter().filter_map(|p| p.work.clone()).collect();
        v.sort();
        v.dedup();
        v
    }
}

fn upsert(rows: &mut Vec<PostRow>, p: PostRow) {
    if let Some(r) = rows.iter_mut().find(|r| r.id == p.id) {
        *r = p;
    } else {
        rows.push(p);
    }
}

/// What the engine tells the UI about the chat (mapped from `am_engine::ChatEvent`).
#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)] // notes are moved once; boxing buys nothing
pub enum ChatNote {
    Page {
        box_: ChatBox,
        posts: Vec<PostRow>,
        has_older: bool,
    },
    Thread {
        thread: String,
        posts: Vec<PostRow>,
    },
    Post(PostRow),
    Unread {
        you: usize,
        reports: usize,
    },
    Refused(String),
    CopyFailed(String),
}

/// Everything the Chat screen can do (`app/update/chat.rs` acts on it).
#[derive(Debug, Clone)]
pub enum ChatMsg {
    /// A composer of the chat: draft key `chat` or `thread:<post>`.
    Compose(String, crate::composer::ComposerMsg),
    Filter(TagFilter),
    Agent(String),
    RAgent(String),
    RWork(String),
    ClearFilters,
    /// One box at a time when the window is narrow.
    Switch(ChatBox),
    Scrolled(ChatBox, bool),
    ThreadScrolled,
    Pill(ChatBox),
    Older(ChatBox),
    OpenThread(String, bool),
    CloseThread,
    More(String),
    /// An option button on a question post: (post, option index).
    Option(String, usize),
    /// Send the toggled options of a multi-choice question.
    OptionsSend(String),
    Dismiss(String),
    OpenAtt(String),
    ShowAtt(String),
    /// Go to the card of a post's work id.
    Card(String),
    ConfirmFloor(bool),
    NeverAsk(bool),
    DismissNotice,
    /// Go to the chat with this post's thread open ("Open in chat" on Ask me).
    Show(String),
}

/// "14:02" from an ISO time such as `2026-11-16T14:02:11Z` (UTC, as the rest of the app shows it).
pub fn hhmm(iso: &str) -> String {
    iso.get(11..16).unwrap_or(iso).to_string()
}

/// Day divider text: "Today" when the date equals `today` (`YYYY-MM-DD`), else "16 Nov".
pub fn day_label(iso: &str, today: &str) -> String {
    let d = iso.get(..10).unwrap_or(iso);
    if d == today {
        return "Today".into();
    }
    let m: usize = iso.get(5..7).and_then(|x| x.parse().ok()).unwrap_or(0);
    let day: u32 = iso.get(8..10).and_then(|x| x.parse().ok()).unwrap_or(0);
    const MON: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    match MON.get(m.wrapping_sub(1)) {
        Some(mn) => format!("{day} {mn}"),
        None => d.to_string(),
    }
}

/// Today as `YYYY-MM-DD` (UTC).
pub fn today_iso() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (y, m, d) = civil(secs.div_euclid(86_400));
    format!("{y:04}-{m:02}-{d:02}")
}

/// Days since 1970-01-01 to (year, month, day).
fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Chat state of every open floor.
#[derive(Default)]
pub struct ChatUi {
    pub floors: HashMap<FloorId, ChatFloor>,
    /// The window has focus (a box is read only while it does).
    pub focused: bool,
    /// Shown for a floor that has no chat state yet.
    pub empty: ChatFloor,
}

impl ChatUi {
    pub fn floor(&mut self, f: FloorId) -> &mut ChatFloor {
        self.floors.entry(f).or_default()
    }

    pub fn get(&self, f: FloorId) -> Option<&ChatFloor> {
        self.floors.get(&f)
    }
}

/// A bare post for tests in this crate.
#[cfg(test)]
pub fn test_row(id: &str, from: &str) -> PostRow {
    tests::row(
        id,
        from,
        if from == "user" {
            Tag::Post
        } else {
            Tag::Report
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn row(id: &str, from: &str, tag: Tag) -> PostRow {
        PostRow {
            id: id.into(),
            thread: None,
            day: "Today".into(),
            time: "10:00".into(),
            from: from.into(),
            from_name: from.into(),
            gone: false,
            to: vec!["user".into()],
            tag,
            subject: String::new(),
            body: format!("body of {id}"),
            work: None,
            prd_id: None,
            attachments: vec![],
            deliveries: vec![],
            replies: 0,
            unread: false,
            in_you: tag != Tag::Done,
            in_reports: tag == Tag::Done,
            q: QState::None,
            ask: None,
            answer: None,
            closed_note: None,
        }
    }

    #[test]
    fn a_page_replaces_the_list_and_an_older_page_goes_in_front() {
        let mut c = ChatFloor::new();
        c.apply_page(
            ChatBox::You,
            vec![row("b", "api", Tag::Report), row("c", "api", Tag::Report)],
            true,
            false,
        );
        assert!(c.older[0] && c.loaded && c.snap[0]);
        c.apply_page(
            ChatBox::You,
            vec![row("a", "api", Tag::Report), row("b", "api", Tag::Report)],
            false,
            true,
        );
        let ids: Vec<_> = c.you.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["a", "b", "c"]);
        assert!(!c.older[0]);
    }

    #[test]
    fn a_new_post_lands_in_its_box_and_a_changed_one_is_replaced() {
        let mut c = ChatFloor::new();
        assert_eq!(
            c.apply_post(row("1", "api", Tag::Report)),
            Some(ChatBox::You)
        );
        assert_eq!(
            c.apply_post(row("2", "qa", Tag::Done)),
            Some(ChatBox::Reports)
        );
        let mut changed = row("1", "api", Tag::Report);
        changed.body = "edited".into();
        assert_eq!(c.apply_post(changed), None);
        assert_eq!(c.you.len(), 1);
        assert_eq!(c.you[0].body, "edited");
    }

    #[test]
    fn the_open_thread_reply_is_newer_than_every_row() {
        let mut c = ChatFloor::new();
        c.apply_post(row("1", "api", Tag::Question));
        c.thread = Some("1".into());
        c.apply_thread("1", vec![row("1", "api", Tag::Question)]);
        assert_eq!(c.open_thread_last_id(), None, "no reply yet");
        let mut r = row("9", "api", Tag::Report);
        r.thread = Some("1".into());
        c.apply_post(r);
        assert_eq!(c.open_thread_last_id().as_deref(), Some("9"));
        assert!(c.last_id(ChatBox::You).as_deref() < Some("9"));
        c.thread = None;
        assert_eq!(
            c.open_thread_last_id(),
            None,
            "a closed thread marks nothing"
        );
    }

    #[test]
    fn a_reply_joins_the_open_thread_and_counts_on_the_first_post() {
        let mut c = ChatFloor::new();
        c.apply_post(row("1", "api", Tag::Question));
        c.thread = Some("1".into());
        c.apply_thread("1", vec![row("1", "api", Tag::Question)]);
        let mut r = row("2", "user", Tag::Post);
        r.thread = Some("1".into());
        c.apply_post(r);
        assert_eq!(c.thread_rows.len(), 2);
        assert_eq!(c.you[0].replies, 1);
    }

    #[test]
    fn filters_keep_open_questions_and_one_agent() {
        let mut c = ChatFloor::new();
        let mut q = row("1", "qa", Tag::Question);
        q.q = QState::Open;
        c.apply_post(q);
        c.apply_post(row("2", "api", Tag::Report));
        c.tag = TagFilter::Open;
        assert_eq!(c.visible(ChatBox::You).len(), 1);
        c.tag = TagFilter::All;
        c.agent = "api".into();
        assert_eq!(c.visible(ChatBox::You).len(), 1);
        assert!(c.filtered(ChatBox::You));
        c.clear_filters();
        assert_eq!(c.visible(ChatBox::You).len(), 2);
    }

    #[test]
    fn marking_a_box_read_clears_its_rows_and_pill() {
        let mut c = ChatFloor::new();
        let mut r = row("1", "api", Tag::Report);
        r.unread = true;
        c.apply_post(r);
        c.pill[0] = 2;
        assert!(c.has_unread(ChatBox::You));
        c.mark_box_read(ChatBox::You);
        assert!(!c.has_unread(ChatBox::You));
        assert_eq!(c.pill[0], 0);
    }

    #[test]
    fn times_and_days_read_like_the_mockup() {
        assert_eq!(hhmm("2026-11-16T14:02:11Z"), "14:02");
        assert_eq!(day_label("2026-11-16T14:02:11Z", "2026-11-16"), "Today");
        assert_eq!(day_label("2026-10-13T14:02:11Z", "2026-11-16"), "13 Oct");
        let t = today_iso();
        assert_eq!(t.len(), 10);
        assert!(t.starts_with("20"));
    }

    #[test]
    fn draft_keys_round_trip() {
        use crate::composer::Target;
        assert_eq!(Target::from_key("chat"), Target::Chat);
        assert_eq!(Target::from_key("thread:p1"), Target::Thread("p1".into()));
        assert_eq!(Target::Thread("p1".into()).key(), "thread:p1");
        assert_eq!(Target::from_key("api-dev"), Target::Agent("api-dev".into()));
    }
}
