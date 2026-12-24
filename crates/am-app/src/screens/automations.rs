//! S10 Automations (mockups `design/automations.html`, `automations-states.html`, CSS `m8.css`;
//! plan-m8.md M8-F01, M8-F02). Two tabs, Missions and Webhooks, for the front folder: header with
//! the approval setting, the pending banner (Run now, Skip), rows with switch and actions, a
//! history pane for the picked row, and the forms and confirmations as dialogs over the screen.
//! Actions are `app/update/automations.rs`; the data is `automations::AutoData`.

use iced::widget::{
    column, container, mouse_area, opaque, pick_list, row, scrollable, stack, text_editor,
};
use iced::{Alignment, Color, Element, Length, Padding};

use am_core::automation::{Mission, Webhook, WebhookAuth};

use crate::app::{App, Message, Screen};
use crate::automations::*;
use crate::theme::*;
use crate::ui::*;
use crate::undo::UndoKey;

fn m(a: AutoMsg) -> Message {
    Message::Auto(a)
}

pub fn tone_color(t: &Tokens, tone: Tone) -> Color {
    match tone {
        Tone::Plain => t.text_muted,
        Tone::Ok => t.ok,
        Tone::Warn => t.warn,
        Tone::Bad => t.danger,
    }
}

fn state_color(t: &Tokens, s: RowState) -> Color {
    match s {
        RowState::Live => t.ok,
        RowState::Off | RowState::Refused => t.text_faint,
        RowState::Waiting | RowState::Pending => t.warn,
        RowState::Failed => t.danger,
    }
}

fn state_tag<'a>(t: &Tokens, s: RowState, word: Option<&str>) -> El<'a> {
    tag(word.unwrap_or(s.word()).to_owned(), state_color(t, s))
}

/// A label above a control, with the error under it when there is one.
pub fn field<'a>(
    t: &Tokens,
    name: &'a str,
    control: impl Into<El<'a>>,
    hint: Option<String>,
    error: Option<String>,
) -> El<'a> {
    let mut c = column![label(name, TS_SM, t.text_muted), control.into()].spacing(SP_1);
    if let Some(e) = error {
        c = c.push(label(e, TS_XS, t.danger));
    } else if let Some(h) = hint {
        c = c.push(label(h, TS_XS, t.text_faint));
    }
    c.into()
}

pub fn input<'a>(
    t: &Tokens,
    scope: String,
    value: &str,
    placeholder: &str,
    on: impl Fn(String) -> AutoMsg + Send + Sync + 'static,
    invalid: bool,
) -> El<'a> {
    let t = *t;
    undo_input(
        UndoKey::new("automations.input", format!("{scope}{placeholder}")),
        placeholder,
        value,
        move |s| m(on(s)),
    )
    .size(TS_MD)
    .padding(Padding::from([6.0, SP_3]))
    .style(move |_, s| input_style(&t, s, invalid))
    .into()
}

pub fn editor<'a>(
    t: &Tokens,
    scope: String,
    content: &'a text_editor::Content,
    placeholder: &'a str,
    invalid: bool,
) -> El<'a> {
    let t = *t;
    undo_editor(
        UndoKey::new("automations.body", format!("{scope}{placeholder}")),
        content,
        |a| m(AutoMsg::FBody(a)),
    )
    .placeholder(placeholder)
    .size(TS_MD)
    .height(Length::Fixed(110.0))
    .padding(Padding::from([SP_2, SP_3]))
    .style(move |_, s| editor_style(&t, s, invalid))
    .into()
}

fn picker<'a>(
    t: &Tokens,
    options: Vec<String>,
    current: String,
    on: impl Fn(String) -> AutoMsg + 'a,
) -> El<'a> {
    let t = *t;
    pick_list(options, Some(current), move |s| m(on(s)))
        .text_size(TS_MD)
        .padding(Padding::from([6.0, SP_3]))
        .width(Length::Fill)
        .style(move |_, s| pick_style(&t, s))
        .menu_style(move |_| menu_style(&t))
        .into()
}

fn who<'a>(t: &Tokens, to: &str) -> El<'a> {
    label(target_label(to), TS_SM, t.text).into()
}

