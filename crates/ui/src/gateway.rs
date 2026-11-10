//! The gateway's client (see `models::gateway`): one websocket for the whole
//! app while you're signed in, saying when something on screen has changed,
//! so a page fetches it again straight away instead of every few seconds.
//!
//! The shell holds it (`provide_gateway`). A page's loop asks for its topic
//! with `use_topic` and waits on that instead of a bare `sleep`:
//!
//! ```ignore
//! let topic = use_topic(Topic::Channel(id));
//! use_future(move || async move {
//!     loop {
//!         topic.changed(POLL_MS).await;
//!         // fetch it again
//!     }
//! });
//! ```
//!
//! `changed` returns when the topic changes, when the gateway says to fetch
//! everything (`Resync`, or it's just connected and may have missed
//! something), or after a while anyway: `SAFETY_POLL_MS` while the gateway
//! is telling us about the topic, and the loop's own interval while it isn't
//! (not connected yet, down, or the topic wasn't accepted). Without a
//! gateway, outside the shell, it's just `sleep`.
//!
//! What's wanted is counted per topic, so two parts of a page on one topic
//! are one subscription, dropped when the last of them goes. Each change to
//! the set is sent as a whole new `Subscribe`.

use std::collections::{HashMap, HashSet};

use chrono::Utc;
use dioxus::prelude::*;
use futures_channel::{mpsc, oneshot};
use futures_util::future::{Either, select};

use crate::sleep;
use models::{
    gateway::{FromGateway, MAX_TOPICS, SAFETY_POLL_MS, Topic},
    user::User,
};

/// The shell's gateway: what's wanted and what's been heard. `Copy`, for
/// loops and drops to hold.
#[derive(Clone, Copy)]
pub(crate) struct Gateway {
    hub: CopyValue<Hub>,
}

impl Gateway {
    /// `f` on the hub, unless the shell (and the hub with it) has gone.
    fn with<R>(self, f: impl FnOnce(&mut Hub) -> R) -> Option<R> {
        let mut hub = self.hub;
        let mut hub = hub.try_write().ok()?;
        Some(f(&mut hub))
    }
}

/// Makes the gateway for the shell, and keeps it connected while `me` is
/// someone. Only the browser and the apps connect: on the server, where
/// nothing outlives the render, it never does.
pub(crate) fn provide_gateway(me: Signal<Option<User>>) {
    let gateway = use_context_provider(|| Gateway { hub: CopyValue::new(Hub::default()) });
    let mut kicks = use_hook(|| {
        let (tx, rx) = mpsc::unbounded();
        gateway.with(|hub| hub.kick = Some(tx));
        CopyValue::new(Some(rx))
    });
    use_future(move || {
        let kicks = kicks.write().take();
        async move {
            // A constant, so the server's build still checks the code but
            // never opens the websocket.
            let after_render = cfg!(any(all(feature = "web", target_arch = "wasm32"), feature = "native"));
            if let Some(kicks) = kicks
                && after_render
            {
                connection::run(gateway, me, kicks).await;
            }
        }
    });
}

/// Hears about `topic` for as long as the calling component is mounted; wait
/// on what it returns (`TopicWatch::changed`). The topic is the one it was
/// first called with. `None`, or no gateway (outside the shell), and waiting
/// is just sleeping.
pub(crate) fn use_topic(topic: impl Into<Option<Topic>>) -> TopicWatch {
    let topic = topic.into();
    let gateway = try_use_context::<Gateway>();
    let watch = use_hook(|| {
        let seen = match (gateway, topic) {
            (Some(gateway), Some(topic)) => gateway.with(|hub| {
                hub.want(topic);
                hub.generation(topic)
            }),
            _ => None,
        };
        TopicWatch { gateway, topic, seen: CopyValue::new(seen.unwrap_or(0)) }
    });
    use_drop(move || {
        if let (Some(gateway), Some(topic)) = (watch.gateway, watch.topic) {
            gateway.with(|hub| hub.unwant(topic));
        }
    });
    watch
}

/// One component's wait on its topic (`use_topic`).
#[derive(Clone, Copy)]
pub(crate) struct TopicWatch {
    gateway: Option<Gateway>,
    topic: Option<Topic>,
    /// The topic's generation when `changed` last returned, so a change that
    /// lands while the loop is fetching still wakes the next wait.
    seen: CopyValue<u64>,
}

impl TopicWatch {
    /// Waits until the topic has changed, or `poll_ms` while the gateway
    /// isn't telling us about it (`SAFETY_POLL_MS` while it is): a polling
    /// loop's old interval goes here.
    pub async fn changed(self, poll_ms: u32) {
        self.wait(poll_ms, SAFETY_POLL_MS).await;
    }

