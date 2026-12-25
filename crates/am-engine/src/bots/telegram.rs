//! Telegram Bot API. Only a committed update can advance a poll.
use super::{
    api::{BotSecret, Credentials},
    commands,
    transport::*,
};
use serde_json::{json, Value};
use std::{collections::VecDeque, time::Duration};

pub(super) struct Client {
    root: &'static str,
    http: Option<reqwest::Client>,
    token: BotSecret,
    installation: String,
    cursor: Option<i64>,
    pending: VecDeque<Value>,
}

impl Default for Client {
    fn default() -> Self {
        Self {
            root: "https://api.telegram.org",
            http: None,
            token: BotSecret::new(String::new()),
            installation: String::new(),
            cursor: None,
            pending: VecDeque::new(),
        }
    }
}

impl Client {
    async fn call(&self, method: &str, body: Value) -> Response<Value> {
        let http = self.http.as_ref().ok_or(Failure::Configuration)?;
        let response = http
            .post(format!("{}/bot{}/{method}", self.root, self.token.expose()))
            .json(&body)
            .send()
            .await
            .map_err(|_| Failure::Network)?;
        let status = response.status().as_u16();
        let data = response.json::<Value>().await.unwrap_or(Value::Null);
        let code = data["error_code"].as_u64().unwrap_or(status.into());
        match code {
            401 | 404 => Err(Failure::Rejected),
            403 => Err(Failure::Scope),
            409 => Err(Failure::Conflict),
            429 => Err(Failure::RetryAfter(
                data["parameters"]["retry_after"].as_u64().unwrap_or(1),
            )),
            200 if status == 200 && data["ok"] == true => Ok(data["result"].clone()),
            400..=499 => Err(Failure::Configuration),
            _ => Err(Failure::Network),
        }
    }
    fn decode(&self, update: &Value) -> Response<Inbound> {
        let key = update["update_id"]
            .as_i64()
            .filter(|v| *v >= 0)
            .ok_or(Failure::Network)?;
        let m = &update["message"];
        let from = &m["from"];
        let sender = from["id"]
            .as_u64()
            .map(|v| v.to_string())
            .unwrap_or_default();
        let dm = m["chat"]["id"]
            .as_i64()
            .map(|v| v.to_string())
            .unwrap_or_default();
        let forwarded = [
            "forward_origin",
            "forward_from",
            "forward_from_chat",
            "forward_date",
            "forward_sender_name",
            "is_automatic_forward",
            "via_bot",
            "business_connection_id",
            "sender_chat",
            "sender_business_bot",
            "edit_date",
        ]
        .iter()
        .any(|k| m.get(k).is_some());
        let payload = if forwarded || !m.is_object() {
            Payload::Ignore
        } else if let Some(c) = m.get("contact") {
            Payload::Contact {
                owner: c["user_id"]
                    .as_u64()
                    .map(|v| v.to_string())
                    .unwrap_or_default(),
                phone: BotSecret::new(c["phone_number"].as_str().unwrap_or_default().into()),
                forwarded,
            }
        } else if let Some(line) = m["text"].as_str() {
            Payload::Command(line.into())
        } else {
            Payload::Attachment
        };
        Ok(Inbound {
            installation: self.installation.clone(),
            event: key.to_string(),
            fingerprint: None,
            created: m["date"].as_i64(),
            sender,
            username: from["username"].as_str().map(str::to_owned),
            human: from["is_bot"] == false,
            private: m["chat"]["type"] == "private",
            peer: dm.clone(),
            dm,
            payload,
            cursor: Some(key.checked_add(1).ok_or(Failure::Network)?),
        })
    }
}
#[async_trait::async_trait]
impl Adapter for Client {
    async fn test(&mut self, c: &Credentials) -> Response<Installation> {
        if !c
            .token
            .expose()
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b":_-".contains(&b))
        {
            return Err(Failure::Rejected);
        }
        self.http = Some(
            reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .no_proxy()
                .timeout(Duration::from_secs(35))
                .build()
                .map_err(|_| Failure::Configuration)?,
        );
        self.token = BotSecret::new(c.token.expose().into());
        let bot = self.call("getMe", json!({})).await?;
        if bot["is_bot"] != true {
            return Err(Failure::Rejected);
        }
        let id = bot["id"].as_u64().ok_or(Failure::Rejected)?.to_string();
        let webhook = self.call("getWebhookInfo", json!({})).await?;
        match webhook["url"].as_str() {
            Some("") => {}
            Some(_) => return Err(Failure::Conflict),
            None => return Err(Failure::Configuration),
        }
        Ok(Installation {
            id,
            name: bot["username"].as_str().ok_or(Failure::Rejected)?.into(),
            scopes: vec![],
        })
    }

    async fn connect(&mut self, c: &Credentials, cursor: Option<i64>) -> Response<Installation> {
        let me = self.test(c).await?;
        self.installation = me.id.clone();
        self.pending.clear();
        self.cursor = cursor;
        let list: Vec<_> = commands::help(true)
            .lines()
            .filter_map(|line| line.strip_prefix('/'))
            .map(|line| json!({"command":line.split_whitespace().next(),"description":line}))
            .collect();
        self.call(
            "setMyCommands",
            json!({"scope":{"type":"all_private_chats"},"commands":list}),
        )
        .await?;
        Ok(me)
    }

    async fn next_event(&mut self) -> Response<Inbound> {
        loop {
            if let Some(update) = self.pending.front() {
                return self.decode(update);
            }
            let mut body = json!({"timeout":25,"allowed_updates":["message"],"limit":50});
            if let Some(offset) = self.cursor {
                body["offset"] = offset.into();
            }
            let batch = self.call("getUpdates", body).await?;
            self.pending
                .extend(batch.as_array().ok_or(Failure::Network)?.iter().cloned());
        }
    }

    async fn committed(&mut self, cursor: Option<i64>) {
        self.cursor = cursor;
        self.pending.pop_front();
    }

    async fn send_page(&mut self, page: &Page) -> Response<()> {
        let mut body =
            json!({"chat_id":page.dm,"text":page.text,"link_preview_options":{"is_disabled":true}});
        if page.contact {
            body["reply_markup"] = json!({"keyboard":[[{"text":"Share my own contact","request_contact":true}]],"one_time_keyboard":true,"resize_keyboard":true});
        }
        self.call("sendMessage", body).await.map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };

    fn fake(
        sequence: Vec<(&'static str, u16, Value)>,
    ) -> (Client, std::thread::JoinHandle<Vec<Value>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let root = Box::leak(format!("http://{}", listener.local_addr().unwrap()).into_boxed_str());
        let task = std::thread::spawn(move || {
            let mut bodies = Vec::new();
            for (method, status, data) in sequence {
                let (mut stream, _) = listener.accept().unwrap();
                let mut bytes = Vec::new();
                let mut one = [0; 1];
                while !bytes.ends_with(b"\r\n\r\n") {
                    stream.read_exact(&mut one).unwrap();
                    bytes.push(one[0]);
                }
                let header = String::from_utf8(bytes).unwrap().to_ascii_lowercase();
                assert!(header
                    .lines()
                    .next()
                    .unwrap()
                    .contains(&format!("/{method} ").to_lowercase()));
                let size = header
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length: "))
                    .unwrap()
                    .parse()
                    .unwrap();
                let mut body = vec![0; size];
                stream.read_exact(&mut body).unwrap();
                bodies.push(serde_json::from_slice(&body).unwrap());
                let result = if status == 200 {
                    json!({"ok":true,"result":data})
                } else {
                    json!({"error_code":status,"parameters":data})
                }
                .to_string();
                write!(stream,"HTTP/1.1 {status} Result\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{result}", result.len()).unwrap();
            }
            bodies
        });
        (
            Client {
                root,
                ..Default::default()
            },
            task,
        )
    }
    fn credentials() -> Credentials {
        Credentials {
            token: BotSecret::new("fixture".into()),
            app_token: None,
            application_id: None,
        }
    }
    fn identity() -> Value {
        json!({"id":42,"username":"example","is_bot":true})
    }
    fn update() -> Value {
        json!({"update_id":11,"message":{"chat":{"type":"private","id":3},"from":{"id":3,"is_bot":false},"date":12,"text":"/help"}})
    }

    #[tokio::test]
    async fn only_commit_moves_the_offset_and_conflict_stops_polling() {
        let (mut client, task) = fake(vec![
            ("getMe", 200, identity()),
            ("getWebhookInfo", 200, json!({"url":""})),
            ("setMyCommands", 200, json!(true)),
            ("getUpdates", 200, json!([update()])),
            ("sendMessage", 200, json!(true)),
            ("getUpdates", 409, json!({})),
        ]);
        assert!(client.connect(&credentials(), Some(7)).await.is_ok());
        let first = client.next_event().await.unwrap_or_else(|_| panic!());
        assert!(first.private && first.human && first.sender == first.peer);
        assert_eq!(first.created, Some(12));
        assert_eq!(client.cursor, Some(7));
        assert_eq!(client.next_event().await.ok().unwrap().cursor, Some(12));
        client.committed(first.cursor).await;
        assert!(client
            .send_page(&Page {
                dm: first.dm,
                event: None,
                text: "test".into(),
                contact: true,
                index: 0,
                epoch: 0,
                stamp: std::time::Instant::now()
            })
            .await
            .is_ok());
        assert!(matches!(client.next_event().await, Err(Failure::Conflict)));
        let calls = task.join().unwrap();
        assert_eq!(calls[2]["scope"]["type"], "all_private_chats");
        assert_eq!(calls[3]["offset"], 7);
        assert_eq!(
            calls[4]["reply_markup"]["keyboard"][0][0]["request_contact"],
            true
        );
        assert_eq!(calls[5]["offset"], 12);
    }

    #[tokio::test]
    async fn rejected_webhook_network_and_backoff() {
        let (mut client, task) = fake(vec![
            ("getMe", 401, json!({})),
            ("getMe", 429, json!({"retry_after":12})),
            ("getMe", 503, json!({})),
            ("getMe", 200, identity()),
            ("getWebhookInfo", 200, json!({"url":"occupied"})),
        ]);
        for expected in [None, Some(12), Some(2), None] {
            let err = client.test(&credentials()).await.err().unwrap();
            assert_eq!(err.delay(1), expected);
        }
        task.join().unwrap();
    }

    #[test]
    fn direct_sender_and_original_contact_evidence() {
        let client = Client::default();
        let decode = |data: &Value| client.decode(data).ok().unwrap();
        let mut e = update();
        e["message"]["chat"]["type"] = "group".into();
        assert!(!decode(&e).private);
        e = update();
        e["message"]["chat"]["id"] = 4.into();
        assert_ne!(decode(&e).peer, decode(&e).sender);
        e = update();
        e["message"]["contact"] = json!({"user_id":3,"phone_number":"fixture"});
        assert!(
            matches!(decode(&e).payload,Payload::Contact{owner,forwarded:false,..} if owner=="3")
        );
        e["message"]["contact"]["user_id"] = 4.into();
        assert!(matches!(decode(&e).payload,Payload::Contact{owner,..} if owner!="3"));
        e["message"]["contact"]["user_id"] = Value::Null;
        assert!(matches!(decode(&e).payload,Payload::Contact{owner,..} if owner.is_empty()));
        e["message"]["forward_origin"] = json!({});
        assert!(matches!(decode(&e).payload, Payload::Ignore));
        assert!(matches!(
            decode(&json!({"update_id":3,"edited_message":{}})).payload,
            Payload::Ignore
        ));
    }
}
