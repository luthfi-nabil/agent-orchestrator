//! Maps the engine's activity entries (`am_core::activity::Entry`) to the UI's view types
//! (milestone 12, M12-F01). The engine sends one entry per turn, tool call, message, delivery,
//! guardrail event, session or gap; the UI keeps its own typed view of them.

use am_core::activity as core;

use crate::activity::*;

/// `2026-11-17T11:20:10.097Z` as local `HH:MM:SS`; the text itself when it is not a time.
pub fn clock(iso: &str) -> String {
    match chrono::DateTime::parse_from_rfc3339(iso) {
        Ok(t) => t
            .with_timezone(&chrono::Local)
            .format("%H:%M:%S")
            .to_string(),
        Err(_) => iso.chars().skip(11).take(8).collect(),
    }
}

fn source(s: Option<&str>) -> Option<Source> {
    Some(match s? {
        "user" => Source::User,
        // The engine says which kind of sender, not which agent; the row reads "agent".
        "agent" => Source::Agent("agent".into()),
        "automation" => Source::Automation,
        _ => Source::App,
    })
}

fn proof(s: Option<&str>) -> Proof {
    match s {
        Some("hook") => Proof::Hook,
        Some("ack") => Proof::Ack,
        Some("screen") => Proof::Screen,
        _ => Proof::None,
    }
}

fn s(o: &Option<String>) -> String {
    o.clone().unwrap_or_default()
}

pub fn entry(e: &core::Entry) -> ActivityEntry {
    let detail = match &e.detail {
        core::Detail::Turn {
            by,
            item,
            source: src,
            mode,
            prompt,
            end,
            tools,
            failed,
            files,
            tokens,
        } => Detail::Turn {
            n: e.turn.unwrap_or(0) as u32,
            by: match by.as_deref() {
                Some("queue") => TurnBy::Queue,
                Some("typed") => TurnBy::Typed,
                _ => TurnBy::Unknown,
            },
            source: source(src.as_deref()),
            kind_text: s(item),
            steer: mode.as_deref() == Some("now"),
            prompt: prompt.clone(),
            end: end.as_deref().map(|x| match x {
                "stop" => TurnEnd::Stop,
                "interrupted" => TurnEnd::Interrupted,
                "exit" => TurnEnd::Exit,
                _ => TurnEnd::Unknown,
            }),
            tools: *tools as u32,
            failed: *failed as u32,
            files: *files as u32,
            tokens: *tokens,
        },
        core::Detail::Tool {
            tool,
            input,
            files,
            error,
            interrupt,
            cut,
            ..
        } => Detail::Tool {
            tool: tool.clone(),
            input: input.clone(),
            files: files
                .iter()
                .map(|f| FileChange {
                    path: f.path.clone(),
                    op: if f.op == "write" {
                        FileOp::Write
                    } else {
                        FileOp::Edit
                    },
                })
                .collect(),
            error: error.clone(),
            interrupt: *interrupt,
            cut: *cut,
        },
        core::Detail::Message {
            msg,
            peer,
            act,
            subject,
            work,
            failed,
        } => {
            if e.kind == core::EntryKind::MsgOut {
                Detail::MsgOut {
                    msg: s(msg),
                    to: s(peer),
                    act: s(act),
                    subject: s(subject),
                    work: s(work),
                    failed: failed.clone(),
                }
            } else {
                Detail::MsgIn {
                    msg: s(msg),
                    from: s(peer),
                    act: s(act),
                    subject: s(subject),
                    work: s(work),
                }
            }
        }
        core::Detail::Delivery {
            item,
            source: src,
            item_kind,
            mode,
            proof: p,
            outcome,
            messages,
            error,
        } => {
            let mut kind_text = match item_kind.as_deref() {
                Some("messages") => match messages.len() {
                    0 | 1 => "1 message".to_string(),
                    n => format!("{n} messages"),
                },
                Some(k) => k.to_string(),
                None => String::new(),
            };
            if item_kind.as_deref() == Some("messages") && messages.len() > 1 {
                kind_text.push_str(&format!(" ({})", messages.join(" + ")));
            }
            Detail::Delivery {
                item: s(item),
                source: source(src.as_deref()).unwrap_or(Source::App),
                kind_text,
                steer: mode.as_deref() == Some("now"),
                proof: proof(p.as_deref()),
                failed: outcome.as_deref() == Some("failed"),
                error: error.clone(),
                note: None,
            }
        }
        core::Detail::Guard {
            what,
            level,
            rule,
            detail,
        } => Detail::Guard {
            what: s(what),
            level: s(level),
            rule: s(rule),
            detail: s(detail),
        },
        core::Detail::Session { what, detail } => Detail::Session {
            what: s(what),
            detail: s(detail),
        },
        core::Detail::Gap { why, from, to } => Detail::Gap {
            why: s(why),
            from: from.as_deref().map(clock).unwrap_or_default(),
            to: to.as_deref().map(clock).unwrap_or_default(),
        },
        core::Detail::Unknown { kind, fields } => Detail::Unknown {
            raw: serde_json::json!({"kind": kind, "fields": fields}).to_string(),
        },
    };
    ActivityEntry {
        seq: e.seq,
        time: clock(&e.time),
        turn: e.turn.map(|n| n as u32),
        src: match e.src.as_str() {
            "hook" => Src::Hook,
            "screen" => Src::Screen,
            _ => Src::App,
        },
        running: e.running,
        ms: e.ms,
        ok: e.ok,
        detail,
    }
}

