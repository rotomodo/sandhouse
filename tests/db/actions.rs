//! `backend::actions`: what the app's server functions and MCP's tools
//! share. The `db` calls under them have their own tests; these check what
//! the action adds on top (who may, side effects like notices and
//! revisions), from both ways in.

use axum_extra::extract::cookie::Key;
use backend::{
    actions::{self, ActionError, Actor},
    auth::session::CurrentUser,
    db::{self, api_tokens::Bearer, boards, boards::RoleWrite},
    link_icons::IconClient,
    pdf::PdfClient,
    state::AppState,
};
use models::{
    board::{CustomRoleInput, Permission, Permissions, Role, RoleRef},
    inbox::NoticeKind,
    space::SpaceKind,
    study::CardInput,
    token::TokenAccess,
    user::User,
    work_item::{LabelColor, LabelInput, WorkItemInput, WorkItemState},
};
use sqlx::{PgPool, types::Uuid};

use crate::{
    notes, space_of,
    study::{app, deck_file},
    todo, user,
};

/// The server's state around `pool`, with nothing optional configured: no
/// mail (it's logged), no Google, no embedding model, no PDF service, and
/// files kept in Postgres (no R2).
pub(crate) fn state(pool: &PgPool) -> AppState {
    AppState {
        db: pool.clone(),
        bus: Default::default(),
        site: backend::state::Site {
            board_place: |_, path| Some(path.to_owned()),
            wiki_page: |board, page| format!("/boards/{board}/wiki/{page}"),
            public_wiki_page: |space, page| format!("/w/{space}/{page}"),
            item: |target, _| format!("/items/{}", target.item.id),
        },
        public_url: "http://test.invalid".into(),
        google: None,
        apple: None,
        admin_domain: None,
        mailer: None,
        signup_alerts: None,
        cookie_key: Key::generate(),
        secure_cookies: false,
        link_icons: IconClient::new().unwrap(),
        pdf: PdfClient::from_env().unwrap(),
        latex: backend::latex::LatexClient::from_env().unwrap(),
        citations: backend::citations::CitationClient::new().unwrap(),
        embedder: None,
        voice: std::sync::Arc::new(backend::voice::Livekit::from_env("http://test.invalid").unwrap()),
        presenting: Default::default(),
        presence: Default::default(),
        files: std::sync::Arc::new(backend::files::FileStore::database(pool.clone())),
    }
}

/// `user`, signed in to the app with a confirmed email.
pub(crate) fn signed_in(mut user: User) -> CurrentUser {
    user.email_verified = true;
    CurrentUser(user)
}

/// A read-write token of `user`'s for all their boards.
pub(crate) fn bearer(user: Uuid, verified: bool) -> Bearer {
    Bearer { token_id: Some(Uuid::new_v4()), user_id: user, access: TokenAccess::Write, boards: None, verified }
}

/// A board by `owner` with `members` on it, as collaborators.
pub(crate) async fn board_with(pool: &PgPool, owner: Uuid, members: &[Uuid]) -> Uuid {
    let board = boards::create(pool, owner, "Co-op puzzle game").await.unwrap();
    for &member in members {
        assert!(boards::request(pool, board, member).await.unwrap());
        assert!(boards::accept(pool, board, owner, member).await.unwrap());
    }
    board
}

pub(crate) fn forbidden<T: std::fmt::Debug>(result: Result<T, ActionError>) -> String {
    match result {
        Err(ActionError::Forbidden(message)) => message.into_owned(),
        other => panic!("expected Forbidden, got {other:?}"),
    }
}

#[sqlx::test]
async fn a_new_work_item_tells_the_other_members(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let board = board_with(&pool, maya.id, &[priya.id]).await;
    let space = todo(&pool, board).await;

    let mut input = WorkItemInput::new("  Title screen ".into(), WorkItemState::Todo);
    input.assignee_id = Some(priya.id);
    let item =
        actions::work_items::create(&Actor::app(&state, &signed_in(maya.clone())), board, space, input).await.unwrap();
    assert_eq!((item.title.as_str(), item.assignee.map(|a| a.id)), ("Title screen", Some(priya.id)));

    let theirs = db::inbox::notices(&pool, priya.id, 10).await.unwrap();
    assert_eq!(theirs.len(), 1);
    assert_eq!(
        (theirs[0].kind, theirs[0].work_item.clone()),
        (NoticeKind::WorkItem, Some((item.number, "Title screen".into())))
    );
    assert!(db::inbox::notices(&pool, maya.id, 10).await.unwrap().is_empty(), "not the one who added it");
}

