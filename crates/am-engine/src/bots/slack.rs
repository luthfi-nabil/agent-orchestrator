//! Slack Socket Mode. ACK before API lookups. Never follow response_url or open a modal.
use super::{
    api::{BotSecret, Credentials},
    storage::now,
    transport::*,
};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};
use tokio::sync::mpsc;
use tokio_tungstenite::{connect_async, tungstenite::Message};

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;
struct Api {
    root: &'static str,
    http: reqwest::Client,
    bot: BotSecret,
    app: BotSecret,
    workspace: String,
    installation: String,
}

fn required<'a>(v: &'a Value, name: &str) -> Response<&'a str> {
    v[name]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 128)
        .ok_or(Failure::Configuration)
}

fn slash(command: &str, args: &str) -> String {
    let args = args.trim();
    if command == "/am" {
        if args.is_empty() {
            "/help".into()
        } else if args.starts_with('/') {
            args.into()
        } else {
            format!("/{args}")
        }
    } else if args.is_empty() {
        command.into()
    } else {
        format!("{command} {args}")
    }
}
fn endpoint(raw: &str) -> Response<BotSecret> {
    let u = reqwest::Url::parse(raw).map_err(|_| Failure::Configuration)?;
    let host = u.host_str().unwrap_or_default();
    if !u.username().is_empty()
        || u.password().is_some()
        || u.port().is_some()
        || u.scheme() != "wss"
        || !(host == "wss-primary.slack.com"
            || host == "wss-backup.slack.com"
            || host == "wss-mobile.slack.com"
            || host == "wss.slack.com"
            || host.ends_with(".slack-edge.com") && host.starts_with("wss-"))
    {
        return Err(Failure::Configuration);
    }
    Ok(BotSecret::new(raw.to_owned()))
}
impl Api {
    async fn request(&self, method: &str, body: Value) -> Response<(Value, Vec<String>)> {
        let key = if method == "apps.connections.open" {
            &self.app
        } else {
            &self.bot
        };
        let res = self
            .http
            .post(format!("{}/{method}", self.root))
            .bearer_auth(key.expose())
            .json(&body)
            .send()
            .await
            .map_err(|_| Failure::Network)?;
        let code = res.status().as_u16();
        let headers = res.headers();
        if code == 429 {
            return Err(Failure::RetryAfter(
                headers
                    .get("retry-after")
                    .and_then(|h| h.to_str().ok()?.parse().ok())
                    .unwrap_or(1),
            ));
        }
        if code == 401 {
            return Err(Failure::Rejected);
        }
        if code == 403 {
            return Err(Failure::Scope);
        }
        if code != 200 {
            return Err(Failure::Network);
        }
        let scopes = headers
            .get("x-oauth-scopes")
            .and_then(|h| h.to_str().ok())
            .unwrap_or_default()
            .split(',')
            .map(|s| s.trim().to_owned())
            .collect();
        let v = res.json::<Value>().await.map_err(|_| Failure::Network)?;
        if v["ok"] == true {
            return Ok((v, scopes));
        }
        Err(match v["error"].as_str() {
            Some(
                "invalid_auth" | "not_authed" | "token_revoked" | "account_inactive"
                | "token_expired",
            ) => Failure::Rejected,
            Some("missing_scope" | "no_permission" | "not_allowed_token_type") => Failure::Scope,
            Some("ratelimited") => Failure::RetryAfter(1),
            Some("not_enabled" | "invalid_arguments" | "not_a_bot_token") => Failure::Configuration,
            _ => Failure::Network,
        })
    }
    async fn open_url(&self) -> Response<BotSecret> {
        let (result, _) = self.request("apps.connections.open", json!({})).await?;
        endpoint(result["url"].as_str().ok_or(Failure::Configuration)?)
    }
    async fn inspect(
        &self,
        envelope: &Value,
        application: &str,
        received: i64,
    ) -> Response<Inbound> {
        let payload = &envelope["payload"];
        let sender = payload["user_id"].as_str().unwrap_or_default().to_owned();
        let dm = payload["channel_id"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let mut e = Inbound {
            installation: self.installation.clone(),
            event: required(envelope, "envelope_id")?.to_owned(),
            fingerprint: None,
            created: Some(received),
            sender: sender.clone(),
            username: None,
            human: false,
            private: false,
            peer: String::new(),
            dm: dm.clone(),
            payload: Payload::Ignore,
            cursor: None,
        };
        if envelope["type"] != "slash_commands"
            || payload["api_app_id"] != application
            || payload["team_id"] != self.workspace
            || !sender.starts_with('U')
            || !dm.starts_with('D')
            || payload["is_bot"] == true
            || payload.get("bot_id").is_some()
            || payload["is_enterprise_install"] == "true"
            || payload["is_enterprise_install"] == true
        {
            return Ok(e);
        }
        let Some(trigger) = payload["trigger_id"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 512)
        else {
            return Ok(e);
        };
        e.fingerprint = Some(BotSecret::new(format!("{}:{trigger}", self.workspace)));
        let (proof, _) = self
            .request("conversations.info", json!({"channel":dm}))
            .await?;
        let ch = &proof["channel"];
        if ch["id"] != dm
            || ch["is_im"] != true
            || ch["user"] != sender
            || ch["is_mpim"] == true
            || ch["is_group"] == true
            || ch["is_channel"] == true
            || ch["is_shared"] == true
            || ch["is_ext_shared"] == true
            || ch["is_org_shared"] == true
            || ch["is_pending_ext_shared"] == true
            || ["context_team_id", "team_id"]
                .iter()
                .any(|name| ch.get(name).is_some_and(|v| v != &self.workspace))
        {
            return Ok(e);
        }
        let (profile, _) = self.request("users.info", json!({"user":sender})).await?;
        let user = &profile["user"];
        if user["id"] != sender
            || user["is_bot"] != false
            || user["deleted"] == true
            || user["is_app_user"] == true
            || user["team_id"] != self.workspace
        {
            return Ok(e);
        }
        e.human = true;
        e.private = true;
        e.peer = sender;
        e.username = user["name"].as_str().map(str::to_owned);
        e.payload = Payload::Command(slash(
            required(payload, "command")?,
            payload["text"].as_str().unwrap_or_default(),
        ));
        Ok(e)
    }
}
async fn receive(socket: &mut Socket) -> Response<Value> {
    loop {
        let packet = socket
            .next()
            .await
            .ok_or(Failure::Network)?
            .map_err(|_| Failure::Network)?;
        match packet {
            Message::Text(line) => {
                return serde_json::from_str(&line).map_err(|_| Failure::Network)
            }
            Message::Ping(_) => socket.flush().await.map_err(|_| Failure::Network)?,
            Message::Close(_) => return Err(Failure::Network),
            _ => {}
        }
    }
}

#[derive(Default)]
pub(super) struct Client {
    api: Option<Arc<Api>>,
    application: String,
    pending: Option<(Value, i64)>,
    events: Option<mpsc::Receiver<Response<(Value, i64)>>>,
    pump: Option<tokio::task::JoinHandle<()>>,
    #[cfg(test)]
    base: Option<&'static str>,
}
impl Client {
    async fn verify(&mut self, credentials: &Credentials) -> Response<Installation> {
        let key = credentials
            .app_token
            .as_ref()
            .ok_or(Failure::Configuration)?;
        let mut api = Api {
            root: "https://slack.com/api",
            http: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .no_proxy()
                .timeout(Duration::from_secs(7))
                .build()
                .map_err(|_| Failure::Configuration)?,
            bot: BotSecret::new(credentials.token.expose().into()),
            app: BotSecret::new(key.expose().into()),
            workspace: String::new(),
            installation: String::new(),
        };
        #[cfg(test)]
        if let Some(root) = self.base {
            api.root = root;
        }
        let (me, scopes) = api.request("auth.test", json!({})).await?;
        for required in ["commands", "im:read", "chat:write", "users:read"] {
            if !scopes.iter().any(|s| s == required) {
                return Err(Failure::Scope);
            }
        }
        let bot = required(&me, "bot_id")?;
        let team = required(&me, "team_id")?;
        if !bot.starts_with('B') || !team.starts_with('T') || me["is_enterprise_install"] == true {
            return Err(Failure::Rejected);
        }
        api.workspace = team.into();
        api.installation = format!("{team}-{bot}");
        let me = Installation {
            id: api.installation.clone(),
            name: required(&me, "user")?.into(),
            scopes,
        };
        self.api = Some(Arc::new(api));
        Ok(me)
    }
    fn listen(&mut self, mut socket: Socket, application: String) -> Response<()> {
        let (tx, rx) = mpsc::channel(128);
        self.events = Some(rx);
        self.pump = Some(tokio::spawn(async move {
            if let Err(failure) = Self::pump(&mut socket, &tx).await {
                let _ = tx.send(Err(failure)).await;
            }
        }));
        // Socket receipt and acknowledgement continue while the worker validates the DM.
        self.application = application;
        Ok(())
    }
    async fn pump(socket: &mut Socket, tx: &mpsc::Sender<Response<(Value, i64)>>) -> Response<()> {
        loop {
            let frame = receive(socket).await?;
            let received = now();
            if frame["type"] == "disconnect" {
                return Err(Failure::Network);
            }
            let Some(envelope) = frame["envelope_id"].as_str() else {
                continue;
            };
            socket
                .send(Message::text(json!({"envelope_id":envelope}).to_string()))
                .await
                .map_err(|_| Failure::Network)?;
            if frame["type"] == "slash_commands" {
                tx.try_send(Ok((frame, received)))
                    .map_err(|_| Failure::Network)?;
            }
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if let Some(job) = self.pump.take() {
            job.abort();
        }
    }
}
#[async_trait::async_trait]
impl Adapter for Client {
    async fn test(&mut self, c: &Credentials) -> Response<Installation> {
        let me = self.verify(c).await?;
        self.api
            .as_ref()
            .ok_or(Failure::Configuration)?
            .open_url()
            .await?;
        Ok(me)
    }
    async fn connect(&mut self, c: &Credentials, _: Option<i64>) -> Response<Installation> {
        let me = self.verify(c).await?;
        let fresh = self
            .api
            .as_ref()
            .ok_or(Failure::Configuration)?
            .open_url()
            .await?;
        let (mut socket, _) = connect_async(fresh.expose())
            .await
            .map_err(|_| Failure::Network)?;
        let hello = receive(&mut socket).await?;
        if hello["type"] != "hello" {
            return Err(Failure::Configuration);
        }
        self.listen(
            socket,
            required(&hello["connection_info"], "app_id")?.into(),
        )?;
        Ok(me)
    }
    async fn next_event(&mut self) -> Response<Inbound> {
        if self.pending.is_none() {
            self.pending = Some(
                self.events
                    .as_mut()
                    .ok_or(Failure::Network)?
                    .recv()
                    .await
                    .ok_or(Failure::Network)??,
            );
        }
        let (frame, received) = self.pending.as_ref().unwrap();
        let result = self
            .api
            .as_ref()
            .ok_or(Failure::Configuration)?
            .inspect(frame, &self.application, *received)
            .await;
        self.pending = None;
        result
    }
    async fn send_page(&mut self, page: &Page) -> Response<()> {
        if !page.dm.starts_with('D') {
            return Err(Failure::Configuration);
        }
        let api = self.api.as_ref().ok_or(Failure::Configuration)?;
        let text = page
            .text
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        api.request("chat.postMessage",json!({"channel":page.dm,"text":text,"mrkdwn":false,"parse":"none","unfurl_links":false,"unfurl_media":false})).await.map(|_|())
    }
    async fn close(&mut self) {
        if let Some(job) = self.pump.take() {
            job.abort();
            let _ = job.await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    async fn fake(responses: Vec<(u16, Value)>) -> (Client, tokio::task::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut c = Client::default();
        c.base = Some(Box::leak(
            format!("http://{}", listener.local_addr().unwrap()).into_boxed_str(),
        ));
        let task = tokio::spawn(async move {
            let mut paths = vec![];
            for (code, body) in responses {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut bytes = vec![];
                while !bytes.ends_with(b"\r\n\r\n") {
                    bytes.push(stream.read_u8().await.unwrap());
                }
                let header = String::from_utf8(bytes).unwrap().to_ascii_lowercase();
                let route = header
                    .lines()
                    .next()
                    .unwrap()
                    .split_whitespace()
                    .nth(1)
                    .unwrap();
                let role = if route == "/apps.connections.open" {
                    "app"
                } else {
                    "bot"
                };
                assert!(header.contains(&format!("authorization: bearer {role}\r\n")));
                paths.push(route.to_string());
                let len = header
                    .lines()
                    .find_map(|s| s.strip_prefix("content-length: "))
                    .map_or(0, |s| s.parse().unwrap());
                let mut data = vec![0; len];
                stream.read_exact(&mut data).await.unwrap();
                if route == "/chat.postmessage" {
                    let request: Value = serde_json::from_slice(&data).unwrap();
                    assert_eq!(request["mrkdwn"], false);
                    assert_eq!(request["unfurl_links"], false);
                    assert_eq!(request["text"], "&lt;@all&gt;");
                }
                let body = body.to_string();
                write_response(&mut stream, code, &body).await;
            }
            paths
        });
        (c, task)
    }
    async fn write_response(stream: &mut tokio::net::TcpStream, code: u16, body: &str) {
        let response=format!("HTTP/1.1 {code} response\r\nContent-Length: {}\r\nConnection: close\r\nRetry-After: 8\r\nX-OAuth-Scopes: im:read,commands,users:read,chat:write\r\n\r\n{body}",body.len());
        stream.write_all(response.as_bytes()).await.unwrap();
    }
    fn creds() -> Credentials {
        Credentials {
            token: BotSecret::new("bot".into()),
            app_token: Some(BotSecret::new("app".into())),
            application_id: None,
        }
    }
    fn auth() -> (u16, Value) {
        (
            200,
            json!({"ok":true,"team_id":"T1","bot_id":"B2","user":"local"}),
        )
    }
    fn dm() -> (u16, Value) {
        (
            200,
            json!({"ok":true,"channel":{"id":"D4","user":"U3","is_im":true,"context_team_id":"T1"}}),
        )
    }
    fn user() -> (u16, Value) {
        (
            200,
            json!({"ok":true,"user":{"id":"U3","team_id":"T1","is_bot":false,"name":"human"}}),
        )
    }
    fn slash_event() -> Value {
        json!({"type":"slash_commands","envelope_id":"e1","payload":{"api_app_id":"A2","team_id":"T1","channel_id":"D4","user_id":"U3","trigger_id":"one","command":"/am","text":"usage"}})
    }
    #[tokio::test]
    async fn fresh_url_and_independent_key_checks() {
        let url = |suffix: &str| {
            (
                200,
                json!({"ok":true,"url":format!("wss://wss-primary.slack.com/link?ticket={suffix}")}),
            )
        };
        let (mut c, log) = fake(vec![
            auth(),
            url("a"),
            url("b"),
            (429, json!({})),
            (200, json!({"ok":false,"error":"missing_scope"})),
            (200, json!({"ok":false,"error":"invalid_auth"})),
        ])
        .await;
        assert!(c.test(&creds()).await.is_ok());
        let api = c.api.as_ref().unwrap();
        assert!(api.open_url().await.ok().unwrap().expose().ends_with("=b"));
        assert!(matches!(api.open_url().await, Err(Failure::RetryAfter(8))));
        assert!(matches!(api.open_url().await, Err(Failure::Scope)));
        assert!(matches!(api.open_url().await, Err(Failure::Rejected)));
        assert!(endpoint("wss://wss-primary.slack.com.example.invalid").is_err());
        assert_eq!(log.await.unwrap().len(), 6);
    }

    #[tokio::test]
    async fn acknowledge_even_duplicates_before_dm_checks_and_keep_stable_trigger() {
        let (mut c, log) = fake(vec![
            auth(),
            dm(),
            user(),
            dm(),
            user(),
            (200, json!({"ok":true})),
        ])
        .await;
        assert!(c.verify(&creds()).await.is_ok());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let peer = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut peer = tokio_tungstenite::accept_async(tcp).await.unwrap();
            for id in ["e1", "e2"] {
                let mut data = slash_event();
                data["envelope_id"] = id.into();
                peer.send(Message::text(data.to_string())).await.unwrap();
                let ack = tokio::time::timeout(Duration::from_secs(2), peer.next())
                    .await
                    .unwrap()
                    .unwrap()
                    .unwrap();
                assert_eq!(
                    serde_json::from_str::<Value>(ack.to_text().unwrap()).unwrap(),
                    json!({"envelope_id":id})
                );
            }
            peer.send(Message::text(json!({"type":"disconnect"}).to_string()))
                .await
                .unwrap();
        });
        assert!(c
            .listen(connect_async(url).await.unwrap().0, "A2".into())
            .is_ok());
        peer.await.unwrap();
        let e = c.next_event().await.ok().unwrap();
        let duplicate = c.next_event().await.ok().unwrap();
        assert!(e.private && e.human && e.sender == e.peer);
        assert!(matches!(e.payload,Payload::Command(v) if v=="/usage"));
        assert!(e.fingerprint.unwrap().expose() == duplicate.fingerprint.unwrap().expose());
        assert!(matches!(c.next_event().await, Err(Failure::Network)));
        let page = Page {
            dm: e.dm,
            event: None,
            text: "<@all>".into(),
            contact: false,
            index: 0,
            epoch: 0,
            stamp: std::time::Instant::now(),
        };
        assert!(c.send_page(&page).await.is_ok());
        assert_eq!(log.await.unwrap().len(), 6);
    }
    #[tokio::test]
    async fn dm_proof_requires_workspace_app_peer_and_unshared_channel() {
        let mut replies = vec![auth()];
        for (key, value) in [
            ("user", json!("U8")),
            ("is_shared", json!(true)),
            ("is_mpim", json!(true)),
            ("is_im", json!(false)),
            ("context_team_id", json!("T9")),
        ] {
            let mut proof = dm();
            proof.1["channel"][key] = value;
            replies.push(proof);
        }
        let (mut c, log) = fake(replies).await;
        assert!(c.verify(&creds()).await.is_ok());
        let api = c.api.as_ref().unwrap();
        for (key, value) in [
            ("team_id", "T2"),
            ("api_app_id", "A3"),
            ("channel_id", "C6"),
            ("trigger_id", ""),
        ] {
            let mut event = slash_event();
            event["payload"][key] = value.into();
            assert!(!api.inspect(&event, "A2", 1).await.ok().unwrap().private);
        }
        for _ in 0..5 {
            assert!(
                !api.inspect(&slash_event(), "A2", 1)
                    .await
                    .ok()
                    .unwrap()
                    .private
            );
        }
        log.await.unwrap();
        assert_eq!(slash("/am", "/help"), "/help");
        assert_eq!(slash("/am", "ask hello"), slash("/ask", "hello"));
        assert_eq!(slash("/am", "board"), "/board");
    }
}
