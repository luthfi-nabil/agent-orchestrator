//! Maps guardrail views and commands between `am_engine` and `am_app::model`.

use crate::model::*;

fn clock_or_raw(iso: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(iso)
        .map(|t| t.with_timezone(&chrono::Local).format("%H:%M").to_string())
        .unwrap_or_else(|_| iso.to_owned())
}

fn map_period(p: am_core::budget::BudgetPeriod) -> BudgetPeriod {
    match p {
        am_core::budget::BudgetPeriod::Rolling5h => BudgetPeriod::Rolling5h,
        am_core::budget::BudgetPeriod::Daily => BudgetPeriod::Daily,
    }
}

fn map_period_to_core(p: BudgetPeriod) -> am_core::budget::BudgetPeriod {
    match p {
        BudgetPeriod::Rolling5h => am_core::budget::BudgetPeriod::Rolling5h,
        BudgetPeriod::Daily => am_core::budget::BudgetPeriod::Daily,
    }
}

fn map_level(l: am_core::breaker::BreakerLevel) -> BreakerLevel {
    match l {
        am_core::breaker::BreakerLevel::None => BreakerLevel::None,
        am_core::breaker::BreakerLevel::Steer => BreakerLevel::Steer,
        am_core::breaker::BreakerLevel::Constrain => BreakerLevel::Constrain,
        am_core::breaker::BreakerLevel::Stop => BreakerLevel::Stop,
    }
}

fn map_pause(k: am_core::queue::PauseKind) -> PauseReason {
    match k {
        am_core::queue::PauseKind::BreakerStop => PauseReason::BreakerStop,
        am_core::queue::PauseKind::Limit => PauseReason::Limit,
        am_core::queue::PauseKind::Budget => PauseReason::Budget,
        am_core::queue::PauseKind::DeliveryFailed => PauseReason::DeliveryFailed,
        am_core::queue::PauseKind::Constrain => PauseReason::Constrain,
        am_core::queue::PauseKind::User => PauseReason::User,
        am_core::queue::PauseKind::Cancelled => PauseReason::Cancelled,
    }
}

fn map_status(s: am_core::limits::LimitStatus) -> LimitStatus {
    match s {
        am_core::limits::LimitStatus::Ok => LimitStatus::Ok,
        am_core::limits::LimitStatus::NoReading => LimitStatus::NoReading,
        am_core::limits::LimitStatus::NotApplicable => LimitStatus::NotApplicable,
        am_core::limits::LimitStatus::NotLoggedIn => LimitStatus::NotLoggedIn,
        am_core::limits::LimitStatus::NotInstalled => LimitStatus::NotInstalled,
        am_core::limits::LimitStatus::Error => LimitStatus::Error,
    }
}

/// The demo backend reads an engine guard command back into the UI's type.
pub fn unmap_guard_cmd(cmd: am_engine::GuardCommand) -> GuardCmd {
    use am_engine::GuardCommand as G;
    match cmd {
        G::Period(p) => GuardCmd::Period(map_period(p)),
        G::FloorLimit(v) => GuardCmd::FloorLimit(v),
        G::AgentDefault(v) => GuardCmd::AgentDefault(v),
        G::AgentLimit { agent, limit } => GuardCmd::AgentLimit { agent, limit },
        G::Rule(k, v) => GuardCmd::Rule(unmap_rule_key(k), v),
        G::ResetBreaker(a) => GuardCmd::ResetBreaker(a),
        G::Resume(a) => GuardCmd::Resume(a),
        G::ResumeFloor => GuardCmd::ResumeFloor,
        G::RaiseFloorAndResume(v) => GuardCmd::RaiseFloorAndResume(v),
        G::LimitWarn { provider, pct } => GuardCmd::LimitWarn(Provider::from_id(&provider), pct),
        G::LimitPause { provider, pct } => GuardCmd::LimitPause(Provider::from_id(&provider), pct),
        G::RefreshLimits(p) => GuardCmd::RefreshLimits(Provider::from_id(&p)),
        G::BannerAnswer(i) => GuardCmd::BannerAnswer(i),
    }
}

