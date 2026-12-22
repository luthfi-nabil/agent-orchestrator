//! `model` part: board (moved out of `model.rs`, M9-F01).

// ---- board, plan and questions (milestone 3, plan 3.9) -----------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CardStatus {
    Todo,
    Doing,
    Blocked,
    Done,
}

impl CardStatus {
    pub const ALL: [CardStatus; 4] = [Self::Todo, Self::Doing, Self::Blocked, Self::Done];

    pub fn label(self) -> &'static str {
        match self {
            Self::Todo => "todo",
            Self::Doing => "doing",
            Self::Blocked => "blocked",
            Self::Done => "done",
        }
    }

    pub fn column(self) -> &'static str {
        match self {
            Self::Todo => "To do",
            Self::Doing => "Doing",
            Self::Blocked => "Blocked",
            Self::Done => "Done",
        }
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }

    pub fn prev(self) -> Option<Self> {
        self.index().checked_sub(1).map(|i| Self::ALL[i])
    }

    pub fn next(self) -> Option<Self> {
        Self::ALL.get(self.index() + 1).copied()
    }
}

impl std::fmt::Display for CardStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardView {
    /// Ticket key given by the app, e.g. `INV-12`.
    pub id: String,
    pub title: String,
    pub status: CardStatus,
    pub assignee: Option<String>,
    /// 1 high, 2 normal, 3 low.
    pub priority: Option<u8>,
    pub deps: Vec<String>,
    /// Optional parent PRD key (e.g. `"PRD-1"`), M25.
    pub prd: Option<String>,
}

/// How the answer reached the asking agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AskDelivery {
    Queued,
    Delivered,
    Cancelled,
    Failed(String),
}

impl AskDelivery {
    pub fn label(&self) -> String {
        match self {
            Self::Queued => "queued, waiting for the agent's turn".into(),
            Self::Delivered => "delivered".into(),
            Self::Cancelled => "cancelled in the queue".into(),
            Self::Failed(why) => format!("failed: {why}"),
        }
    }
}

/// One question on a card (`humanQA` entry), open or answered.
#[derive(Debug, Clone, PartialEq)]
pub struct AskItem {
    pub card: String,
    pub card_title: String,
    pub card_status: CardStatus,
    /// Position in the card's `humanQA`.
    pub index: usize,
    /// Agent that asked and gets the answer.
    pub agent: String,
    /// The ask, markdown.
    pub q: String,
    /// (label, detail) per option.
    pub options: Vec<(String, Option<String>)>,
    pub recommended: Option<usize>,
    pub multi: bool,
    pub asked_at: Option<String>,
    pub answer: Option<String>,
    pub answered_at: Option<String>,
    pub chosen: Vec<usize>,
    pub delivery: Option<AskDelivery>,
    /// Proof of delivery (`hook`, `screen`, `ack`) once delivered.
    pub proof: Option<String>,
    /// A question with no card (it lives in the chat); `card` and `index` are then empty.
    pub chat: bool,
    /// Id of the question's post in the chat.
    pub post: Option<String>,
}

impl AskItem {
    /// Key of the question in the Ask me state: its card and index, or its chat post.
    pub fn key(&self) -> (String, usize) {
        match (&self.post, self.chat) {
            (Some(p), true) => (format!("chat:{p}"), 0),
            _ => (self.card.clone(), self.index),
        }
    }

    pub fn is_open(&self) -> bool {
        self.answer.as_deref().is_none_or(|a| a.trim().is_empty())
    }

    /// First non-empty line without markdown marks.
    pub fn headline(&self) -> String {
        let line = self
            .q
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("");
        let t = line.trim_start_matches(['#', '>', '-', '*', ' ']);
        t.chars()
            .filter(|c| !matches!(c, '`' | '*' | '_'))
            .take(120)
            .collect()
    }
}

#[derive(Debug, Clone, Default)]
pub struct BoardData {
    pub cards: Vec<CardView>,
    /// Every question of every card: open ones first (oldest first), then answered ones.
    pub asks: Vec<AskItem>,
    /// Number the next new card gets.
    pub next_ticket: u64,
    /// `tasks.json` could not be read; the last good state stays on screen.
    pub error: Option<String>,
}

impl BoardData {
    pub fn card(&self, id: &str) -> Option<&CardView> {
        self.cards.iter().find(|c| c.id == id)
    }

    pub fn open_asks(&self) -> usize {
        self.asks
            .iter()
            .filter(|a| a.is_open() && a.card_status != CardStatus::Done)
            .count()
    }

    pub fn open_on(&self, card: &str) -> usize {
        self.asks
            .iter()
            .filter(|a| a.card == card && a.is_open())
            .count()
    }

    pub fn answered_on(&self, card: &str) -> usize {
        self.asks
            .iter()
            .filter(|a| a.card == card && !a.is_open())
            .count()
    }
}

/// A `board.md` edit by someone other than the orchestrator that the app undid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanRevert {
    pub time: String,
    pub agent: Option<String>,
    pub kept_at: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct PlanData {
    pub text: String,
    pub reverts: Vec<PlanRevert>,
}
