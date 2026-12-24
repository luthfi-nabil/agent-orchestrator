//! The Chat screen (plan-m7 M7-F02 to F04; mockups `design/chat.html`, `chat-states.html`, CSS
//! `m7.css`): two boxes (You, Done reports), the thread pane, the composer in chat mode with its
//! address chips, the whole-floor dialog. State is `chat::ChatFloor`; actions are
//! `app/update/chat.rs`.

use iced::keyboard::{key::Named, Key};
use iced::widget::text_editor::{self, Binding};
use iced::widget::{
    button, column, container, mouse_area, pick_list, row, scrollable, stack, text_editor as te,
    tooltip, Space,
};
use iced::{Alignment, Color, Element, Length, Padding};

use crate::app::{App, Message};
use crate::chat::*;
use crate::composer::{size_text, ComposerMsg, Draft, NoticeKind, CHAT_KEY, LIM_COUNT, LIM_MSG};
use crate::model::*;
use crate::theme::*;
use crate::ui::*;

/// Width where both boxes fit side by side (mockup `--w-boxes-two`).
const W_BOXES_TWO: f32 = 890.0;
const W_THREAD: f32 = 420.0;
/// Lines of a post shown before "more" (mockup: 12, 6 in Done reports).
const CUT_YOU: usize = 12;
const CUT_REP: usize = 6;

fn m(c: ChatMsg) -> Message {
    Message::Chat(c)
}

fn cmp(key: &str, c: ComposerMsg) -> Message {
    Message::Chat(ChatMsg::Compose(key.to_string(), c))
}

/// Id of the scrollable of a box (`None`: the thread pane), for the jump to the end.
pub fn scroll_id(b: Option<ChatBox>) -> iced::widget::Id {
    iced::widget::Id::new(match b {
        Some(ChatBox::You) => "chat-you",
        Some(ChatBox::Reports) => "chat-reports",
        None => "chat-thread",
    })
}

fn tag_colors(t: &Tokens, tag: Tag) -> Option<(&'static str, Color)> {
    match tag {
        Tag::Post => None,
        Tag::Report => Some(("report", t.act[1])),
        Tag::Question => Some(("question", t.act[3])),
        Tag::Done => Some(("done", t.act[4])),
    }
}

fn initials(name: &str) -> String {
    let parts: Vec<&str> = name
        .split(['-', '_', ' '])
        .filter(|s| !s.is_empty())
        .collect();
    let s: String = if parts.len() >= 2 {
        parts
            .iter()
            .take(2)
            .filter_map(|p| p.chars().next())
            .collect()
    } else {
        name.chars().take(2).collect()
    };
    s.to_uppercase()
}

pub fn view(app: &App) -> Element<'_, Message> {
    let t = app.t;
    let Some(fid) = app.active_floor_id() else {
        return container(label("Starting…", TS_MD, t.text_faint))
            .center(Length::Fill)
            .into();
    };
    let cf = app.chat_ui.get(fid).unwrap_or(&app.chat_ui.empty);
    let thread_open = cf.thread.is_some();
    let avail = app.window_w - W_SIDEBAR - if thread_open { W_THREAD } else { 0.0 };
    let one = avail < W_BOXES_TWO;
    let full_thread = thread_open && avail < 380.0;
    let shown = cf.one.unwrap_or(ChatBox::You);

    // ---- page head
    let floor_name = app
        .floor
        .as_ref()
        .map(|f| f.folder_name.clone())
        .unwrap_or_default();
    let mut head = row![
        container(page_title(&t, "Chat")),
        label(
            format!(
                "You and the agents of {floor_name}. Agent-to-agent messages are not shown here."
            ),
            TS_SM,
            t.text_faint
        ),
        grow(),
    ]
    .spacing(SP_3)
    .align_y(Alignment::Center);
    if one && !full_thread {
        let (y, r) = cf.unread;
        head = head.push(segmented(
            &t,
            vec![
                (
                    if y > 0 {
                        format!("You {y}")
                    } else {
                        "You".into()
                    },
                    ChatBox::You,
                ),
                (
                    if r > 0 {
                        format!("Done reports {r}")
                    } else {
                        "Done reports".into()
                    },
                    ChatBox::Reports,
                ),
            ],
            shown,
            |b| m(ChatMsg::Switch(b)),
        ));
    }
    let head = container(head)
        .padding(Padding::from([SP_3, SP_4]))
        .width(Length::Fill);

    // ---- boxes
    let boxes: Element<Message> = if one {
        box_view(app, cf, shown)
    } else {
        row![
            container(box_view(app, cf, ChatBox::You)).width(Length::FillPortion(3)),
            container(vline(&t)).width(Length::Fixed(1.0)),
            container(box_view(app, cf, ChatBox::Reports)).width(Length::FillPortion(2)),
        ]
        .into()
    };
    let main: Element<Message> = if full_thread {
        thread_pane(app, cf, true)
    } else if thread_open {
        row![
            container(boxes).width(Length::Fill),
            vline(&t),
            thread_pane(app, cf, false)
        ]
        .into()
    } else {
        boxes
    };
    let page = column![head, hline(&t), container(main).height(Length::Fill)].height(Length::Fill);

    // ---- whole-floor confirmation (R7.3)
    if let Some(p) = &cf.confirm {
        let dialog = confirm_dialog(app, p);
        return stack![page, dialog].into();
    }
    page.into()
}

fn vline<'a>(t: &Tokens) -> Element<'a, Message> {
    let c = t.border;
    container(Space::new())
        .width(Length::Fixed(1.0))
        .height(Length::Fill)
        .style(move |_| fill(c))
        .into()
}

