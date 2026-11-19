//! Who's asking, and whether they may: one access check for both ways in.
//! In the app that's being on the board and a role that allows the change
//! (`api::boards::ensure_*` are this); through MCP it's also the token,
//! the board's MCP switch, the role's `mcp.read` / `mcp.write` and a
//! verified email (docs/guides/mcp.md#who-may-do-what). Each way words its
//! refusals for its own readers: people in the app, or an assistant.

use std::{borrow::Cow, collections::HashMap, sync::Mutex};

use uuid::Uuid;

use super::{ActionError, ActionResult};
use crate::{
    auth::session::SignedIn,
    db::{
        self,
        api_tokens::Bearer,
        spaces::{Holder, Sight},
    },
    locks::MutexExt,
    state::AppState,
};
use models::board::{Access, Permission};

/// What an action needs on its board.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Need {
    /// To look.
    Read,
    /// A change, which the caller's role must allow (`Edit` to write a
    /// page, `Delete` to trash it, `Spaces` to add a space, ...).
    Write(Permission),
}

impl From<Option<Permission>> for Need {
    fn from(permission: Option<Permission>) -> Self {
        permission.map_or(Need::Read, Need::Write)
    }
}

/// How the caller came.
#[derive(Clone, Copy, Debug)]
pub enum Via<'a> {
    /// Signed in to the app (a server function).
    App,
    /// An MCP client, with this token.
    Mcp(&'a Bearer),
}

/// Someone doing something, and how they came. Remembers the access it
/// looked up, so an adapter can check before its own steps and the action
/// it then calls checks again for free.
pub struct Actor<'a> {
    pub state: &'a AppState,
    pub user: Uuid,
    /// Whether their email is confirmed.
    pub verified: bool,
    pub via: Via<'a>,
    /// The board looked up last, and the caller's access there.
    reached: Mutex<Option<(Uuid, Access)>>,
    /// How they see the spaces things are in (`db::spaces::sight`), by
    /// board and thing, as looked up.
    sights: Mutex<HashMap<(Uuid, Holder), Sight>>,
}

impl<'a> Actor<'a> {
    fn new(state: &'a AppState, user: Uuid, verified: bool, via: Via<'a>) -> Self {
        Self { state, user, verified, via, reached: Mutex::new(None), sights: Mutex::new(HashMap::new()) }
    }

    /// Someone signed in to the app, or a guest on their own board (who
    /// counts as verified: nobody else is there).
    pub fn app(state: &'a AppState, user: &impl SignedIn) -> Self {
        let user = user.user();
        Self::new(state, user.id, user.email_verified || user.is_guest, Via::App)
    }

    /// Someone in the app, for access checks alone (`api::boards::ensure_*`):
    /// counts as unverified, so `require_verified` refuses.
    pub fn checking(state: &'a AppState, user: Uuid) -> Self {
        Self::new(state, user, false, Via::App)
    }

    /// An MCP client, with the token it came with.
    pub fn mcp(state: &'a AppState, bearer: &'a Bearer) -> Self {
        Self::new(state, bearer.user_id, bearer.verified, Via::Mcp(bearer))
    }

