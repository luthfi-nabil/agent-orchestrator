//! The AI job strip, warning list, inert report view and rewrite diff (M27 F1, mockup
//! `design/ai-review-m27.html`; plan-m27.md 1.4, 1.5 and 1.10). Used by Workflow review, PRD review
//! and AI PRD generation. The strip shows one job's newest [`AiJobEvent`].

use iced::widget::{column, container, row, text};
use iced::{Alignment, Color, Element, Length, Padding};

use crate::ai_job::{AiJobEvent, AiJobKind, AiJobMsg, AiJobPhase};
use crate::app::{App, Message, Screen};
use crate::model::Provider;
use crate::theme::*;
use crate::ui::*;

/// What the strip's buttons do when the caller has to supply the action (it rebuilds the input).
#[derive(Default, Clone)]
pub struct StripActions {
    /// "Run again" on a failed, cancelled, timed out or interrupted job.
    pub again: Option<Message>,
    /// "Show it" on a refusal because the same kind of job already runs.
    pub show: Option<Message>,
    /// Two-step generation (writer, then reviewer): shows the steps.
    pub steps: bool,
    /// The slim form for the editor toolbar after Close.
    pub compact: bool,
}

/// "2:14" for a number of seconds.
pub fn fmt_elapsed(secs: i64) -> String {
    let s = secs.max(0);
    format!("{}:{:02}", s / 60, s % 60)
}

/// Seconds since `started_at` (RFC 3339), 0 when it is missing or malformed.
pub fn elapsed_secs(job: &AiJobEvent) -> i64 {
    job.started_at
        .as_deref()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|t| (chrono::Utc::now() - t.with_timezone(&chrono::Utc)).num_seconds())
        .unwrap_or(0)
}

fn what(kind: AiJobKind) -> &'static str {
    match kind {
        AiJobKind::WorkflowReview => "AI review",
        AiJobKind::PrdReview => "AI PRD review",
        AiJobKind::PrdWrite => "AI PRD writer",
        AiJobKind::PrdGenerateReview => "AI PRD reviewer",
    }
}

fn provider_name(id: &str) -> String {
    Provider::ALL
        .into_iter()
        .find(|p| p.id() == id)
        .map(|p| p.name().to_owned())
        .unwrap_or_else(|| id.to_owned())
}

/// Label, color and the text of a job's current phase.
struct Look {
    label: &'static str,
    color: Color,
    fill: Color,
    why: String,
    elapsed: bool,
}

fn look(t: &Tokens, job: &AiJobEvent) -> Look {
    let reason = job.reason.clone().unwrap_or_default();
    let temp = job.temp.clone().unwrap_or_default();
    let who = format!("{} · {}", provider_name(&job.provider), job.model);
    let none = Color::TRANSPARENT;
    match job.phase {
        AiJobPhase::Starting => Look {
            label: "Starting…",
            color: t.text_muted,
            fill: none,
            why: format!("Starting the AI agent ({temp}). A CLI start takes 10–40 s."),
            elapsed: true,
        },
        AiJobPhase::Running => Look {
            label: match job.step.as_deref() {
                Some("reviewing") => "Reviewing",
                Some("writing") => "Writing",
                _ => "Running",
            },
            color: t.accent,
            fill: t.accent_weak,
            why: format!("{} · {who} · temp {temp}", what(job.kind)),
            elapsed: true,
        },
        AiJobPhase::Waiting => Look {
            label: "Waiting",
            color: t.text_muted,
            fill: none,
            why: format!(
                "{} It starts by itself.",
                if reason.is_empty() {
                    "Waiting for a temp slot."
                } else {
                    reason.as_str()
                }
            ),
            elapsed: true,
        },
        AiJobPhase::Refused => Look {
            label: "Refused",
            color: t.warn,
            fill: t.state_paused_weak,
            why: reason,
            elapsed: false,
        },
        AiJobPhase::Failed => {
            let timed_out = reason.starts_with("Timed out");
            Look {
                label: if timed_out { "Timed out" } else { "Failed" },
                color: t.danger,
                fill: t.danger_weak,
                why: reason,
                elapsed: false,
            }
        }
        AiJobPhase::Cancelled => Look {
            label: "Cancelled",
            color: t.warn,
            fill: t.state_paused_weak,
            why: "Cancelled. The last report is kept.".into(),
            elapsed: false,
        },
        AiJobPhase::Interrupted => Look {
            label: "Interrupted",
            color: t.state_handoff,
            fill: t.state_handoff_weak,
            why: "The app closed while this ran. No AI agent is left running.".into(),
            elapsed: false,
        },
        AiJobPhase::Completed => Look {
            label: "Done",
            color: t.ok,
            fill: t.state_active_weak,
            why: format!("Report ready · {who}"),
            elapsed: false,
        },
    }
}

