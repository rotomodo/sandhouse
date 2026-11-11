//! What a member's role lets them do: the built-in roles' sets (and a
//! board changing them), the board's own roles, and the queries that ask
//! the database what someone may do (`board_member_permissions()`).

use models::{
    board::{CustomRoleInput, Permission, Permissions, Role, RoleRef},
    inbox::NoticeKind,
};
use backend::db::{self, boards, boards::RoleWrite};
use sqlx::{PgPool, types::Uuid};

use crate::user;

/// A board by `owner` with `member` on it, as a collaborator.
async fn board_with(pool: &PgPool, owner: Uuid, member: Uuid) -> Uuid {
    let board = boards::create(pool, owner, "Co-op puzzle game").await.unwrap();
    assert!(boards::request(pool, board, member).await.unwrap());
    assert!(boards::accept(pool, board, owner, member).await.unwrap());
    board
}

fn input(name: &str, permissions: &[Permission]) -> CustomRoleInput {
    CustomRoleInput { name: name.into(), description: String::new(), permissions: Permissions::of(permissions) }
}

async fn created(pool: &PgPool, board: Uuid, input: &CustomRoleInput) -> Uuid {
    match boards::create_custom_role(pool, board, input).await.unwrap() {
        RoleWrite::Done(id) => id,
        other => panic!("couldn't make the role: {other:?}"),
    }
}

#[sqlx::test]
async fn the_database_and_rust_agree_on_the_built_in_roles(pool: PgPool) {
    for role in Role::ALL {
        let slugs: Vec<String> = sqlx::query_scalar("SELECT builtin_role_permissions($1::text::board_role)")
            .bind(role.slug())
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(Permissions::from_slugs(&slugs), role.default_permissions(), "{}", role.slug());
        assert_eq!(slugs.len(), role.default_permissions().count(), "no unknown slugs for {}", role.slug());
    }
}

#[sqlx::test]
async fn members_get_their_roles_permissions(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let board = board_with(&pool, maya.id, priya.id).await;

    let owner = boards::member_access(&pool, board, maya.id).await.unwrap().unwrap();
    assert!(owner.is_owner() && owner.permissions == Permissions::all());
    let theirs = boards::member_access(&pool, board, priya.id).await.unwrap().unwrap();
    assert_eq!(theirs.role, Role::Collaborator);
    assert_eq!(theirs.permissions, Role::Collaborator.default_permissions());

    let stranger = user(&pool, "sam").await;
    assert!(boards::member_access(&pool, board, stranger.id).await.unwrap().is_none());
}

#[sqlx::test]
async fn a_board_can_change_what_a_built_in_role_allows(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let board = board_with(&pool, maya.id, priya.id).await;
    let other = boards::create(&pool, maya.id, "Zine").await.unwrap();

    let without_mcp = Role::Collaborator.default_permissions().with(Permission::McpRead, false).with(Permission::McpWrite, false);
    assert!(boards::set_builtin_permissions(&pool, board, Role::Collaborator, without_mcp).await.unwrap());
    let theirs = boards::member_access(&pool, board, priya.id).await.unwrap().unwrap();
    assert!(theirs.can(Permission::Edit) && !theirs.can(Permission::McpRead));
    let settings = boards::settings(&pool, board).await.unwrap().unwrap();
    let collaborator = settings.builtin_roles.iter().find(|role| role.role == Role::Collaborator).unwrap();
    assert!(collaborator.customized);
    assert_eq!(collaborator.member_count, 1);

    // Only on that board.
    assert_eq!(
        boards::role_permissions(&pool, other, RoleRef::Builtin(Role::Collaborator)).await.unwrap(),
        Some(Role::Collaborator.default_permissions())
    );

    // Back to the defaults, it forgets the change; the owner's never changes.
    let defaults = Role::Collaborator.default_permissions();
    assert!(boards::set_builtin_permissions(&pool, board, Role::Collaborator, defaults).await.unwrap());
    let settings = boards::settings(&pool, board).await.unwrap().unwrap();
    assert!(!settings.builtin_roles.iter().any(|role| role.customized));
    assert!(!boards::set_builtin_permissions(&pool, board, Role::Owner, Permissions::NONE).await.unwrap());
}