#[sqlx::test]
async fn work_items_are_assigned_only_to_members(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let sam = user(&pool, "sam").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let space = todo(&pool, board).await;

    let mut input = WorkItemInput::new("Title screen".into(), WorkItemState::Todo);
    input.assignee_id = Some(sam.id);
    let result = actions::work_items::create(&Actor::app(&state, &signed_in(maya)), board, space, input).await;
    assert!(matches!(result, Err(ActionError::BadRequest(message)) if message.contains("aren't on this board")));
    assert!(db::work_items::list(&pool, board, space).await.unwrap().is_empty());
}

#[sqlx::test]
async fn a_work_item_comes_with_its_labels_or_not_at_all(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let board = board_with(&pool, maya.id, &[priya.id]).await;
    let space = todo(&pool, board).await;
    let actor = Actor::app(&state, &signed_in(maya.clone()));
    let bug = LabelInput { name: "Bug".into(), color: LabelColor::Red };
    let bug = actions::work_items::create_label(&actor, board, space, bug).await.unwrap()[0].id;
    let other = crate::trash::new_space(&pool, board, SpaceKind::Todo, maya.id, false).await;
    let theirs = LabelInput { name: "Theirs".into(), color: LabelColor::Blue };
    let theirs = actions::work_items::create_label(&actor, board, other, theirs).await.unwrap()[0].id;

    // Another todo board's label: refused, and nothing made or told.
    let input = WorkItemInput::new("Title screen".into(), WorkItemState::Todo);
    let result = actions::work_items::create_labelled(&actor, board, space, input.clone(), vec![theirs]).await;
    assert!(matches!(result, Err(ActionError::BadRequest(_))), "{result:?}");
    assert!(db::work_items::list(&pool, board, space).await.unwrap().is_empty());
    assert!(db::inbox::notices(&pool, priya.id, 10).await.unwrap().is_empty());

    let item = actions::work_items::create_labelled(&actor, board, space, input, vec![bug, bug]).await.unwrap();
    assert_eq!(item.labels, [bug]);
    assert_eq!(db::inbox::notices(&pool, priya.id, 10).await.unwrap().len(), 1);

    // Changed whole, labels and all.
    let mut input = WorkItemInput::from_item(&item);
    input.state = WorkItemState::Done;
    let result = actions::work_items::update_labelled(&actor, board, item.number, input.clone(), Some(vec![theirs]));
    assert!(matches!(result.await, Err(ActionError::BadRequest(_))));
    assert_eq!(db::work_items::find(&pool, board, item.number).await.unwrap().unwrap().state, WorkItemState::Todo);
    let changed =
        actions::work_items::update_labelled(&actor, board, item.number, input, Some(Vec::new())).await.unwrap();
    assert_eq!((changed.state, changed.labels.len()), (WorkItemState::Done, 0));
}

#[sqlx::test]
async fn a_page_made_with_a_body_keeps_it_as_a_revision(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let space = notes(&pool, board).await;

    let actor = Actor::app(&state, &signed_in(maya.clone()));
    let id = crate::new_page(&actor, board, space, None, " Level ideas ", "Ice world.").await.unwrap();
    let page = db::pages::find(&pool, board, id).await.unwrap().unwrap();
    assert_eq!((page.title.as_str(), page.body.as_str()), ("Level ideas", "Ice world."));

    let history = db::space_docs::versions(&pool, board, id).await.unwrap().unwrap();
    let latest = crate::page_version(&pool, board, id, history[0].id).await.unwrap();
    assert_eq!(latest.body, "Ice world.");
    assert_eq!(history[0].edited_by.as_ref().map(|by| by.id), Some(maya.id));
}