fn two<'a>(t: &Tokens, l1: String, l2: String) -> El<'a> {
    column![label(l1, TS_SM, t.text), label(l2, TS_XS, t.text_faint)]
        .spacing(1)
        .into()
}

fn heads<'a>(t: &Tokens, cols: &[(&'a str, Length)]) -> El<'a> {
    let mut r = row![].spacing(SP_3).padding(Padding::from([SP_2, SP_3]));
    for (name, w) in cols {
        r = r.push(container(label(name.to_uppercase(), TS_XS, t.text_faint)).width(*w));
    }
    column![r, hline(t)].into()
}

const W_STATE: Length = Length::Fixed(140.0);
const W_TARGET: Length = Length::Fixed(110.0);
const W_ACTS: Length = Length::Fixed(210.0);

fn on_switch<'a>(t: &Tokens, on: bool, msg: AutoMsg) -> El<'a> {
    switch(t, on, move |_| m(msg.clone())).into()
}

fn mission_row<'a>(t: &Tokens, mi: &Mission, selected: bool) -> El<'a> {
    let st = mission_state(mi);
    let locked = matches!(st, RowState::Waiting | RowState::Refused);
    let l2 = match (st, &mi.pending) {
        (RowState::Pending, Some(p)) => {
            format!("came due {} · missed {}", when_text(&p.due_at), p.missed)
        }
        (RowState::Waiting, _) => "not live until you allow it in Ask me".into(),
        (RowState::Refused, _) => "you refused it · never ran".into(),
        (RowState::Off, _) => "no next run while off".into(),
        _ => format!("next run {}", when_text(&mi.next_due_at)),
    };
    let last: El<'a> = match mi.runs.first() {
        None => label("never", TS_SM, t.text_faint).into(),
        Some(r) => {
            let (w, tone) = run_label(r);
            let mut c = column![row![
                label(when_text(&r.at), TS_SM, t.text),
                label(w, TS_SM, tone_color(t, tone))
            ]
            .spacing(SP_2)];
            if let Some(d) = &r.detail {
                c = c.push(label(d.clone(), TS_XS, t.danger));
            }
            c.into()
        }
    };
    let id = mi.id.clone();
    let mut acts = row![].spacing(SP_1).align_y(Alignment::Center);
    match st {
        RowState::Pending => {
            acts = acts
                .push(btn_sm(
                    t,
                    "Run now",
                    Btn::Primary,
                    Some(m(AutoMsg::RunNow(id.clone()))),
                ))
                .push(btn_sm(
                    t,
                    "Skip",
                    Btn::Default,
                    Some(m(AutoMsg::Skip(id.clone()))),
                ));
        }
        RowState::Live | RowState::Failed => {
            acts = acts.push(btn_sm(
                t,
                "Run now",
                Btn::Ghost,
                Some(m(AutoMsg::RunNow(id.clone()))),
            ));
        }
        _ => {}
    }
    if !locked {
        acts = acts.push(on_switch(t, mi.enabled, AutoMsg::Toggle(id.clone())));
        acts = acts.push(btn_sm(
            t,
            "✎",
            Btn::Ghost,
            Some(m(AutoMsg::EditMission(id.clone()))),
        ));
    }
    acts = acts.push(btn_sm(
        t,
        "✕",
        Btn::Ghost,
        Some(m(AutoMsg::RemoveAsk(id.clone()))),
    ));
    let cells = row![
        container(state_tag(t, st, None)).width(W_STATE),
        container(two(t, mi.label.clone(), made_by(&mi.created_by).into()))
            .width(Length::FillPortion(3)),
        container(who(t, &mi.to)).width(W_TARGET),
        container(two(t, schedule_text(&mi.schedule), l2)).width(Length::FillPortion(3)),
        container(last).width(Length::FillPortion(3)),
        container(acts).width(W_ACTS),
    ]
    .spacing(SP_3)
    .align_y(Alignment::Center)
    .padding(Padding::from([SP_2, SP_3]));
    selectable(t, cells.into(), selected, id)
}

