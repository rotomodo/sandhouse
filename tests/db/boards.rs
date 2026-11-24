//! `db::boards`, and boards as posts show them: starting one, linking it
//! from a post, asking to join, and the owner letting people in or not.

use backend::db::{self, boards};
use models::{
    board::{ACTIVE_TIMEOUT_SECS, Board, Membership, MyBoards},
    post::{Post, PostKind},
    user::PublicUser,
};
use sqlx::{PgPool, types::Uuid};

use crate::{post_input, user};

/// A board by `author` and a post linking it, named alike: the post's id,
/// then the board's.
async fn post_with_board(pool: &PgPool, author: Uuid, title: &str) -> (Uuid, Uuid) {
    let board = boards::create(pool, author, title).await.unwrap();
    let post = db::posts::create(pool, author, &post_input(PostKind::Game, title), Some(board)).await.unwrap();
    (post, board)
}

async fn seen_by(pool: &PgPool, viewer: Option<Uuid>, post: Uuid) -> Post {
    db::posts::find(pool, viewer, post).await.unwrap().unwrap()
}

async fn page(pool: &PgPool, viewer: Uuid, board: Uuid) -> Board {
    boards::find(pool, Some(viewer), board).await.unwrap().unwrap()
}

#[sqlx::test]
async fn a_new_board_has_its_owner_as_its_only_member(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();

    let page = page(&pool, maya.id, board).await;
    assert_eq!(page.name, "Co-op puzzle game");
    assert_eq!(page.owner.id, maya.id);
    assert_eq!(page.members.iter().map(|m| m.id).collect::<Vec<_>>(), [maya.id]);
    assert_eq!(page.membership, Membership::Owner);

    let mine = boards::mine(&pool, maya.id).await.unwrap();
    assert_eq!(mine.boards.iter().map(|b| b.id).collect::<Vec<_>>(), [board]);
}

#[sqlx::test]
async fn a_post_can_link_a_board(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let (post, board) = post_with_board(&pool, maya.id, "Co-op puzzle game").await;

    let summary = seen_by(&pool, Some(maya.id), post).await.board.unwrap();
    assert_eq!(summary.name, "Co-op puzzle game");
    assert_eq!(summary.member_count, 1);
    assert_eq!(summary.membership, Membership::Owner);

    let page = page(&pool, maya.id, board).await;
    assert_eq!(page.owner.id, maya.id);
    assert_eq!(page.members.len(), 1);

    let plain = db::posts::create(&pool, maya.id, &post_input(PostKind::Art, "Mural"), None).await.unwrap();
    assert!(seen_by(&pool, Some(maya.id), plain).await.board.is_none());
}

#[sqlx::test]
async fn asking_to_join_waits_for_the_owner(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let (post, board) = post_with_board(&pool, maya.id, "Co-op puzzle game").await;

    boards::request(&pool, board, jonah.id).await.unwrap();
    // Asking twice is still one request.
    boards::request(&pool, board, jonah.id).await.unwrap();

    let theirs = seen_by(&pool, Some(jonah.id), post).await.board.unwrap();
    assert_eq!(theirs.membership, Membership::Requested);
    assert_eq!(theirs.member_count, 1);
    // Only the owner sees how many are waiting, and who.
    assert_eq!(theirs.pending_count, 0);
    assert!(page(&pool, jonah.id, board).await.requests.is_empty());
    assert_eq!(seen_by(&pool, Some(maya.id), post).await.board.unwrap().pending_count, 1);
    let requests = page(&pool, maya.id, board).await.requests;
    assert_eq!(requests.iter().map(|r| r.user.id).collect::<Vec<_>>(), [jonah.id]);

    // Only the owner can let them in.
    assert!(!boards::accept(&pool, board, jonah.id, jonah.id).await.unwrap());
    assert!(boards::accept(&pool, board, maya.id, jonah.id).await.unwrap());

    let theirs = seen_by(&pool, Some(jonah.id), post).await.board.unwrap();
    assert_eq!(theirs.membership, Membership::Member);
    assert_eq!(theirs.member_count, 2);
    let page = page(&pool, maya.id, board).await;
    assert!(page.requests.is_empty());
    // The owner first.
    assert_eq!(page.members.iter().map(|u| u.id).collect::<Vec<_>>(), [maya.id, jonah.id]);
}

