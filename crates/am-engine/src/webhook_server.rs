//! The webhook listener (milestone 8, plan-m8.md section 1.6). One blocking `tiny_http` server for
//! the whole app, bound to `127.0.0.1:<port>` and to no other address. It runs on helper threads
//! and never touches a floor: a request becomes a [`WebhookCall`] that the engine thread hands to
//! the floor owning the webhook (`WebhookHub::pump`); the floor's [`WebhookReply`] goes back to the
//! caller. The listener runs only while some webhook is switched on.

use crate::floor::Floor;
use std::collections::HashMap;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// A body over this size is answered `413` (the check order is the floor's job).
pub const MAX_BODY: usize = 64 * 1024;
/// How long a caller waits for the floor's answer.
const REPLY_WAIT: Duration = Duration::from_secs(10);
const RETRY_BIND: Duration = Duration::from_secs(5);
const SETTINGS_EVERY: Duration = Duration::from_secs(1);

/// One request for a webhook, already parsed.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WebhookCall {
    pub id: String,
    /// `Some(card key)` for `GET /hook/<id>/status/<card key>`.
    pub status_card: Option<String>,
    /// Header names in lower case.
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
    /// The body was over the limit and was not read.
    pub too_large: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WebhookReply {
    pub status: u16,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(
    tag = "type",
    content = "data",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ListenerState {
    /// No webhook is switched on.
    #[default]
    Off,
    Listening {
        port: u16,
    },
    /// The port could not be bound (in use, not allowed); the app takes no other port.
    Failed {
        port: u16,
        reason: String,
    },
}

pub struct Pending {
    pub call: WebhookCall,
    pub reply: Sender<WebhookReply>,
}

pub struct WebhookServer {
    stop: Arc<AtomicBool>,
    rx: Receiver<Pending>,
    join: Option<JoinHandle<()>>,
    port: u16,
}

impl WebhookServer {
    /// Bind `127.0.0.1:<port>`. Port 0 takes any free port (tests); see [`Self::port`].
    pub fn start(port: u16) -> Result<Self, String> {
        let server = tiny_http::Server::http(("127.0.0.1", port)).map_err(|e| e.to_string())?;
        let port = server
            .server_addr()
            .to_ip()
            .map(|a| a.port())
            .unwrap_or(port);
        let (tx, rx) = channel::<Pending>();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let join = std::thread::Builder::new()
            .name("am-webhooks".into())
            .spawn(move || {
                while !flag.load(Ordering::Acquire) {
                    match server.recv_timeout(Duration::from_millis(100)) {
                        Ok(Some(req)) => {
                            let tx = tx.clone();
                            // One short thread per request: a slow caller blocks nobody else.
                            // harmless: a hook must never fail the CLI that called it
                            let _ = std::thread::Builder::new()
                                .name("am-webhook-req".into())
                                .spawn(move || serve(req, tx));
                        }
                        Ok(None) => {}
                        Err(_) => break,
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            stop,
            rx,
            join: Some(join),
            port,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Requests that arrived since the last call.
    pub fn poll(&self) -> Vec<Pending> {
        let mut v = vec![];
        while let Ok(p) = self.rx.try_recv() {
            v.push(p);
        }
        v
    }
}

impl Drop for WebhookServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(j) = self.join.take() {
            // harmless: the thread already ended
            let _ = j.join();
        }
    }
}

fn json_header() -> tiny_http::Header {
    tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).unwrap()
}

fn answer(req: tiny_http::Request, status: u16, body: String) {
    let r = tiny_http::Response::from_string(body)
        .with_status_code(status)
        .with_header(json_header());
    // harmless: the client went away
    let _ = req.respond(r);
}

fn name_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 80
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// `/hook/<id>` or `/hook/<id>/status/<card>`: the id and the card key.
fn route(path: &str) -> Option<(String, Option<String>)> {
    let rest = path.strip_prefix("/hook/")?;
    let mut parts = rest.split('/');
    let id = parts.next()?;
    if !name_ok(id) {
        return None;
    }
    match (parts.next(), parts.next(), parts.next()) {
        (None, _, _) => Some((id.to_owned(), None)),
        (Some("status"), Some(card), None) if name_ok(card) => {
            Some((id.to_owned(), Some(card.to_owned())))
        }
        _ => None,
    }
}

fn serve(mut req: tiny_http::Request, tx: Sender<Pending>) {
    let path = req.url().split('?').next().unwrap_or("").to_owned();
    let Some((id, status_card)) = route(&path) else {
        return answer(req, 404, r#"{"error":"not found"}"#.into());
    };
    let wanted = if status_card.is_some() {
        tiny_http::Method::Get
    } else {
        tiny_http::Method::Post
    };
    if *req.method() != wanted {
        return answer(req, 405, r#"{"error":"method not allowed"}"#.into());
    }
    let mut headers = HashMap::new();
    for h in req.headers() {
        headers.insert(
            h.field.as_str().as_str().to_ascii_lowercase(),
            h.value.as_str().to_owned(),
        );
    }
    let declared = req.body_length().unwrap_or(0);
    let mut too_large = declared > MAX_BODY;
    let mut body = Vec::new();
    if !too_large && status_card.is_none() {
        let mut limited = req.as_reader().take(MAX_BODY as u64 + 1);
        if limited.read_to_end(&mut body).is_err() {
            return answer(req, 400, r#"{"error":"unreadable body"}"#.into());
        }
        if body.len() > MAX_BODY {
            too_large = true;
            body.clear();
        }
    }
    let (rtx, rrx) = channel();
    let call = WebhookCall {
        id,
        status_card,
        headers,
        body,
        too_large,
    };
    if tx.send(Pending { call, reply: rtx }).is_err() {
        return answer(req, 503, r#"{"error":"app is closing"}"#.into());
    }
    match rrx.recv_timeout(REPLY_WAIT) {
        Ok(r) => answer(req, r.status, r.body),
        Err(_) => answer(req, 503, r#"{"error":"no answer in time"}"#.into()),
    }
}

/// Owned by the engine thread: starts and stops the listener, moves calls to floors.
pub struct WebhookHub {
    server: Option<WebhookServer>,
    state: Arc<Mutex<ListenerState>>,
    last_bind: Option<Instant>,
    last_settings: Option<Instant>,
    port: u16,
    /// Tests fix a port; the app reads it from `app.json`.
    fixed_port: Option<u16>,
}

impl WebhookHub {
    pub fn new(state: Arc<Mutex<ListenerState>>) -> Self {
        Self {
            server: None,
            state,
            last_bind: None,
            last_settings: None,
            port: am_core::automation::DEFAULT_WEBHOOK_PORT,
            fixed_port: None,
        }
    }

    pub fn with_port(mut self, port: u16) -> Self {
        self.fixed_port = Some(port);
        self
    }

    fn set(&self, s: ListenerState) {
        *self.state.lock().unwrap() = s;
    }

    /// The port the listener is bound to, when it is.
    pub fn bound_port(&self) -> Option<u16> {
        self.server.as_ref().map(WebhookServer::port)
    }

    /// Start, stop or restart the listener, then answer the calls that came in.
    pub fn pump(&mut self, floors: &mut [(String, Floor)]) {
        let wanted = floors.iter().any(|(_, f)| f.has_live_webhook());
        if self
            .last_settings
            .is_none_or(|t| t.elapsed() >= SETTINGS_EVERY)
        {
            self.last_settings = Some(Instant::now());
            if let Some(p) = self.fixed_port {
                self.port = p;
            } else if let Some((_, f)) = floors.iter().find(|(_, f)| f.has_live_webhook()) {
                self.port = f.automations.port();
            }
        }
        if !wanted {
            if self.server.take().is_some() || *self.state.lock().unwrap() != ListenerState::Off {
                self.set(ListenerState::Off);
            }
            self.last_bind = None;
            return;
        }
        if self
            .server
            .as_ref()
            .is_some_and(|s| self.port != 0 && s.port() != self.port)
        {
            // The port changed: restart on the new one.
            self.server = None;
            self.last_bind = None;
        }
        if self.server.is_none() && self.last_bind.is_none_or(|t| t.elapsed() >= RETRY_BIND) {
            self.last_bind = Some(Instant::now());
            match WebhookServer::start(self.port) {
                Ok(s) => {
                    self.set(ListenerState::Listening { port: s.port() });
                    self.server = Some(s);
                }
                Err(reason) => {
                    let new = ListenerState::Failed {
                        port: self.port,
                        reason,
                    };
                    if *self.state.lock().unwrap() != new {
                        self.set(new);
                    }
                }
            }
        }
        let Some(server) = &self.server else {
            return;
        };
        for p in server.poll() {
            let r = match floors.iter_mut().find(|(_, f)| f.has_webhook(&p.call.id)) {
                Some((_, f)) => f.webhook_call(&p.call),
                None => WebhookReply {
                    status: 404,
                    body: r#"{"error":"unknown webhook"}"#.into(),
                },
            };
            // harmless: the receiver is gone, so nobody is waiting for it
            let _ = p.reply.send(r);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_are_the_two_documented_shapes() {
        assert_eq!(route("/hook/wh_ab12"), Some(("wh_ab12".into(), None)));
        assert_eq!(
            route("/hook/wh_ab12/status/AMN-4"),
            Some(("wh_ab12".into(), Some("AMN-4".into())))
        );
        assert_eq!(route("/hook/"), None);
        assert_eq!(route("/other"), None);
        assert_eq!(route("/hook/a/b"), None);
        assert_eq!(route("/hook/a/status/b/c"), None);
        assert_eq!(route("/hook/a b"), None);
    }
}