fn webhook_row<'a>(
    t: &Tokens,
    w: &Webhook,
    selected: bool,
    l: &Listener,
    port: u16,
    change: bool,
) -> El<'a> {
    let st = webhook_state(w, l);
    let locked = matches!(st, RowState::Waiting | RowState::Refused);
    let last: El<'a> = match w.calls.first() {
        None => label("never", TS_SM, t.text_faint).into(),
        Some(c) => {
            let (word, tone) = call_label(c);
            let mut col = column![row![
                label(when_text(&c.at), TS_SM, t.text),
                label(word, TS_SM, tone_color(t, tone))
            ]
            .spacing(SP_2)];
            if c.outcome == am_core::automation::CallOutcome::Rejected {
                col = col.push(label(reject_text(c.detail.as_deref()), TS_XS, t.danger));
            } else if let Some(card) = &c.card {
                col = col.push(label(format!("card {card}"), TS_XS, t.text_faint));
            }
            col.into()
        }
    };
    let id = w.id.clone();
    let mut name = row![label(w.name.clone(), TS_SM, t.text)].spacing(SP_2);
    if change {
        name = name.push(tag("change waiting", t.warn));
    }
    let l2 = format!(
        "{}{}",
        made_by(&w.created_by),
        if w.description.is_empty() {
            String::new()
        } else {
            format!(" · {}", w.description)
        }
    );
    let mut acts = row![].spacing(SP_1).align_y(Alignment::Center);
    if !locked {
        acts = acts.push(on_switch(t, w.enabled, AutoMsg::ToggleWebhook(id.clone())));
        acts = acts.push(btn_sm(
            t,
            "✎",
            Btn::Ghost,
            Some(m(AutoMsg::EditWebhook(id.clone()))),
        ));
    }
    acts = acts.push(btn_sm(
        t,
        "✕",
        Btn::Ghost,
        Some(m(AutoMsg::RemoveAsk(id.clone()))),
    ));
    let addr = row![
        mono(format!("…/hook/{}", w.id), TS_XS, t.text_muted),
        btn_sm(t, "Copy", Btn::Ghost, Some(m(AutoMsg::CopyUrl(id.clone()))))
    ]
    .spacing(SP_1)
    .align_y(Alignment::Center);
    let _ = port;
    let cells = row![
        container(state_tag(
            t,
            st,
            (st == RowState::Failed).then_some("listener off")
        ))
        .width(W_STATE),
        container(column![name, label(l2, TS_XS, t.text_faint)].spacing(1))
            .width(Length::FillPortion(3)),
        container(who(t, &w.to)).width(W_TARGET),
        container(
            column![
                addr,
                label(
                    format!(
                        "{}{}",
                        auth_word(w.auth),
                        if w.hold { " · held for your yes" } else { "" }
                    ),
                    TS_XS,
                    t.text_faint
                )
            ]
            .spacing(1)
        )
        .width(Length::FillPortion(3)),
        container(last).width(Length::FillPortion(3)),
        container(acts).width(W_ACTS),
    ]
    .spacing(SP_3)
    .align_y(Alignment::Center)
    .padding(Padding::from([SP_2, SP_3]));
    selectable(t, cells.into(), selected, id)
}

fn selectable<'a>(t: &Tokens, content: El<'a>, selected: bool, id: String) -> El<'a> {
    let t = *t;
    let bg = if selected {
        t.bg_selected
    } else {
        Color::TRANSPARENT
    };
    mouse_area(
        container(content)
            .width(Length::Fill)
            .style(move |_| fill(bg)),
    )
    .on_press(m(AutoMsg::Select(if selected { None } else { Some(id) })))
    .into()
}

// ------------------------------------------------------------------------------ detail pane

fn pane<'a>(t: &Tokens, title: String, edit: AutoMsg, remove: AutoMsg, body: El<'a>) -> El<'a> {
    let head = row![
        bold(title, TS_LG, t.text),
        grow(),
        btn_sm(t, "Edit", Btn::Default, Some(m(edit))),
        btn_sm(t, "Remove", Btn::Danger, Some(m(remove))),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    container(scrollable(column![head, body].spacing(SP_3).padding(SP_4)))
        .width(Length::Fixed(340.0))
        .height(Length::Fill)
        .into()
}

fn kv<'a>(t: &Tokens, k: &'a str, v: String) -> El<'a> {
    column![label(k, TS_XS, t.text_faint), label(v, TS_SM, t.text)]
        .spacing(1)
        .into()
}