#[sqlx::test]
async fn cards_are_edited_alike_from_the_app_and_mcp(pool: PgPool) {
    use models::diagram::{DiagramDoc, Shape, ShapeKind};

    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    db::boards::set_mcp_enabled(&pool, board, true).await.unwrap();
    let space = space_of(&pool, board, SpaceKind::Study).await;
    let app = Actor::app(&state, &signed_in(maya.clone()));
    let token = bearer(maya.id, true);
    let mcp = Actor::mcp(&state, &token);

    let drawing = DiagramDoc { shapes: vec![Shape::new(ShapeKind::Ellipse, 0.0, 0.0, 80.0, 40.0)], edges: vec![] };
    let drawn = CardInput { back_diagram: Some(drawing.clone()), ..CardInput::text("What's this cell part?", "") };
    let deck =
        app::create_deck(&app, board, space, "Cells", "", &[drawn, CardInput::text("ATP", "energy")]).await.unwrap();
    let cards = deck_file(&pool, board, deck).await.cards;
    let (drawn, plain) = (cards[0].id.clone(), cards[1].id.clone());
    assert_eq!((cards[0].front_diagram.as_ref(), cards[0].back_diagram.as_ref()), (None, Some(&drawing)));

    // Through MCP, which writes the deck's file, a side with a drawing may
    // go without text, as in the app, and the drawing stays.
    let read = actions::space_docs::read(&mcp, board, deck).await.unwrap();
    let mut file = read.value.clone();
    file["cards"][0]["front"] = "Nucleus?".into();
    actions::space_docs::write(&mcp, board, deck, Some(&read.version), file).await.unwrap();
    let cards = deck_file(&pool, board, deck).await.cards;
    assert_eq!((cards[0].front.as_str(), cards[0].back_diagram.as_ref()), ("Nucleus?", Some(&drawing)));
    assert_eq!(cards[0].id, drawn);
    // A side with neither is refused, either way in.
    let mut file = actions::space_docs::read(&mcp, board, deck).await.unwrap().value;
    file["cards"][1]["back"] = "".into();
    let result = actions::space_docs::write(&mcp, board, deck, None, file).await;
    assert!(matches!(result, Err(ActionError::BadRequest(_))), "{result:?}");
    let result = app::update_card(&app, board, deck, &plain, CardInput::text("", "energy")).await;
    assert!(matches!(result, Err(ActionError::BadRequest(_))), "{result:?}");

    // The app's editor writes drawings too.
    let input = CardInput { front_diagram: Some(drawing.clone()), ..CardInput::text("", "energy") };
    app::update_card(&app, board, deck, &plain, input).await.unwrap();
    let cards = deck_file(&pool, board, deck).await.cards;
    assert_eq!(cards[1].front_diagram.as_ref(), Some(&drawing));

    // In the trash with its deck: still read, no longer changed.
    actions::space_docs::trash(&app, board, deck).await.unwrap();
    let cards = deck_file(&pool, board, deck).await.cards;
    assert_eq!(cards[0].back_diagram.as_ref(), Some(&drawing));
    let file = actions::space_docs::read(&mcp, board, deck).await.unwrap().value;
    let result = actions::space_docs::write(&mcp, board, deck, None, file).await;
    assert!(matches!(result, Err(ActionError::NotFound(_))), "{result:?}");
}

