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
//! everything (`Resync`), when it's just started telling us about the topic
//! and what was fetched is older than `JOIN_WINDOW_MS` (newer, and the
//! gateway says if it changed since), or after a while anyway: `SAFETY_POLL_MS` while the gateway
//! is telling us about the topic, and the loop's own interval while it isn't
//! (not connected yet, down, or the topic wasn't accepted). Without a
//! gateway, outside the shell, it's just `sleep`.
//!
//! What's wanted is counted per topic, so two parts of a page on one topic
//! are one subscription, dropped when the last of them goes. Each change to
//! the set is sent as a whole new `Subscribe`.
//!
//! Documents open on the device are sent the same way (`Gateway::open_docs`,
//! from `device_docs::use_doc_stream`), and their edits come back as
//! `DocNews` (`Gateway::take_news`), an edit sent in parts put together
//! first. Where my caret is in them goes out the same way
//! (`Gateway::say_caret`), and others' come into `Gateway::carets`, for
//! their editors.

use std::collections::{HashMap, HashSet, VecDeque};

use chrono::Utc;
use dioxus::prelude::*;
use futures_channel::{mpsc, oneshot};
use futures_util::future::{Either, select};
use uuid::Uuid;

use crate::sleep;
use models::{
    collab::Bytes,
    gateway::{
        CARET_SECS, Caret, DocAt, FromGateway, JOIN_WINDOW_MS, MAX_OPEN_DOCS, MAX_TOPICS, SAFETY_POLL_MS, SeqEdit,
        Topic,
    },
    user::User,
};

/// What the gateway says about the documents open here, for `device_docs`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum DocNews {
    /// Edits of an open document, in order.
    Edits { board: Uuid, doc: Uuid, edits: Vec<SeqEdit> },
    /// An open document's edits can't come this way: fetch it.
    Behind { board: Uuid, doc: Uuid },
}

/// Someone else's caret in a document open here (`FromGateway::Caret`),
/// and when it was last heard of.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OthersCaret {
    pub user: Uuid,
    pub caret: Caret,
    pub heard_ms: i64,
}

/// The shell's gateway: what's wanted and what's been heard. `Copy`, for
/// loops and drops to hold.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Gateway {
    hub: CopyValue<Hub>,
    /// Others' carets in the documents open here, by document: gone after
    /// `CARET_SECS` without word of them, or when the connection drops.
    carets: Signal<HashMap<Uuid, Vec<OthersCaret>>>,
}

impl Gateway {
    /// `f` on the hub, unless the shell (and the hub with it) has gone.
    fn with<R>(self, f: impl FnOnce(&mut Hub) -> R) -> Option<R> {
        let mut hub = self.hub;
        let mut hub = hub.try_write().ok()?;
        Some(f(&mut hub))
    }

    /// The documents open here now, each at the edit it has: sent when
    /// which they are changes, and in full on every connect.
    pub(crate) fn open_docs(self, docs: Vec<DocAt>) {
        self.with(|hub| hub.open_docs(docs));
    }

    /// Where my caret is in open document `doc` (`None`: I've left its
    /// editor), sent at once; only the latest, if several wait.
    pub(crate) fn say_caret(self, doc: Uuid, caret: Option<Caret>) {
        self.with(|hub| {
            hub.carets_out.insert(doc, caret);
            hub.kick();
        });
    }

    /// Others' carets in `doc`, read: the caller hears when they move.
    pub(crate) fn carets_in(self, doc: Uuid) -> Vec<OthersCaret> {
        self.carets.try_read().ok().and_then(|book| book.get(&doc).cloned()).unwrap_or_default()
    }

    /// Others' carets in `doc`, as they are now.
    pub(crate) fn peek_carets(self, doc: Uuid) -> Vec<OthersCaret> {
        self.carets.try_peek().ok().and_then(|book| book.get(&doc).cloned()).unwrap_or_default()
    }

    fn heard_caret(self, doc: Uuid, user: Uuid, caret: Option<Caret>) {
        let mut carets = self.carets;
        let Ok(mut book) = carets.try_write() else { return };
        let list = book.entry(doc).or_default();
        list.retain(|other| other.user != user);
        if let Some(caret) = caret {
            list.push(OthersCaret { user, caret, heard_ms: now_ms() });
        }
        if list.is_empty() {
            book.remove(&doc);
        }
    }