/// The engine's page of the newest or an older range of entries.
pub fn page(p: &am_engine::ActivityPage) -> ActivityPage {
    ActivityPage {
        entries: entries(&p.entries),
        has_older: p.has_older,
        partial: p.partial,
        on: p.on,
    }
}

/// The entry kinds the chips stand for; empty when every chip is on (the engine reads "all").
pub fn kinds_of(chips: &[Chip]) -> Vec<core::EntryKind> {
    if Chip::ALL.iter().all(|c| chips.contains(c)) {
        return vec![];
    }
    let mut k: Vec<core::EntryKind> = vec![];
    for c in chips {
        let add: &[core::EntryKind] = match c {
            Chip::Turns => &[core::EntryKind::Turn],
            Chip::Tools | Chip::Files => &[core::EntryKind::Tool],
            Chip::Messages => &[core::EntryKind::MsgOut, core::EntryKind::MsgIn],
            Chip::Queue => &[core::EntryKind::Delivery],
            Chip::Guardrails => &[core::EntryKind::Guard],
            Chip::Session => &[
                core::EntryKind::Session,
                core::EntryKind::Gap,
                core::EntryKind::Unknown,
            ],
        };
        for a in add {
            if !k.contains(a) {
                k.push(*a);
            }
        }
    }
    k
}

pub fn entries(v: &[core::Entry]) -> Vec<ActivityEntry> {
    v.iter().map(entry).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base(kind: core::EntryKind, detail: core::Detail) -> core::Entry {
        core::Entry {
            seq: 7,
            time: "2026-11-17T11:20:10.097Z".into(),
            kind,
            turn: Some(3),
            src: "hook".into(),
            running: false,
            ms: Some(1200),
            ok: Some(true),
            detail,
        }
    }

    #[test]
    fn a_tool_call_keeps_its_files_and_result() {
        let e = base(
            core::EntryKind::Tool,
            core::Detail::Tool {
                tool: "Edit".into(),
                input: "src/a.rs".into(),
                files: vec![core::FileChange {
                    path: "src/a.rs".into(),
                    op: "edit".into(),
                }],
                call_id: Some("toolu_1".into()),
                error: None,
                interrupt: false,
                cut: false,
            },
        );
        let v = entry(&e);
        assert_eq!(
            (v.seq, v.turn, v.ok, v.ms),
            (7, Some(3), Some(true), Some(1200))
        );
        assert_eq!(v.changed_files().len(), 1);
        assert_eq!(v.time.len(), 8, "HH:MM:SS");
    }

    #[test]
    fn a_message_takes_its_direction_from_the_entry_kind() {
        let d = core::Detail::Message {
            msg: Some("m1".into()),
            peer: Some("lead".into()),
            act: Some("done".into()),
            subject: Some("x".into()),
            work: Some("INV-1".into()),
            failed: Some("unknown recipient".into()),
        };
        assert!(matches!(
            entry(&base(core::EntryKind::MsgOut, d.clone())).detail,
            Detail::MsgOut { .. }
        ));
        assert!(entry(&base(core::EntryKind::MsgOut, d.clone())).is_failed());
        assert!(matches!(
            entry(&base(core::EntryKind::MsgIn, d)).detail,
            Detail::MsgIn { .. }
        ));
    }

    #[test]
    fn a_turn_and_a_failed_delivery_map_their_words() {
        let t = entry(&base(
            core::EntryKind::Turn,
            core::Detail::Turn {
                by: Some("queue".into()),
                item: Some("q-1".into()),
                source: Some("user".into()),
                mode: Some("now".into()),
                prompt: Some("hi".into()),
                end: Some("interrupted".into()),
                tools: 4,
                failed: 1,
                files: 2,
                tokens: Some(900),
            },
        ));
        match t.detail {
            Detail::Turn {
                by,
                source,
                steer,
                end,
                tools,
                ..
            } => {
                assert_eq!(by, TurnBy::Queue);
                assert_eq!(source, Some(Source::User));
                assert!(steer);
                assert_eq!(end, Some(TurnEnd::Interrupted));
                assert_eq!(tools, 4);
            }
            _ => panic!(),
        }
        let d = entry(&base(
            core::EntryKind::Delivery,
            core::Detail::Delivery {
                item: Some("q-2".into()),
                source: Some("agent".into()),
                item_kind: Some("messages".into()),
                mode: Some("idle".into()),
                proof: Some("screen".into()),
                outcome: Some("failed".into()),
                messages: vec!["request".into(), "note".into()],
                error: Some("stuck".into()),
            },
        ));
        assert!(d.is_failed());
        match d.detail {
            Detail::Delivery {
                kind_text, proof, ..
            } => {
                assert_eq!(kind_text, "2 messages (request + note)");
                assert_eq!(proof, Proof::Screen);
            }
            _ => panic!(),
        }
    }

    #[test]
    fn a_kind_this_version_does_not_know_becomes_a_plain_row() {
        let u = entry(&base(
            core::EntryKind::Unknown,
            core::Detail::Unknown {
                kind: "review-note".into(),
                fields: serde_json::Map::new(),
            },
        ));
        match u.detail {
            Detail::Unknown { raw } => assert!(raw.contains("review-note")),
            _ => panic!(),
        }
    }

    #[test]
    fn a_time_that_is_not_iso_is_cut_not_lost() {
        assert_eq!(clock("not a time at all"), "at all");
    }
}