#[sqlx::test]
async fn a_declined_request_disappears_for_the_owner_but_not_the_asker(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let sam = user(&pool, "sam").await;
    let (_, board) = post_with_board(&pool, maya.id, "Co-op puzzle game").await;

    boards::request(&pool, board, sam.id).await.unwrap();
    assert!(boards::decline(&pool, board, maya.id, sam.id).await.unwrap());
    assert!(page(&pool, maya.id, board).await.requests.is_empty());
    assert_eq!(boards::membership(&pool, board, sam.id).await.unwrap(), Some(Membership::Requested));

    // Taking it back and asking again doesn't put it back in front of the
    // owner.
    boards::withdraw(&pool, board, sam.id).await.unwrap();
    boards::request(&pool, board, sam.id).await.unwrap();
    assert!(page(&pool, maya.id, board).await.requests.is_empty());
}

#[sqlx::test]
async fn members_can_leave_but_owners_cant(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let (_, board) = post_with_board(&pool, maya.id, "Co-op puzzle game").await;

    boards::request(&pool, board, jonah.id).await.unwrap();
    boards::withdraw(&pool, board, jonah.id).await.unwrap();
    assert_eq!(boards::membership(&pool, board, jonah.id).await.unwrap(), Some(Membership::None));

    boards::request(&pool, board, jonah.id).await.unwrap();
    boards::accept(&pool, board, maya.id, jonah.id).await.unwrap();
    boards::withdraw(&pool, board, jonah.id).await.unwrap();
    assert_eq!(boards::membership(&pool, board, jonah.id).await.unwrap(), Some(Membership::None));

    boards::withdraw(&pool, board, maya.id).await.unwrap();
    assert_eq!(boards::membership(&pool, board, maya.id).await.unwrap(), Some(Membership::Owner));
    assert_eq!(boards::membership(&pool, Uuid::nil(), maya.id).await.unwrap(), None);
}

#[sqlx::test]
async fn posts_know_whose_they_are(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let post = db::posts::create(&pool, maya.id, &post_input(PostKind::Art, "Mural"), None).await.unwrap();

    assert!(seen_by(&pool, Some(maya.id), post).await.mine);
    assert!(!seen_by(&pool, Some(jonah.id), post).await.mine);
    assert!(!seen_by(&pool, None, post).await.mine);
}

