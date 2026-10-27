//! The trash, for things in a space. Each kind's table has `board_id`,
//! `trashed_at` and `trashed_by`; its rows are found by board and a key
//! (`id`, or a work item's `number`). In the trash means `trashed_at` is
//! set: it's out of sight, can't be changed, and can be put back or deleted
//! for good. Deleting only works from the trash.
//!
//! [`trash_ops!`] writes the plain versions of those three for a kind; a
//! kind whose versions do more (pages take the pages under them along,
//! a work item comes back on top of its column) writes its own.

/// Writes a kind's `trash` / `restore` / `delete`, with the docs and names
/// given, each returning whether exactly one row changed:
///
/// ```ignore
/// trash_ops! { "diagrams", "id": Uuid;
///     /// Moves a diagram to the trash. …
///     trash => pub trash;
///     /// Takes a diagram out of the trash. …
///     restore => pub restore;
///     /// Deletes a diagram for good. …
///     delete => pub delete;
/// }
/// ```
///
/// Any of the three may be left out and written by hand. The SQL is put
/// together from string literals with `+`, which `query!` still checks at
/// compile time; keep its text as it is, since `.sqlx/` is keyed by it.
macro_rules! trash_ops {
    ($table:literal, $key:literal: $Key:ty; $($(#[$doc:meta])* $op:ident => $vis:vis $name:ident;)*) => {
        $($crate::server::db::trash::trash_ops!(@$op $table, $key: $Key, $(#[$doc])* $vis $name);)*
    };
    (@trash $table:literal, $key:literal: $Key:ty, $(#[$doc:meta])* $vis:vis $name:ident) => {
        $(#[$doc])*
        $vis async fn $name(db: &::sqlx::PgPool, board: ::sqlx::types::Uuid, id: $Key, by: ::sqlx::types::Uuid) -> ::sqlx::Result<bool> {
            use $crate::server::db::Affects;
            ::sqlx::query!(
                "UPDATE " + $table + " SET trashed_at = now(), trashed_by = $3\n         WHERE board_id = $1 AND "
                    + $key + " = $2 AND trashed_at IS NULL",
                board,
                id,
                by,
            )
            .one(db)
            .await
        }
    };
    (@restore $table:literal, $key:literal: $Key:ty, $(#[$doc:meta])* $vis:vis $name:ident) => {
        $(#[$doc])*
        $vis async fn $name(db: &::sqlx::PgPool, board: ::sqlx::types::Uuid, id: $Key) -> ::sqlx::Result<bool> {
            use $crate::server::db::Affects;
            ::sqlx::query!(
                "UPDATE " + $table + " SET trashed_at = NULL, trashed_by = NULL\n         WHERE board_id = $1 AND "
                    + $key + " = $2 AND trashed_at IS NOT NULL",
                board,
                id,
            )
            .one(db)
            .await
        }
    };
    (@delete $table:literal, $key:literal: $Key:ty, $(#[$doc:meta])* $vis:vis $name:ident) => {
        $(#[$doc])*
        $vis async fn $name(db: &::sqlx::PgPool, board: ::sqlx::types::Uuid, id: $Key) -> ::sqlx::Result<bool> {
            use $crate::server::db::Affects;
            ::sqlx::query!(
                "DELETE FROM " + $table + " WHERE board_id = $1 AND " + $key + " = $2 AND trashed_at IS NOT NULL",
                board,
                id,
            )
            .one(db)
            .await
        }
    };
}

pub(crate) use trash_ops;