fn map_rule_key(k: RuleKey) -> am_core::breaker::RuleKey {
    match k {
        RuleKey::Loop => am_core::breaker::RuleKey::Loop,
        RuleKey::Storm => am_core::breaker::RuleKey::Storm,
        RuleKey::PingPong => am_core::breaker::RuleKey::PingPong,
        RuleKey::Repeat => am_core::breaker::RuleKey::Repeat,
        RuleKey::RepeatTurns => am_core::breaker::RuleKey::RepeatTurns,
        RuleKey::Spend => am_core::breaker::RuleKey::Spend,
    }
}

fn unmap_rule_key(k: am_core::breaker::RuleKey) -> RuleKey {
    use am_core::breaker::RuleKey as K;
    match k {
        K::Loop => RuleKey::Loop,
        K::Storm => RuleKey::Storm,
        K::PingPong => RuleKey::PingPong,
        K::Repeat => RuleKey::Repeat,
        K::RepeatTurns => RuleKey::RepeatTurns,
        K::Spend => RuleKey::Spend,
    }
}

pub fn map_guard_cmd(cmd: GuardCmd) -> am_engine::GuardCommand {
    match cmd {
        GuardCmd::Period(p) => am_engine::GuardCommand::Period(map_period_to_core(p)),
        GuardCmd::FloorLimit(v) => am_engine::GuardCommand::FloorLimit(v),
        GuardCmd::AgentDefault(v) => am_engine::GuardCommand::AgentDefault(v),
        GuardCmd::AgentLimit { agent, limit } => {
            am_engine::GuardCommand::AgentLimit { agent, limit }
        }
        GuardCmd::Rule(k, v) => am_engine::GuardCommand::Rule(map_rule_key(k), v),
        GuardCmd::ResetBreaker(a) => am_engine::GuardCommand::ResetBreaker(a),
        GuardCmd::Resume(a) => am_engine::GuardCommand::Resume(a),
        GuardCmd::ResumeFloor => am_engine::GuardCommand::ResumeFloor,
        GuardCmd::RaiseFloorAndResume(v) => am_engine::GuardCommand::RaiseFloorAndResume(v),
        GuardCmd::LimitWarn(p, pct) => am_engine::GuardCommand::LimitWarn {
            provider: p.id().to_string(),
            pct,
        },
        GuardCmd::LimitPause(p, pct) => am_engine::GuardCommand::LimitPause {
            provider: p.id().to_string(),
            pct,
        },
        GuardCmd::RefreshLimits(p) => am_engine::GuardCommand::RefreshLimits(p.id().to_string()),
        GuardCmd::BannerAnswer(idx) => am_engine::GuardCommand::BannerAnswer(idx),
    }
}