fn confirm_dialog<'a>(app: &'a App, p: &'a PendingPost) -> Element<'a, Message> {
    let t = app.t;
    let body = column![
        bold("Post to the whole floor?", TS_LG, t.text),
        label(
            format!(
                "{} agents are woken and each one uses tokens to read it. Archived agents are skipped.",
                p.count
            ),
            TS_MD,
            t.text_muted
        ),
        row![
            btn(&t, "Cancel", Btn::Default, Some(m(ChatMsg::ConfirmFloor(false)))),
            Space::new().width(Length::Fill),
            btn(&t, "Post to all", Btn::Primary, Some(m(ChatMsg::ConfirmFloor(true)))),
        ]
        .spacing(SP_2),
        row![
            switch(&t, p.never, |on| m(ChatMsg::NeverAsk(on))),
            label("Do not ask again (setting: confirm a post to the whole floor)", TS_SM, t.text_muted),
        ]
        .spacing(SP_2)
        .align_y(Alignment::Center),
    ]
    .spacing(SP_3);
    let panel = container(body)
        .padding(SP_4)
        .width(Length::Fixed(W_DIALOG - 100.0))
        .style(move |_| boxed(t.bg_surface, t.border_strong, R_LG));
    let scrim = t.scrim;
    container(panel)
        .center(Length::Fill)
        .style(move |_| fill(scrim))
        .into()
}

// ------------------------------------------------------------------ one box

fn box_view<'a>(app: &'a App, cf: &'a ChatFloor, b: ChatBox) -> Element<'a, Message> {
    let t = app.t;
    let i = ChatFloor::idx(b);
    let n_unread = if b == ChatBox::You {
        cf.unread.0
    } else {
        cf.unread.1
    };
    let mut head = row![bold(
        if b == ChatBox::You {
            "You"
        } else {
            "Done reports"
        },
        TS_MD,
        t.text
    )]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    if n_unread > 0 {
        let (fg, bg) = if b == ChatBox::You {
            (t.accent, t.accent_weak)
        } else {
            (t.text_muted, t.bg_raised)
        };
        head = head.push(crate::screens::tabs::pill(
            format!("{n_unread} new"),
            fg,
            bg,
        ));
    }
    head = head.push(grow());
    let any = |first: &str,
               opts: Vec<String>,
               cur: &str,
               f: fn(String) -> ChatMsg|
     -> Element<'a, Message> {
        let mut all = vec![first.to_string()];
        all.extend(opts);
        let sel = if cur.is_empty() {
            first.to_string()
        } else {
            cur.to_string()
        };
        let first = first.to_string();
        pick_list(all, Some(sel), move |v: String| {
            m(f(if v == first { String::new() } else { v }))
        })
        .text_size(TS_SM)
        .padding(Padding::from([3.0, SP_2]))
        .width(Length::Fixed(140.0))
        .style(move |_, s| pick_style(&t, s))
        .menu_style(move |_| menu_style(&t))
        .into()
    };
    if b == ChatBox::You {
        let open = cf.open_questions();
        let items = TagFilter::ALL
            .iter()
            .map(|f| {
                let w = if *f == TagFilter::Open && open > 0 {
                    format!("{} {open}", f.word())
                } else {
                    f.word().to_string()
                };
                (w, *f)
            })
            .collect();
        head = head.push(segmented(&t, items, cf.tag, |f| m(ChatMsg::Filter(f))));
        head = head.push(any(
            "All agents",
            cf.agent_options(),
            &cf.agent,
            ChatMsg::Agent,
        ));
    } else {
        head = head.push(any(
            "All agents",
            cf.report_agents(),
            &cf.r_agent,
            ChatMsg::RAgent,
        ));
        head = head.push(any(
            "All cards",
            cf.report_works(),
            &cf.r_work,
            ChatMsg::RWork,
        ));
    }
    let head = container(head.wrap())
        .padding(Padding::from([SP_2, SP_4]))
        .width(Length::Fill)
        .style(move |_| fill(t.bg_surface));

    let list = list_view(app, cf, b);
    let pill: Option<Element<Message>> = (cf.pill[i] > 0).then(|| {
        container(
            button(bold(
                format!("{} new ↓", cf.pill[i]),
                TS_SM,
                t.text_on_accent,
            ))
            .padding(Padding::from([4.0, SP_3]))
            .style(move |_, _| button::Style {
                background: Some(iced::Background::Color(t.accent)),
                border: iced::Border {
                    color: t.accent,
                    width: 1.0,
                    radius: iced::border::radius(R_PILL),
                },
                ..Default::default()
            })
            .on_press(m(ChatMsg::Pill(b))),
        )
        .center_x(Length::Fill)
        .align_y(iced::alignment::Vertical::Bottom)
        .padding(SP_3)
        .height(Length::Fill)
        .into()
    });
    let body: Element<Message> = match pill {
        Some(p) => stack![list, p].into(),
        None => list,
    };

    let mut col =
        column![head, hline(&t), container(body).height(Length::Fill)].height(Length::Fill);
    if let Some(n) = &cf.notice {
        if b == ChatBox::You {
            col = col.push(
                container(
                    row![
                        label(n.clone(), TS_SM, t.danger),
                        grow(),
                        btn_sm(&t, "Dismiss", Btn::Ghost, Some(m(ChatMsg::DismissNotice)))
                    ]
                    .align_y(Alignment::Center),
                )
                .padding(Padding::from([SP_1, SP_4])),
            );
        }
    }
    if b == ChatBox::You {
        col = col.push(composer(app, CHAT_KEY, false));
    } else {
        col = col.push(
            container(label(
                "Every done report, whoever it was sent to · read-only · Reply opens a thread",
                TS_XS,
                t.text_faint,
            ))
            .padding(Padding::from([SP_2, SP_4]))
            .width(Length::Fill)
            .style(move |_| fill(t.bg_surface)),
        );
    }
    col.into()
}

