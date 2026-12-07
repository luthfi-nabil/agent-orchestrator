//! Connection requests: JSON files the orchestrator writes to ask the app for an automation
//! change (milestone 8, plan-m8.md section 1.3). Parsing is strict: an unknown field, an unknown
//! `op`, a bad `id` or a file over 16 KB refuses the whole request and nothing is applied.

use crate::automation::{
    MissionDraft, MissionPatch, Schedule, WebhookAuth, WebhookDraft, WebhookPatch,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const MAX_REQUEST_BYTES: usize = 16 * 1024;
pub const MAX_ID_LEN: usize = 64;

#[derive(Debug, Clone, PartialEq)]
pub enum ConnOp {
    MissionAdd(MissionDraft),
    MissionEdit {
        mission_id: String,
        patch: MissionPatch,
    },
    MissionRemove {
        mission_id: String,
    },
    WebhookAdd(WebhookDraft),
    WebhookEdit {
        webhook_id: String,
        patch: WebhookPatch,
    },
    WebhookRemove {
        webhook_id: String,
    },
    List,
}

impl ConnOp {
    pub fn name(&self) -> &'static str {
        match self {
            ConnOp::MissionAdd(_) => "mission.add",
            ConnOp::MissionEdit { .. } => "mission.edit",
            ConnOp::MissionRemove { .. } => "mission.remove",
            ConnOp::WebhookAdd(_) => "webhook.add",
            ConnOp::WebhookEdit { .. } => "webhook.edit",
            ConnOp::WebhookRemove { .. } => "webhook.remove",
            ConnOp::List => "list",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConnRequest {
    pub id: String,
    pub op: ConnOp,
}

/// A refused request: the reason, and the id (and op text) when they could be read, so a result
/// file can still be written.
#[derive(Debug, Clone, PartialEq)]
pub struct ConnRefusal {
    pub id: Option<String>,
    pub op: Option<String>,
    pub reason: String,
}

impl ConnRefusal {
    fn new(id: Option<&str>, op: Option<&str>, reason: impl Into<String>) -> Self {
        Self {
            id: id.map(str::to_owned),
            op: op.map(str::to_owned),
            reason: reason.into(),
        }
    }
}

/// Letters, digits, dot, dash, underscore; 1 to 64 characters.
pub fn valid_request_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_LEN
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ResultStatus {
    Applied,
    WaitingApproval,
    Refused,
}

/// The result file the app writes for each request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnResult {
    pub id: String,
    pub op: String,
    pub status: ResultStatus,
    pub reason: Option<String>,
    pub mission_id: Option<String>,
    pub webhook_id: Option<String>,
    /// For a webhook: `http://127.0.0.1:<port>/hook/<id>`. Never the secret.
    pub url: Option<String>,
    pub decided_at: String,
}

impl ConnResult {
    pub fn new(id: &str, op: &str, status: ResultStatus) -> Self {
        Self {
            id: id.to_owned(),
            op: op.to_owned(),
            status,
            reason: None,
            mission_id: None,
            webhook_id: None,
            url: None,
            decided_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        }
    }
    pub fn refused(id: &str, op: &str, reason: impl Into<String>) -> Self {
        let mut r = Self::new(id, op, ResultStatus::Refused);
        r.reason = Some(reason.into());
        r
    }
    pub fn from_refusal(r: &ConnRefusal) -> Self {
        Self::refused(
            r.id.as_deref().unwrap_or("unknown"),
            r.op.as_deref().unwrap_or("unknown"),
            r.reason.clone(),
        )
    }
}

const MISSION_FIELDS: &[&str] = &["label", "to", "body", "everyMinutes", "weekly", "enabled"];
const WEBHOOK_FIELDS: &[&str] = &[
    "name",
    "description",
    "to",
    "prompt",
    "auth",
    "hold",
    "enabled",
];

/// Parse one request file's text. See the module doc for what refuses it.
pub fn parse_request(text: &str) -> Result<ConnRequest, ConnRefusal> {
    if text.len() > MAX_REQUEST_BYTES {
        return Err(ConnRefusal::new(
            None,
            None,
            format!("a request is at most {} KB", MAX_REQUEST_BYTES / 1024),
        ));
    }
    let v: Value = serde_json::from_str(text)
        .map_err(|e| ConnRefusal::new(None, None, format!("not valid JSON: {e}")))?;
    let Value::Object(top) = v else {
        return Err(ConnRefusal::new(None, None, "a request is a JSON object"));
    };
    // The id first, so every later refusal can name it.
    let id = match top.get("id") {
        Some(Value::String(s)) if valid_request_id(s) => s.clone(),
        Some(_) => {
            return Err(ConnRefusal::new(
                None,
                None,
                "id must be 1 to 64 letters, digits, dot, dash or underscore",
            ))
        }
        None => return Err(ConnRefusal::new(None, None, "id is missing")),
    };
    let op_text = match top.get("op") {
        Some(Value::String(s)) => s.clone(),
        _ => return Err(ConnRefusal::new(Some(&id), None, "op is missing")),
    };
    let fail = |reason: String| ConnRefusal::new(Some(&id), Some(&op_text), reason);

    let (allowed_top, op): (&[&str], _) = match op_text.as_str() {
        "mission.add" => (&["id", "op", "mission"], Kind::MissionAdd),
        "mission.edit" => (&["id", "op", "missionId", "mission"], Kind::MissionEdit),
        "mission.remove" => (&["id", "op", "missionId"], Kind::MissionRemove),
        "webhook.add" => (&["id", "op", "webhook"], Kind::WebhookAdd),
        "webhook.edit" => (&["id", "op", "webhookId", "webhook"], Kind::WebhookEdit),
        "webhook.remove" => (&["id", "op", "webhookId"], Kind::WebhookRemove),
        "list" => (&["id", "op"], Kind::List),
        other => return Err(fail(format!("unknown op \"{other}\""))),
    };
    if let Some(k) = top.keys().find(|k| !allowed_top.contains(&k.as_str())) {
        return Err(fail(format!("unknown field \"{k}\"")));
    }

    let kind = match op {
        Kind::List => ConnOp::List,
        Kind::MissionRemove => ConnOp::MissionRemove {
            mission_id: string_field(&top, "missionId").map_err(fail)?,
        },
        Kind::WebhookRemove => ConnOp::WebhookRemove {
            webhook_id: string_field(&top, "webhookId").map_err(fail)?,
        },
        Kind::MissionAdd => {
            let m = object_field(&top, "mission", MISSION_FIELDS).map_err(fail)?;
            ConnOp::MissionAdd(mission_draft(&m).map_err(fail)?)
        }
        Kind::MissionEdit => {
            let m = object_field(&top, "mission", MISSION_FIELDS).map_err(fail)?;
            ConnOp::MissionEdit {
                mission_id: string_field(&top, "missionId").map_err(fail)?,
                patch: mission_patch(&m).map_err(fail)?,
            }
        }
        Kind::WebhookAdd => {
            let w = object_field(&top, "webhook", WEBHOOK_FIELDS).map_err(fail)?;
            ConnOp::WebhookAdd(webhook_draft(&w).map_err(fail)?)
        }
        Kind::WebhookEdit => {
            let w = object_field(&top, "webhook", WEBHOOK_FIELDS).map_err(fail)?;
            ConnOp::WebhookEdit {
                webhook_id: string_field(&top, "webhookId").map_err(fail)?,
                patch: webhook_patch(&w).map_err(fail)?,
            }
        }
    };
    Ok(ConnRequest { id, op: kind })
}

enum Kind {
    MissionAdd,
    MissionEdit,
    MissionRemove,
    WebhookAdd,
    WebhookEdit,
    WebhookRemove,
    List,
}

fn string_field(o: &Map<String, Value>, key: &str) -> Result<String, String> {
    match o.get(key) {
        Some(Value::String(s)) if !s.trim().is_empty() => Ok(s.clone()),
        Some(_) => Err(format!("{key} must be a non-empty string")),
        None => Err(format!("{key} is missing")),
    }
}

fn object_field(
    top: &Map<String, Value>,
    key: &str,
    allowed: &[&str],
) -> Result<Map<String, Value>, String> {
    let Some(Value::Object(o)) = top.get(key) else {
        return Err(format!("{key} is missing or not an object"));
    };
    if let Some(k) = o.keys().find(|k| !allowed.contains(&k.as_str())) {
        return Err(format!("unknown field \"{key}.{k}\""));
    }
    Ok(o.clone())
}

fn opt_string(o: &Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match o.get(key) {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("{key} must be a string")),
    }
}

fn opt_bool(o: &Map<String, Value>, key: &str) -> Result<Option<bool>, String> {
    match o.get(key) {
        None => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(format!("{key} must be true or false")),
    }
}

/// `everyMinutes` or `weekly`, not both.
fn schedule_of(o: &Map<String, Value>) -> Result<Option<Schedule>, String> {
    let every = o.get("everyMinutes");
    let weekly = o.get("weekly");
    match (every, weekly) {
        (None, None) => Ok(None),
        (Some(_), Some(_)) => Err("give everyMinutes or weekly, not both".into()),
        (Some(v), None) => {
            let n = v
                .as_u64()
                .filter(|n| *n <= u64::from(u32::MAX))
                .ok_or("everyMinutes must be a whole number")?;
            Ok(Some(Schedule::Interval {
                every_minutes: n as u32,
            }))
        }
        (None, Some(Value::Object(w))) => {
            if let Some(k) = w.keys().find(|k| !["days", "minute"].contains(&k.as_str())) {
                return Err(format!("unknown field \"weekly.{k}\""));
            }
            let days = w
                .get("days")
                .and_then(Value::as_array)
                .ok_or("weekly.days must be a list of numbers 0 to 6")?
                .iter()
                .map(|d| {
                    d.as_u64()
                        .filter(|d| *d <= 255)
                        .map(|d| d as u8)
                        .ok_or("weekly.days must be a list of numbers 0 to 6")
                })
                .collect::<Result<Vec<u8>, _>>()?;
            let minute = w
                .get("minute")
                .and_then(Value::as_u64)
                .filter(|m| *m <= u64::from(u32::MAX))
                .ok_or("weekly.minute must be a whole number")? as u32;
            Ok(Some(Schedule::Weekly { days, minute }))
        }
        (None, Some(_)) => Err("weekly must be an object with days and minute".into()),
    }
}

fn mission_draft(o: &Map<String, Value>) -> Result<MissionDraft, String> {
    let schedule = schedule_of(o)?.ok_or("give everyMinutes or weekly")?;
    let d = MissionDraft {
        label: string_field(o, "label")?,
        to: opt_string(o, "to")?.unwrap_or_default(),
        body: string_field(o, "body")?,
        schedule,
        enabled: opt_bool(o, "enabled")?.unwrap_or(true),
    };
    d.validate().map_err(|e| invalid(&e))
}

fn mission_patch(o: &Map<String, Value>) -> Result<MissionPatch, String> {
    let p = MissionPatch {
        label: opt_string(o, "label")?,
        to: opt_string(o, "to")?,
        body: opt_string(o, "body")?,
        schedule: schedule_of(o)?.map(Schedule::normalized),
        enabled: opt_bool(o, "enabled")?,
    };
    if let Some(s) = &p.schedule {
        s.validate().map_err(|e| invalid(&e))?;
    }
    if p.is_empty() {
        return Err("the edit changes nothing".into());
    }
    Ok(p)
}

fn auth_of(o: &Map<String, Value>) -> Result<Option<WebhookAuth>, String> {
    match opt_string(o, "auth")? {
        None => Ok(None),
        Some(s) => WebhookAuth::parse(&s)
            .map(Some)
            .ok_or_else(|| format!("auth must be bearer, header or hmac, not \"{s}\"")),
    }
}

fn webhook_draft(o: &Map<String, Value>) -> Result<WebhookDraft, String> {
    let d = WebhookDraft {
        name: string_field(o, "name")?,
        description: opt_string(o, "description")?.unwrap_or_default(),
        to: opt_string(o, "to")?.unwrap_or_default(),
        prompt: string_field(o, "prompt")?,
        auth: auth_of(o)?.unwrap_or_default(),
        hold: opt_bool(o, "hold")?.unwrap_or(false),
        enabled: opt_bool(o, "enabled")?.unwrap_or(true),
    };
    d.validate().map_err(|e| invalid(&e))
}

fn webhook_patch(o: &Map<String, Value>) -> Result<WebhookPatch, String> {
    let p = WebhookPatch {
        name: opt_string(o, "name")?,
        description: opt_string(o, "description")?,
        to: opt_string(o, "to")?,
        prompt: opt_string(o, "prompt")?,
        auth: auth_of(o)?,
        hold: opt_bool(o, "hold")?,
        enabled: opt_bool(o, "enabled")?,
    };
    if p.is_empty() {
        return Err("the edit changes nothing".into());
    }
    Ok(p)
}

fn invalid(e: &crate::Error) -> String {
    match e {
        crate::Error::Invalid(s) => s.clone(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(s: &str) -> ConnRequest {
        parse_request(s).unwrap_or_else(|e| panic!("{e:?}"))
    }
    fn refused(s: &str) -> ConnRefusal {
        parse_request(s).unwrap_err()
    }

    #[test]
    fn plan_examples_parse() {
        let r = ok(r#"{ "id": "r1", "op": "mission.add",
                 "mission": { "label": "Board update", "to": "lead", "body": "Run your board update.", "everyMinutes": 720 } }"#);
        assert_eq!(r.id, "r1");
        let ConnOp::MissionAdd(d) = r.op else {
            panic!()
        };
        assert_eq!(d.schedule, Schedule::Interval { every_minutes: 720 });

        let r = ok(r#"{ "id": "r2", "op": "mission.add",
                 "mission": { "label": "Standup", "to": "lead", "body": "x", "weekly": { "days": [5,1,1], "minute": 540 } } }"#);
        let ConnOp::MissionAdd(d) = r.op else {
            panic!()
        };
        assert_eq!(
            d.schedule,
            Schedule::Weekly {
                days: vec![1, 5],
                minute: 540
            }
        );

        assert!(matches!(
            ok(r#"{ "id": "r3", "op": "mission.edit", "missionId": "m_8f3a1c", "mission": { "enabled": false } }"#).op,
            ConnOp::MissionEdit { .. }
        ));
        assert!(matches!(
            ok(r#"{ "id": "r4", "op": "mission.remove", "missionId": "m_8f3a1c" }"#).op,
            ConnOp::MissionRemove { .. }
        ));
        let ConnOp::WebhookAdd(w) = ok(
            r#"{ "id": "r5", "op": "webhook.add",
                 "webhook": { "name": "Support desk", "to": "lead", "prompt": "Draft a reply.", "auth": "bearer", "hold": false } }"#,
        )
        .op
        else {
            panic!()
        };
        assert_eq!(w.auth, WebhookAuth::Bearer);
        assert!(matches!(
            ok(r#"{ "id": "r6", "op": "webhook.edit", "webhookId": "wh_c41d7e90ab12", "webhook": { "to": "api-dev" } }"#).op,
            ConnOp::WebhookEdit { .. }
        ));
        assert!(matches!(
            ok(r#"{ "id": "r7", "op": "webhook.remove", "webhookId": "wh_c41d7e90ab12" }"#).op,
            ConnOp::WebhookRemove { .. }
        ));
        assert_eq!(ok(r#"{ "id": "r8", "op": "list" }"#).op, ConnOp::List);
    }

    #[test]
    fn unknown_op_is_refused_with_its_id() {
        for op in ["slack.set", "defaults.set", "webhook.rotateSecret", "nope"] {
            let r = refused(&format!(r#"{{"id":"x1","op":"{op}"}}"#));
            assert_eq!(r.id.as_deref(), Some("x1"));
            assert_eq!(r.op.as_deref(), Some(op));
            assert!(r.reason.contains("unknown op"), "{}", r.reason);
        }
    }

    #[test]
    fn unknown_fields_are_refused_at_every_level() {
        let base = |extra: &str| {
            format!(
                r#"{{"id":"a","op":"mission.add",{extra}"mission":{{"label":"L","body":"b","everyMinutes":60}}}}"#
            )
        };
        assert!(refused(&base(r#""source":"x","#)).reason.contains("source"));
        assert!(refused(&base(r#""schema":1,"#)).reason.contains("schema"));
        for f in ["mode", "guardrails", "zone"] {
            let s = format!(
                r#"{{"id":"a","op":"mission.add","mission":{{"label":"L","body":"b","everyMinutes":60,"{f}":1}}}}"#
            );
            assert!(refused(&s).reason.contains(f), "{f}");
        }
        // the target temp:<agent id> is not in version 1
        let s =
            r#"{"id":"a","op":"webhook.add","webhook":{"name":"n","prompt":"p","to":"temp:abc"}}"#;
        assert!(parse_request(s).is_err());
        let s = r#"{"id":"a","op":"mission.add","mission":{"label":"L","body":"b","weekly":{"days":[1],"minute":5,"tz":1}}}"#;
        assert!(refused(s).reason.contains("weekly.tz"));
        // a field of the wrong op
        let s = r#"{"id":"a","op":"mission.remove","missionId":"m","mission":{}}"#;
        assert!(refused(s).reason.contains("mission"));
    }

    #[test]
    fn id_rule_and_size() {
        assert!(refused(r#"{"op":"list"}"#).id.is_none());
        for bad in ["", "a b", "a/b", &"x".repeat(65)] {
            let s = format!(r#"{{"id":"{bad}","op":"list"}}"#);
            assert!(parse_request(&s).is_err(), "{bad:?}");
        }
        assert!(parse_request(&format!(r#"{{"id":"{}","op":"list"}}"#, "x".repeat(64))).is_ok());
        assert!(parse_request(r#"{"id":"a.b-c_9","op":"list"}"#).is_ok());
        let big = format!(
            r#"{{"id":"a","op":"mission.add","mission":{{"label":"L","body":"{}","everyMinutes":60}}}}"#,
            "x".repeat(MAX_REQUEST_BYTES)
        );
        assert!(refused(&big).reason.contains("16 KB"));
        assert!(refused("not json").reason.contains("JSON"));
        assert!(refused("[1]").reason.contains("object"));
    }

    #[test]
    fn rule_violations_are_refused_whole() {
        let m = |inner: &str| {
            format!(
                r#"{{"id":"a","op":"mission.add","mission":{{"label":"L","body":"b",{inner}}}}}"#
            )
        };
        assert!(refused(&m(r#""everyMinutes":14"#)).reason.contains("15"));
        assert!(refused(&m(r#""everyMinutes":10081"#))
            .reason
            .contains("10080"));
        assert!(
            refused(&m(r#""everyMinutes":60,"weekly":{"days":[1],"minute":1}"#))
                .reason
                .contains("not both")
        );
        assert!(refused(&m(r#""enabled":true"#))
            .reason
            .contains("everyMinutes or weekly"));
        assert!(refused(&m(r#""weekly":{"days":[9],"minute":1}"#))
            .reason
            .contains("0 (Sunday)"));
        let e = r#"{"id":"a","op":"mission.edit","missionId":"m","mission":{}}"#;
        assert!(refused(e).reason.contains("changes nothing"));
        let w =
            r#"{"id":"a","op":"webhook.add","webhook":{"name":"n","prompt":"p","auth":"basic"}}"#;
        assert!(refused(w).reason.contains("bearer, header or hmac"));
    }

    #[test]
    fn result_shape() {
        let mut r = ConnResult::new("r1", "webhook.add", ResultStatus::WaitingApproval);
        r.webhook_id = Some("wh_1".into());
        r.url = Some("http://127.0.0.1:4319/hook/wh_1".into());
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["status"], "waiting-approval");
        assert_eq!(v["webhookId"], "wh_1");
        assert!(v["reason"].is_null() && v["missionId"].is_null());
        assert!(v.get("secret").is_none());
        let back: ConnResult = serde_json::from_value(v).unwrap();
        assert_eq!(back, r);
        let rf = ConnResult::from_refusal(&refused(r#"{"id":"q","op":"slack.set"}"#));
        assert_eq!(rf.status, ResultStatus::Refused);
        assert_eq!(rf.id, "q");
    }
}
