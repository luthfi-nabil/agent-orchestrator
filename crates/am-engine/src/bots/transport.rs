//! M28 section 1.1. A client owns its private interaction handles and heartbeat state.
use super::{api::*, storage::*};
use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use tokio::{
    sync::mpsc,
    time::{sleep, timeout},
};

pub(super) struct Installation {
    pub id: String, // bot or application id, include workspace for Slack
    pub name: String,
    pub scopes: Vec<String>,
}
#[derive(Clone, Copy)]
#[allow(dead_code)] // Reserved for G/C/E adapters.
pub(super) enum Failure {
    Network,
    RetryAfter(u64),
    Rejected,
    Conflict,
    Scope,
    Configuration,
    Ambiguous,
}
impl Failure {
    pub fn reason(self) -> &'static str {
        match self {
            Self::Network => "Connection lost",
            Self::RetryAfter(_) => "Rate limited",
            Self::Rejected => "Credentials rejected",
            Self::Conflict => "Another connection is active",
            Self::Scope => "Missing scope",
            Self::Configuration => "Invalid configuration",
            Self::Ambiguous => "Receipt unknown",
        }
    }
    pub(super) fn delay(self, attempt: u32) -> Option<u64> {
        let base = (1u64 << attempt.min(6)).min(60);
        match self {
            Self::RetryAfter(s) => Some(s.max(base)),
            Self::Network | Self::Ambiguous => Some(base),
            _ => None,
        }
    }
}
pub(super) type Response<T> = std::result::Result<T, Failure>;
#[allow(dead_code)] // Reserved for G/C/E adapters.
pub(super) enum Payload {
    Command(String),
    Contact {
        owner: String,
        phone: BotSecret,
        forwarded: bool,
    },
    Attachment,
    Ignore,
}
/// IDs and human/peer evidence must come from authenticated transport fields.
pub(super) struct Inbound {
    pub installation: String,
    pub event: String,
    pub fingerprint: Option<BotSecret>,
    pub created: Option<i64>,
    pub sender: String,
    pub username: Option<String>,
    pub human: bool,
    pub private: bool,
    pub peer: String,
    pub dm: String,
    pub payload: Payload,
    pub cursor: Option<i64>,
}
#[derive(Clone)]
#[allow(dead_code)] // Reserved for G/C/E adapters.
pub(super) struct Page {
    pub dm: String,
    pub event: Option<String>,
    pub text: String,
    pub contact: bool,
    pub index: usize,
    pub epoch: u64,
    pub stamp: Instant,
}
/// next_event must be cancellation safe. Long-running socket heartbeats belong
/// in the adapter. ACK at receipt. Advance Telegram only on committed().
#[async_trait::async_trait]
pub(super) trait Adapter: Send + 'static {
    async fn test(&mut self, _credentials: &Credentials) -> Response<Installation> {
        Err(Failure::Configuration)
    }
    async fn connect(
        &mut self,
        _credentials: &Credentials,
        _cursor: Option<i64>,
    ) -> Response<Installation> {
        Err(Failure::Configuration)
    }
    async fn next_event(&mut self) -> Response<Inbound> {
        std::future::pending().await
    }
    async fn acknowledge(&mut self, _event: &Inbound) -> Response<()> {
        Ok(())
    }
    async fn committed(&mut self, _cursor: Option<i64>) {}
    async fn send_page(&mut self, _page: &Page) -> Response<()> {
        Err(Failure::Configuration)
    }
    async fn close(&mut self) {}
}
pub(super) async fn test(p: Platform, c: &Credentials) -> Response<Installation> {
    let mut client = adapter(p);
    timeout(Duration::from_secs(15), client.test(c))
        .await
        .map_err(|_| Failure::Network)?
}
fn adapter(p: Platform) -> Box<dyn Adapter> {
    fn client<T: Adapter + Default>() -> Box<dyn Adapter> {
        Box::new(T::default())
    }
    match p {
        Platform::Telegram => client::<super::telegram::Client>(),
        Platform::Discord => client::<super::discord::Client>(),
        Platform::Slack => client::<super::slack::Client>(),
    }
}