fn mission_pane<'a>(t: &Tokens, mi: &Mission) -> El<'a> {
    let mut hist = column![label("LAST RUNS", TS_XS, t.text_faint)].spacing(SP_1);
    if mi.runs.is_empty() {
        hist = hist.push(label("It has not run yet.", TS_SM, t.text_faint));
    }
    for r in &mi.runs {
        let (w, tone) = run_label(r);
        let mut c = column![row![
            label(when_text(&r.at), TS_SM, t.text),
            label(w, TS_SM, tone_color(t, tone))
        ]
        .spacing(SP_2)];
        if let Some(why) = run_why(r) {
            c = c.push(label(why, TS_XS, t.text_faint));
        }
        hist = hist.push(c);
    }
    let body = column![
        kv(t, "SENDS TO", target_label(&mi.to)),
        kv(t, "SCHEDULE", schedule_text(&mi.schedule)),
        kv(t, "TEXT", mi.body.clone()),
        hist,
    ]
    .spacing(SP_3);
    pane(
        t,
        mi.label.clone(),
        AutoMsg::EditMission(mi.id.clone()),
        AutoMsg::RemoveAsk(mi.id.clone()),
        body.into(),
    )
}

fn webhook_pane<'a>(t: &Tokens, w: &Webhook, port: u16) -> El<'a> {
    let mut hist = column![label("LAST CALLS", TS_XS, t.text_faint)].spacing(SP_1);
    if w.calls.is_empty() {
        hist = hist.push(label("No call yet.", TS_SM, t.text_faint));
    }
    for c in &w.calls {
        let (word, tone) = call_label(c);
        let mut col = column![row![
            label(when_text(&c.at), TS_SM, t.text),
            label(word, TS_SM, tone_color(t, tone))
        ]
        .spacing(SP_2)];
        if c.outcome == am_core::automation::CallOutcome::Rejected {
            col = col.push(label(reject_text(c.detail.as_deref()), TS_XS, t.danger));
        } else if let Some(card) = &c.card {
            col = col.push(label(format!("card {card}"), TS_XS, t.text_faint));
        }
        hist = hist.push(col);
    }
    let secret = row![
        btn_sm(
            t,
            "Reveal",
            Btn::Default,
            Some(m(AutoMsg::Reveal(w.id.clone())))
        ),
        btn_sm(
            t,
            "Rotate",
            Btn::Default,
            Some(m(AutoMsg::RotateAsk(w.id.clone())))
        ),
    ]
    .spacing(SP_2);
    let body = column![
        kv(t, "ADDRESS", webhook_url(port, &w.id)),
        column![
            label("SECRET", TS_XS, t.text_faint),
            secret,
            label("Hidden until you press Reveal.", TS_XS, t.text_faint)
        ]
        .spacing(SP_1),
        kv(t, "SENDS TO", target_label(&w.to)),
        kv(
            t,
            "AUTH",
            format!(
                "{}{}",
                auth_word(w.auth),
                if w.hold {
                    " · each call waits for your yes"
                } else {
                    ""
                }
            )
        ),
        kv(t, "TEXT", w.prompt.clone()),
        hist,
    ]
    .spacing(SP_3);
    pane(
        t,
        w.name.clone(),
        AutoMsg::EditWebhook(w.id.clone()),
        AutoMsg::RemoveAsk(w.id.clone()),
        body.into(),
    )
}

// ------------------------------------------------------------------------------------- view

