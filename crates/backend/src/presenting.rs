//! Presentations being presented live: who's presenting each, the slide
//! they're on, and the websockets of everyone following along
//! (`api::slides::present_live`, `follow_live`). The presenter's moves go
//! straight out to the followers.
//!
//! In memory, so it's per process, like voice calls (`backend::voice`): a
//! restart drops every live presentation, and the presenter's browser
//! starts it again. One presentation has one presenter at a time; the same
//! person presenting from another tab takes over.

use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use uuid::Uuid;

use models::{
    slides::{LiveSession, LiveToBrowser},
    user::PublicUser,
};

/// Every live presentation, by presentation.
///
/// Lives in this process's memory, so with more than one copy of the app
/// the proxy must send every route that uses it to the same copy. Keep such
/// routes under the paths listed in docs/guides/ci-and-deploy.md ("More
/// than one copy"), or add to that list and prod's nginx config.
#[derive(Default)]
pub struct PresentHub {
    sessions: Mutex<HashMap<Uuid, Session>>,
    next: AtomicU64,
}

struct Session {
    board: Uuid,
    presenter: PublicUser,
    /// Which websocket is presenting, so a stop from an old one (a tab
    /// that was taken over) doesn't end the new one.
    conn: u64,
    to_presenter: UnboundedSender<LiveToBrowser>,
    slide: Uuid,
    followers: HashMap<u64, UnboundedSender<LiveToBrowser>>,
}

impl Session {
    fn tell_followers(&self, msg: &LiveToBrowser) {
        for tx in self.followers.values() {
            let _ = tx.send(msg.clone());
        }
    }

    fn tell_count(&self) {
        let _ = self.to_presenter.send(LiveToBrowser::Following { count: self.followers.len() as u32 });
    }
}

/// A websocket's place in a session: which one it is, and what's for it.
pub struct Joined {
    pub id: u64,
    pub rx: UnboundedReceiver<LiveToBrowser>,
}

/// Following: who's presenting, and where they are.
pub struct Following {
    pub joined: Joined,
    pub presenter: PublicUser,
    pub slide: Uuid,
}

impl PresentHub {
    fn joined(&self) -> (Joined, UnboundedSender<LiveToBrowser>) {
        let (tx, rx) = unbounded_channel();
        (Joined { id: self.next.fetch_add(1, Ordering::Relaxed), rx }, tx)
    }

    /// Starts presenting `presentation` from `slide`, or takes over from
    /// another tab of the same presenter (which is told it's been
    /// replaced; followers stay). `Err` with whoever's presenting it if
    /// it's someone else.
    pub fn start(
        &self,
        board: Uuid,
        presentation: Uuid,
        presenter: PublicUser,
        slide: Uuid,
    ) -> Result<Joined, PublicUser> {
        let mut sessions = self.sessions.lock().unwrap();
        let (joined, tx) = self.joined();
        match sessions.get_mut(&presentation) {
            Some(session) if session.presenter.id != presenter.id => return Err(session.presenter.clone()),
            Some(session) => {
                let _ = session.to_presenter.send(LiveToBrowser::Replaced);
                session.conn = joined.id;
                session.to_presenter = tx;
                if session.slide != slide {
                    session.slide = slide;
                    session.tell_followers(&LiveToBrowser::Slide { slide });
                }
                session.tell_count();
            }
            None => {
                let session =
                    Session { board, presenter, conn: joined.id, to_presenter: tx, slide, followers: HashMap::new() };
                session.tell_count();
                sessions.insert(presentation, session);
            }
        }
        Ok(joined)
    }

    /// The presenter (websocket `conn`) moved to `slide`.
    pub fn go(&self, presentation: Uuid, conn: u64, slide: Uuid) {
        let mut sessions = self.sessions.lock().unwrap();
        if let Some(session) = sessions.get_mut(&presentation)
            && session.conn == conn
            && session.slide != slide
        {
            session.slide = slide;
            session.tell_followers(&LiveToBrowser::Slide { slide });
        }
    }

    /// The presenting websocket `conn` closed: the presentation's over, for
    /// its followers too. Nothing if another has taken over since.
    pub fn stop(&self, presentation: Uuid, conn: u64) {
        let mut sessions = self.sessions.lock().unwrap();
        if sessions.get(&presentation).is_some_and(|session| session.conn == conn)
            && let Some(session) = sessions.remove(&presentation)
        {
            session.tell_followers(&LiveToBrowser::Ended);
        }
    }