fn empty_box<'a>(t: &Tokens, b: ChatBox, filtered: bool) -> Element<'a, Message> {
    let t = *t;
    if filtered {
        return container(
            column![
                bold("Nothing matches the filter", TS_MD, t.text),
                btn_sm(&t, "Show all", Btn::Default, Some(m(ChatMsg::ClearFilters))),
            ]
            .spacing(SP_2)
            .align_x(Alignment::Center),
        )
        .center(Length::Fill)
        .into();
    }
    let (g, h, s) = if b == ChatBox::You {
        (
            "✉",
            "No posts yet",
            "Write below to give the orchestrator a task, or pick agents with ＋ Agent.\nAgents answer here, and their questions also show on Ask me.",
        )
    } else {
        (
            "✓",
            "No done reports yet",
            "When an agent or a temp finishes a piece of work, its report lands here,\nwhoever it was sent to.",
        )
    };
    container(
        column![
            label(g, 28.0, t.text_faint),
            bold(h, TS_MD, t.text),
            label(s, TS_SM, t.text_muted)
        ]
        .spacing(SP_2)
        .align_x(Alignment::Center),
    )
    .center(Length::Fill)
    .into()
}

fn divider<'a>(t: &Tokens, s: String, accent: bool) -> Element<'a, Message> {
    let c = if accent { t.accent } else { t.text_faint };
    let line = if accent { t.accent } else { t.border };
    let rule = move || {
        container(Space::new())
            .width(Length::Fill)
            .height(Length::Fixed(1.0))
            .style(move |_| fill(line))
    };
    container(
        row![rule(), label(s.to_uppercase(), TS_XS, c), rule()]
            .spacing(SP_2)
            .align_y(Alignment::Center),
    )
    .padding(Padding::from([SP_2, SP_4]))
    .into()
}

fn list_view<'a>(app: &'a App, cf: &'a ChatFloor, b: ChatBox) -> Element<'a, Message> {
    let t = app.t;
    let i = ChatFloor::idx(b);
    let rows = cf.visible(b);
    if !cf.loaded {
        return container(label("Loading the chat…", TS_SM, t.text_faint))
            .center(Length::Fill)
            .into();
    }
    if rows.is_empty() {
        return empty_box(&t, b, cf.filtered(b) && !cf.rows(b).is_empty());
    }
    let mut col = column![].width(Length::Fill);
    if !cf.filtered(b) {
        if cf.loading[i] {
            col = col.push(
                container(label("loading older posts…", TS_SM, t.text_faint))
                    .padding(SP_3)
                    .center_x(Length::Fill),
            );
        } else if cf.older[i] {
            col = col.push(
                container(
                    row![
                        btn_sm(
                            &t,
                            format!("Load {PAGE} older posts"),
                            Btn::Default,
                            Some(m(ChatMsg::Older(b)))
                        ),
                        label(
                            format!("showing the newest {}", cf.rows(b).len()),
                            TS_XS,
                            t.text_faint
                        ),
                    ]
                    .spacing(SP_2)
                    .align_y(Alignment::Center),
                )
                .padding(SP_3)
                .center_x(Length::Fill),
            );
        } else {
            col = col.push(
                container(label("Beginning of the chat", TS_SM, t.text_faint))
                    .padding(SP_3)
                    .center_x(Length::Fill),
            );
        }
    }
    let mut day: Option<&str> = None;
    let mut marked = false;
    for p in rows {
        if !marked && p.unread {
            col = col.push(divider(&t, "new".into(), true));
            marked = true;
        }
        if day != Some(p.day.as_str()) {
            col = col.push(divider(&t, p.day.clone(), false));
            day = Some(p.day.as_str());
        }
        col = col.push(post_row(app, cf, p, Some(b), false));
    }
    scrollable(col)
        .id(scroll_id(Some(b)))
        .anchor_bottom()
        .on_scroll(move |v| m(ChatMsg::Scrolled(b, v.absolute_offset_reversed().y < 24.0)))
        .height(Length::Fill)
        .width(Length::Fill)
        .into()
}

// ------------------------------------------------------------------ one post

/// The answer to a question, from the post, the card or the thread.
fn answer_of(app: &App, cf: &ChatFloor, p: &PostRow) -> Option<(String, String)> {
    if let Some(a) = &p.answer {
        return Some((a.text.clone(), a.via.clone()));
    }
    if let (Some(r), Some(f)) = (&p.ask, app.floor.as_ref()) {
        if let Some(a) = f
            .board
            .asks
            .iter()
            .find(|a| a.card == r.card && a.index == r.index)
        {
            if let Some(text) = a.answer.clone().filter(|s| !s.trim().is_empty()) {
                let via = a
                    .delivery
                    .as_ref()
                    .map_or("saved on the card".to_string(), |d| d.label());
                return Some((text, via));
            }
        }
    }
    cf.thread_rows
        .iter()
        .find(|r| r.thread.as_deref() == Some(p.id.as_str()) && r.from_user())
        .map(|r| (r.body.clone(), "sent to the agent".to_string()))
}