pub fn view(app: &App) -> Element<'_, Message> {
    let t = app.t;
    let ui = &app.auto.ui;
    let conn = &app.auto.conn;
    let empty = AutoData::default();
    let d = app.auto_data().unwrap_or(&empty);
    let folder = app
        .floor
        .as_ref()
        .map(|f| f.folder_name.clone())
        .unwrap_or_default();

    let head = row![
        column![
            page_title(&t, "Automations"),
            row![
                label("Missions send a text to an agent on a timer. Webhooks turn a request to a local address into work. For ", TS_SM, t.text_muted),
                bold(folder, TS_SM, t.text),
                label(" only.", TS_SM, t.text_muted),
            ],
        ]
        .spacing(SP_1),
        grow(),
        btn(&t, "＋ New webhook", Btn::Default, Some(m(AutoMsg::NewWebhook))),
        btn(&t, "＋ New mission", Btn::Primary, Some(m(AutoMsg::NewMission))),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);

    let setting = row![
        label(
            "When the orchestrator adds or changes one:",
            TS_SM,
            t.text_muted
        ),
        segmented(
            &t,
            vec![("Ask me first".into(), true), ("No approval".into(), false)],
            d.ask_first,
            |v| m(AutoMsg::SetApproval(v)),
        ),
        label(
            if d.ask_first {
                "Each one waits for your yes in Ask me."
            } else {
                "Each one is live at once."
            },
            TS_XS,
            t.text_faint,
        ),
    ]
    .spacing(SP_3)
    .align_y(Alignment::Center);

    let mut page = column![head, setting].spacing(SP_3);
    if let Some(n) = &ui.notice {
        page = page.push(label(n.clone(), TS_SM, t.ok));
    }
    if d.pending_count > 0 {
        page = page.push(callout(
            &t,
            CalloutKind::Warn,
            "!",
            row![
                label(
                    format!(
                        "{} came due while the app was closed. Run it now, or skip that run.",
                        if d.pending_count == 1 {
                            "1 mission".to_owned()
                        } else {
                            format!("{} missions", d.pending_count)
                        }
                    ),
                    TS_SM,
                    t.text
                ),
                grow(),
                btn_sm(
                    &t,
                    "Run all now",
                    Btn::Primary,
                    Some(m(AutoMsg::RunAllPending))
                ),
                btn_sm(
                    &t,
                    "Skip all",
                    Btn::Default,
                    Some(m(AutoMsg::SkipAllPending))
                ),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center),
        ));
    }
    if d.waiting_count > 0 {
        page = page.push(callout(
            &t,
            CalloutKind::Info,
            "?",
            row![
                label(
                    format!("{} from the orchestrator wait for your yes in Ask me. They are not live until you allow them.", d.waiting_count),
                    TS_SM,
                    t.text
                ),
                grow(),
                btn_sm(&t, "Open Ask me", Btn::Default, Some(Message::Nav(Screen::Ask))),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center),
        ));
    }
    page = page.push(segmented(
        &t,
        vec![
            (
                format!("Missions ({})", d.missions.len()),
                AutoTab::Missions,
            ),
            (
                format!("Webhooks ({})", d.webhooks.len()),
                AutoTab::Webhooks,
            ),
        ],
        ui.tab,
        |v| m(AutoMsg::Tab(v)),
    ));

    let sel = ui.selected.as_deref();
    let (table, side): (El<'_>, Option<El<'_>>) = match ui.tab {
        AutoTab::Missions => {
            let mut col = column![heads(
                &t,
                &[
                    ("State", W_STATE),
                    ("Mission", Length::FillPortion(3)),
                    ("Sends to", W_TARGET),
                    ("Schedule", Length::FillPortion(3)),
                    ("Last run", Length::FillPortion(3)),
                    ("", W_ACTS),
                ],
            )];
            for mi in &d.missions {
                col = col.push(mission_row(&t, mi, sel == Some(mi.id.as_str())));
                col = col.push(hline(&t));
            }
            let side = sel
                .and_then(|id| d.missions.iter().find(|x| x.id == id))
                .map(|mi| mission_pane(&t, mi));
            (col.into(), side)
        }
        AutoTab::Webhooks => {
            let mut col = column![heads(
                &t,
                &[
                    ("State", W_STATE),
                    ("Webhook", Length::FillPortion(3)),
                    ("Sends to", W_TARGET),
                    ("Address", Length::FillPortion(3)),
                    ("Last call", Length::FillPortion(3)),
                    ("", W_ACTS),
                ],
            )];
            for w in &d.webhooks {
                let change = d
                    .waiting
                    .iter()
                    .any(|x| x.target == w.id && x.kind == WaitKind::WebhookEdit);
                col = col.push(webhook_row(
                    &t,
                    w,
                    sel == Some(w.id.as_str()),
                    &conn.listener,
                    conn.port,
                    change,
                ));
                col = col.push(hline(&t));
            }
            let side = sel
                .and_then(|id| d.webhooks.iter().find(|x| x.id == id))
                .map(|w| webhook_pane(&t, w, conn.port));
            (col.into(), side)
        }
    };
    let empty_text = match ui.tab {
        AutoTab::Missions if d.missions.is_empty() => {
            Some("A mission starts work on a schedule. Add one, or ask the orchestrator.")
        }
        AutoTab::Webhooks if d.webhooks.is_empty() => Some(
            "A webhook starts work when something calls this PC. Add one, or ask the orchestrator.",
        ),
        _ => None,
    };
    let mut body = row![].spacing(SP_3);
    let list: El<'_> = if !d.loaded {
        column![
            label("Loading…", TS_SM, t.text_faint),
            btn(
                &t,
                "Retry",
                Btn::Default,
                Some(Message::Retry(crate::bridge::RetryTarget::Automations))
            ),
        ]
        .spacing(SP_2)
        .into()
    } else if let Some(txt) = empty_text {
        let (title, action) = match ui.tab {
            AutoTab::Missions => (
                "No missions yet",
                ("New mission", Message::Auto(AutoMsg::NewMission)),
            ),
            _ => (
                "No webhooks yet",
                ("New webhook", Message::Auto(AutoMsg::NewWebhook)),
            ),
        };
        column![table, empty_state(&t, title, txt, Some(action))].into()
    } else {
        scrollable(table).height(Length::Fill).into()
    };
    body = body.push(panel(&t, container(list).width(Length::Fill)));
    if let Some(s) = side {
        body = body.push(panel(&t, s));
    }
    page = page.push(container(body).height(Length::Fill));

    let base: Element<'_, Message> = container(page)
        .padding(SP_5)
        .width(Length::Fill)
        .height(Length::Fill)
        .into();
    match dialog(app) {
        Some(dlg) => {
            let scrim = t.scrim;
            stack![
                base,
                opaque(
                    container(dlg)
                        .center(Length::Fill)
                        .padding(SP_6)
                        .style(move |_| fill(scrim))
                )
            ]
            .into()
        }
        None => base,
    }
}