    /// Ends a presentation however it's going: it went in the trash, or
    /// was deleted.
    pub fn end(&self, presentation: Uuid) {
        if let Some(session) = self.sessions.lock().unwrap().remove(&presentation) {
            session.tell_followers(&LiveToBrowser::Ended);
            let _ = session.to_presenter.send(LiveToBrowser::Ended);
        }
    }

    /// Follows `presentation`; `None` if nobody's presenting it.
    pub fn follow(&self, presentation: Uuid) -> Option<Following> {
        let mut sessions = self.sessions.lock().unwrap();
        let session = sessions.get_mut(&presentation)?;
        let (joined, tx) = self.joined();
        session.followers.insert(joined.id, tx);
        session.tell_count();
        Some(Following { joined, presenter: session.presenter.clone(), slide: session.slide })
    }

    /// A follower's websocket (`id`) closed.
    pub fn unfollow(&self, presentation: Uuid, id: u64) {
        let mut sessions = self.sessions.lock().unwrap();
        if let Some(session) = sessions.get_mut(&presentation)
            && session.followers.remove(&id).is_some()
        {
            session.tell_count();
        }
    }

    /// What's being presented on `board` right now.
    pub fn live(&self, board: Uuid) -> Vec<LiveSession> {
        let sessions = self.sessions.lock().unwrap();
        let mut live: Vec<LiveSession> = sessions
            .iter()
            .filter(|(_, session)| session.board == board)
            .map(|(&presentation, session)| LiveSession {
                presentation,
                presenter: session.presenter.clone(),
                slide: session.slide,
                following: session.followers.len() as u32,
            })
            .collect();
        live.sort_by_key(|session| session.presentation);
        live
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(name: &str) -> PublicUser {
        PublicUser::new(Uuid::new_v4(), Some(name.into()), None)
    }

    fn drain(rx: &mut UnboundedReceiver<LiveToBrowser>) -> Vec<LiveToBrowser> {
        std::iter::from_fn(|| rx.try_recv().ok()).collect()
    }

    #[test]
    fn followers_see_the_presenters_slides_until_it_ends() {
        let hub = PresentHub::default();
        let (board, deck, one, two) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let maya = person("maya");
        let mut presenter = hub.start(board, deck, maya.clone(), one).unwrap();
        assert_eq!(drain(&mut presenter.rx), [LiveToBrowser::Following { count: 0 }]);

        let mut follower = hub.follow(deck).unwrap();
        assert_eq!((follower.presenter.id, follower.slide), (maya.id, one));
        assert_eq!(drain(&mut presenter.rx), [LiveToBrowser::Following { count: 1 }]);
        assert_eq!(hub.live(board)[0].following, 1);
        assert!(hub.live(Uuid::new_v4()).is_empty());

        hub.go(deck, presenter.id, two);
        // Not the same slide twice.
        hub.go(deck, presenter.id, two);
        assert_eq!(drain(&mut follower.joined.rx), [LiveToBrowser::Slide { slide: two }]);

        hub.stop(deck, presenter.id);
        assert_eq!(drain(&mut follower.joined.rx), [LiveToBrowser::Ended]);
        assert!(hub.follow(deck).is_none());
        assert!(hub.live(board).is_empty());
    }

    #[test]
    fn one_presenter_at_a_time_and_their_other_tab_takes_over() {
        let hub = PresentHub::default();
        let (board, deck, slide) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let maya = person("maya");
        let mut first = hub.start(board, deck, maya.clone(), slide).unwrap();
        assert_eq!(hub.start(board, deck, person("jonah"), slide).err().map(|by| by.id), Some(maya.id));

        let second = hub.start(board, deck, maya, slide).unwrap();
        assert!(drain(&mut first.rx).contains(&LiveToBrowser::Replaced));
        // The old tab closing doesn't end the new one's.
        hub.stop(deck, first.id);
        assert_eq!(hub.live(board).len(), 1);
        // Nor do its moves count.
        hub.go(deck, first.id, Uuid::new_v4());
        assert_eq!(hub.live(board)[0].slide, slide);
        hub.stop(deck, second.id);
        assert!(hub.live(board).is_empty());
    }

    #[test]
    fn ending_tells_everyone() {
        let hub = PresentHub::default();
        let (board, deck, slide) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let mut presenter = hub.start(board, deck, person("maya"), slide).unwrap();
        let mut follower = hub.follow(deck).unwrap();
        hub.unfollow(deck, follower.joined.id);
        hub.end(deck);
        assert!(drain(&mut presenter.rx).ends_with(&[LiveToBrowser::Following { count: 0 }, LiveToBrowser::Ended]));
        assert!(drain(&mut follower.joined.rx).is_empty());
    }
}