#[sqlx::test]
async fn a_new_wiki_starts_on_its_home_page(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let vic = user(&pool, "vic").await;
    let board = board_with(&pool, maya.id, &[vic.id]).await;
    assert!(boards::set_role(&pool, board, vic.id, RoleRef::Builtin(Role::Viewer)).await.unwrap());
    let actor = Actor::app(&state, &signed_in(maya.clone()));

    let wiki = actions::spaces::create(&actor, board, SpaceKind::Wiki, "Player guide", None, false).await.unwrap();
    let home = wiki.home_page.expect("a home page");
    let page = db::pages::find(&pool, board, home).await.unwrap().unwrap();
    assert_eq!((page.space_id, page.title.as_str()), (wiki.id, "Home"));
    assert!(page.body.starts_with("Welcome to Player guide."));
    // Other kinds start empty.
    let notes = actions::spaces::create(&actor, board, SpaceKind::Pages, "Notes", None, false).await.unwrap();
    assert_eq!(notes.home_page, None);
    assert!(db::pages::in_space(&pool, notes.id).await.unwrap().is_empty());

    // Changing it is a setting of the wiki's: not for viewers.
    let other = crate::new_page(&actor, board, wiki.id, None, "Rules", "").await.unwrap();
    forbidden(actions::spaces::set_home(&Actor::app(&state, &signed_in(vic)), board, wiki.id, Some(other)).await);
    actions::spaces::set_home(&actor, board, wiki.id, Some(other)).await.unwrap();
    assert_eq!(db::spaces::find(&pool, board, wiki.id).await.unwrap().unwrap().0.home_page, Some(other));
}

#[sqlx::test]
async fn viewers_add_only_private_spaces(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let vic = user(&pool, "vic").await;
    let board = board_with(&pool, maya.id, &[vic.id]).await;
    assert!(boards::set_role(&pool, board, vic.id, RoleRef::Builtin(Role::Viewer)).await.unwrap());
    let actor = Actor::app(&state, &signed_in(vic.clone()));

    let named = SpaceKind::Pages.default_title(&db::spaces::list(&pool, board, vic.id).await.unwrap());
    let space = actions::spaces::create(&actor, board, SpaceKind::Pages, "  ", None, true).await.unwrap();
    assert!(space.private);
    assert_eq!(space.created_by, Some(vic.id));
    assert_eq!(space.title, named, "named after its kind");

    forbidden(actions::spaces::create(&actor, board, SpaceKind::Pages, "Shared", None, false).await);
}

#[sqlx::test]
async fn the_space_dialog_saves_a_space_all_or_nothing(pool: PgPool) {
    use models::space::Visibility;

    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let vic = user(&pool, "vic").await;
    let board = board_with(&pool, maya.id, &[vic.id]).await;
    assert!(boards::set_role(&pool, board, vic.id, RoleRef::Builtin(Role::Viewer)).await.unwrap());
    let as_vic = Actor::app(&state, &signed_in(vic.clone()));
    let as_maya = Actor::app(&state, &signed_in(maya.clone()));

    // A viewer adds one for chosen members: made private, then theirs.
    let chosen = Visibility::Members(vec![maya.id]);
    let space = actions::spaces::create_as(&as_vic, board, SpaceKind::Pages, "Ours", None, chosen).await.unwrap();
    let mut expected = vec![maya.id, vic.id];
    expected.sort();
    assert_eq!(space.visibility(), Visibility::Members(expected.clone()));
    // Public at once takes Publish, which a viewer hasn't: nothing's made.
    let before = db::spaces::list(&pool, board, vic.id).await.unwrap().len();
    let public = actions::spaces::create_as(&as_vic, board, SpaceKind::Wiki, "Out", None, Visibility::Public).await;
    forbidden(public);
    assert_eq!(db::spaces::list(&pool, board, vic.id).await.unwrap().len(), before);
    let wiki = actions::spaces::create_as(&as_maya, board, SpaceKind::Wiki, "Out", None, Visibility::Public).await;
    let wiki = wiki.unwrap();
    assert!(wiki.is_public && wiki.home_page.is_some(), "public, with its home page");

    // Renaming takes Spaces, so the visibility doesn't change either.
    let renamed = actions::spaces::save(&as_vic, board, space.id, "Renamed", None, Visibility::Members(vec![])).await;
    forbidden(renamed);
    let (found, _) = db::spaces::find(&pool, board, space.id).await.unwrap().unwrap();
    assert_eq!((found.title.as_str(), found.visibility()), ("Ours", Visibility::Members(expected)));
    // Made private, it's theirs to rename too.
    let set = actions::spaces::save(&as_vic, board, space.id, "Mine", Some("🌱".into()), Visibility::Private);
    assert_eq!(set.await.unwrap(), Visibility::Private);
    let (found, _) = db::spaces::find(&pool, board, space.id).await.unwrap().unwrap();
    assert_eq!((found.title.as_str(), found.emoji.as_deref(), found.private), ("Mine", Some("🌱"), true));
}