fn attachment_chip<'a>(t: &Tokens, a: &'a AttRow, post: &str) -> Element<'a, Message> {
    let t = *t;
    let kind = match a.kind {
        AttKind::Image => "IMG",
        AttKind::File => "FILE",
        AttKind::Folder => "DIR",
        AttKind::Audio => "WAV",
    };
    let expired = a.expired;
    let kd = container(label(kind, 8.0, t.text_muted))
        .width(Length::Fixed(26.0))
        .height(Length::Fixed(20.0))
        .center(Length::Fixed(26.0))
        .style(move |_| boxed(t.bg_sunken, t.border_strong, 3.0));
    let mut r = row![
        kd,
        label(
            ellipsize(&a.name, 32),
            TS_SM,
            if expired { t.text_faint } else { t.text }
        ),
        label(
            if expired {
                "expired".to_string()
            } else {
                size_text(a.size)
            },
            TS_XS,
            t.text_faint
        ),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    if !expired {
        r = r.push(btn_sm(
            &t,
            "Open",
            Btn::Ghost,
            Some(m(ChatMsg::OpenAtt(a.path.clone()))),
        ));
        r = r.push(btn_sm(
            &t,
            "Show in folder",
            Btn::Ghost,
            Some(m(ChatMsg::ShowAtt(a.path.clone()))),
        ));
    }
    let _ = post;
    container(r)
        .padding(Padding::from([0.0, 6.0]))
        .height(Length::Fixed(28.0))
        .center_y(Length::Fixed(28.0))
        .style(move |_| boxed(t.bg_surface, t.border_strong, R_MD))
        .into()
}

fn recipient_chip<'a>(t: &Tokens, d: &'a DeliveryRow) -> Element<'a, Message> {
    let t = *t;
    let bad = matches!(d.state, DeliveryState::Failed);
    let (c, word) = match d.state {
        DeliveryState::Delivered => (t.ok, "delivered".to_string()),
        DeliveryState::Queued => (t.warn, "queued".to_string()),
        DeliveryState::Cancelled => (t.text_faint, "cancelled".to_string()),
        DeliveryState::Failed => (
            t.danger,
            format!(
                "failed{}",
                d.reason
                    .as_ref()
                    .map_or(String::new(), |r| format!(": {}", ellipsize(r, 40)))
            ),
        ),
    };
    container(
        row![
            label(d.name.clone(), TS_XS, t.text),
            label("●", 8.0, c),
            label(word, TS_XS, c)
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([2.0, SP_2]))
    .style(move |_| {
        if bad {
            boxed(t.danger_weak, t.danger, R_PILL)
        } else {
            boxed(t.bg_raised, t.border_strong, R_PILL)
        }
    })
    .into()
}