// ----------------------------------------------------------------------------------- dialogs

fn shell<'a>(t: &Tokens, title: &'a str, body: El<'a>, actions: El<'a>, width: f32) -> El<'a> {
    let (bg, line) = (t.bg_surface, t.border_strong);
    container(column![bold(title, TS_LG, t.text), body, actions].spacing(SP_3))
        .padding(SP_5)
        .width(Length::Fixed(width))
        .style(move |_| boxed(bg, line, R_LG))
        .into()
}

fn scroll_shell<'a>(
    t: &Tokens,
    title: &'a str,
    body: El<'a>,
    actions: El<'a>,
    width: f32,
    height: f32,
) -> El<'a> {
    let (bg, line) = (t.bg_surface, t.border_strong);
    let inner = column![
        bold(title, TS_LG, t.text),
        scrollable(
            container(body)
                .padding(Padding {
                    right: SP_3,
                    ..Padding::ZERO
                })
                .width(Length::Fill)
        )
        .width(Length::Fill)
        .height(Length::Fill),
        actions,
    ]
    .spacing(SP_3)
    .height(Length::Fill);
    container(inner)
        .padding(SP_5)
        .width(Length::Fixed(width))
        .height(Length::Fixed(height))
        .style(move |_| boxed(bg, line, R_LG))
        .into()
}

fn buttons<'a>(t: &Tokens, ok: &str, kind: Btn, enabled: bool, msg: AutoMsg) -> El<'a> {
    row![
        grow(),
        btn(t, "Cancel", Btn::Default, Some(m(AutoMsg::Close))),
        btn(t, ok, kind, enabled.then(|| m(msg))),
    ]
    .spacing(SP_2)
    .into()
}

