//! What every kind of thing with a trash does the same way (see the
//! model-changes guide): it goes in once, leaves its list but still opens, comes
//! back, is deleted for good only from there, stays on its own board, and
//! in a private space is listed in its owner's trash alone. Things in a
//! space also leave the trash list while their space is in the trash.
//!
//! Each kind implements [`Kind`] in its own test module and calls
//! [`trash_contract!`], which adds these tests there as `<kind>::trash::*`.
//! What a kind does beyond this (pages taking the pages under them, work
//! items coming back on top) stays in that module's own tests.

use std::fmt::Debug;

use models::space::SpaceKind;
use backend::db::{boards, spaces};
use sqlx::{PgPool, types::Uuid};

use crate::user;

/// One kind of thing with a trash, as the contract drives it.
pub(crate) trait Kind {
    /// How it's found on its board: an id, or a work item's number.
    type Key: Copy + PartialEq + Debug;

    /// A new one on `board` by `by`, in a new space of its own (private to
    /// `by` if `private`), and that space. A space is its own space.
    async fn make(pool: &PgPool, board: Uuid, by: Uuid, private: bool) -> (Self::Key, Uuid);
    async fn trash(pool: &PgPool, board: Uuid, key: Self::Key, by: Uuid) -> bool;
    async fn restore(pool: &PgPool, board: Uuid, key: Self::Key) -> bool;
    async fn delete(pool: &PgPool, board: Uuid, key: Self::Key) -> bool;
    /// The board's trash list of this kind as `viewer` sees it: each one,
    /// and who trashed it.
    async fn trashed(pool: &PgPool, board: Uuid, viewer: Uuid) -> Vec<(Self::Key, Option<Uuid>)>;
    /// What's out of the trash in `space` (for spaces: on the board), as
    /// `viewer` sees it.
    async fn listed(pool: &PgPool, board: Uuid, space: Uuid, viewer: Uuid) -> Vec<Self::Key>;
    /// Opened by key: `None` if it isn't there, else whether it says it's
    /// in the trash.
    async fn opened(pool: &PgPool, board: Uuid, key: Self::Key) -> Option<bool>;
}

/// Adds the trash tests for `$kind` (a type implementing [`Kind`] in the
/// calling module) as a `trash` module there; `in a space` adds the one for
/// things a space holds.
macro_rules! trash_contract {
    ($kind:ident) => {
        $crate::trash::trash_contract!(@tests $kind {});
    };
    ($kind:ident in a space) => {
        $crate::trash::trash_contract!(@tests $kind {
            #[sqlx::test]
            async fn leaves_the_trash_list_while_its_space_is_in_the_trash(pool: PgPool) {
                $crate::trash::leaves_the_trash_list_while_its_space_is_in_the_trash::<$kind>(pool).await
            }
        });
    };
    (@tests $kind:ident { $($extra:item)* }) => {
        mod trash {
            use sqlx::PgPool;

            use super::$kind;

            #[sqlx::test]
            async fn goes_in_once_and_comes_back(pool: PgPool) {
                $crate::trash::goes_in_once_and_comes_back::<$kind>(pool).await
            }

            #[sqlx::test]
            async fn is_deleted_for_good_only_from_the_trash(pool: PgPool) {
                $crate::trash::is_deleted_for_good_only_from_the_trash::<$kind>(pool).await
            }

            #[sqlx::test]
            async fn cant_be_reached_through_another_board(pool: PgPool) {
                $crate::trash::cant_be_reached_through_another_board::<$kind>(pool).await
            }

            #[sqlx::test]
            async fn in_a_private_space_is_in_its_owners_trash_alone(pool: PgPool) {
                $crate::trash::in_a_private_space_is_in_its_owners_trash_alone::<$kind>(pool).await
            }

            $($extra)*
        }
    };
}
pub(crate) use trash_contract;

/// Maya's board, and one of the kind on it in a shared space.
async fn one<K: Kind>(pool: &PgPool) -> (Uuid, Uuid, K::Key, Uuid) {
    let maya = user(pool, "maya").await.id;
    let board = boards::create(pool, maya, "Co-op puzzle game").await.unwrap();
    let (key, space) = K::make(pool, board, maya, false).await;
    (maya, board, key, space)
}