    /// Drops carets not heard of for `CARET_SECS` (`all`: every one, the
    /// connection gone).
    fn forget_carets(self, all: bool) {
        let mut carets = self.carets;
        let since = now_ms() - i64::from(CARET_SECS) * 1000;
        let stale =
            carets.try_read().is_ok_and(|book| book.values().flatten().any(|other| all || other.heard_ms < since));
        if stale && let Ok(mut book) = carets.try_write() {
            for list in book.values_mut() {
                list.retain(|other| !all && other.heard_ms >= since);
            }
            book.retain(|_, list| !list.is_empty());
        }
    }

    /// What's heard about the documents open here: for the one reader
    /// (`device_docs::use_doc_stream`), `None` once taken.
    pub(crate) fn take_news(self) -> Option<mpsc::UnboundedReceiver<DocNews>> {
        self.with(|hub| {
            let (tx, rx) = mpsc::unbounded();
            hub.news.is_none().then(|| {
                hub.news = Some(tx);
                rx
            })
        })
        .flatten()
    }
}

/// The shell's gateway, if there is one (outside the shell, none).
pub(crate) fn try_use_gateway() -> Option<Gateway> {
    try_use_context::<Gateway>()
}

/// Makes the gateway for the shell, and keeps it connected while `me` is
/// someone. Only the browser and the apps connect: on the server, where
/// nothing outlives the render, it never does.
pub(crate) fn provide_gateway(me: Signal<Option<User>>) {
    let gateway =
        use_context_provider(|| Gateway { hub: CopyValue::new(Hub::default()), carets: Signal::new(HashMap::new()) });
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
    // Others' carets that have gone quiet (they went without saying).
    use_future(move || async move {
        if cfg!(any(all(feature = "web", target_arch = "wasm32"), feature = "native")) {
            loop {
                sleep(5_000).await;
                gateway.forget_carets(false);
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
        let (seen, joined) = match (gateway, topic) {
            (Some(gateway), Some(topic)) => gateway.with(|hub| {
                hub.want(topic);
                (hub.generation(topic), hub.joined.get(&topic).copied().unwrap_or(0))
            }),
            _ => None,
        }
        .unwrap_or_default();
        TopicWatch {
            gateway,
            topic,
            seen: CopyValue::new(seen),
            // The page fetches what it shows as it opens (or just did).
            fetched: CopyValue::new(now_ms()),
            joined: CopyValue::new(joined),
        }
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
    /// When the page last fetched: as it opened, or when `changed` (or
    /// `moved`) last said to.
    fetched: CopyValue<i64>,
    /// When the gateway started telling us about the topic, as last seen
    /// (`Hub::joined`).
    joined: CopyValue<i64>,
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

    /// Whether the gateway is telling us about the topic now: connected,
    /// and the topic accepted.
    pub fn heard(self) -> bool {
        let (Some(gateway), Some(topic)) = (self.gateway, self.topic) else { return false };
        gateway.with(|hub| hub.is_heard(topic)).unwrap_or(false)
    }

    /// Notes that the page is fetching now, for its own reasons (a loop on
    /// its own clock): what `changed` and `moved` weigh joining against.
    pub fn fetching(self) {
        let mut fetched = self.fetched;
        fetched.set(now_ms());
    }

    /// Whether the topic has changed since this last returned (or `changed`
    /// did), without waiting: for a loop that wakes on its own clock.
    pub fn moved(self) -> bool {
        let Some(gateway) = self.gateway else { return false };
        gateway.with(|hub| self.news(hub)).unwrap_or(false)
    }

    /// Whether to fetch again (and it's taken as fetched now): the topic
    /// changed, or the gateway's just started telling us about it and what
    /// was fetched is too old for it to say whether it changed since.
    fn news(self, hub: &Hub) -> bool {
        let Some(topic) = self.topic else { return false };
        let (mut seen, mut fetched, mut joined) = (self.seen, self.fetched, self.joined);
        let generation = hub.generation(topic);
        let mut news = generation != *seen.peek();
        seen.set(generation);
        if let Some(&at) = hub.joined.get(&topic)
            && at != *joined.peek()
        {
            joined.set(at);
            news |= too_old(*fetched.peek(), at);
        }
        if news {
            fetched.set(now_ms());
        }
        news
    }

    async fn wait(self, poll_ms: u32, heard_ms: u32) {
        let (Some(gateway), Some(topic)) = (self.gateway, self.topic) else {
            return sleep(poll_ms).await;
        };
        let start = now_ms();
        loop {
            // Asks again after each wake: the topic may have changed, or the
            // gateway connected or dropped, which changes how long to wait.
            let Some((news, heard, woken)) = gateway.with(|hub| (self.news(hub), hub.is_heard(topic), hub.waiter()))
            else {
                return sleep(poll_ms).await;
            };
            if news {
                return;
            }
            let wait = i64::from(interval(heard, poll_ms, heard_ms));
            let left = start + wait - now_ms();
            if left <= 0 {
                // Fetched again on the clock.
                let mut fetched = self.fetched;
                fetched.set(now_ms());
                return;
            }
            let pause = Box::pin(sleep(u32::try_from(left).unwrap_or(u32::MAX)));
            if let Either::Right(_) = select(woken, pause).await {
                return;
            }
        }
    }
}

/// Whether what was fetched at `fetched` is too long before its topic was
/// heard (`joined`) for the gateway to say if it changed since.
fn too_old(fetched: i64, joined: i64) -> bool {
    fetched < joined - i64::from(JOIN_WINDOW_MS)
}

/// How long a loop waits before fetching anyway: `heard_ms` while the
/// gateway is telling us about its topic, its own `poll_ms` while not.
fn interval(heard: bool, poll_ms: u32, heard_ms: u32) -> u32 {
    if heard { heard_ms } else { poll_ms }
}

fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

/// Which documents `docs` are, in order, to tell whether that changed.
fn doc_ids(docs: &[DocAt]) -> Vec<Uuid> {
    docs.iter().map(|doc| doc.id).collect()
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
    /// What the gateway said it's telling us about; empty while not
    /// connected.
    heard: HashSet<Topic>,
    /// When each topic heard started being heard: when the `Subscribe` that
    /// asked for it was sent. Changes since then come as `Changed`, and
    /// those up to `JOIN_WINDOW_MS` before too (`TopicWatch::news`).
    joined: HashMap<Topic, i64>,
    /// When each `Subscribe` not yet answered was sent, oldest first.
    asked: VecDeque<i64>,
    /// Bumped for a topic on `Changed`, and `everything` for all of them.
    /// A wait returns once their sum passes what it last saw.
    changes: HashMap<Topic, u64>,
    everything: u64,
    /// The waits under way. All are woken on anything, and each checks for
    /// itself: there are only ever a few.
    waiting: Vec<oneshot::Sender<()>>,
    /// Tells the connection that what's wanted has changed.
    kick: Option<mpsc::UnboundedSender<()>>,
    /// The documents open here, at the edits they have (`open_docs`).
    docs: Vec<DocAt>,
    /// Where what's heard about them goes (`take_news`).
    news: Option<mpsc::UnboundedSender<DocNews>>,
    /// An edit coming in parts (`FromGateway::EditChunk`): which, and what's
    /// come of it so far.
    chunk: Option<((Uuid, i64), Vec<u8>)>,
    /// Where my caret is in each open document, waiting to go
    /// (`Gateway::say_caret`).
    carets_out: HashMap<Uuid, Option<Caret>>,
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

    /// The documents open here now: kicks the connection when which they
    /// are changes (not just how far they are).
    fn open_docs(&mut self, mut docs: Vec<DocAt>) {
        docs.truncate(MAX_OPEN_DOCS);
        let changed = doc_ids(&docs) != doc_ids(&self.docs);
        self.docs = docs;
        if changed {
            self.kick();
        }
    }

    fn tell(&self, news: DocNews) {
        if let Some(tx) = &self.news {
            let _ = tx.unbounded_send(news);
        }
    }

    /// One part of an edit sent in parts: the whole edit once its last
    /// part is here. A part out of turn drops what was put together, and
    /// the document is fetched instead.
    fn chunk(&mut self, board: Uuid, doc: Uuid, seq: i64, part: u32, parts: u32, bytes: Bytes) {
        let key = (doc, seq);
        let mut sofar = match self.chunk.take() {
            Some((had, sofar)) if had == key && part > 0 => sofar,
            _ if part == 0 => Vec::new(),
            _ => return self.tell(DocNews::Behind { board, doc }),
        };
        sofar.extend(bytes.0);
        if part + 1 == parts {
            self.tell(DocNews::Edits { board, doc, edits: vec![SeqEdit { seq, edit: Bytes(sofar) }] });
        } else {
            self.chunk = Some((key, sofar));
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
        self.wanted.topics()
    }

    /// A `Subscribe` is being sent now.
    fn asking(&mut self) {
        self.asked.push_back(now_ms());
    }

    /// Dropped: the waits go back to their own pace.
    fn disconnect(&mut self) {
        self.connected = false;
        self.heard.clear();
        self.asked.clear();
        self.chunk = None;
        self.wake();
    }

    fn heard_from(&mut self, msg: FromGateway) {
        match msg {
            FromGateway::Subscribed { topics } => {
                let topics: HashSet<Topic> = topics.into_iter().collect();
                // Newly heard (all of them, just connected): what was
                // fetched before then may have missed a change. The gateway
                // says which changed lately; what was fetched longer ago is
                // fetched again (`TopicWatch::news`).
                let asked = self.asked.pop_front().unwrap_or_else(now_ms);
                for topic in topics.difference(&self.heard) {
                    self.joined.insert(*topic, asked);
                }
                self.joined.retain(|topic, _| topics.contains(topic));
                self.heard = topics;
            }
            FromGateway::Changed { topic } => *self.changes.entry(topic).or_default() += 1,
            FromGateway::Resync => self.everything += 1,
            FromGateway::Pong | FromGateway::Opened { .. } => return,
            FromGateway::Edits { board, doc, edits } => return self.tell(DocNews::Edits { board, doc, edits }),
            FromGateway::EditChunk { board, doc, seq, part, parts, bytes } => {
                return self.chunk(board, doc, seq, part, parts, bytes);
            }
            FromGateway::Behind { board, doc } => return self.tell(DocNews::Behind { board, doc }),
            // The connection hands these to `Gateway::heard_caret`.
            FromGateway::Caret { .. } => return,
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

    use super::{Gateway, Hub, doc_ids, now_ms};
    use crate::sleep;
    use models::{
        gateway::{FromGateway, PING_SECS, ToGateway},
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
                gateway.forget_carets(true);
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
        let Some((mut sent, open)) = gateway.with(|hub| {
            hub.asking();
            (hub.connect(), hub.docs.clone())
        }) else {
            return false;
        };
        if socket.send(ToGateway::Subscribe { topics: sent.clone() }).await.is_err() {
            return false;
        }
        let mut sent_docs = doc_ids(&open);
        if !open.is_empty() && socket.send(ToGateway::Docs { open }).await.is_err() {
            return false;
        }
        if socket.send(ToGateway::HearCarets).await.is_err() {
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
                    let Some((topics, open, carets)) = gateway
                        .with(|hub| (hub.wanted.topics(), hub.docs.clone(), std::mem::take(&mut hub.carets_out)))
                    else {
                        return live;
                    };
                    if topics != sent {
                        gateway.with(Hub::asking);
                        if socket.send(ToGateway::Subscribe { topics: topics.clone() }).await.is_err() {
                            return live;
                        }
                        sent = topics;
                    }
                    let ids = doc_ids(&open);
                    if ids != sent_docs {
                        if socket.send(ToGateway::Docs { open }).await.is_err() {
                            return live;
                        }
                        sent_docs = ids;
                    }
                    // After the documents: a caret in one just opened is
                    // only taken once it's open.
                    for (doc, caret) in carets {
                        if socket.send(ToGateway::Caret { doc, caret }).await.is_err() {
                            return live;
                        }
                    }
                },
                msg = socket.recv().fuse() => match msg {
                    Ok(FromGateway::Caret { doc, user, caret, .. }) => {
                        live = true;
                        gateway.heard_caret(doc, user, caret);
                    }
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
    fn an_edit_in_parts_is_put_together_and_one_out_of_turn_fetches_it() {
        let (tx, mut rx) = mpsc::unbounded();
        let mut hub = Hub { news: Some(tx), ..Hub::default() };
        let (board, doc) = (Uuid::new_v4(), Uuid::new_v4());
        let part = |part, bytes: &[u8]| FromGateway::EditChunk {
            board,
            doc,
            seq: 9,
            part,
            parts: 3,
            bytes: Bytes(bytes.to_vec()),
        };
        hub.heard_from(part(0, b"ab"));
        hub.heard_from(part(1, b"cd"));
        assert!(rx.try_recv().is_err(), "not whole yet");
        hub.heard_from(part(2, b"e"));
        let whole = vec![SeqEdit { seq: 9, edit: Bytes(b"abcde".to_vec()) }];
        assert_eq!(rx.try_recv().unwrap(), DocNews::Edits { board, doc, edits: whole });

        // A part missing (the connection dropped meanwhile).
        hub.heard_from(part(0, b"ab"));
        hub.disconnect();
        hub.heard_from(part(1, b"cd"));
        assert_eq!(rx.try_recv().unwrap(), DocNews::Behind { board, doc });
    }

    #[test]
    fn open_documents_are_sent_again_only_when_which_they_are_changes() {
        let (tx, mut kicks) = mpsc::unbounded();
        let mut hub = Hub { kick: Some(tx), ..Hub::default() };
        let (board, a, b) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        hub.open_docs(vec![DocAt { board, id: a, head: 1 }]);
        assert!(kicks.try_recv().is_ok());
        // Further along: kept for the next connect, but nothing sent.
        hub.open_docs(vec![DocAt { board, id: a, head: 5 }]);
        assert!(kicks.try_recv().is_err());
        assert_eq!(hub.docs[0].head, 5);
        hub.open_docs(vec![DocAt { board, id: a, head: 5 }, DocAt { board, id: b, head: 0 }]);
        assert!(kicks.try_recv().is_ok());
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
        hub.heard_from(FromGateway::Changed { topic: a });
        assert_eq!((hub.generation(a), hub.generation(b)), (1, 0));
        hub.heard_from(FromGateway::Pong);
        assert_eq!((hub.generation(a), hub.generation(b)), (1, 0));
        hub.heard_from(FromGateway::Resync);
        assert_eq!((hub.generation(a), hub.generation(b)), (2, 1));
    }

    #[test]
    fn topics_join_when_the_subscribe_asking_for_them_was_sent() {
        let (a, b) = (channel(), channel());
        let mut hub = Hub::default();
        hub.connect();
        hub.asked.push_back(1_000);
        hub.heard_from(FromGateway::Subscribed { topics: vec![a] });
        // Joining isn't a change: whether to fetch again is the page's
        // (`too_old`), and the gateway's `Changed` after.
        assert_eq!(hub.generation(a), 0);
        assert_eq!(hub.joined.get(&a), Some(&1_000));

        // Newly heard on the same connection: just that one joins then.
        hub.asked.push_back(5_000);
        hub.heard_from(FromGateway::Subscribed { topics: vec![a, b] });
        assert_eq!((hub.joined[&a], hub.joined[&b]), (1_000, 5_000));

        // Reconnecting: all of them join again; and those no longer heard
        // are forgotten.
        hub.disconnect();
        hub.connect();
        hub.asked.push_back(9_000);
        hub.heard_from(FromGateway::Subscribed { topics: vec![b] });
        assert_eq!(hub.joined.get(&b), Some(&9_000));
        assert!(!hub.joined.contains_key(&a));
    }

    #[test]
    fn only_what_was_fetched_before_the_window_is_fetched_again_on_joining() {
        let window = i64::from(JOIN_WINDOW_MS);
        // Fetched as the page opened, heard a moment later.
        assert!(!too_old(10_000, 10_300));
        // Fetched before a drop; heard again after the window.
        assert!(too_old(10_000, 10_000 + window + 1));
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