#[sqlx::test]
async fn your_boards_keep_their_order_and_remember_the_last_one_open(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let sam = user(&pool, "sam").await;
    assert_eq!(boards::mine(&pool, maya.id).await.unwrap(), MyBoards::default());

    let (_, puzzle) = post_with_board(&pool, maya.id, "Co-op puzzle game").await;
    let (_, transit) = post_with_board(&pool, jonah.id, "Transit delay model").await;
    boards::request(&pool, transit, maya.id).await.unwrap();
    boards::request(&pool, puzzle, sam.id).await.unwrap();

    // Asked isn't on: only her own so far.
    let mine = boards::mine(&pool, maya.id).await.unwrap();
    assert_eq!(mine.boards.iter().map(|b| b.id).collect::<Vec<_>>(), [puzzle]);
    assert_eq!(mine.boards[0].membership, Membership::Owner);
    assert_eq!(mine.pending_count(), 1);

    // Newest joined until she opens one.
    boards::accept(&pool, transit, jonah.id, maya.id).await.unwrap();
    let mine = boards::mine(&pool, maya.id).await.unwrap();
    assert_eq!(mine.boards.iter().map(|b| b.id).collect::<Vec<_>>(), [puzzle, transit]);
    assert_eq!(mine.boards[1].membership, Membership::Member);
    assert_eq!(mine.boards[1].pending_count, 0);
    assert_eq!(mine.last_visited, Some(transit));

    // Opening one makes it the last; the order stays.
    boards::visit(&pool, puzzle, maya.id).await.unwrap();
    let mine = boards::mine(&pool, maya.id).await.unwrap();
    assert_eq!(mine.last_visited, Some(puzzle));
    assert_eq!(mine.boards.iter().map(|b| b.id).collect::<Vec<_>>(), [puzzle, transit]);

    // Visiting a board you only asked to join counts for nothing.
    boards::visit(&pool, puzzle, sam.id).await.unwrap();
    assert_eq!(boards::mine(&pool, sam.id).await.unwrap().last_visited, None);

    // Where in a board she was: none until she opens something in it.
    assert!(mine.places.is_empty());
    let general = format!("/boards/{transit}/c/{}", Uuid::new_v4());
    boards::place(&pool, transit, maya.id, &general).await.unwrap();
    let mine = boards::mine(&pool, maya.id).await.unwrap();
    // Being somewhere in a board makes it the last board, too.
    assert_eq!(mine.last_visited, Some(transit));
    assert_eq!(mine.place(transit), Some(general.as_str()));
    assert_eq!(mine.place(puzzle), None);

    // Each board keeps its own; opening another board's overview keeps it.
    let page = format!("/boards/{puzzle}/pages/{}", Uuid::new_v4());
    boards::place(&pool, puzzle, maya.id, &page).await.unwrap();
    boards::visit(&pool, transit, maya.id).await.unwrap();
    let mine = boards::mine(&pool, maya.id).await.unwrap();
    assert_eq!(mine.last_visited, Some(transit));
    assert_eq!(mine.place(transit), Some(general.as_str()));
    assert_eq!(mine.place(puzzle), Some(page.as_str()));

    // Someone who only asked to join keeps nothing.
    boards::place(&pool, puzzle, sam.id, &page).await.unwrap();
    assert!(boards::mine(&pool, sam.id).await.unwrap().places.is_empty());
}