    /// `app` for people in the app, `mcp` for an assistant, where the two
    /// have always been told different things.
    pub fn say(&self, app: impl Into<Cow<'static, str>>, mcp: impl Into<Cow<'static, str>>) -> Cow<'static, str> {
        match self.via {
            Via::App => app.into(),
            Via::Mcp(_) => mcp.into(),
        }
    }

    /// In the app, adding things (and copies) takes a confirmed email; the
    /// first check of those actions. Through MCP every change takes one,
    /// which `allow` checks, so here it's nothing.
    pub fn require_verified(&self) -> ActionResult<()> {
        match self.via {
            Via::App if !self.verified => Err(ActionError::Forbidden(
                "confirm your email first: open the link we sent you, or send a new one from Settings → Account".into(),
            )),
            _ => Ok(()),
        }
    }

    /// Their access to `board`, if they may `need` there.
    pub async fn board(&self, board: Uuid, need: Need) -> ActionResult<Access> {
        let access = self.reach(board).await?;
        self.allow(access, need, false)
    }

    /// `board`, for something in a space (`thing`): in someone else's
    /// private space, or a members-only one you're not on, it's as if it
    /// weren't there; in your own private space your role's permissions
    /// don't limit you (MCP's own still do).
    pub async fn within(&self, board: Uuid, thing: Holder, need: Need) -> ActionResult<Access> {
        let access = self.reach(board).await?;
        self.inside(access, board, thing, need).await
    }

    /// `within`, with the caller's `access` to `board` (from `reach`)
    /// already in hand.
    pub async fn inside(&self, access: Access, board: Uuid, thing: Holder, need: Need) -> ActionResult<Access> {
        let own = match self.sight(board, thing).await? {
            Sight::Hidden => {
                return Err(ActionError::NotFound(
                    self.say("not found, or it's in a space you can't see", "not found on this board"),
                ));
            }
            Sight::Own => true,
            Sight::Shared | Sight::Listed => false,
        };
        self.allow(access, need, own)
    }

    /// Their access to `board`, if they may look inside it at all: they're
    /// on it, and through MCP, the token is for it, MCP is on there and
    /// their role includes it. The only lookups the checks make, so each
    /// action makes them once (and the actor keeps them); `allow` then
    /// decides what that access permits.
    pub async fn reach(&self, board: Uuid) -> ActionResult<Access> {
        if let Some((seen, access)) = &*self.reached.locked()
            && *seen == board
        {
            return Ok(access.clone());
        }
        let access = match self.via {
            Via::App => self.reach_in_app(board).await?,
            Via::Mcp(bearer) => self.reach_through_mcp(bearer, board).await?,
        };
        *self.reached.locked() = Some((board, access.clone()));
        Ok(access)
    }

    async fn reach_in_app(&self, board: Uuid) -> ActionResult<Access> {
        let Some((_, access)) = db::boards::access(&self.state.db, board, self.user).await? else {
            return Err(ActionError::NotFound("no such board".into()));
        };
        access.ok_or(ActionError::Forbidden("only the board's members can see inside it".into()))
    }

    async fn reach_through_mcp(&self, bearer: &Bearer, board: Uuid) -> ActionResult<Access> {
        // The token first, before any lookup.
        if !bearer.allows_board(board) {
            return Self::through_mcp(bearer, board, None, false);
        }
        let db = &self.state.db;
        let access = db::boards::member_access(db, board, self.user).await?;
        let enabled = match access {
            Some(_) => db::boards::mcp_enabled(db, board).await? == Some(true),
            None => false,
        };
        Self::through_mcp(bearer, board, access, enabled)
    }

    /// What `reach` decides from what it looks up: their `access` to
    /// `board` (`None` if they aren't on it) and whether its MCP switch is
    /// on. For a summary of many boards read at once
    /// (`db::boards::reached`, for MCP's `list_boards`), so each needs no
    /// lookup of its own.
    pub fn reach_from(&self, board: Uuid, access: Option<Access>, mcp_enabled: bool) -> ActionResult<Access> {
        match self.via {
            Via::App => access.ok_or(ActionError::Forbidden("only the board's members can see inside it".into())),
            Via::Mcp(bearer) => Self::through_mcp(bearer, board, access, mcp_enabled),
        }
    }

    fn through_mcp(bearer: &Bearer, board: Uuid, access: Option<Access>, mcp_enabled: bool) -> ActionResult<Access> {
        let refused = |message: Cow<'static, str>| Err(ActionError::Forbidden(message));
        if !bearer.allows_board(board) {
            return refused("this token isn't for that board".into());
        }
        let Some(access) = access else {
            return Err(ActionError::NotFound("no such board, or you aren't on it".into()));
        };
        if !mcp_enabled {
            return refused(
                "MCP is off for this board; its owner or an admin can turn it on in the board's Settings, under MCP"
                    .into(),
            );
        }
        if !access.can(Permission::McpRead) {
            return refused(
                format!("your role on this board ({}) doesn't include MCP access", access.role_name).into(),
            );
        }
        Ok(access)
    }

    /// `access` (from `reach`), if it allows `need`; `own` means it's for
    /// the caller's own private space, where their role's permissions
    /// don't apply (but through MCP, its own and verification still do).
    pub fn allow(&self, access: Access, need: Need, own: bool) -> ActionResult<Access> {
        let Need::Write(permission) = need else {
            return Ok(access);
        };
        self.may_change(&access)?;
        if !own && !access.can(permission) {
            return Err(ActionError::Forbidden(permission.refusal().into()));
        }
        Ok(access)
    }

    /// Whether `access` (from `reach`) lets them make changes at all, before
    /// what each change needs of their role: through MCP, the role's
    /// `mcp.write` and a verified email; in the app, nothing more.
    pub fn may_change(&self, access: &Access) -> ActionResult<()> {
        if let Via::Mcp(_) = self.via {
            if !access.can(Permission::McpWrite) {
                return Err(ActionError::Forbidden(
                    format!("your role on this board ({}) can read through MCP but not make changes", access.role_name)
                        .into(),
                ));
            }
            if !self.verified {
                return Err(ActionError::Forbidden(
                    "verify your email address on SandHouse before making changes".into(),
                ));
            }
        }
        Ok(())
    }

    /// Their access to `board`, if they may put document `doc` in the
    /// trash, take it out, delete it or take things out of it: what their
    /// role allows (`Permission::Delete`), or, if it lets them add
    /// documents (`Permission::Edit`), one that only they have worked on,
    /// with everything under it (`db::space_docs::only_by`), so a page made
    /// by mistake needs no admin to clear it away.
    pub async fn may_bin(&self, board: Uuid, doc: Uuid) -> ActionResult<Access> {
        let thing = Holder::SpaceDoc(doc);
        let refused = match self.within(board, thing, Need::Write(Permission::Delete)).await {
            Err(ActionError::Forbidden(why)) => why,
            allowed_or_not => return allowed_or_not,
        };
        // Those who can't add documents are told what they can't do.
        let access = match self.within(board, thing, Need::Write(Permission::Edit)).await {
            Err(ActionError::Forbidden(_)) => return Err(ActionError::Forbidden(refused)),
            access => access?,
        };
        match db::space_docs::only_by(&self.state.db, board, doc, self.user).await? {
            true => Ok(access),
            false => Err(ActionError::Forbidden(
                "your role here can only delete what nobody else has changed, and someone else has changed this or what's in it"
                    .into(),
            )),
        }
    }

    /// Looks up how they see the spaces of space documents `docs` on
    /// `board` all at once (`db::spaces::doc_sights`), for checks that then
    /// ask of each (`within`, with `Holder::SpaceDoc`): one query, not one
    /// a document. Only for documents already there: one made after would
    /// read as the missing one did.
    pub async fn see_docs(&self, board: Uuid, docs: &[Uuid]) -> ActionResult<()> {
        let found = db::spaces::doc_sights(&self.state.db, board, docs, self.user).await?;
        let mut sights = self.sights.locked();
        for (doc, sight) in found {
            sights.insert((board, Holder::SpaceDoc(doc)), sight);
        }
        for &doc in docs {
            sights.entry((board, Holder::SpaceDoc(doc))).or_insert(Sight::Shared);
        }
        Ok(())
    }

    /// `db::spaces::sight`, looked up once per thing.
    pub async fn sight(&self, board: Uuid, thing: Holder) -> ActionResult<Sight> {
        let key = (board, thing);
        if let Some(sight) = self.sights.locked().get(&key) {
            return Ok(*sight);
        }
        let sight = db::spaces::sight(&self.state.db, board, thing, self.user).await?;
        self.sights.locked().insert(key, sight);
        Ok(sight)
    }
}