pub fn dialog(app: &App) -> Option<Element<'_, Message>> {
    let t = app.t;
    let ui = &app.auto.ui;
    let d = app.auto_data();
    let name_of = |id: &str| -> String {
        d.and_then(|d| {
            d.missions
                .iter()
                .find(|x| x.id == id)
                .map(|x| x.label.clone())
                .or_else(|| {
                    d.webhooks
                        .iter()
                        .find(|x| x.id == id)
                        .map(|x| x.name.clone())
                })
        })
        .unwrap_or_else(|| id.to_owned())
    };
    Some(match ui.dialog.as_ref()? {
        Dialog::Mission(f) => mission_form(app, f),
        Dialog::Webhook(f) => webhook_form(app, f),
        Dialog::Secret(f) => super::connections::secret_dialog(app, f),
        Dialog::RemoveMission(id) => shell(
            &t,
            "Remove this mission?",
            label(format!("\"{}\" stops now and its history is deleted. The agent keeps what it already received.", name_of(id)), TS_SM, t.text).into(),
            buttons(&t, "Remove", Btn::Danger, true, AutoMsg::Confirm),
            460.0,
        ),
        Dialog::RemoveWebhook(id) => shell(
            &t,
            "Remove this webhook?",
            label(format!("\"{}\" stops answering at once and its secret is deleted. Callers get an error.", name_of(id)), TS_SM, t.text).into(),
            buttons(&t, "Remove", Btn::Danger, true, AutoMsg::Confirm),
            460.0,
        ),
        Dialog::RotateWebhook(id) => shell(
            &t,
            "Rotate the secret?",
            label(format!("\"{}\" gets a new secret. The old one is refused from now on, so update the caller first or right after.", name_of(id)), TS_SM, t.text).into(),
            buttons(&t, "Rotate", Btn::Primary, true, AutoMsg::Confirm),
            460.0,
        ),
        Dialog::DeleteSecret(n) => shell(
            &t,
            "Delete this secret?",
            label(format!("{n} is removed from Credential Manager. Commands that use it will fail until you add it again."), TS_SM, t.text).into(),
            buttons(&t, "Delete", Btn::Danger, true, AutoMsg::Confirm),
            460.0,
        ),
        Dialog::Reveal { id } => {
            let shown = ui.revealed.as_ref().filter(|r| r.id == *id);
            let body: El<'_> = match shown {
                Some(r) => column![
                    container(mono(r.value.clone(), TS_SM, t.text)).padding(SP_3).width(Length::Fill).style({
                        let (bg, line) = (t.bg_sunken, t.border);
                        move |_| boxed(bg, line, R_MD)
                    }),
                    label(format!("Hidden again in {} seconds. Send it as the caller's bearer token or signing key.", ui.seconds_left()), TS_XS, t.text_faint),
                ]
                .spacing(SP_2)
                .into(),
                None => label("Loading…", TS_SM, t.text_faint).into(),
            };
            let acts = row![
                grow(),
                btn(&t, "Copy", Btn::Default, shown.map(|_| m(AutoMsg::CopySecret))),
                btn(&t, "Hide", Btn::Primary, Some(m(AutoMsg::Close))),
            ]
            .spacing(SP_2);
            shell(&t, "Webhook secret", body, acts.into(), 480.0)
        }
    })
}

fn tried_err(tried: bool, e: Option<&str>) -> Option<String> {
    if tried {
        e.map(str::to_owned)
    } else {
        None
    }
}