fn keys<K: Kind>(trashed: &[(K::Key, Option<Uuid>)]) -> Vec<K::Key> {
    trashed.iter().map(|(key, _)| *key).collect()
}

pub(crate) async fn goes_in_once_and_comes_back<K: Kind>(pool: PgPool) {
    let (maya, board, key, space) = one::<K>(&pool).await;
    assert!(!K::restore(&pool, board, key).await, "not in the trash");

    assert!(K::trash(&pool, board, key, maya).await);
    assert!(!K::trash(&pool, board, key, maya).await, "already there");
    assert!(!K::listed(&pool, board, space, maya).await.contains(&key), "out of its list");
    assert_eq!(K::opened(&pool, board, key).await, Some(true), "still opens, and says so");
    assert_eq!(K::trashed(&pool, board, maya).await, [(key, Some(maya))]);

    assert!(K::restore(&pool, board, key).await);
    assert!(!K::restore(&pool, board, key).await, "not in the trash any more");
    assert!(K::listed(&pool, board, space, maya).await.contains(&key));
    assert_eq!(K::opened(&pool, board, key).await, Some(false));
    assert!(K::trashed(&pool, board, maya).await.is_empty());
}

pub(crate) async fn is_deleted_for_good_only_from_the_trash<K: Kind>(pool: PgPool) {
    let (maya, board, key, _) = one::<K>(&pool).await;
    assert!(!K::delete(&pool, board, key).await, "only from the trash");
    assert_eq!(K::opened(&pool, board, key).await, Some(false));

    assert!(K::trash(&pool, board, key, maya).await);
    assert!(K::delete(&pool, board, key).await);
    assert_eq!(K::opened(&pool, board, key).await, None);
    assert!(K::trashed(&pool, board, maya).await.is_empty());
    assert!(!K::delete(&pool, board, key).await, "gone already");
}

pub(crate) async fn cant_be_reached_through_another_board<K: Kind>(pool: PgPool) {
    let (maya, board, key, _) = one::<K>(&pool).await;
    let zine = boards::create(&pool, maya, "Zine").await.unwrap();

    assert!(!K::trash(&pool, zine, key, maya).await);
    assert!(K::trash(&pool, board, key, maya).await);
    assert!(K::trashed(&pool, zine, maya).await.is_empty());
    assert!(!K::restore(&pool, zine, key).await);
    assert!(!K::delete(&pool, zine, key).await);
    assert_eq!(K::opened(&pool, board, key).await, Some(true), "still there, in the trash");
}

pub(crate) async fn in_a_private_space_is_in_its_owners_trash_alone<K: Kind>(pool: PgPool) {
    let maya = user(&pool, "maya").await.id;
    let jonah = user(&pool, "jonah").await.id;
    let board = boards::create(&pool, maya, "Biology study group").await.unwrap();
    boards::request(&pool, board, jonah).await.unwrap();
    assert!(boards::accept(&pool, board, maya, jonah).await.unwrap());

    let (key, _) = K::make(&pool, board, jonah, true).await;
    assert!(K::trash(&pool, board, key, jonah).await);
    assert_eq!(keys::<K>(&K::trashed(&pool, board, jonah).await), [key]);
    assert!(K::trashed(&pool, board, maya).await.is_empty());
}

pub(crate) async fn leaves_the_trash_list_while_its_space_is_in_the_trash<K: Kind>(pool: PgPool) {
    let (maya, board, key, space) = one::<K>(&pool).await;
    assert!(K::trash(&pool, board, key, maya).await);

    assert!(spaces::trash(&pool, board, space, maya).await.unwrap());
    assert!(K::trashed(&pool, board, maya).await.is_empty(), "in the trash with its space");
    assert!(spaces::restore(&pool, board, space).await.unwrap());
    assert_eq!(keys::<K>(&K::trashed(&pool, board, maya).await), [key]);
}

/// A new space of `kind` on `board`, for [`Kind::make`].
pub(crate) async fn new_space(pool: &PgPool, board: Uuid, kind: SpaceKind, by: Uuid, private: bool) -> Uuid {
    spaces::create(pool, board, kind, kind.label(), None, by, private).await.unwrap().id
}