#[sqlx::test]
async fn custom_roles_replace_the_built_in_one_until_deleted(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let board = board_with(&pool, maya.id, priya.id).await;
    let moderator = created(&pool, board, &input("Moderator", &[Permission::Invite, Permission::Members])).await;

    assert!(boards::set_role(&pool, board, priya.id, RoleRef::Custom(moderator)).await.unwrap());
    let theirs = boards::member_access(&pool, board, priya.id).await.unwrap().unwrap();
    assert_eq!(theirs.custom_role, Some(moderator));
    assert_eq!(theirs.role_name, "Moderator");
    assert!(theirs.can(Permission::Invite) && !theirs.can(Permission::Edit));
    assert_eq!(boards::role(&pool, board, priya.id).await.unwrap(), Some(Role::Viewer), "what they fall back to");

    // Names are the board's own, ignoring case.
    assert_eq!(boards::create_custom_role(&pool, board, &input("moderator", &[])).await.unwrap(), RoleWrite::NameTaken);
    let other = boards::create(&pool, maya.id, "Zine").await.unwrap();
    created(&pool, other, &input("Moderator", &[])).await;
    // And can't be given on another board.
    assert!(!boards::set_role(&pool, other, maya.id, RoleRef::Custom(moderator)).await.unwrap());

    let helper = created(&pool, board, &input("Helper", &[])).await;
    assert_eq!(boards::update_custom_role(&pool, board, helper, &input("Moderator", &[])).await.unwrap(), RoleWrite::NameTaken);
    assert_eq!(
        boards::update_custom_role(&pool, board, moderator, &input("Mods", &[Permission::Invite])).await.unwrap(),
        RoleWrite::Done(moderator)
    );
    let theirs = boards::member_access(&pool, board, priya.id).await.unwrap().unwrap();
    assert!(!theirs.can(Permission::Members), "a change reaches whoever has it");
    assert_eq!(boards::update_custom_role(&pool, other, moderator, &input("X", &[])).await.unwrap(), RoleWrite::NotFound);

    let roles = boards::custom_roles(&pool, board).await.unwrap();
    assert_eq!(roles.iter().map(|role| (role.name.as_str(), role.member_count)).collect::<Vec<_>>(), [("Helper", 0), ("Mods", 1)]);

    assert!(boards::delete_custom_role(&pool, board, moderator).await.unwrap());
    let theirs = boards::member_access(&pool, board, priya.id).await.unwrap().unwrap();
    assert_eq!(theirs.custom_role, None);
    assert_eq!(theirs.role, Role::Viewer);
    assert!(theirs.permissions.is_empty());
}

#[sqlx::test]
async fn people_can_join_in_one_of_the_boards_own_roles(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let jonah = user(&pool, "jonah").await;
    let board = boards::create(&pool, maya.id, "Co-op puzzle game").await.unwrap();
    let tester = created(&pool, board, &input("Tester", &[Permission::Edit])).await;
    assert!(boards::set_default_role(&pool, board, RoleRef::Custom(tester)).await.unwrap());
    assert_eq!(boards::settings(&pool, board).await.unwrap().unwrap().default_role, RoleRef::Custom(tester));

    assert!(boards::request(&pool, board, priya.id).await.unwrap());
    assert!(boards::accept(&pool, board, maya.id, priya.id).await.unwrap());
    assert_eq!(boards::member_access(&pool, board, priya.id).await.unwrap().unwrap().custom_role, Some(tester));
    boards::invite(&pool, board, maya.id, jonah.id).await.unwrap().unwrap();
    boards::accept_invite(&pool, board, jonah.id).await.unwrap().unwrap();
    assert_eq!(boards::member_access(&pool, board, jonah.id).await.unwrap().unwrap().custom_role, Some(tester));

    // Deleting it leaves joiners starting as viewers.
    assert!(boards::delete_custom_role(&pool, board, tester).await.unwrap());
    assert_eq!(boards::settings(&pool, board).await.unwrap().unwrap().default_role, RoleRef::Builtin(Role::Viewer));

    let other = boards::create(&pool, priya.id, "Zine").await.unwrap();
    let theirs = created(&pool, other, &input("Tester", &[])).await;
    assert!(!boards::set_default_role(&pool, board, RoleRef::Custom(theirs)).await.unwrap(), "another board's role");
    assert!(!boards::set_default_role(&pool, board, RoleRef::Builtin(Role::Admin)).await.unwrap());
}