    /// Like `changed`, but returns every `every_ms` even while the gateway's
    /// connected: for a fetch that also does something on a clock.
    pub async fn changed_or_every(self, every_ms: u32) {
        self.wait(every_ms, every_ms).await;
    }

    /// Whether the topic has changed since this last returned (or `changed`
    /// did), without waiting: for a loop that wakes on its own clock.
    pub fn moved(self) -> bool {
        let (Some(gateway), Some(topic)) = (self.gateway, self.topic) else { return false };
        let Some(generation) = gateway.with(|hub| hub.generation(topic)) else { return false };
        let mut seen = self.seen;
        if generation == *seen.peek() {
            return false;
        }
        seen.set(generation);
        true
    }

    async fn wait(self, poll_ms: u32, heard_ms: u32) {
        let (Some(gateway), Some(topic)) = (self.gateway, self.topic) else {
            return sleep(poll_ms).await;
        };
        let mut seen = self.seen;
        let start = now_ms();
        loop {
            // Asks again after each wake: the topic may have changed, or the
            // gateway connected or dropped, which changes how long to wait.
            let Some((generation, heard, woken)) =
                gateway.with(|hub| (hub.generation(topic), hub.is_heard(topic), hub.waiter()))
            else {
                return sleep(poll_ms).await;
            };
            if generation != *seen.peek() {
                seen.set(generation);
                return;
            }
            let wait = i64::from(interval(heard, poll_ms, heard_ms));
            let left = start + wait - now_ms();
            if left <= 0 {
                return;
            }
            let pause = Box::pin(sleep(u32::try_from(left).unwrap_or(u32::MAX)));
            if let Either::Right(_) = select(woken, pause).await {
                return;
            }
        }
    }
}

/// How long a loop waits before fetching anyway: `heard_ms` while the
/// gateway is telling us about its topic, its own `poll_ms` while not.
fn interval(heard: bool, poll_ms: u32, heard_ms: u32) -> u32 {
    if heard { heard_ms } else { poll_ms }
}

fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

/// The topics wanted, each with how many want it, in the order first wanted.
#[derive(Default)]
struct Wanted(Vec<(Topic, usize)>);

impl Wanted {
    /// True if nobody wanted it before.
    fn add(&mut self, topic: Topic) -> bool {
        match self.0.iter_mut().find(|(wanted, _)| *wanted == topic) {
            Some((_, count)) => {
                *count += 1;
                false
            }
            None => {
                self.0.push((topic, 1));
                true
            }
        }
    }

    /// True if nobody wants it any more.
    fn remove(&mut self, topic: Topic) -> bool {
        let Some(at) = self.0.iter().position(|(wanted, _)| *wanted == topic) else {
            return false;
        };
        self.0[at].1 -= 1;
        if self.0[at].1 > 0 {
            return false;
        }
        self.0.remove(at);
        true
    }

    /// What to subscribe to: at most `MAX_TOPICS`, the longest wanted first
    /// (the shell's own, like the inbox, before a page's). Any past that
    /// are polled at their own pace.
    fn topics(&self) -> Vec<Topic> {
        self.0.iter().take(MAX_TOPICS).map(|(topic, _)| *topic).collect()
    }
}

/// What the gateway's client knows, shared by the connection and the loops
/// waiting on it.
#[derive(Default)]
struct Hub {
    wanted: Wanted,
    connected: bool,
    /// Whether the connection's first `Subscribed` is still to come.
    fresh: bool,
    /// What the gateway said it's telling us about; empty while not
    /// connected.
    heard: HashSet<Topic>,
    /// Bumped for a topic on `Changed`, and `everything` for all of them.
    /// A wait returns once their sum passes what it last saw.
    changes: HashMap<Topic, u64>,
    everything: u64,
    /// The waits under way. All are woken on anything, and each checks for
    /// itself: there are only ever a few.
    waiting: Vec<oneshot::Sender<()>>,
    /// Tells the connection that what's wanted has changed.
    kick: Option<mpsc::UnboundedSender<()>>,
}

impl Hub {
    fn generation(&self, topic: Topic) -> u64 {
        self.everything + self.changes.get(&topic).copied().unwrap_or(0)
    }

    fn is_heard(&self, topic: Topic) -> bool {
        self.connected && self.heard.contains(&topic)
    }

    fn want(&mut self, topic: Topic) {
        if self.wanted.add(topic) {
            self.kick();
        }
    }

    fn unwant(&mut self, topic: Topic) {
        if self.wanted.remove(topic) {
            self.kick();
        }
    }

    fn kick(&self) {
        if let Some(kick) = &self.kick {
            let _ = kick.unbounded_send(());
        }
    }

