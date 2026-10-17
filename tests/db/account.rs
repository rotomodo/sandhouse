//! `db::account`: per-user settings.

use ant::{
    models::account::{Theme, WorkItemsLayout},
    server::db::account,
};
use sqlx::PgPool;

use crate::user;

#[sqlx::test]
async fn settings_default_until_changed_and_change_one_at_a_time(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    assert_eq!(account::work_items_layout(&pool, maya.id).await.unwrap(), WorkItemsLayout::List);

    account::set_work_items_layout(&pool, maya.id, WorkItemsLayout::Kanban).await.unwrap();
    assert_eq!(account::work_items_layout(&pool, maya.id).await.unwrap(), WorkItemsLayout::Kanban);

    // Each setting's write leaves the others be.
    account::set_theme(&pool, maya.id, Theme::Dark).await.unwrap();
    assert_eq!(account::work_items_layout(&pool, maya.id).await.unwrap(), WorkItemsLayout::Kanban);
    account::set_work_items_layout(&pool, maya.id, WorkItemsLayout::List).await.unwrap();
    assert_eq!(account::theme(&pool, maya.id).await.unwrap(), Theme::Dark);
    assert_eq!(account::work_items_layout(&pool, maya.id).await.unwrap(), WorkItemsLayout::List);
}
