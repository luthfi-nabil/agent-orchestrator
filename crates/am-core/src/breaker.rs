//! Circuit breaker rules, levels, thresholds and pure detection state
//! (plan.md section 3.9, M5-B06, F8.1a–i).

use crate::message::Act;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Window for `storm`, `repeat` (outbox), `spend` and `ping-pong` (10 minutes).
pub const WINDOW_10M_SECS: i64 = 10 * 60;
/// Step down one level after 30 minutes without a trip (`Stop` never steps down by itself, F8.1f).
pub const STEP_DOWN_SECS: i64 = 30 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BreakerLevel {
    #[default]
    None,
    Steer,
    Constrain,
    Stop,
}

impl BreakerLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Steer => "steer",
            Self::Constrain => "constrain",
            Self::Stop => "stop",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "steer" => Self::Steer,
            "constrain" => Self::Constrain,
            "stop" => Self::Stop,
            _ => Self::None,
        }
    }

    pub fn escalate(self) -> Self {
        match self {
            Self::None => Self::Steer,
            Self::Steer => Self::Constrain,
            Self::Constrain | Self::Stop => Self::Stop,
        }
    }

    pub fn step_down(self) -> Self {
        match self {
            Self::None | Self::Steer => Self::None,
            Self::Constrain => Self::Steer,
            Self::Stop => Self::Stop,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RuleKey {
    Loop,
    Storm,
    PingPong,
    Repeat,
    RepeatTurns,
    Spend,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BreakerRules {
    pub loop_n: u32,
    pub storm_n: u32,
    pub pingpong_n: u32,
    pub repeat_n: u32,
    pub repeat_turns_n: u32,
    pub spend_tokens: u64,
}

impl Default for BreakerRules {
    fn default() -> Self {
        Self {
            loop_n: 5,
            storm_n: 8,
            pingpong_n: 6,
            repeat_n: 3,
            repeat_turns_n: 5,
            spend_tokens: 400_000,
        }
    }
}

impl BreakerRules {
    pub fn set(&mut self, key: RuleKey, val: u64) {
        match key {
            RuleKey::Loop => self.loop_n = (val as u32).max(2),
            RuleKey::Storm => self.storm_n = (val as u32).max(2),
            RuleKey::PingPong => self.pingpong_n = (val as u32).max(2),
            RuleKey::Repeat => self.repeat_n = (val as u32).max(2),
            RuleKey::RepeatTurns => self.repeat_turns_n = (val as u32).max(2),
            RuleKey::Spend => self.spend_tokens = val.max(1_000),
        }
    }
}

/// One recorded breaker trip (newest first in `BreakerTracker::trips`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TripRecord {
    pub time: String,
    pub agent: String,
    pub level: BreakerLevel,
    pub rule: String,
    pub detail: String,
}

impl TripRecord {
    /// Forced prompt text injected into the agent's queue on `Steer` or `Constrain` (F8.1g, F8.1h).
    pub fn forced_prompt(&self) -> Option<String> {
        match self.level {
            BreakerLevel::Steer => Some(format!(
                "Circuit breaker: steer — {} ({}). Stop repeating the failing action, summarize what you tried, and change approach.",
                self.rule, self.detail
            )),
            BreakerLevel::Constrain => Some(format!(
                "Circuit breaker: constrain — {} ({}). Your queue is now constrained to user, app, and orchestrator messages. Stop repeating, summarize what you tried, and follow instructions.",
                self.rule, self.detail
            )),
            BreakerLevel::None | BreakerLevel::Stop => None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct AgentBreakerState {
    pub level: BreakerLevel,
    pub last_trip_at: Option<i64>,
    pub trip_since: Option<String>,
    pub trip_rule: Option<String>,
    pub trip_why: Option<String>,
    tool_streak: Option<(String, String, u32)>,
    error_times: Vec<i64>,
    outbox_history: Vec<(i64, String)>,
    turn_text_streak: Option<(String, u32)>,
    last_spend_trip_at: Option<i64>,
}

/// Pure breaker state for one floor.
#[derive(Debug, Clone, Default)]
pub struct BreakerTracker {
    pub rules: BreakerRules,
    pub agents: BTreeMap<String, AgentBreakerState>,
    pub trips: Vec<TripRecord>,
    pair_messages: BTreeMap<(String, String), Vec<i64>>,
}

impl BreakerTracker {
    pub fn agent(&self, id: &str) -> Option<&AgentBreakerState> {
        self.agents.get(id)
    }

    pub fn level(&self, id: &str) -> BreakerLevel {
        self.agents
            .get(id)
            .map(|a| a.level)
            .unwrap_or(BreakerLevel::None)
    }

    /// Reset an agent's breaker level to `None` and clear its rolling counters (F8.1f).
    pub fn reset_agent(&mut self, id: &str) {
        self.agents
            .insert(id.to_owned(), AgentBreakerState::default());
        self.pair_messages.retain(|(a, b), _| a != id && b != id);
    }

    /// Check all agents for the 30-minute step-down (`Stop` never steps down by itself, F8.1f).
    /// Returns the list of `(agent_id, old_level, new_level)` that stepped down.
    pub fn step_down_due(
        &mut self,
        now: DateTime<Utc>,
    ) -> Vec<(String, BreakerLevel, BreakerLevel)> {
        let now_secs = now.timestamp();
        let mut changed = Vec::new();
        for (id, st) in &mut self.agents {
            if matches!(st.level, BreakerLevel::Steer | BreakerLevel::Constrain) {
                if let Some(last) = st.last_trip_at {
                    if now_secs - last >= STEP_DOWN_SECS {
                        let old = st.level;
                        let next = old.step_down();
                        st.level = next;
                        if next == BreakerLevel::None {
                            st.last_trip_at = None;
                            st.trip_since = None;
                            st.trip_rule = None;
                            st.trip_why = None;
                        } else {
                            st.last_trip_at = Some(now_secs);
                        }
                        changed.push((id.clone(), old, next));
                    }
                }
            }
        }
        changed
    }

    fn trip(&mut self, agent: &str, rule: &str, detail: String, now: DateTime<Utc>) -> TripRecord {
        let iso = now.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let st = self.agents.entry(agent.to_owned()).or_default();
        let next_level = st.level.escalate();
        st.level = next_level;
        st.last_trip_at = Some(now.timestamp());
        st.trip_since = Some(iso.clone());
        st.trip_rule = Some(rule.to_owned());
        st.trip_why = Some(detail.clone());
        let rec = TripRecord {
            time: iso,
            agent: agent.to_owned(),
            level: next_level,
            rule: rule.to_owned(),
            detail,
        };
        self.trips.insert(0, rec.clone());
        self.trips.truncate(50);
        rec
    }

    /// F8.1a (`loop`): same tool with the same input `loop_n` times in a row.
    pub fn on_tool_call(
        &mut self,
        agent: &str,
        tool: &str,
        input_sig: &str,
        now: DateTime<Utc>,
    ) -> Option<TripRecord> {
        let threshold = self.rules.loop_n.max(2);
        let st = self.agents.entry(agent.to_owned()).or_default();
        let count = match &mut st.tool_streak {
            Some((t, inp, n)) if t == tool && inp == input_sig => {
                *n += 1;
                *n
            }
            _ => {
                st.tool_streak = Some((tool.to_owned(), input_sig.to_owned(), 1));
                1
            }
        };
        if count >= threshold {
            st.tool_streak = None;
            return Some(self.trip(
                agent,
                "loop",
                format!("`{tool}` called {count} times in a row with identical input"),
                now,
            ));
        }
        None
    }

    /// F8.1b (`storm`): `storm_n` failed tool calls within 10 minutes.
    pub fn on_tool_done(
        &mut self,
        agent: &str,
        error: bool,
        now: DateTime<Utc>,
    ) -> Option<TripRecord> {
        if !error {
            return None;
        }
        let threshold = self.rules.storm_n.max(2) as usize;
        let now_secs = now.timestamp();
        let cutoff = now_secs - WINDOW_10M_SECS;
        let st = self.agents.entry(agent.to_owned()).or_default();
        st.error_times.retain(|&t| t >= cutoff);
        st.error_times.push(now_secs);
        let count = st.error_times.len();
        if count >= threshold {
            st.error_times.clear();
            return Some(self.trip(
                agent,
                "storm",
                format!("{count} failed tool calls in 10 minutes"),
                now,
            ));
        }
        None
    }

    /// F8.1c (`repeat` outbox) and F8.1e (`ping-pong`): inspect a routed outbox message.
    /// Returns up to 2 trips (one for `repeat`, or two for `ping-pong`).
    // One argument per fact of the message; a struct would only move the list (kept as is).
    #[allow(clippy::too_many_arguments)]
    pub fn on_outbox_message(
        &mut self,
        from: &str,
        to: &str,
        act: Act,
        subject: &str,
        body: &str,
        in_reply_to: Option<&str>,
        now: DateTime<Utc>,
    ) -> Vec<TripRecord> {
        let mut out = Vec::new();
        let now_secs = now.timestamp();
        let cutoff = now_secs - WINDOW_10M_SECS;

        // 1. F8.1c: same outbox message (to, act, subject, body) `repeat_n` times within 10m
        let repeat_threshold = self.rules.repeat_n.max(2) as usize;
        let sig = format!("{to}\x1f{:?}\x1f{}\x1f{}", act, subject.trim(), body.trim());
        {
            let st = self.agents.entry(from.to_owned()).or_default();
            st.outbox_history.retain(|(t, _)| *t >= cutoff);
            st.outbox_history.push((now_secs, sig.clone()));
            let same_count = st.outbox_history.iter().filter(|(_, s)| s == &sig).count();
            if same_count >= repeat_threshold {
                st.outbox_history.retain(|(_, s)| s != &sig);
                out.push(self.trip(
                    from,
                    "repeat",
                    format!("sent identical message to `{to}` {same_count} times in 10 minutes"),
                    now,
                ));
            }
        }

        // 2. F8.1e: ping-pong — `pingpong_n` messages between the same two agents within 10m
        // without `in_reply_to` and `act != Act::Note`. Trips both agents.
        if act != Act::Note
            && in_reply_to.map(str::trim).unwrap_or("").is_empty()
            && from != to
            && to != "all"
            && !crate::chat::is_user_address(to)
        {
            let pp_threshold = self.rules.pingpong_n.max(2) as usize;
            let pair = if from <= to {
                (from.to_owned(), to.to_owned())
            } else {
                (to.to_owned(), from.to_owned())
            };
            let times = self.pair_messages.entry(pair.clone()).or_default();
            times.retain(|&t| t >= cutoff);
            times.push(now_secs);
            if times.len() >= pp_threshold {
                let count = times.len();
                times.clear();
                let detail = format!(
                    "{count} messages between `{}` and `{}` in 10 minutes without in_reply_to",
                    pair.0, pair.1
                );
                out.push(self.trip(&pair.0, "ping-pong", detail.clone(), now));
                out.push(self.trip(&pair.1, "ping-pong", detail, now));
            }
        }

        out
    }

    /// F8.1c (`repeat` screen turns): same end-of-turn screen text `repeat_turns_n` turns in a row.
    pub fn on_turn_end_screen(
        &mut self,
        agent: &str,
        screen_tail: &str,
        now: DateTime<Utc>,
    ) -> Option<TripRecord> {
        let norm: String = screen_tail
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        if norm.is_empty() {
            return None;
        }
        let threshold = self.rules.repeat_turns_n.max(2);
        let st = self.agents.entry(agent.to_owned()).or_default();
        let count = match &mut st.turn_text_streak {
            Some((prev, n)) if prev == &norm => {
                *n += 1;
                *n
            }
            _ => {
                st.turn_text_streak = Some((norm, 1));
                1
            }
        };
        if count >= threshold {
            st.turn_text_streak = None;
            return Some(self.trip(
                agent,
                "repeat",
                format!("same end-of-turn screen output {count} turns in a row"),
                now,
            ));
        }
        None
    }

    /// F8.1d (`spend`): > `spend_tokens` counted tokens within 10 minutes.
    pub fn on_spend_check(
        &mut self,
        agent: &str,
        tokens_10m: u64,
        now: DateTime<Utc>,
    ) -> Option<TripRecord> {
        if tokens_10m <= self.rules.spend_tokens {
            return None;
        }
        let now_secs = now.timestamp();
        let st = self.agents.entry(agent.to_owned()).or_default();
        if st
            .last_spend_trip_at
            .is_some_and(|last| now_secs - last < WINDOW_10M_SECS)
        {
            return None;
        }
        st.last_spend_trip_at = Some(now_secs);
        let limit = self.rules.spend_tokens;
        Some(self.trip(
            agent,
            "spend",
            format!("{tokens_10m} counted tokens in 10 minutes (threshold {limit})"),
            now,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loop_rule_trips_on_fifth_identical_tool_call_not_fourth() {
        let mut b = BreakerTracker::default();
        let now = Utc::now();
        for _ in 0..4 {
            assert!(b.on_tool_call("a", "Bash", "ls -la", now).is_none());
        }
        let trip = b
            .on_tool_call("a", "Bash", "ls -la", now)
            .expect("5th trips");
        assert_eq!(trip.rule, "loop");
        assert_eq!(trip.level, BreakerLevel::Steer);
        assert_eq!(b.level("a"), BreakerLevel::Steer);
    }

    #[test]
    fn storm_rule_trips_on_eighth_error_in_10m_not_seventh() {
        let mut b = BreakerTracker::default();
        let now = Utc::now();
        for _ in 0..7 {
            assert!(b.on_tool_done("a", true, now).is_none());
        }
        let trip = b.on_tool_done("a", true, now).expect("8th error trips");
        assert_eq!(trip.rule, "storm");
        assert_eq!(trip.level, BreakerLevel::Steer);
    }

    #[test]
    fn repeat_outbox_and_screen_turns_trip_at_thresholds() {
        let mut b = BreakerTracker::default();
        let now = Utc::now();
        assert!(b
            .on_outbox_message("a", "b", Act::Inform, "hi", "same", Some("m1"), now)
            .is_empty());
        assert!(b
            .on_outbox_message("a", "b", Act::Inform, "hi", "same", Some("m1"), now)
            .is_empty());
        let trips = b.on_outbox_message("a", "b", Act::Inform, "hi", "same", Some("m1"), now);
        assert_eq!(trips.len(), 1);
        assert_eq!(trips[0].rule, "repeat");

        for _ in 0..4 {
            assert!(b.on_turn_end_screen("c", "stuck output", now).is_none());
        }
        let t = b
            .on_turn_end_screen("c", "stuck output", now)
            .expect("5th identical turn screen trips");
        assert_eq!(t.rule, "repeat");
    }

    #[test]
    fn ping_pong_trips_both_agents_and_ignores_notes_or_replies() {
        let mut b = BreakerTracker::default();
        let now = Utc::now();
        // Notes and messages with in_reply_to do not count toward ping-pong
        for i in 0..10 {
            assert!(b
                .on_outbox_message("a", "b", Act::Note, "s", &format!("note {i}"), None, now)
                .is_empty());
            assert!(b
                .on_outbox_message(
                    "a",
                    "b",
                    Act::Request,
                    "s",
                    &format!("reply {i}"),
                    Some("id-1"),
                    now
                )
                .is_empty());
        }
        // 5 distinct messages without in_reply_to do not trip
        for i in 0..5 {
            let (from, to) = if i % 2 == 0 { ("a", "b") } else { ("b", "a") };
            assert!(b
                .on_outbox_message(from, to, Act::Request, "s", &format!("msg {i}"), None, now)
                .is_empty());
        }
        let trips = b.on_outbox_message("b", "a", Act::Request, "s", "msg 5", None, now);
        assert_eq!(trips.len(), 2);
        assert_eq!(b.level("a"), BreakerLevel::Steer);
        assert_eq!(b.level("b"), BreakerLevel::Steer);
    }

    #[test]
    fn posts_to_the_user_never_trip_ping_pong() {
        let mut b = BreakerTracker::default();
        let now = Utc::now();
        for to in ["user", "inbox"] {
            for i in 0..10 {
                let trips = b.on_outbox_message(
                    "a",
                    to,
                    Act::Inform,
                    "s",
                    &format!("progress {to} {i}"),
                    None,
                    now,
                );
                assert!(trips.is_empty());
            }
        }
        assert_eq!(b.level("a"), BreakerLevel::None);
        assert_eq!(b.level("user"), BreakerLevel::None);
    }

    #[test]
    fn escalation_step_down_and_reset_follow_spec() {
        let mut b = BreakerTracker::default();
        let t0 = DateTime::from_timestamp(1_700_000_000, 0).unwrap();
        // 1st trip -> Steer
        assert_eq!(
            b.on_spend_check("a", 400_001, t0).unwrap().level,
            BreakerLevel::Steer
        );
        // Step down after 30m -> None
        let stepped = b.step_down_due(t0 + chrono::Duration::minutes(30));
        assert_eq!(
            stepped,
            vec![("a".into(), BreakerLevel::Steer, BreakerLevel::None)]
        );
        assert_eq!(b.level("a"), BreakerLevel::None);

        // Escalate None -> Steer -> Constrain -> Stop
        let t1 = t0 + chrono::Duration::minutes(31);
        b.on_spend_check("a", 500_000, t1).unwrap();
        let t2 = t1 + chrono::Duration::minutes(11);
        assert_eq!(
            b.on_spend_check("a", 500_000, t2).unwrap().level,
            BreakerLevel::Constrain
        );
        let t3 = t2 + chrono::Duration::minutes(11);
        assert_eq!(
            b.on_spend_check("a", 500_000, t3).unwrap().level,
            BreakerLevel::Stop
        );
        // Stop never steps down by itself even after hours
        assert!(b.step_down_due(t3 + chrono::Duration::hours(5)).is_empty());
        assert_eq!(b.level("a"), BreakerLevel::Stop);

        // Reset clears it
        b.reset_agent("a");
        assert_eq!(b.level("a"), BreakerLevel::None);
    }
}