fn mission_form<'a>(app: &'a App, f: &'a MissionForm) -> El<'a> {
    let t = app.t;
    let title = if f.id.is_some() {
        "Edit mission"
    } else {
        "New mission"
    };
    let name = field(
        &t,
        "Name",
        input(
            &t,
            app.undo_scope(""),
            &f.label,
            "Board update",
            AutoMsg::FLabel,
            f.tried && f.label_error().is_some(),
        ),
        None,
        tried_err(f.tried, f.label_error()),
    );
    let to = field(
        &t,
        "Sends to",
        picker(&t, app.auto_targets(), f.to.clone(), AutoMsg::FTo),
        Some("\"temp\" starts a new temp for each run.".into()),
        None,
    );
    let text = field(
        &t,
        "Text",
        editor(
            &t,
            app.undo_scope(""),
            &f.body,
            "What should the agent do on each run?",
            f.tried && f.body_error().is_some(),
        ),
        None,
        tried_err(f.tried, f.body_error()),
    );
    let kind = segmented(
        &t,
        vec![
            ("Every".into(), Kind::Interval),
            ("On days".into(), Kind::Weekly),
        ],
        f.kind,
        |k| m(AutoMsg::FKind(k)),
    );
    let when: El<'_> = match f.kind {
        Kind::Interval => row![
            container(input(
                &t,
                app.undo_scope(""),
                &f.every,
                "1",
                AutoMsg::FEvery,
                f.tried && f.schedule().is_err()
            ))
            .width(Length::Fixed(90.0)),
            container(picker(
                &t,
                UNITS.iter().map(|s| s.to_string()).collect(),
                f.unit.clone(),
                AutoMsg::FUnit
            ))
            .width(Length::Fixed(130.0)),
        ]
        .spacing(SP_2)
        .into(),
        Kind::Weekly => {
            let mut days = row![].spacing(SP_1);
            for (i, d) in ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
                .iter()
                .enumerate()
            {
                days = days.push(btn_sm(
                    &t,
                    *d,
                    if f.days[i] {
                        Btn::Selected
                    } else {
                        Btn::Default
                    },
                    Some(m(AutoMsg::FDay(i))),
                ));
            }
            row![
                days,
                label("at", TS_SM, t.text_muted),
                container(input(
                    &t,
                    app.undo_scope(""),
                    &f.time,
                    "09:00",
                    AutoMsg::FTime,
                    f.tried && f.schedule().is_err()
                ))
                .width(Length::Fixed(80.0)),
            ]
            .spacing(SP_2)
            .align_y(Alignment::Center)
            .into()
        }
    };
    let schedule = field(
        &t,
        "Schedule",
        column![kind, when].spacing(SP_2),
        Some("This PC's clock. Every 15 minutes to 7 days.".into()),
        if f.tried { f.schedule_error() } else { None },
    );
    let on = row![
        switch(&t, f.enabled, |b| m(AutoMsg::FEnabled(b))),
        label("On", TS_SM, t.text),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    scroll_shell(
        &t,
        title,
        column![name, to, text, schedule, on].spacing(SP_3).into(),
        buttons(&t, "Save", Btn::Primary, true, AutoMsg::FSave),
        560.0,
        modal_height(app.win_size.height, 640.0),
    )
}

fn webhook_form<'a>(app: &'a App, f: &'a WebhookForm) -> El<'a> {
    let t = app.t;
    let title = if f.id.is_some() {
        "Edit webhook"
    } else {
        "New webhook"
    };
    let name = field(
        &t,
        "Name",
        input(
            &t,
            app.undo_scope(""),
            &f.name,
            "Support desk",
            AutoMsg::FLabel,
            f.tried && f.name_error().is_some(),
        ),
        None,
        tried_err(f.tried, f.name_error()),
    );
    let desc = field(
        &t,
        "Description (optional)",
        input(
            &t,
            app.undo_scope(""),
            &f.description,
            "Where the calls come from",
            AutoMsg::FDescription,
            false,
        ),
        None,
        None,
    );
    let to = field(
        &t,
        "Sends to",
        picker(&t, app.auto_targets(), f.to.clone(), AutoMsg::FTo),
        None,
        None,
    );
    let text = field(
        &t,
        "Text",
        editor(
            &t,
            app.undo_scope(""),
            &f.prompt,
            "What should the agent do with each call? The call's body is added after it.",
            f.tried && f.prompt_error().is_some(),
        ),
        None,
        tried_err(f.tried, f.prompt_error()),
    );
    let auth = field(
        &t,
        "Authentication",
        segmented(
            &t,
            vec![
                ("Bearer".into(), WebhookAuth::Bearer),
                ("Header".into(), WebhookAuth::Header),
                ("Signed (HMAC)".into(), WebhookAuth::Hmac),
            ],
            f.auth,
            |a| m(AutoMsg::FAuth(a)),
        ),
        Some("The secret is made when you save. Reveal it on the row.".into()),
        None,
    );
    let hold = row![
        switch(&t, f.hold, |b| m(AutoMsg::FHold(b))),
        label("Hold each call for my yes", TS_SM, t.text),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    let on = row![
        switch(&t, f.enabled, |b| m(AutoMsg::FEnabled(b))),
        label("On", TS_SM, t.text),
    ]
    .spacing(SP_2)
    .align_y(Alignment::Center);
    scroll_shell(
        &t,
        title,
        column![name, desc, to, text, auth, hold, on]
            .spacing(SP_3)
            .into(),
        buttons(&t, "Save", Btn::Primary, true, AutoMsg::FSave),
        560.0,
        modal_height(app.win_size.height, 700.0),
    )
}