/// One post. `list` is the box it is drawn in (`None` in the thread pane); `reply` is a reply row.
pub fn post_row<'a>(
    app: &'a App,
    cf: &'a ChatFloor,
    p: &'a PostRow,
    list: Option<ChatBox>,
    reply: bool,
) -> Element<'a, Message> {
    let t = app.t;
    let selected = cf.thread.as_deref() == Some(p.id.as_str());
    let open_q = p.is_open_question();
    // ---- avatar
    let (ini, acc) = if p.from_user() {
        ("YOU".to_string(), Some(t.accent))
    } else if p.from == "app" {
        ("APP".to_string(), None)
    } else {
        (initials(&p.from_name), None)
    };
    let av: Element<Message> = if p.gone {
        container(avatar_text(&t, &ini, None, 32.0)).into()
    } else {
        avatar_text(&t, &ini, acc, 32.0)
    };

    // ---- header
    let name_c = if p.gone { t.text_faint } else { t.text };
    let mut hd = row![bold(
        if p.from_user() {
            "You".to_string()
        } else {
            p.from_name.clone()
        },
        TS_MD,
        name_c
    )]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    if p.gone {
        hd = hd.push(label("removed", TS_XS, t.text_faint));
    }
    hd = hd.push(label(p.time.clone(), TS_XS, t.text_faint));
    if p.unread {
        hd = hd.push(label("●", 9.0, t.accent));
    }
    if let Some((w, c)) = tag_colors(&t, p.tag) {
        hd = hd.push(tag(w, c));
    }
    if let Some(w) = &p.work {
        hd = hd.push(
            button(mono(w.clone(), TS_XS, t.accent))
                .padding(0)
                .style(|_, _| button::Style::default())
                .on_press(m(ChatMsg::Card(w.clone()))),
        );
    }
    if let Some(pid) = &p.prd_id {
        let status = app
            .floor
            .as_ref()
            .and_then(|f| f.prds.find(pid))
            .map(|s| s.status);
        hd = hd.push(
            button(super::prd::prd_key_chip(&t, pid, status))
                .padding(0)
                .style(|_, _| button::Style::default())
                .on_press(Message::Prd(crate::prd::PrdMsg::Open(pid.clone()))),
        );
    }
    if !p.subject.is_empty() {
        hd = hd.push(bold(p.subject.clone(), TS_SM, t.text));
    }
    let mut col = column![hd.wrap()].spacing(6).width(Length::Fill);

    // ---- body, cut to a few lines
    let cut = if list == Some(ChatBox::Reports) {
        CUT_REP
    } else {
        CUT_YOU
    };
    let lines = p.body.lines().count();
    let long = list.is_some() && lines > cut && !cf.expanded.contains(&p.id);
    if long {
        let short: String = p.body.lines().take(cut).collect::<Vec<_>>().join("\n");
        col = col.push(super::md::view(&t, &short));
        col = col.push(btn_sm(
            &t,
            format!("Show more ({} more lines)", lines - cut),
            Btn::Ghost,
            Some(m(ChatMsg::More(p.id.clone()))),
        ));
    } else {
        col = col.push(super::md::view(&t, &p.body));
    }

    // ---- attachments
    if !p.attachments.is_empty() {
        let mut r = row![].spacing(6).align_y(Alignment::Center);
        for a in &p.attachments {
            r = r.push(attachment_chip(&t, a, &p.id));
        }
        col = col.push(r.wrap());
    }

    // ---- recipients of a user post, with delivery state
    if p.from_user() && !p.deliveries.is_empty() {
        let mut r = row![label("to", TS_XS, t.text_faint)]
            .spacing(6)
            .align_y(Alignment::Center);
        if p.to.iter().any(|x| x == "all") {
            r = r.push(tag("whole floor", t.warn));
        }
        for d in &p.deliveries {
            r = r.push(recipient_chip(&t, d));
        }
        col = col.push(r.wrap());
    }

    // ---- question parts
    if let Some(a) = &p.ask {
        if open_q && !a.options.is_empty() {
            let picked = cf.picked.get(&p.id);
            let mut opts = row![].spacing(6).align_y(Alignment::Center);
            for (i, (name, detail)) in a.options.iter().enumerate() {
                let on = picked.is_some_and(|s| s.contains(&i));
                let rec = a.recommended == Some(i);
                let mut inner = row![label(name.clone(), TS_SM, t.text)]
                    .spacing(6)
                    .align_y(Alignment::Center);
                if rec {
                    inner = inner.push(label("suggested", TS_XS, t.accent));
                }
                let (bg, edge) = if on {
                    (t.accent_weak, t.accent)
                } else {
                    (t.bg_raised, if rec { t.accent } else { t.border_strong })
                };
                let b = button(inner)
                    .padding(Padding::from([4.0, SP_3]))
                    .style(move |_, _| button::Style {
                        background: Some(iced::Background::Color(bg)),
                        border: iced::Border {
                            color: edge,
                            width: 1.0,
                            radius: iced::border::radius(R_MD),
                        },
                        text_color: t.text,
                        ..Default::default()
                    })
                    .on_press(m(ChatMsg::Option(p.id.clone(), i)));
                let el: Element<Message> = match detail {
                    Some(d) => tooltip(b, label(d.clone(), TS_XS, t.text), tooltip::Position::Top)
                        .style(move |_| boxed(t.bg_raised, t.border_strong, R_SM))
                        .padding(SP_1)
                        .into(),
                    None => b.into(),
                };
                opts = opts.push(el);
            }
            if a.multi {
                let any = picked.is_some_and(|s| !s.is_empty());
                opts = opts.push(btn_sm(
                    &t,
                    "Send choices",
                    Btn::Primary,
                    any.then(|| m(ChatMsg::OptionsSend(p.id.clone()))),
                ));
            }
            col = col.push(opts.wrap());
        }
    }
    match p.q {
        QState::Answered => {
            if let Some((text, via)) = answer_of(app, cf, p) {
                let (bg, line) = (t.bg_raised, t.border);
                col = col.push(
                    container(
                        column![
                            row![
                                bold("Your answer", TS_XS, t.text_muted),
                                label(via, TS_XS, t.text_faint)
                            ]
                            .spacing(SP_2),
                            label(ellipsize(&text, 400), TS_SM, t.text),
                        ]
                        .spacing(2),
                    )
                    .padding(Padding::from([SP_2, SP_3]))
                    .width(Length::Fill)
                    .style(move |_| boxed(bg, line, R_MD)),
                );
            } else {
                col = col.push(label("answered", TS_SM, t.text_faint));
            }
        }
        QState::Dismissed => {
            col = col.push(label(
                p.closed_note.clone().unwrap_or_else(|| "dismissed".into()),
                TS_SM,
                t.text_faint,
            ));
        }
        _ => {}
    }

    // ---- foot: replies, reply / answer, dismiss
    if !reply && list.is_some() {
        let mut foot = row![].spacing(SP_3).align_y(Alignment::Center);
        if p.replies > 0 {
            foot = foot.push(label(
                format!(
                    "{} {}",
                    p.replies,
                    if p.replies == 1 { "reply" } else { "replies" }
                ),
                TS_XS,
                t.text_muted,
            ));
        }
        let word = if open_q { "Answer" } else { "Reply" };
        foot = foot.push(btn_sm(
            &t,
            word,
            if open_q { Btn::Primary } else { Btn::Ghost },
            Some(m(ChatMsg::OpenThread(p.id.clone(), true))),
        ));
        if open_q && p.ask.is_none() {
            foot = foot.push(btn_sm(
                &t,
                "Dismiss",
                Btn::Ghost,
                Some(m(ChatMsg::Dismiss(p.id.clone()))),
            ));
        }
        col = col.push(foot);
    } else if list.is_none() && open_q && p.ask.is_none() && !reply {
        col = col.push(btn_sm(
            &t,
            "Dismiss",
            Btn::Ghost,
            Some(m(ChatMsg::Dismiss(p.id.clone()))),
        ));
    }

    let bar_c = if open_q {
        t.warn
    } else if selected {
        t.accent
    } else {
        Color::TRANSPARENT
    };
    let bg = if selected {
        t.bg_selected
    } else {
        Color::TRANSPARENT
    };
    let line = t.border;
    let inner = row![
        container(Space::new())
            .width(Length::Fixed(3.0))
            .height(Length::Fill)
            .style(move |_| fill(bar_c)),
        container(row![av, col].spacing(SP_3).width(Length::Fill))
            .padding(Padding::from([SP_3, SP_4]))
            .width(Length::Fill),
    ]
    .height(Length::Shrink);
    let boxed_row = container(inner)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(iced::Background::Color(bg)),
            border: iced::Border {
                color: line,
                width: 0.0,
                radius: iced::border::radius(0.0),
            },
            ..Default::default()
        });
    let rowc: Element<Message> = column![boxed_row, hline(&t)].into();
    if list.is_some() {
        mouse_area(rowc)
            .on_press(m(ChatMsg::OpenThread(p.id.clone(), false)))
            .into()
    } else {
        rowc
    }
}