#[sqlx::test]
async fn letting_people_in_follows_the_invite_permission(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    let priya = user(&pool, "priya").await;
    let sam = user(&pool, "sam").await;
    let board = board_with(&pool, maya.id, priya.id).await;
    let doorkeeper = created(&pool, board, &input("Doorkeeper", &[Permission::Invite])).await;

    assert!(boards::request(&pool, board, sam.id).await.unwrap());
    db::inbox::notify_managers(&pool, board, NoticeKind::JoinRequest, sam.id).await.unwrap();
    let told = |pool: PgPool, who: Uuid| async move {
        let n: i64 = sqlx::query_scalar("SELECT count(*) FROM notifications WHERE user_id = $1").bind(who).fetch_one(&pool).await.unwrap();
        n
    };
    assert_eq!(told(pool.clone(), maya.id).await, 1);
    assert_eq!(told(pool.clone(), priya.id).await, 0, "collaborators don't let people in");
    assert!(!boards::mine(&pool, priya.id).await.unwrap().boards[0].manages);

    assert!(boards::set_role(&pool, board, priya.id, RoleRef::Custom(doorkeeper)).await.unwrap());
    db::inbox::notify_managers(&pool, board, NoticeKind::JoinRequest, sam.id).await.unwrap();
    assert_eq!(told(pool.clone(), priya.id).await, 1);
    let mine = boards::mine(&pool, priya.id).await.unwrap();
    assert!(mine.boards[0].manages);
    assert_eq!(mine.boards[0].pending_count, 1);
    assert!(boards::accept(&pool, board, priya.id, sam.id).await.unwrap());
}

#[sqlx::test]
async fn the_overviews_members_list_sorts_by_role_or_by_who_joined_last(pool: PgPool) {
    use models::board::{JoinPolicy, MemberOrder, Visibility};

    let maya = user(&pool, "maya").await;
    let ana = user(&pool, "ana").await;
    let zed = user(&pool, "zed").await;
    let bo = user(&pool, "bo").await;
    let sam = user(&pool, "sam").await;
    let board = board_with(&pool, maya.id, zed.id).await;
    for member in [ana.id, bo.id] {
        assert!(boards::request(&pool, board, member).await.unwrap());
        assert!(boards::accept(&pool, board, maya.id, member).await.unwrap());
    }
    assert!(boards::set_role(&pool, board, bo.id, RoleRef::Builtin(Role::Admin)).await.unwrap());
    assert!(boards::set_role(&pool, board, ana.id, RoleRef::Builtin(Role::Viewer)).await.unwrap());

    let names = |page: Vec<models::board::BoardMember>| {
        page.into_iter().map(|member| member.user.display_name().to_owned()).collect::<Vec<_>>()
    };
    let by_role = boards::members_page(&pool, board, Some(maya.id), MemberOrder::Role, 0).await.unwrap().unwrap();
    assert_eq!(by_role[0].access.role_name, "Owner");
    assert_eq!(by_role[1].access.role, Role::Admin);
    assert_eq!(names(by_role), ["maya", "bo", "zed", "ana"], "owner, admin, collaborator, viewer");

    let recent = boards::members_page(&pool, board, Some(maya.id), MemberOrder::Recent, 0).await.unwrap().unwrap();
    assert_eq!(recent.len(), 4);
    assert_eq!(recent.last().unwrap().user.id, maya.id, "the owner joined first");
    let paged = boards::members_page(&pool, board, Some(maya.id), MemberOrder::Role, 3).await.unwrap().unwrap();
    assert_eq!(names(paged), ["ana"]);

    // Anyone sees a public board's members; only members a private one's.
    assert!(boards::members_page(&pool, board, Some(sam.id), MemberOrder::Role, 0).await.unwrap().is_some());
    assert!(boards::members_page(&pool, board, None, MemberOrder::Role, 0).await.unwrap().is_some());
    assert!(boards::set_access(&pool, board, Visibility::Private, JoinPolicy::Invite).await.unwrap());
    assert!(boards::members_page(&pool, board, Some(sam.id), MemberOrder::Role, 0).await.unwrap().is_none());
    assert!(boards::members_page(&pool, board, Some(zed.id), MemberOrder::Role, 0).await.unwrap().is_some());
    assert!(boards::members_page(&pool, Uuid::nil(), Some(maya.id), MemberOrder::Role, 0).await.unwrap().is_none());
}
