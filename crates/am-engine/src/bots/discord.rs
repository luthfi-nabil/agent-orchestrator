//! Gateway v10 with a dedicated heartbeat and immediate interaction deferral.
use super::{
    api::{BotSecret, Credentials},
    commands,
    transport::*,
};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{sync::mpsc, time::timeout};
use tokio_tungstenite::{connect_async, tungstenite::Message};

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;
struct Api {
    root: &'static str,
    http: reqwest::Client,
    secret: BotSecret,
    app: String,
}

fn required<'a>(v: &'a Value, key: &str) -> Response<&'a str> {
    v[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or(Failure::Configuration)
}
fn digits(id: &str) -> bool {
    !id.is_empty() && id.len() <= 20 && id.bytes().all(|v| v.is_ascii_digit())
}

fn command(name: &str) -> Value {
    let options = match name {
        "use" => vec!["project"],
        "agent" | "queue" => vec!["agent"],
        "send" => vec!["agent", "text"],
        "ask" => vec!["text"],
        "cancel" => vec!["item"],
        _ => vec![],
    };
    let fields: Vec<_> = options
        .into_iter()
        .map(|n| json!({"name":n,"description":n,"type":3,"required":true}))
        .collect();
    json!({"name":name,"type":1,"description":format!("Agent Monitor /{name}"),"contexts":[1],"options":fields})
}
fn line(data: &Value) -> String {
    let name = data["name"].as_str().unwrap_or_default();
    let mut result = format!("/{name}");
    let schema = command(name);
    let options = data["options"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    for spec in schema["options"].as_array().unwrap() {
        let Some(value) = options
            .iter()
            .find(|v| v["name"] == spec["name"] && v["type"] == 3)
            .and_then(|v| v["value"].as_str())
            .filter(|s| !s.trim().is_empty() && (spec["name"] == "text" || !s.contains('"')))
        else {
            return format!("/{name}");
        };
        result.push(' ');
        if spec["name"] == "agent" && name == "send" {
            result.push_str(&format!("\"{value}\""));
        } else {
            result.push_str(value)
        }
    }
    result
}

impl Api {
    async fn rest(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
        auth: bool,
    ) -> Response<Value> {
        let mut r = self.http.request(method, format!("{}{path}", self.root));
        if auth {
            r = r.header("Authorization", format!("Bot {}", self.secret.expose()));
        }
        if let Some(b) = body {
            r = r.json(&b);
        }
        let res = r.send().await.map_err(|_| Failure::Network)?;
        let status = res.status().as_u16();
        if status == 204 {
            return Ok(Value::Null);
        }
        let data = res.json::<Value>().await.unwrap_or(Value::Null);
        match status {
            200..=299 => Ok(data),
            401 => Err(Failure::Rejected),
            403 => Err(Failure::Scope),
            429 => Err(Failure::RetryAfter(
                data["retry_after"].as_f64().unwrap_or(1.).ceil() as u64,
            )),
            400..=499 => Err(Failure::Configuration),
            _ => Err(Failure::Network),
        }
    }
    async fn get(&self, path: &str) -> Response<Value> {
        self.rest(reqwest::Method::GET, path, None, true).await
    }
    async fn register(&self) -> Response<()> {
        let path = format!("/applications/{}/commands", self.app);
        let old = self.get(&path).await?;
        let existing = old.as_array().ok_or(Failure::Configuration)?;
        for name in commands::help(true)
            .lines()
            .filter_map(|l| l.strip_prefix('/'))
            .filter_map(|l| l.split_whitespace().next())
        {
            let desired = command(name);
            if let Some(found) = existing
                .iter()
                .find(|v| v["name"] == name && v["type"] == 1)
            {
                if found["description"] != desired["description"] {
                    return Err(Failure::Conflict);
                }
                if found["contexts"] == json!([1])
                    && found["options"].as_array().map(Vec::len).unwrap_or(0)
                        == desired["options"].as_array().unwrap().len()
                {
                    continue;
                }
            }
            self.rest(reqwest::Method::POST, &path, Some(desired), true)
                .await?;
        }
        Ok(())
    }
    fn interaction(&self, d: &Value) -> Option<Inbound> {
        if d["application_id"] != self.app || d["type"] != 2 || d["data"]["type"] != 1 {
            return None;
        }
        let event = d["id"].as_str()?.to_owned();
        let stamp = event.parse::<u64>().ok()?;
        let user = &d["user"];
        let sender = user["id"].as_str().unwrap_or_default().to_owned();
        let dm = d["channel"]["id"].as_str().unwrap_or_default().to_owned();
        let private = d["context"] == 1
            && d["channel"]["type"] == 1
            && d.get("guild_id").is_none()
            && d.get("member").is_none()
            && digits(&dm)
            && digits(&sender)
            && d["channel_id"] == dm;
        Some(Inbound {
            installation: self.app.clone(),
            event,
            fingerprint: None,
            created: Some((((stamp >> 22) + 1420070400000) / 1000) as i64),
            peer: sender.clone(),
            sender,
            username: user["username"].as_str().map(str::to_owned),
            human: user["bot"] != true && user["system"] != true,
            private,
            dm,
            payload: Payload::Command(line(&d["data"])),
            cursor: None,
        })
    }
    async fn defer(&self, d: &Value, event: &Inbound) -> Response<BotSecret> {
        let key = required(d, "token")?;
        if !key
            .bytes()
            .all(|v| v.is_ascii_alphanumeric() || b"._-".contains(&v))
        {
            return Err(Failure::Configuration);
        }
        self.rest(
            reqwest::Method::POST,
            &format!("/interactions/{}/{key}/callback", event.event),
            Some(json!({"type":5})),
            false,
        )
        .await?;
        Ok(BotSecret::new(key.into()))
    }
}

#[derive(Default, Clone)]
struct Resume {
    url: String,
    session: String,
    sequence: Option<u64>,
}
fn gateway_url(raw: &str) -> Response<String> {
    let url = reqwest::Url::parse(raw).map_err(|_| Failure::Configuration)?;
    let host = url.host_str().unwrap_or_default();
    if url.scheme() != "wss"
        || !(host == "gateway.discord.gg" || host.ends_with(".discord.gg"))
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(Failure::Configuration);
    }
    Ok(format!("wss://{host}/?v=10&encoding=json"))
}
fn close_reason(code: u16, resume: &mut Resume) -> Failure {
    match code {
        4004 => Failure::Rejected,
        4010..=4014 => Failure::Configuration,
        4007 | 4009 | 1000 | 1001 => {
            *resume = Resume::default();
            Failure::Network
        }
        4008 => Failure::RetryAfter(5),
        _ => Failure::Network,
    }
}