// ------------------------------------------------------------------ thread pane

fn thread_pane<'a>(app: &'a App, cf: &'a ChatFloor, full: bool) -> Element<'a, Message> {
    let t = app.t;
    let Some(id) = cf.thread.clone() else {
        return Space::new().into();
    };
    let first = cf.thread_rows.first().or_else(|| cf.find(&id));
    let mut head = row![bold("Thread", TS_MD, t.text)]
        .spacing(SP_2)
        .align_y(Alignment::Center);
    if let Some(f) = first {
        if let Some(w) = &f.work {
            head = head.push(
                button(mono(w.clone(), TS_XS, t.accent))
                    .padding(0)
                    .style(|_, _| button::Style::default())
                    .on_press(m(ChatMsg::Card(w.clone()))),
            );
        }
        head = head.push(label(
            format!(
                "started by {} · {}",
                if f.from_user() {
                    "you".to_string()
                } else {
                    f.from_name.clone()
                },
                f.time
            ),
            TS_SM,
            t.text_faint,
        ));
    }
    head = head
        .push(grow())
        .push(btn_sm(&t, "✕", Btn::Ghost, Some(m(ChatMsg::CloseThread))));
    let head = container(head)
        .padding(Padding::from([SP_2, SP_3]))
        .width(Length::Fill)
        .style(move |_| fill(t.bg_surface));

    let mut list = column![].width(Length::Fill);
    if let Some(f) = first {
        list = list.push(post_row(app, cf, f, None, false));
    }
    let replies: Vec<&PostRow> = cf.thread_rows.iter().skip(1).collect();
    if replies.is_empty() {
        list = list.push(
            container(label("No replies yet.", TS_SM, t.text_faint))
                .padding(SP_3)
                .center_x(Length::Fill),
        );
    } else {
        list = list.push(divider(
            &t,
            format!(
                "{} {}",
                replies.len(),
                if replies.len() == 1 {
                    "reply"
                } else {
                    "replies"
                }
            ),
            false,
        ));
        for r in replies {
            list = list.push(post_row(app, cf, r, None, true));
        }
    }
    let body = scrollable(list)
        .id(scroll_id(None))
        .anchor_bottom()
        .on_scroll(|_| m(ChatMsg::ThreadScrolled))
        .height(Length::Fill)
        .width(Length::Fill);
    let key = format!("thread:{id}");
    let pane = column![head, hline(&t), body, composer(app, &key, true)].height(Length::Fill);
    container(pane)
        .width(if full {
            Length::Fill
        } else {
            Length::Fixed(W_THREAD)
        })
        .height(Length::Fill)
        .into()
}

// ------------------------------------------------------------------ composer in chat mode