    /// Something to wait on until the next wake.
    fn waiter(&mut self) -> oneshot::Receiver<()> {
        // Waits that timed out or were dropped leave theirs behind.
        self.waiting.retain(|tx| !tx.is_canceled());
        let (tx, rx) = oneshot::channel();
        self.waiting.push(tx);
        rx
    }

    fn wake(&mut self) {
        for tx in self.waiting.drain(..) {
            let _ = tx.send(());
        }
    }

    /// Just connected: what to subscribe to.
    fn connect(&mut self) -> Vec<Topic> {
        self.connected = true;
        self.fresh = true;
        self.wanted.topics()
    }

    /// Dropped: the waits go back to their own pace.
    fn disconnect(&mut self) {
        self.connected = false;
        self.heard.clear();
        self.wake();
    }

    fn heard_from(&mut self, msg: FromGateway) {
        match msg {
            FromGateway::Subscribed { topics } => {
                let topics: HashSet<Topic> = topics.into_iter().collect();
                if std::mem::take(&mut self.fresh) {
                    // Anything may have changed while we weren't connected
                    // (or since the page loaded): fetch it all once, now
                    // that changes will be heard.
                    self.everything += 1;
                } else {
                    // Newly heard topics, the same, from when they were
                    // fetched to now.
                    for topic in topics.difference(&self.heard) {
                        *self.changes.entry(*topic).or_default() += 1;
                    }
                }
                self.heard = topics;
            }
            FromGateway::Changed { topic } => *self.changes.entry(topic).or_default() += 1,
            FromGateway::Resync => self.everything += 1,
            FromGateway::Pong => return,
        }
        self.wake();
    }
}

/// The websocket itself.
mod connection {
    use chrono::Utc;
    use dioxus::{
        fullstack::{WebSocketOptions, Websocket},
        prelude::*,
    };
    use futures_channel::mpsc::UnboundedReceiver;
    use futures_util::{FutureExt, StreamExt, select};

    use super::{Gateway, now_ms};
    use crate::sleep;
    use models::{
        gateway::{FromGateway, PING_SECS, ToGateway, Topic},
        user::User,
    };

    /// The wait before trying again after a drop, doubling each failed try
    /// up to the last.
    const FIRST_RETRY_MS: u32 = 1_000;
    const LAST_RETRY_MS: u32 = 30_000;

    /// Connects, and connects again whenever it drops, for as long as the
    /// shell is up.
    pub(super) async fn run(gateway: Gateway, me: Signal<Option<User>>, mut kicks: UnboundedReceiver<()>) {
        let mut retry = FIRST_RETRY_MS;
        loop {
            // Signed out (in another tab, say): wait for the shell to see
            // someone again.
            if me.peek().is_some() {
                if let Ok(socket) = api::gateway::connect(WebSocketOptions::new()).await
                    && connected(gateway, &socket, &mut kicks).await
                {
                    retry = FIRST_RETRY_MS;
                }
                if gateway.with(|hub| hub.disconnect()).is_none() {
                    return;
                }
            }
            sleep(jitter(retry)).await;
            retry = (retry * 2).min(LAST_RETRY_MS);
        }
    }

    /// Half to all of `ms`, so that clients dropped together (a server
    /// restarting) don't all come back at once.
    fn jitter(ms: u32) -> u32 {
        let half = ms / 2;
        half + Utc::now().timestamp_subsec_millis() % half.max(1)
    }