pub(super) enum Signal {
    State(BotState),
    Event(Box<Inbound>, tokio::sync::oneshot::Sender<()>),
    Lost,
}
pub(super) struct Link {
    pub epoch: u64,
    pub tx: mpsc::Sender<Page>,
    pub rx: mpsc::Receiver<Signal>,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Link {
    fn drop(&mut self) {
        self.task.abort()
    }
}
pub(super) struct Runner {
    pub platform: Platform,
    pub credentials: Credentials,
    pub installation: String,
    pub cursor: Option<i64>,
    pub fence: Arc<AtomicU64>,
    pub epoch: u64,
}
impl Runner {
    pub fn spawn(self, rt: &tokio::runtime::Handle) -> Link {
        let client = adapter(self.platform);
        self.start(rt, client)
    }
    pub fn start(self, rt: &tokio::runtime::Handle, client: Box<dyn Adapter>) -> Link {
        let (tx, pages) = mpsc::channel(128);
        let (events, rx) = mpsc::channel(128);
        let epoch = self.epoch;
        let task = rt.spawn(self.run(client, pages, events));
        Link {
            epoch,
            tx,
            rx,
            task,
        }
    }
    fn valid(&self) -> bool {
        self.fence.load(Ordering::Acquire) == self.epoch
    }
    async fn run(
        mut self,
        mut client: Box<dyn Adapter>,
        mut pages: mpsc::Receiver<Page>,
        events: mpsc::Sender<Signal>,
    ) {
        let mut attempt = 0;
        while self.valid() {
            if events
                .send(Signal::State(BotState::Connecting))
                .await
                .is_err()
            {
                return;
            }
            let start = Instant::now();
            let e = self
                .session(&mut *client, &mut pages, &events)
                .await
                .err()
                .unwrap_or(Failure::Configuration);
            let _closed = timeout(Duration::from_secs(2), client.close()).await;
            if start.elapsed().as_secs() >= 120 {
                attempt = 0
            }
            let delay = e.delay(attempt).map(|n| n.min(86400));
            let retry_at = delay.map(|n| now() + n as i64);
            if events
                .send(Signal::State(BotState::Error {
                    reason: e.reason().into(),
                    retry_at,
                }))
                .await
                .is_err()
            {
                return;
            }
            let Some(seconds) = delay else { return };
            attempt = attempt.saturating_add(1);
            sleep(Duration::from_millis(
                seconds * 1000 + (uuid::Uuid::new_v4().as_u128() % 251) as u64,
            ))
            .await;
        }
    }
    async fn session(
        &mut self,
        client: &mut dyn Adapter,
        pages: &mut mpsc::Receiver<Page>,
        events: &mpsc::Sender<Signal>,
    ) -> Response<()> {
        let me = timeout(
            Duration::from_secs(30),
            client.connect(&self.credentials, self.cursor),
        )
        .await
        .map_err(|_| Failure::Network)??;
        if me.id != self.installation {
            return Err(Failure::Rejected);
        }
        events
            .send(Signal::State(BotState::Connected))
            .await
            .map_err(|_| Failure::Configuration)?;
        while self.valid() {
            tokio::select! {
            event = client.next_event() => {
                let event=event?;
                if !self.valid(){return Ok(())}
            client.acknowledge(&event).await?;
            let cursor=event.cursor;
            let (commit,wait)=tokio::sync::oneshot::channel();
            events.try_send(Signal::Event(Box::new(event),commit)).map_err(|_|Failure::Network)?;
            wait.await.map_err(|_|Failure::Network)?;
            if !self.valid(){return Ok(())}
            if cursor.is_some(){self.cursor=cursor}
            client.committed(cursor).await;
            }
            Some(page) = pages.recv() => {
            self.dispatch(client,events,&page).await?;
            }
            }
        }
        Ok(())
    }
    async fn dispatch(
        &self,
        client: &mut dyn Adapter,
        events: &mpsc::Sender<Signal>,
        page: &Page,
    ) -> Response<()> {
        while self.valid() && page.epoch == self.epoch {
            if page.stamp.elapsed() >= Duration::from_secs(10) {
                if page.index == 0 {
                    let mut stale = page.clone();
                    stale.text = "Status unavailable. Try again.".into();
                    return client.send_page(&stale).await;
                }
                break;
            }
            match timeout(Duration::from_secs(10), client.send_page(page)).await {
                Ok(Ok(())) => break,
                Ok(Err(Failure::RetryAfter(n))) => {
                    if n >= 10 {
                        return Err(Failure::RetryAfter(n));
                    }
                    sleep(Duration::from_secs(n.max(1))).await
                }
                Ok(Err(e)) => {
                    events
                        .send(Signal::Lost)
                        .await
                        .map_err(|_| Failure::Configuration)?;
                    return Err(e);
                }
                Err(_) => {
                    events
                        .send(Signal::Lost)
                        .await
                        .map_err(|_| Failure::Configuration)?;
                    return Err(Failure::Ambiguous);
                }
            }
        }
        Ok(())
    }
}