#[sqlx::test]
async fn members_with_the_board_open_lately_are_active(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let jonah = user(&pool, "jonah").await;
    let sam = user(&pool, "sam").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    boards::request(&pool, board, jonah.id).await.unwrap();
    boards::accept(&pool, board, maya.id, jonah.id).await.unwrap();
    boards::request(&pool, board, sam.id).await.unwrap();

    assert!(boards::active(&pool, board).await.unwrap().is_empty());

    // Listed in the order they joined, not the order they showed up; someone
    // who's only asked to join doesn't count.
    boards::here(&pool, jonah.id, &[board]).await.unwrap();
    boards::here(&pool, maya.id, &[board]).await.unwrap();
    boards::here(&pool, sam.id, &[board]).await.unwrap();
    let ids = |active: Vec<PublicUser>| active.into_iter().map(|u| u.id).collect::<Vec<_>>();
    assert_eq!(ids(boards::active(&pool, board).await.unwrap()), [maya.id, jonah.id]);

    // Gone quiet for longer than the timeout.
    sqlx::query("UPDATE board_members SET last_seen_at = now() - make_interval(secs => $1) WHERE user_id = $2")
        .bind((ACTIVE_TIMEOUT_SECS + 1) as f64)
        .bind(jonah.id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(ids(boards::active(&pool, board).await.unwrap()), [maya.id]);

    // Active on one board isn't active on another.
    let other = boards::create(&pool, jonah.id, "Album").await.unwrap();
    assert!(boards::active(&pool, other).await.unwrap().is_empty());
}

#[sqlx::test]
async fn meetings_are_off_until_turned_on(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    assert!(!page(&pool, maya.id, board).await.show_meetings);
    assert!(!boards::settings(&pool, board).await.unwrap().unwrap().show_meetings);

    assert!(boards::set_show_meetings(&pool, board, true).await.unwrap());
    assert!(page(&pool, maya.id, board).await.show_meetings);
    assert!(boards::settings(&pool, board).await.unwrap().unwrap().show_meetings);
    assert!(!boards::set_show_meetings(&pool, Uuid::nil(), true).await.unwrap());
}

#[sqlx::test]
async fn a_board_can_change_how_it_looks(pool: PgPool) {
    use models::board::{BoardBackground, BoardImageKind, BoardTheme};

    let maya = user(&pool, "maya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let look = page(&pool, maya.id, board).await.look;
    assert_eq!(
        (look.image_url, look.color, look.theme, look.background),
        (None, None, BoardTheme::Default, BoardBackground::None)
    );

    assert!(boards::set_profile(&pool, board, "Puzzle game", "Two players, one map.").await.unwrap());
    assert!(boards::set_look(&pool, board, Some(2), BoardTheme::Forest, BoardBackground::Dots).await.unwrap());
    let shown = page(&pool, maya.id, board).await;
    assert_eq!((shown.name.as_str(), shown.description.as_str()), ("Puzzle game", "Two players, one map."));
    assert_eq!(
        (shown.look.color, shown.look.theme, shown.look.background),
        (Some(2), BoardTheme::Forest, BoardBackground::Dots)
    );

    // A picture background needs a picture; uploading one makes it the background.
    assert!(!boards::set_look(&pool, board, None, BoardTheme::Forest, BoardBackground::Image).await.unwrap());
    let picture = |kind| boards::BoardImage {
        content_type: "image/png".into(),
        object_key: backend::files::keys::board_image(board, kind),
    };
    let background = picture(BoardImageKind::Background);
    let url = boards::save_image(&pool, board, BoardImageKind::Background, &background).await.unwrap();
    assert!(url.starts_with(&format!("/api/board-images/{board}/background?v=")));
    let shown = page(&pool, maya.id, board).await.look;
    assert_eq!(shown.background, BoardBackground::Image);
    assert_eq!(shown.background_url.as_deref(), Some(url.as_str()));
    assert_eq!(
        boards::image(&pool, board, BoardImageKind::Background).await.unwrap().unwrap().object_key,
        background.object_key
    );

    // The square's picture shows wherever the board does.
    boards::save_image(&pool, board, BoardImageKind::Icon, &picture(BoardImageKind::Icon)).await.unwrap();
    let mine = boards::mine(&pool, maya.id).await.unwrap();
    assert!(mine.boards[0].image_url.as_deref().is_some_and(|url| url.contains("/icon?v=")));
    assert_eq!(mine.boards[0].color, Some(2));

    // Taking the background picture down leaves it plain.
    assert!(boards::remove_image(&pool, board, BoardImageKind::Background).await.unwrap());
    let shown = page(&pool, maya.id, board).await.look;
    assert_eq!((shown.background, shown.background_url), (BoardBackground::None, None));
    assert!(!boards::remove_image(&pool, board, BoardImageKind::Background).await.unwrap());
    assert!(boards::image(&pool, board, BoardImageKind::Background).await.unwrap().is_none());
}

#[sqlx::test]
async fn private_boards_show_outsiders_only_their_name(pool: PgPool) {
    use models::board::{JoinPolicy, Visibility};

    let maya = user(&pool, "maya").await;
    let sam = user(&pool, "sam").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    assert!(boards::set_profile(&pool, board, "Co-op puzzle game", "Secret plans").await.unwrap());
    assert!(boards::set_access(&pool, board, Visibility::Private, JoinPolicy::Open).await.unwrap());

    let outside = page(&pool, sam.id, board).await;
    assert!(outside.hidden());
    assert!(outside.members.is_empty() && outside.description.is_empty());
    assert_eq!(
        boards::join_policy(&pool, board).await.unwrap(),
        Some(JoinPolicy::Invite),
        "private takes invites only"
    );
    assert!(!boards::join_open(&pool, board, sam.id).await.unwrap());

    let inside = page(&pool, maya.id, board).await;
    assert!(!inside.hidden());
    assert_eq!(inside.description, "Secret plans");
    assert_eq!(inside.members.len(), 1);
}

#[sqlx::test]
async fn anyone_can_join_an_open_board_unless_turned_down(pool: PgPool) {
    use models::board::{JoinPolicy, Visibility};

    let maya = user(&pool, "maya").await;
    let sam = user(&pool, "sam").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    assert!(!boards::join_open(&pool, board, sam.id).await.unwrap(), "asks by default");

    // Jonah asked and was turned down before it opened.
    assert!(boards::request(&pool, board, jonah.id).await.unwrap());
    assert!(boards::decline(&pool, board, maya.id, jonah.id).await.unwrap());

    assert!(boards::set_access(&pool, board, Visibility::Public, JoinPolicy::Open).await.unwrap());
    assert_eq!(boards::join_policy(&pool, board).await.unwrap(), Some(JoinPolicy::Open));
    assert!(boards::join_open(&pool, board, sam.id).await.unwrap());
    assert_eq!(boards::membership(&pool, board, sam.id).await.unwrap(), Some(Membership::Member));
    assert!(!boards::join_open(&pool, board, sam.id).await.unwrap(), "already on it");
    assert!(!boards::join_open(&pool, board, jonah.id).await.unwrap());
    assert_eq!(boards::mine(&pool, sam.id).await.unwrap().boards[0].join_policy, JoinPolicy::Open);
}

#[sqlx::test]
async fn posts_about_a_board_can_be_unlinked(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let (post, board) = post_with_board(&pool, maya.id, "Co-op puzzle game").await;
    let other = boards::create(&pool, priya.id, "Zine").await.unwrap();

    let about = boards::posts_about(&pool, board, maya.id).await.unwrap();
    assert_eq!(about.iter().map(|p| (p.id, p.mine, p.open)).collect::<Vec<_>>(), [(post, true, true)]);
    assert!(!boards::posts_about(&pool, board, priya.id).await.unwrap()[0].mine);

    assert!(!boards::unlink_post(&pool, other, post).await.unwrap(), "not about that board");
    assert!(boards::unlink_post(&pool, board, post).await.unwrap());
    assert!(boards::posts_about(&pool, board, maya.id).await.unwrap().is_empty());
    assert!(seen_by(&pool, Some(maya.id), post).await.board.is_none(), "the post stays, without the board");
}

#[sqlx::test]
async fn only_the_owner_deletes_a_board_and_its_posts_go_with_it(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let (post, board) = post_with_board(&pool, maya.id, "Co-op puzzle game").await;
    let input = post_input(PostKind::Game, "Zine swap");
    let unlinked = db::posts::create(&pool, maya.id, &input, Some(board)).await.unwrap();
    assert!(boards::unlink_post(&pool, board, unlinked).await.unwrap());

    assert!(!boards::delete(&pool, board, priya.id).await.unwrap());
    assert!(boards::delete(&pool, board, maya.id).await.unwrap());
    assert!(boards::find(&pool, Some(maya.id), board).await.unwrap().is_none());
    assert!(db::posts::find(&pool, Some(maya.id), post).await.unwrap().is_none(), "the post went with the board");
    assert!(seen_by(&pool, Some(maya.id), unlinked).await.board.is_none(), "an unlinked post stays");
}

#[sqlx::test]
async fn whoever_may_post_about_a_public_board_sees_it_in_their_list(pool: PgPool) {
    use models::board::{JoinPolicy, Permission, Role, Visibility};

    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    assert!(boards::request(&pool, board, priya.id).await.unwrap());
    assert!(boards::accept(&pool, board, maya.id, priya.id).await.unwrap());
    let can_post = |pool: PgPool, who: Uuid| async move { boards::mine(&pool, who).await.unwrap().boards[0].can_post };

    assert!(can_post(pool.clone(), maya.id).await);
    assert!(!can_post(pool.clone(), priya.id).await, "collaborators don't post about the board by default");
    let with_post = Role::Collaborator.default_permissions().with(Permission::Post, true);
    assert!(boards::set_builtin_permissions(&pool, board, Role::Collaborator, with_post).await.unwrap());
    assert!(can_post(pool.clone(), priya.id).await);

    assert!(boards::set_access(&pool, board, Visibility::Private, JoinPolicy::Request).await.unwrap());
    assert!(!can_post(pool.clone(), maya.id).await, "not while it's private");
    assert_eq!(boards::is_public(&pool, board).await.unwrap(), Some(false));
}