pub fn map_guard_view(v: &am_engine::GuardView) -> GuardData {
    let agents = v
        .agents
        .iter()
        .map(|(id, a)| {
            (
                id.clone(),
                AgentGuard {
                    pause: a.pause.iter().copied().map(map_pause).collect(),
                    level: map_level(a.level),
                    counted: a.counted,
                    budget_limit: a.budget_limit,
                    limit_own: a.limit_own,
                    limit_group: a.limit_group.clone(),
                    limit_pct: a.limit_pct,
                    resumes_at: a.resumes_at.clone(),
                    inbox: a.inbox,
                    last_active: a.last_active.as_deref().map(clock_or_raw),
                    trip_rule: a.trip_rule.clone(),
                    trip_why: a.trip_why.clone(),
                    trip_since: a.trip_since.as_deref().map(clock_or_raw),
                },
            )
        })
        .collect();

    let limits = v
        .limits
        .iter()
        .map(|l| ProviderLimit {
            provider: Provider::from_id(&l.provider),
            status: map_status(l.status),
            plan: l.plan.clone(),
            read_ago: l.read_ago,
            source: l.source.clone(),
            warn_pct: l.warn_pct,
            pause_pct: l.pause_pct,
            windows: l
                .windows
                .iter()
                .map(|w| LimitWindow {
                    group: w.group.clone(),
                    window: w.window.clone(),
                    used_pct: w.used_pct,
                    resets_in: w.resets_in.clone(),
                    resets_at: w.resets_at.clone(),
                })
                .collect(),
        })
        .collect();

    let trips = v
        .trips
        .iter()
        .map(|t| Trip {
            time: clock_or_raw(&t.time),
            agent: t.agent.clone(),
            level: map_level(t.level),
            rule: t.rule.clone(),
            detail: t.detail.clone(),
        })
        .collect();

    GuardData {
        live: true,
        period: map_period(v.period),
        floor_limit: v.floor_limit,
        floor_used: v.floor_used,
        agent_default: v.agent_default,
        agents,
        limits,
        limit_warn: v.limit_warn,
        limit_pause: v.limit_pause,
        rules: BreakerRules {
            loop_n: v.rules.loop_n,
            storm_n: v.rules.storm_n,
            pingpong_n: v.rules.pingpong_n,
            repeat_n: v.rules.repeat_n,
            repeat_turns_n: v.rules.repeat_turns_n,
            spend_tokens: v.rules.spend_tokens,
        },
        trips,
        banner: v.banner.as_ref().map(|b| OrchBanner {
            reason: b.reason.clone(),
            card: b.card.clone(),
            options: b.options.clone(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn guard_view_and_commands_map_between_engine_and_ui_model() {
        let mut agents = HashMap::new();
        agents.insert(
            "lead".to_string(),
            am_engine::AgentGuardView {
                pause: vec![
                    am_core::queue::PauseKind::Budget,
                    am_core::queue::PauseKind::Constrain,
                    am_core::queue::PauseKind::Cancelled,
                ],
                level: am_core::breaker::BreakerLevel::Constrain,
                counted: Some(120_000),
                budget_limit: Some(600_000),
                limit_own: false,
                limit_group: None,
                limit_pct: Some(42),
                resumes_at: Some("14:00".into()),
                inbox: 2,
                last_active: Some("10:00".into()),
                trip_rule: Some("loop".into()),
                trip_why: Some("5 identical calls".into()),
                trip_since: Some("09:59".into()),
            },
        );
        let view = am_engine::GuardView {
            period: am_core::budget::BudgetPeriod::Daily,
            floor_limit: Some(4_000_000),
            floor_used: Some(120_000),
            agent_default: Some(600_000),
            agents,
            limits: vec![am_engine::ProviderLimitView {
                provider: "claude".into(),
                status: am_core::limits::LimitStatus::Ok,
                plan: Some("Max".into()),
                read_ago: Some(12),
                source: Some("statusline".into()),
                warn_pct: 80,
                pause_pct: 90,
                windows: vec![am_engine::LimitWindowView {
                    group: None,
                    window: "5h".into(),
                    used_pct: 42,
                    resets_in: "2 h".into(),
                    resets_at: Some("14:00".into()),
                }],
            }],
            limit_warn: 80,
            limit_pause: 90,
            rules: am_core::breaker::BreakerRules::default(),
            trips: vec![],
            banner: Some(am_engine::OrchBannerView {
                reason: "Orchestrator is constrained".into(),
                card: Some("APP-1".into()),
                options: vec!["Reset breaker".into()],
            }),
        };

        let d = map_guard_view(&view);
        assert!(d.live);
        assert_eq!(d.period, BudgetPeriod::Daily);
        assert_eq!(d.floor_limit, Some(4_000_000));
        assert_eq!(d.agent_default, Some(600_000));
        assert_eq!(d.agent("lead").unwrap().level, BreakerLevel::Constrain);
        assert_eq!(
            d.agent("lead").unwrap().pause,
            vec![
                PauseReason::Budget,
                PauseReason::Constrain,
                PauseReason::Cancelled,
            ]
        );
        assert_eq!(
            d.provider_limit(Provider::ClaudeCode).unwrap().status,
            LimitStatus::Ok
        );
        assert_eq!(d.banner.unwrap().card.as_deref(), Some("APP-1"));

        assert_eq!(
            map_guard_cmd(GuardCmd::Rule(RuleKey::Spend, 500_000)),
            am_engine::GuardCommand::Rule(am_core::breaker::RuleKey::Spend, 500_000)
        );
        assert_eq!(
            map_guard_cmd(GuardCmd::RefreshLimits(Provider::ClaudeCode)),
            am_engine::GuardCommand::RefreshLimits("claude".into())
        );
    }
}