fn composer<'a>(app: &'a App, key: &str, thread: bool) -> Element<'a, Message> {
    let t = app.t;
    let draft: &Draft = app
        .composer
        .drafts
        .get(&(app.tab_key(), key.to_string()))
        .unwrap_or(&app.composer.empty);
    let sending = draft.sending.is_some();
    let key_s = key.to_string();
    let whole = draft.to == ["all"];
    let agents: Vec<&AgentInfo> = app
        .floor
        .as_ref()
        .map(|f| f.agents.iter().filter(|a| !a.is_archived()).collect())
        .unwrap_or_default();

    // ---- address row
    let mut addr = row![label("To", TS_SM, t.text_faint)]
        .spacing(6)
        .align_y(Alignment::Center);
    if draft.to.is_empty() {
        addr = addr.push(
            container(label(
                if thread {
                    "the author of the post"
                } else {
                    "the orchestrator"
                },
                TS_SM,
                t.text_muted,
            ))
            .padding(Padding::from([2.0, SP_2]))
            .style(move |_| boxed(Color::TRANSPARENT, t.border_strong, R_PILL)),
        );
    } else if whole {
        addr = addr.push(
            row![
                label(
                    format!("Whole floor ({} agents)", agents.len()),
                    TS_SM,
                    t.text
                ),
                button(label("✕", 10.0, t.text_faint))
                    .padding(Padding::from([0.0, 4.0]))
                    .style(move |_, s| button_style(&t, Btn::Ghost, s))
                    .on_press(cmp(&key_s, ComposerMsg::ToggleTo("all".into()))),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        );
    } else {
        for who in &draft.to {
            let name = agents
                .iter()
                .find(|a| &a.id == who)
                .map_or(who.clone(), |a| a.name.clone());
            addr = addr.push(
                container(
                    row![
                        label(name, TS_SM, t.text),
                        button(label("✕", 10.0, t.text_faint))
                            .padding(Padding::from([0.0, 4.0]))
                            .style(move |_, s| button_style(&t, Btn::Ghost, s))
                            .on_press(cmp(&key_s, ComposerMsg::ToggleTo(who.clone()))),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                )
                .padding(Padding {
                    top: 0.0,
                    right: 3.0,
                    bottom: 0.0,
                    left: SP_2,
                })
                .style(move |_| boxed(t.accent_weak, t.accent, R_PILL)),
            );
        }
    }
    addr = addr.push(btn_sm(
        &t,
        "＋ Agent",
        Btn::Ghost,
        Some(cmp(&key_s, ComposerMsg::Picker(!draft.picker))),
    ));

    let mut col = column![].spacing(6);
    let mut prd_blocks_send = false;
    let mut prd_why: Option<&'static str> = None;
    let mut active_prd_id: Option<String> = None;
    if !thread {
        let fid = app.active_floor_id().unwrap_or(0);
        let prds = app
            .floor_snapshot_by_id(fid)
            .map(|f| &f.prds)
            .unwrap_or(&app.composer.empty_prds);
        let k_mode = key_s.clone();
        let k_pick = key_s.clone();
        let k_open = key_s.clone();
        let k_create = key_s.clone();
        let (strip, blocks, why, pid) = super::composer::prd_context_strip(
            &t,
            prds,
            "chat",
            sending,
            move |cm| cmp(&k_mode, ComposerMsg::SetPrdMode(cm)),
            move |id| cmp(&k_pick, ComposerMsg::PickPrd(id)),
            move |opt| cmp(&k_open, ComposerMsg::OpenPrd(opt)),
            cmp(&k_create, ComposerMsg::CreatePrd),
        );
        prd_blocks_send = blocks;
        prd_why = why;
        active_prd_id = pid;
        col = col.push(strip).push(hline(&t));
    }
    // ---- picker (above the address row)
    if draft.picker {
        let mut pk = column![].spacing(2);
        let row_for = |on: bool, title: String, sub: String, who: String| -> Element<'a, Message> {
            button(
                row![
                    label(
                        if on { "☑" } else { "☐" },
                        TS_MD,
                        if on { t.accent } else { t.text_faint }
                    ),
                    label(title, TS_SM, t.text),
                    label(sub, TS_XS, t.text_faint),
                ]
                .spacing(SP_2)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding(Padding::from([4.0, SP_2]))
            .style(move |_, s| {
                let mut st = button_style(&t, if on { Btn::Selected } else { Btn::Ghost }, s);
                st.border.width = 0.0;
                st
            })
            .on_press(cmp(&key_s, ComposerMsg::ToggleTo(who)))
            .into()
        };
        pk = pk.push(row_for(
            whole,
            "Whole floor".into(),
            format!("{} agents are woken", agents.len()),
            "all".into(),
        ));
        for a in &agents {
            let on = draft.to.contains(&a.id);
            let sub = if a.kind == AgentKind::Lead {
                "orchestrator".to_string()
            } else {
                a.role.clone()
            };
            pk = pk.push(row_for(
                on,
                a.name.clone(),
                ellipsize(&sub, 24),
                a.id.clone(),
            ));
        }
        pk = pk.push(label(
            "Archived agents are not offered. A stopped agent gets the message when it starts.",
            TS_XS,
            t.text_faint,
        ));
        col = col.push(
            container(scrollable(pk).height(Length::Shrink))
                .max_height(220.0)
                .padding(SP_1)
                .style(move |_| boxed(t.bg_surface, t.border_strong, R_LG)),
        );
    }
    col = col.push(addr.wrap());

    // ---- chips
    if !draft.chips.is_empty() {
        let mut chips = row![].spacing(6).align_y(Alignment::Center);
        for (i, c) in draft.chips.iter().enumerate() {
            let k = key_s.clone();
            chips = chips.push(super::composer::chip_view(&t, c, i, sending, &move |i| {
                cmp(&k, ComposerMsg::Remove(i))
            }));
        }
        let (n, bytes) = draft.totals();
        col = col.push(
            row![
                chips.wrap(),
                Space::new().width(Length::Fill),
                label(
                    format!(
                        "{n} of {LIM_COUNT} · {} of {} MB",
                        size_text(Some(bytes)),
                        LIM_MSG / 1024 / 1024
                    ),
                    TS_XS,
                    if n >= LIM_COUNT || bytes > LIM_MSG * 9 / 10 {
                        t.danger
                    } else {
                        t.text_faint
                    }
                ),
            ]
            .spacing(SP_2),
        );
    }
    if let Some(s) = &draft.sending {
        col = col.push(label(
            if s.files > 0 {
                format!("attaching {} file(s), copying into the floor…", s.files)
            } else {
                "posting…".to_string()
            },
            TS_SM,
            t.accent,
        ));
    }

    // ---- text
    let hist = super::composer::history_for(app, key);
    let hctx = super::composer::HistoryNavCtx::from_draft(draft, !hist.is_empty());
    let lines = draft.text.line_count().clamp(1, 6) as f32;
    let k = key_s.clone();
    let k2 = key_s.clone();
    let k3 = key_s.clone();
    let k4 = key_s.clone();
    let (voice_on, ptt) = (app.voice_shown(), app.media.data.settings.ptt.clone());
    let main_win = app.main_win;
    let tab_key = app.tab_key();
    let floor_id = app.active_floor_id().unwrap_or(0);
    if draft.history_open && !hist.is_empty() {
        let kh = key_s.clone();
        col = col.push(super::composer::history_popover(
            &t,
            hist,
            draft.history_idx,
            move |idx| cmp(&kh, ComposerMsg::HistoryPick(idx)),
        ));
    }
    let undo_key = crate::composer::undo_key(floor_id, &key_s);
    let undo_key_kb = undo_key.clone();
    let editor = te(&draft.text) // undo-wired
        .placeholder(if thread { "Reply in the thread. Enter posts, Shift+Enter adds a line." } else { "Write to the orchestrator, or pick agents. Enter posts, Shift+Enter adds a line; paste an image or drop files to attach." })
        .on_action(crate::ui::undo_on_action(&undo_key, &draft.text, move |a| {
            cmp(&k, ComposerMsg::Edit(a))
        }))
        .key_binding(move |kp| {
            if let Some(b) = crate::ui::undo_key_binding(&undo_key_kb, &draft.text, &kp) {
                return Some(b);
            }
            let focused = matches!(kp.status, text_editor::Status::Focused { .. });
            if voice_on && crate::voice::ptt_down(&ptt, &kp.key, kp.modifiers) {
                return Some(Binding::Custom(Message::Voice(crate::voice::VoiceMsg::KeyDown {
                    win: main_win,
                    key: kp.key.clone(),
                    modifiers: kp.modifiers,
                })));
            }
            if let Some(cm) = hctx.key_action(&kp.key.as_ref(), kp.modifiers, focused) {
                return Some(Binding::Custom(cmp(&k4, cm)));
            }
            match kp.key.as_ref() {
                Key::Named(Named::Escape) if hctx.history_open => {
                    Some(Binding::Custom(Message::Escape))
                }
                Key::Named(Named::Enter) if !kp.modifiers.shift() && focused => {
                    Some(Binding::Custom(cmp(&k2, ComposerMsg::Send)))
                }
                Key::Character("v") if kp.modifiers.command() => Some(Binding::Custom(cmp(&k3, ComposerMsg::PasteKey))),
                _ => Binding::from_key_press(kp),
            }
        })
        .size(TS_MD)
        .height(Length::Fixed(lines * 20.0 + 10.0))
        .padding(Padding::from([2.0, 0.0]))
        .style(move |_, status| {
            let mut s = editor_style(&t, status, false);
            s.background = iced::Background::Color(Color::TRANSPARENT);
            s.border.width = 0.0;
            s
        });
    col = col.push(editor);

    // ---- bar
    let can = !sending && !prd_blocks_send && draft.can_send();
    let has_voice = app.voice_shown();
    let has_hist = !hist.is_empty();
    let history_open = draft.history_open;
    let why_not = prd_why.unwrap_or_else(|| draft.why_not());
    let key_tools = key_s.clone();
    let key_controls = key_s.clone();
    // M23.4: responsive toolbar (wide: tools flush left, Post/Reply flush right; narrow: wraps cleanly).
    col = col.push(super::composer::composer_toolbar(
        has_voice,
        false,
        true,
        move || {
            let key_a = key_tools.clone();
            let add = |text_: &str, c: ComposerMsg| {
                button(vcenter(label(text_.to_string(), TS_SM, t.text_muted)))
                    .height(Length::Fixed(26.0))
                    .padding(Padding::from([0.0, SP_2]))
                    .style(move |_, s| button_style(&t, Btn::Ghost, s))
                    .on_press_maybe((!sending).then(|| cmp(&key_a, c)))
            };
            let mut left = row![
                add("＋ File or image", ComposerMsg::PickFiles),
                add("＋ Folder", ComposerMsg::PickFolder),
                super::composer::history_button(
                    &t,
                    has_hist && !sending,
                    history_open,
                    cmp(&key_tools, ComposerMsg::HistoryToggle),
                ),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center);
            if let Some(m) = super::composer::mic(
                app,
                crate::voice::VoiceTarget {
                    win: main_win,
                    tab_key,
                    floor: floor_id,
                    key: key_tools.clone(),
                },
            ) {
                left = left.push(m);
            }
            left
        },
        move || {
            let send_btn = button(vcenter(label(
                if sending {
                    "Posting…"
                } else if thread {
                    "➤ Reply"
                } else {
                    "➤ Post"
                },
                TS_MD,
                t.text_on_accent,
            )))
            .height(Length::Fixed(H_CONTROL))
            .padding(Padding::from([0.0, SP_3]))
            .width(Length::Fixed(100.0))
            .style(move |_, s| button_style(&t, Btn::Primary, s))
            .on_press_maybe(can.then(|| cmp(&key_controls, ComposerMsg::Send)));
            let send: Element<Message> = if can || sending {
                send_btn.into()
            } else {
                tooltip(
                    send_btn,
                    label(why_not, TS_XS, t.text),
                    tooltip::Position::Top,
                )
                .style(move |_| boxed(t.bg_raised, t.border_strong, R_SM))
                .padding(SP_1)
                .into()
            };
            row![send].align_y(Alignment::Center)
        },
    ));
    let mut effect_row = row![bold("delivers when idle", TS_SM, t.text)]
        .spacing(SP_1)
        .align_y(Alignment::Center);
    if let Some(pid) = active_prd_id {
        effect_row = effect_row.push(label(format!("· wraps with {pid}"), TS_XS, t.accent));
    }
    col = col.push(container(effect_row).width(Length::Fill));
    let inner = container(col)
        .padding(Padding::from([SP_2, SP_3]))
        .width(Length::Fill)
        .style(move |_| {
            boxed(
                t.bg_raised,
                if whole { t.warn } else { t.border_strong },
                R_LG,
            )
        });
    let mut out = column![inner].spacing(6);
    if let Some(l) = super::composer::voice_line(app, tab_key, &key_s) {
        out = out.push(l);
    }
    if let Some(n) = &draft.notice {
        let c = match n.kind {
            NoticeKind::Ok => t.ok,
            _ => t.danger,
        };
        out =
            out.push(row![label("●", 8.0, c), label(n.text.clone(), TS_SM, t.text)].spacing(SP_2));
    }
    container(out)
        .padding(Padding {
            top: SP_2,
            right: SP_3,
            bottom: SP_3,
            left: SP_3,
        })
        .width(Length::Fill)
        .style(move |_| fill(t.bg_surface))
        .into()
}