#[sqlx::test]
async fn things_in_someone_elses_private_space_are_not_there(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let board = board_with(&pool, maya.id, &[priya.id]).await;
    let hers =
        actions::spaces::create(&Actor::app(&state, &signed_in(priya)), board, SpaceKind::Pages, "Diary", None, true)
            .await
            .unwrap();

    // Not even the owner, from the app or through MCP.
    db::boards::set_mcp_enabled(&pool, board, true).await.unwrap();
    let token = bearer(maya.id, true);
    for actor in [Actor::app(&state, &signed_in(maya.clone())), Actor::mcp(&state, &token)] {
        let result = crate::new_page(&actor, board, hers.id, None, "Peek", "").await;
        assert!(matches!(result, Err(ActionError::NotFound(_))), "{result:?}");
    }
    assert!(db::pages::in_space(&pool, hers.id).await.unwrap().is_empty());
}

#[sqlx::test]
async fn the_app_wants_a_confirmed_email_to_add_things(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let space = notes(&pool, board).await;

    let unconfirmed = CurrentUser(User { email_verified: false, ..maya });
    let message = forbidden(crate::new_page(&Actor::app(&state, &unconfirmed), board, space, None, "Ideas", "").await);
    assert!(message.contains("confirm your email"), "{message}");
}

#[sqlx::test]
async fn mcp_changes_need_the_switch_on_a_role_that_writes_and_a_verified_email(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let rae = user(&pool, "rae").await;
    let board = board_with(&pool, maya.id, &[rae.id]).await;
    let space = notes(&pool, board).await;
    let create = |token: Bearer| {
        let state = &state;
        async move { crate::new_page(&Actor::mcp(state, &token), board, space, None, "Ideas", "").await }
    };

    // MCP is off until the board turns it on.
    assert!(forbidden(create(bearer(maya.id, true)).await).contains("MCP is off"));
    db::boards::set_mcp_enabled(&pool, board, true).await.unwrap();

    // An unverified email: changes refused.
    assert!(forbidden(create(bearer(maya.id, false)).await).contains("verify your email"));

    // A role that may edit and read through MCP, but not write through it.
    let reader = CustomRoleInput {
        name: "Reader bot".into(),
        description: String::new(),
        permissions: Permissions::of(&[Permission::Edit, Permission::McpRead]),
    };
    let RoleWrite::Done(role) = boards::create_custom_role(&pool, board, &reader).await.unwrap() else {
        panic!("couldn't make the role");
    };
    assert!(boards::set_role(&pool, board, rae.id, RoleRef::Custom(role)).await.unwrap());
    assert!(forbidden(create(bearer(rae.id, true)).await).contains("can read through MCP but not make changes"));

    // A token for other boards only.
    let elsewhere = Bearer { boards: Some(vec![Uuid::new_v4()]), ..bearer(maya.id, true) };
    assert!(forbidden(create(elsewhere).await).contains("isn't for that board"));

    // With all of it, it goes through, in the token's user's name.
    let id = create(bearer(maya.id, true)).await.unwrap();
    let page = db::pages::find(&pool, board, id).await.unwrap().unwrap();
    assert_eq!(page.created_by.map(|by| by.id), Some(maya.id));
}