    /// One connection, until it drops. True if the gateway answered.
    async fn connected(
        gateway: Gateway,
        socket: &Websocket<ToGateway, FromGateway>,
        kicks: &mut UnboundedReceiver<()>,
    ) -> bool {
        // What's wanted now is sent in full, whatever changed before.
        while kicks.try_recv().is_ok() {}
        let Some(mut sent) = gateway.with(|hub| hub.connect()) else {
            return false;
        };
        if socket.send(ToGateway::Subscribe { topics: sent.clone() }).await.is_err() {
            return false;
        }
        let mut live = false;
        let ping_ms = i64::from(PING_SECS) * 1000;
        let mut next_ping = now_ms() + ping_ms;
        loop {
            let wait = (next_ping - now_ms()).clamp(0, ping_ms) as u32;
            select! {
                kick = kicks.next() => {
                    if kick.is_none() {
                        return live;
                    }
                    while kicks.try_recv().is_ok() {}
                    let Some(topics): Option<Vec<Topic>> = gateway.with(|hub| hub.wanted.topics()) else {
                        return live;
                    };
                    if topics != sent {
                        if socket.send(ToGateway::Subscribe { topics: topics.clone() }).await.is_err() {
                            return live;
                        }
                        sent = topics;
                    }
                },
                msg = socket.recv().fuse() => match msg {
                    Ok(msg) => {
                        live = true;
                        gateway.with(|hub| hub.heard_from(msg));
                    }
                    Err(_) => return live,
                },
                _ = sleep(wait).fuse() => {
                    next_ping = now_ms() + ping_ms;
                    if socket.send(ToGateway::Ping).await.is_err() {
                        return live;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    fn channel() -> Topic {
        Topic::Channel(Uuid::new_v4())
    }

    #[test]
    fn topics_are_counted() {
        let mut wanted = Wanted::default();
        let (a, b) = (channel(), channel());
        assert!(wanted.add(a));
        assert!(!wanted.add(a));
        assert!(wanted.add(b));
        assert_eq!(wanted.topics(), vec![a, b]);
        // Still wanted by the other.
        assert!(!wanted.remove(a));
        assert_eq!(wanted.topics(), vec![a, b]);
        assert!(wanted.remove(a));
        assert_eq!(wanted.topics(), vec![b]);
        // Never wanted: nothing changes.
        assert!(!wanted.remove(a));
        assert!(wanted.remove(b));
        assert!(wanted.topics().is_empty());
    }

    #[test]
    fn at_most_max_topics_the_oldest_first() {
        let mut wanted = Wanted::default();
        let all: Vec<Topic> = (0..MAX_TOPICS + 3).map(|_| channel()).collect();
        for topic in &all {
            wanted.add(*topic);
        }
        assert_eq!(wanted.topics(), all[..MAX_TOPICS]);
        // One going makes room for the next.
        wanted.remove(all[0]);
        assert_eq!(wanted.topics(), all[1..=MAX_TOPICS]);
    }

    #[test]
    fn wanting_kicks_the_connection_only_when_the_set_changes() {
        let (tx, mut rx) = mpsc::unbounded();
        let mut hub = Hub { kick: Some(tx), ..Hub::default() };
        let topic = channel();
        hub.want(topic);
        hub.want(topic);
        hub.unwant(topic);
        assert!(rx.try_recv().is_ok());
        assert!(rx.try_recv().is_err());
        hub.unwant(topic);
        assert!(rx.try_recv().is_ok());
    }

    #[test]
    fn waits_slow_down_only_for_heard_topics() {
        assert_eq!(interval(false, 3_000, SAFETY_POLL_MS), 3_000);
        assert_eq!(interval(true, 3_000, SAFETY_POLL_MS), SAFETY_POLL_MS);
        // Board nav keeps its pace either way.
        assert_eq!(interval(true, 10_000, 10_000), 10_000);

        let (a, b) = (channel(), channel());
        let mut hub = Hub::default();
        hub.want(a);
        hub.want(b);
        assert_eq!(hub.connect(), vec![a, b]);
        // Not until the gateway says so, and only what it accepted.
        assert!(!hub.is_heard(a));
        hub.heard_from(FromGateway::Subscribed { topics: vec![a] });
        assert!(hub.is_heard(a));
        assert!(!hub.is_heard(b));
        hub.disconnect();
        assert!(!hub.is_heard(a));
    }

    #[test]
    fn changes_bump_their_topic_and_resyncs_everything() {
        let (a, b) = (channel(), channel());
        let mut hub = Hub::default();
        hub.connect();
        // Connecting: everything once.
        hub.heard_from(FromGateway::Subscribed { topics: vec![a] });
        assert_eq!((hub.generation(a), hub.generation(b)), (1, 1));

        hub.heard_from(FromGateway::Changed { topic: a });
        assert_eq!((hub.generation(a), hub.generation(b)), (2, 1));
        hub.heard_from(FromGateway::Pong);
        assert_eq!((hub.generation(a), hub.generation(b)), (2, 1));
        hub.heard_from(FromGateway::Resync);
        assert_eq!((hub.generation(a), hub.generation(b)), (3, 2));

        // Newly heard on the same connection: just that one.
        hub.heard_from(FromGateway::Subscribed { topics: vec![a, b] });
        assert_eq!((hub.generation(a), hub.generation(b)), (3, 3));

        // Reconnecting: everything again.
        hub.disconnect();
        hub.connect();
        hub.heard_from(FromGateway::Subscribed { topics: vec![a, b] });
        assert_eq!((hub.generation(a), hub.generation(b)), (4, 4));
    }

    #[test]
    fn waits_are_woken() {
        let mut hub = Hub::default();
        let mut woken = hub.waiter();
        // A dropped wait is forgotten at the next.
        drop(hub.waiter());
        let _next = hub.waiter();
        assert_eq!(hub.waiting.len(), 2);
        assert_eq!(woken.try_recv(), Ok(None));
        hub.heard_from(FromGateway::Resync);
        assert_eq!(woken.try_recv(), Ok(Some(())));
        assert!(hub.waiting.is_empty());
    }
}