type Tickets = Arc<Mutex<HashMap<String, (String, BotSecret, Instant)>>>;
type Session = Arc<Mutex<Resume>>;
type Events = mpsc::Sender<Response<Inbound>>;
struct Gateway {
    api: Arc<Api>,
    resume: Session,
    tickets: Tickets,
    events: Events,
}
async fn send(socket: &mut Socket, msg: Value) -> Response<()> {
    socket
        .send(Message::text(msg.to_string()))
        .await
        .map_err(|_| Failure::Network)
}
async fn read(socket: &mut Socket, state: &Session) -> Response<Value> {
    loop {
        match socket
            .next()
            .await
            .ok_or(Failure::Network)?
            .map_err(|_| Failure::Network)?
        {
            Message::Text(txt) => return serde_json::from_str(&txt).map_err(|_| Failure::Network),
            Message::Close(Some(frame)) => {
                return Err(close_reason(frame.code.into(), &mut state.lock().unwrap()))
            }
            Message::Close(None) => return Err(Failure::Network),
            Message::Ping(_) => socket.flush().await.map_err(|_| Failure::Network)?,
            _ => {}
        }
    }
}

impl Gateway {
    async fn run(
        &self,
        mut socket: Socket,
        ready: tokio::sync::oneshot::Sender<()>,
    ) -> Response<()> {
        let hello = read(&mut socket, &self.resume).await?;
        if hello["op"] != 10 {
            return Err(Failure::Network);
        }
        let period = hello["d"]["heartbeat_interval"]
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or(Failure::Network)?;
        let mut timer = tokio::time::interval(Duration::from_millis(period));
        let saved = self.resume.lock().unwrap().clone();
        let login = if saved.session.is_empty() {
            json!({"op":2,"d":{"token":self.api.secret.expose(),"intents":0,"properties":{"os":std::env::consts::OS,"browser":"AgentMonitor","device":"AgentMonitor"}}})
        } else {
            json!({"op":6,"d":{"token":self.api.secret.expose(),"session_id":saved.session,"seq":saved.sequence}})
        };
        send(&mut socket, login).await?;
        let mut ack = true;
        let mut notify = Some(ready);
        loop {
            let packet = tokio::select! {
                _=timer.tick()=>{if !ack{return Err(Failure::Network);} json!({"op":1})},
                result=read(&mut socket,&self.resume)=>result?,
            };
            let data = &packet["d"];
            match packet["op"].as_i64() {
                Some(1) => {
                    ack = false;
                    let seq = self.resume.lock().unwrap().sequence;
                    send(&mut socket, json!({"op":1,"d":seq})).await?;
                }
                Some(11) => ack = true,
                Some(7) => return Err(Failure::Network),
                Some(9) => {
                    if data != true {
                        *self.resume.lock().unwrap() = Resume::default();
                    }
                    return Err(Failure::Network);
                }
                Some(0) => {
                    match packet["t"].as_str() {
                        Some("READY") => {
                            if data["application"]["id"] != self.api.app {
                                return Err(Failure::Rejected);
                            }
                            let mut state = self.resume.lock().unwrap();
                            state.session = required(data, "session_id")?.into();
                            state.url = gateway_url(required(data, "resume_gateway_url")?)?;
                        }
                        Some("RESUMED") => {}
                        Some("INTERACTION_CREATE") => {
                            if let Some(event) = self.api.interaction(data) {
                                if event.private && event.human {
                                    let secret = timeout(
                                        Duration::from_millis(2400),
                                        self.api.defer(data, &event),
                                    )
                                    .await
                                    .map_err(|_| Failure::Ambiguous)??;
                                    let mut tickets = self.tickets.lock().unwrap();
                                    tickets.retain(|_, (_, _, time)| {
                                        time.elapsed() < Duration::from_secs(840)
                                    });
                                    if tickets.len() >= 2048 {
                                        return Err(Failure::Network);
                                    }
                                    tickets.insert(
                                        event.event.clone(),
                                        (event.dm.clone(), secret, Instant::now()),
                                    );
                                }
                                self.events
                                    .try_send(Ok(event))
                                    .map_err(|_| Failure::Network)?;
                            }
                        }
                        _ => {}
                    }
                    self.resume.lock().unwrap().sequence = packet["s"].as_u64();
                    if matches!(packet["t"].as_str(), Some("READY" | "RESUMED")) {
                        if let Some(tx) = notify.take() {
                            let _ = tx.send(());
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

pub(super) struct Client {
    root: &'static str,
    api: Option<Arc<Api>>,
    resume: Session,
    tickets: Tickets,
    rx: Option<mpsc::Receiver<Response<Inbound>>>,
    job: Option<tokio::task::JoinHandle<()>>,
    registered: bool,
}
impl Default for Client {
    fn default() -> Self {
        Self {
            root: "https://discord.com/api/v10",
            api: None,
            resume: Default::default(),
            tickets: Default::default(),
            rx: None,
            job: None,
            registered: false,
        }
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        if let Some(job) = self.job.take() {
            job.abort();
        }
    }
}
#[async_trait::async_trait]
impl Adapter for Client {
    async fn test(&mut self, c: &Credentials) -> Response<Installation> {
        let id = c
            .application_id
            .as_ref()
            .filter(|v| digits(v))
            .ok_or(Failure::Configuration)?;
        let api = Arc::new(Api {
            root: self.root,
            secret: BotSecret::new(c.token.expose().into()),
            app: id.clone(),
            http: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .no_proxy()
                .timeout(Duration::from_secs(8))
                .build()
                .map_err(|_| Failure::Configuration)?,
        });
        let bot = api.get("/users/@me").await?;
        let app = api.get("/applications/@me").await?;
        let Some(bot_id) = bot["id"].as_str().filter(|v| digits(v)) else {
            return Err(Failure::Rejected);
        };
        if bot["bot"] != true
            || app["id"] != *id
            || app["bot"]["id"].as_str().is_some_and(|v| v != bot_id)
        {
            return Err(Failure::Rejected);
        }
        self.api = Some(api);
        Ok(Installation {
            id: id.clone(),
            name: required(&bot, "username")?.into(),
            scopes: vec!["applications.commands".into()],
        })
    }
    async fn connect(&mut self, c: &Credentials, _: Option<i64>) -> Response<Installation> {
        let me = self.test(c).await?;
        let api = self.api.clone().ok_or(Failure::Configuration)?;
        if !self.registered {
            api.register().await?;
            self.registered = true;
        }
        let mut url = self.resume.lock().unwrap().url.clone();
        if url.is_empty() {
            url = gateway_url(required(&api.get("/gateway/bot").await?, "url")?)?;
        }
        let (socket, _) = connect_async(url).await.map_err(|_| Failure::Network)?;
        let (events, rx) = mpsc::channel(128);
        self.rx = Some(rx);
        let (notify, ready) = tokio::sync::oneshot::channel();
        let gateway = Gateway {
            api,
            resume: self.resume.clone(),
            tickets: self.tickets.clone(),
            events,
        };
        self.job = Some(tokio::spawn(async move {
            if let Err(e) = gateway.run(socket, notify).await {
                let _ = gateway.events.send(Err(e)).await;
            }
        }));
        if ready.await.is_err() {
            return Err(self.next_event().await.err().unwrap_or(Failure::Network));
        }
        Ok(me)
    }
    async fn next_event(&mut self) -> Response<Inbound> {
        self.rx
            .as_mut()
            .ok_or(Failure::Network)?
            .recv()
            .await
            .ok_or(Failure::Network)?
    }
    async fn send_page(&mut self, p: &Page) -> Response<()> {
        let api = self.api.as_ref().ok_or(Failure::Configuration)?;
        if !digits(&p.dm) {
            return Err(Failure::Configuration);
        }
        let body = json!({"content":p.text,"allowed_mentions":{"parse":[]},"flags":4});
        let ticket = p
            .event
            .as_ref()
            .filter(|_| p.index == 0)
            .and_then(|id| self.tickets.lock().unwrap().remove(id));
        if let Some((dm, key, stamp)) = ticket {
            if dm != p.dm {
                return Err(Failure::Configuration);
            }
            if stamp.elapsed() < Duration::from_secs(840) {
                let path = format!("/webhooks/{}/{}/messages/@original", api.app, key.expose());
                return api
                    .rest(reqwest::Method::PATCH, &path, Some(body), false)
                    .await
                    .map(|_| ());
            }
        }
        api.rest(
            reqwest::Method::POST,
            &format!("/channels/{}/messages", p.dm),
            Some(body),
            true,
        )
        .await
        .map(|_| ())
    }
    async fn close(&mut self) {
        if let Some(job) = self.job.take() {
            job.abort();
            let _ = job.await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn http() -> reqwest::Client {
        reqwest::Client::builder().no_proxy().build().unwrap()
    }
    fn api(root: &'static str) -> Arc<Api> {
        Arc::new(Api {
            root,
            http: http(),
            app: "123".into(),
            secret: BotSecret::new("fixture".into()),
        })
    }
    async fn server(
        responses: Vec<(u16, Value)>,
    ) -> (&'static str, tokio::task::JoinHandle<Vec<(String, Value)>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = Box::leak(format!("http://{}", listener.local_addr().unwrap()).into_boxed_str());
        let task = tokio::spawn(async move {
            let mut calls = vec![];
            for (status, body) in responses {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut bytes = vec![];
                while !bytes.ends_with(b"\r\n\r\n") {
                    bytes.push(stream.read_u8().await.unwrap());
                }
                let header = String::from_utf8(bytes).unwrap().to_ascii_lowercase();
                let len = header
                    .lines()
                    .find_map(|s| s.strip_prefix("content-length: "))
                    .map_or(0, |s| s.parse().unwrap());
                let mut data = vec![0; len];
                stream.read_exact(&mut data).await.unwrap();
                let route = header
                    .lines()
                    .next()
                    .unwrap()
                    .split_whitespace()
                    .nth(1)
                    .unwrap();
                let action = if route.starts_with("/interactions/") {
                    "defer"
                } else if route.starts_with("/webhooks/") {
                    "edit"
                } else {
                    route
                };
                calls.push((
                    action.into(),
                    serde_json::from_slice(&data).unwrap_or(Value::Null),
                ));
                let json = body.to_string();
                stream.write_all(format!("HTTP/1.1 {status} response\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{json}",json.len()).as_bytes()).await.unwrap();
            }
            calls
        });
        (base, task)
    }
    fn interaction() -> Value {
        json!({"id":"4194304","application_id":"123","type":2,"context":1,"channel":{"type":1,"id":"32"},"channel_id":"32","user":{"id":"44","bot":false},"token":"fixture","data":{"type":1,"name":"send","options":[{"name":"text","type":3,"value":"hi"},{"name":"agent","type":3,"value":"two words"}]}})
    }
    #[test]
    fn mapped_commands_and_private_context_are_strict() {
        let api = api("http://127.0.0.1:1");
        let d = interaction();
        let event = api.interaction(&d).unwrap();
        assert!(event.private && event.human);
        assert_eq!(event.created, Some(1420070400));
        assert!(matches!(event.payload,Payload::Command(s) if s=="/send \"two words\" hi"));
        for (key, value) in [
            ("guild_id", json!("9")),
            ("context", json!(0)),
            ("channel", json!({"id":"32","type":3})),
            ("user", json!({"bot":true,"id":"44"})),
            ("user", json!({})),
        ] {
            let mut invalid = d.clone();
            invalid[key] = value;
            let event = api.interaction(&invalid).unwrap();
            assert!(!event.private || !event.human);
        }
        let mut wrong = d;
        wrong["application_id"] = "222".into();
        assert!(api.interaction(&wrong).is_none());
        for cmd in commands::help(true)
            .lines()
            .filter_map(|s| s.strip_prefix('/'))
        {
            let schema = command(cmd.split_whitespace().next().unwrap());
            assert_eq!(schema["contexts"], json!([1]));
            assert!(schema["options"]
                .as_array()
                .unwrap()
                .iter()
                .all(|v| v["type"] == 3));
        }
        let mut state = Resume {
            session: "saved".into(),
            ..Default::default()
        };
        assert_eq!(close_reason(4004, &mut state).delay(1), None);
        assert_eq!(close_reason(4014, &mut state).delay(1), None);
        assert_eq!(close_reason(4009, &mut state).delay(2), Some(4));
        assert!(state.session.is_empty());
        assert!(gateway_url("wss://discord.gg.invalid").is_err());
    }

    #[tokio::test]
    async fn rejects_wrong_application_preserves_unrelated_commands_and_respects_429() {
        let (base, history) = server(vec![
            (200, json!({"id":"123","bot":true,"username":"fixture"})),
            (200, json!({"id":"321"})),
            (429, json!({"retry_after":3.1})),
            (403, json!({})),
        ])
        .await;
        let mut c = Client::default();
        c.root = base;
        let creds = Credentials {
            token: BotSecret::new("fixture".into()),
            app_token: None,
            application_id: Some("123".into()),
        };
        assert!(matches!(c.test(&creds).await, Err(Failure::Rejected)));
        let api = api(base);
        assert!(matches!(
            api.get("/limit").await,
            Err(Failure::RetryAfter(4))
        ));
        assert!(matches!(api.register().await, Err(Failure::Scope)));
        history.await.unwrap();
        let mut list = vec![json!({"name":"other","type":1})];
        list.extend(
            commands::help(true)
                .lines()
                .filter_map(|s| s.strip_prefix('/'))
                .filter_map(|s| s.split_whitespace().next())
                .filter(|n| *n != "ask")
                .map(command),
        );
        let (base, history) = server(vec![(200, json!(list)), (200, json!({}))]).await;
        assert!(super::tests::api(base).register().await.is_ok());
        let calls = history.await.unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[1].1, command("ask"));
    }

    #[tokio::test]
    async fn s5_test_supports_modern_and_legacy_bot_ids_and_rejects_mismatch() {
        let creds = Credentials {
            token: BotSecret::new("fixture".into()),
            app_token: None,
            application_id: Some("123".into()),
        };

        // Modern: bot.id == app.id
        let (base, h1) = server(vec![
            (200, json!({"id":"123","bot":true,"username":"ModernBot"})),
            (200, json!({"id":"123"})),
        ])
        .await;
        let mut c = Client::default();
        c.root = base;
        let Ok(me) = c.test(&creds).await else {
            panic!("expected modern bot test to succeed");
        };
        assert_eq!(me.id, "123");
        assert_eq!(me.name, "ModernBot");
        h1.await.unwrap();

        // Legacy: bot.id != app.id with matching app.bot.id
        let (base, h2) = server(vec![
            (200, json!({"id":"999","bot":true,"username":"LegacyBot"})),
            (200, json!({"id":"123","bot":{"id":"999"}})),
        ])
        .await;
        c.root = base;
        let Ok(me) = c.test(&creds).await else {
            panic!("expected modern bot test to succeed");
        };
        assert_eq!(me.id, "123");
        assert_eq!(me.name, "LegacyBot");
        h2.await.unwrap();

        // Mismatched app.bot.id rejected
        let (base, h3) = server(vec![
            (200, json!({"id":"999","bot":true,"username":"LegacyBot"})),
            (200, json!({"id":"123","bot":{"id":"888"}})),
        ])
        .await;
        c.root = base;
        assert!(matches!(c.test(&creds).await, Err(Failure::Rejected)));
        h3.await.unwrap();
    }

    #[tokio::test]
    async fn gateway_identifies_defers_edits_and_resumes_then_uses_dm_for_late_reply() {
        let (base, history) =
            server(vec![(204, Value::Null), (200, json!({})), (200, json!({}))]).await;
        let mut c = Client::default();
        c.api = Some(api(base));
        for attempt in [2, 6] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let (tx, mut rx) = mpsc::channel(4);
            let gate = Gateway {
                api: c.api.clone().unwrap(),
                resume: c.resume.clone(),
                tickets: c.tickets.clone(),
                events: tx,
            };
            let addr = listener.local_addr().unwrap();
            let peer_task = tokio::spawn(async move {
                let (tcp, _) = listener.accept().await.unwrap();
                let mut peer = tokio_tungstenite::accept_async(tcp).await.unwrap();
                peer.send(Message::text(
                    json!({"op":10,"d":{"heartbeat_interval":45000}}).to_string(),
                ))
                .await
                .unwrap();
                let login: Value =
                    serde_json::from_str(peer.next().await.unwrap().unwrap().to_text().unwrap())
                        .unwrap();
                assert_eq!(login["op"], attempt);
                if attempt == 6 {
                    assert_eq!(login["d"]["seq"], 8);
                }
                let msg = if attempt == 2 {
                    json!({"op":0,"s":7,"t":"READY","d":{"application":{"id":"123"},"session_id":"x","resume_gateway_url":"wss://gateway.discord.gg"}})
                } else {
                    json!({"op":0,"s":9,"t":"RESUMED"})
                };
                peer.send(Message::text(msg.to_string())).await.unwrap();
                if attempt == 2 {
                    peer.send(Message::text(
                        json!({"op":0,"s":8,"t":"INTERACTION_CREATE","d":interaction()})
                            .to_string(),
                    ))
                    .await
                    .unwrap();
                }
                peer.send(Message::text(json!({"op":7}).to_string()))
                    .await
                    .unwrap();
                // Drain heartbeats until the reconnect closes the client side.
                while let Some(Ok(_)) = peer.next().await {}
            });
            let client = connect_async(format!("ws://{addr}")).await;
            let (notify, ready) = tokio::sync::oneshot::channel();
            assert!(matches!(
                gate.run(client.unwrap().0, notify).await,
                Err(Failure::Network)
            ));
            peer_task.await.unwrap();
            ready.await.unwrap();
            if attempt == 2 {
                let event = rx.recv().await.unwrap().ok().unwrap();
                let mut page = Page {
                    dm: event.dm,
                    event: Some(event.event),
                    text: "first".into(),
                    contact: false,
                    index: 0,
                    epoch: 0,
                    stamp: Instant::now(),
                };
                assert!(c.send_page(&page).await.is_ok());
                page.event = None;
                assert!(c.send_page(&page).await.is_ok());
            }
        }
        let calls = history.await.unwrap();
        assert_eq!(calls[0], ("defer".into(), json!({"type":5})));
        assert_eq!(calls[1].0, "edit");
        assert_eq!(calls[2].0, "/channels/32/messages");
        assert_eq!(calls[2].1["allowed_mentions"]["parse"], json!([]));
    }
}