#[sqlx::test]
async fn every_boards_reach_is_read_at_once_and_answered_as_a_call_would_be(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let rae = user(&pool, "rae").await;
    let on = board_with(&pool, maya.id, &[rae.id]).await;
    let off = board_with(&pool, maya.id, &[]).await;
    let theirs = board_with(&pool, rae.id, &[]).await;
    db::boards::set_mcp_enabled(&pool, on, true).await.unwrap();

    // Hers, in the order she joined them, however many: one statement.
    let (reached, statements) = crate::statements(boards::reached(&pool, maya.id, None)).await;
    let reached = reached.unwrap();
    assert_eq!(statements, 1);
    assert_eq!(reached.iter().map(|board| board.id).collect::<Vec<_>>(), [on, off]);
    assert_eq!(reached.iter().map(|board| board.mcp_enabled).collect::<Vec<_>>(), [true, false]);
    assert!(reached.iter().all(|board| board.access.role == Role::Owner));
    let only = boards::reached(&pool, maya.id, Some(&[off, theirs][..])).await.unwrap();
    assert_eq!(only.iter().map(|board| board.id).collect::<Vec<_>>(), [off], "not one she isn't on");

    // What the actor says of each is what a call there finds.
    for token in [bearer(maya.id, true), bearer(maya.id, false), bearer(rae.id, true)] {
        for board in boards::reached(&pool, token.user_id, None).await.unwrap() {
            let summary = Actor::mcp(&state, &token).reach_from(board.id, Some(board.access), board.mcp_enabled);
            let called = Actor::mcp(&state, &token).reach(board.id).await;
            assert_eq!(
                summary.map_err(|err| err.message().into_owned()),
                called.map_err(|err| err.message().into_owned())
            );
        }
    }
    let unverified = bearer(maya.id, false);
    let actor = Actor::mcp(&state, &unverified);
    let access = actor.reach(on).await.unwrap();
    assert!(actor.may_change(&access).unwrap_err().message().contains("verify your email"));
}

#[sqlx::test]
async fn what_only_you_have_worked_on_you_may_trash_without_delete(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let ines = user(&pool, "ines").await;
    // Collaborators: they add and change things, but don't delete them.
    let board = board_with(&pool, maya.id, &[jonah.id, ines.id]).await;
    let space = notes(&pool, board).await;
    let jonah_app = Actor::app(&state, &signed_in(jonah.clone()));
    let ines_app = Actor::app(&state, &signed_in(ines.clone()));
    let only_mine = "your role here can only delete what nobody else has changed";

    // A page made by mistake: its maker clears it away, and can bring it
    // back or delete it for good.
    let oops = crate::new_page(&jonah_app, board, space, None, "", "").await.unwrap();
    actions::space_docs::trash(&jonah_app, board, oops).await.unwrap();
    actions::space_docs::restore(&jonah_app, board, oops).await.unwrap();
    actions::space_docs::trash(&jonah_app, board, oops).await.unwrap();
    actions::space_docs::delete(&jonah_app, board, oops).await.unwrap();

    // Not someone else's, and not his once someone else has changed it.
    let page = crate::new_page(&jonah_app, board, space, None, "Level ideas", "Ice world.").await.unwrap();
    assert!(forbidden(actions::space_docs::trash(&ines_app, board, page).await).starts_with(only_mine));
    let read = actions::space_docs::read(&ines_app, board, page).await.unwrap();
    let mut file = read.value.clone();
    file["body"] = "Ice world, and a lava one.".into();
    actions::space_docs::write(&ines_app, board, page, Some(&read.version), file).await.unwrap();
    assert!(forbidden(actions::space_docs::trash(&jonah_app, board, page).await).starts_with(only_mine));

    // Nor his page with hers under it, which would go too.
    let parent = crate::new_page(&jonah_app, board, space, None, "Worlds", "").await.unwrap();
    crate::new_page(&ines_app, board, space, Some(parent), "Lava", "").await.unwrap();
    assert!(forbidden(actions::space_docs::trash(&jonah_app, board, parent).await).starts_with(only_mine));

    // The rest is as the role says: the owner trashes anything.
    let maya_app = Actor::app(&state, &signed_in(maya.clone()));
    actions::space_docs::trash(&maya_app, board, page).await.unwrap();

    // Who can't add documents is told they can't delete them.
    boards::set_role(&pool, board, ines.id, RoleRef::Builtin(Role::Viewer)).await.unwrap();
    let ines_app = Actor::app(&state, &signed_in(ines.clone()));
    let hers = crate::new_page(&maya_app, board, space, None, "Owner's", "").await.unwrap();
    assert_eq!(forbidden(actions::space_docs::trash(&ines_app, board, hers).await), Permission::Delete.refusal());
}