/// One job strip. `actions` carries what the caller owns (Run again, Show it).
pub fn strip<'a>(app: &'a App, job: &'a AiJobEvent, actions: StripActions) -> Element<'a, Message> {
    let t = app.t;
    let l = look(&t, job);
    let reason = job.reason.as_deref().unwrap_or("");
    let mut line = row![bold(l.label, TS_SM, l.color)]
        .spacing(SP_3)
        .align_y(Alignment::Center);
    if actions.steps && matches!(job.kind, AiJobKind::PrdWrite | AiJobKind::PrdGenerateReview) {
        let reviewing =
            job.step.as_deref() == Some("reviewing") || job.kind == AiJobKind::PrdGenerateReview;
        let (w, r): (Element<'a, Message>, Element<'a, Message>) = if reviewing {
            (
                label("✓ writing", TS_XS, t.ok).into(),
                bold("reviewing", TS_XS, t.accent).into(),
            )
        } else {
            (
                bold("writing", TS_XS, t.accent).into(),
                label("reviewing", TS_XS, t.text_muted).into(),
            )
        };
        line = line.push(row![w, label("→", TS_XS, t.text_faint), r].spacing(SP_1));
    }
    line = line.push(container(text(l.why).size(TS_SM).color(t.text)).width(Length::Fill));
    if l.elapsed {
        line = line.push(mono(fmt_elapsed(elapsed_secs(job)), TS_SM, t.text_muted));
    }
    let id = job.job.clone();
    match job.phase {
        AiJobPhase::Starting | AiJobPhase::Running | AiJobPhase::Waiting => {
            line = line.push(btn_sm(
                &t,
                "Cancel",
                Btn::Danger,
                Some(Message::AiJob(AiJobMsg::Cancel(id))),
            ));
        }
        AiJobPhase::Refused => {
            if reason.contains("Temps are switched off") {
                line = line.push(btn_sm(
                    &t,
                    "Open Guardrails",
                    Btn::Default,
                    Some(Message::Nav(Screen::Guardrails)),
                ));
            } else if reason.contains("already running") {
                if let Some(m) = actions.show.clone() {
                    line = line.push(btn_sm(&t, "Show it", Btn::Default, Some(m)));
                }
            }
        }
        AiJobPhase::Failed | AiJobPhase::Cancelled | AiJobPhase::Interrupted => {
            if reason.contains("ended without a valid report") {
                line = line.push(btn_sm(
                    &t,
                    "Open log folder",
                    Btn::Default,
                    Some(Message::AiJob(AiJobMsg::OpenLog(id))),
                ));
            }
            if let Some(m) = actions.again.clone() {
                line = line.push(btn_sm(&t, "Run again", Btn::Default, Some(m)));
            }
        }
        AiJobPhase::Completed => {}
    }
    let (color, fill) = (l.color, l.fill);
    let dashed = job.phase == AiJobPhase::Waiting;
    let pad = if actions.compact {
        Padding::from([SP_1, SP_3])
    } else {
        Padding::from([SP_2, SP_3])
    };
    container(line)
        .padding(pad)
        .width(Length::Fill)
        .style(move |_| {
            let mut s = boxed(fill, color, R_MD);
            if dashed {
                s.border.color = color;
            }
            s
        })
        .into()
}

/// The files that changed while the job ran (plan 1.5): one line each, warning color.
pub fn warnings<'a>(t: &Tokens, lines: &'a [String]) -> Element<'a, Message> {
    let mut col = column![].spacing(SP_2);
    for w in lines {
        col = col.push(callout(
            t,
            CalloutKind::Warn,
            "!",
            text(w.as_str()).size(TS_SM).color(t.text),
        ));
    }
    col.into()
}

/// Review output is untrusted: Markdown parsed, only inert text drawn.
pub fn report<'a>(t: &Tokens, markdown: &str) -> Element<'a, Message> {
    crate::screens::workflow::inert_review_report(t, markdown)
}

/// Side by side diff of the current text and a suggested rewrite.
pub fn rewrite_diff<'a>(t: &Tokens, current: &str, proposal: &str) -> Element<'a, Message> {
    crate::screens::workflow::side_by_side(
        t,
        &crate::workflow::doc_diff_hunks(current, proposal, 3),
    )
}

/// Marks a report as stale (the reviewed file changed while the job ran): Apply must be disabled.
pub fn stale_note<'a>(t: &Tokens) -> Element<'a, Message> {
    callout(
        t,
        CalloutKind::Warn,
        "!",
        text("The reviewed file changed while the review ran. The report is shown for reading; Apply rewrite is off.")
            .size(TS_SM)
            .color(t.text),
    )
}
