//! `db::account`: per-user settings.

use models::{
    account::WorkItemsLayout,
    theme::{Appearance, ColorScheme, TextSize, Theme},
};
use backend::db::account;
use sqlx::PgPool;

use crate::user;

#[sqlx::test]
async fn settings_default_until_changed_and_change_one_at_a_time(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    assert_eq!(account::work_items_layout(&pool, maya.id).await.unwrap(), WorkItemsLayout::List);

    account::set_work_items_layout(&pool, maya.id, WorkItemsLayout::Kanban).await.unwrap();
    assert_eq!(account::work_items_layout(&pool, maya.id).await.unwrap(), WorkItemsLayout::Kanban);

    // Each setting's write leaves the others be.
    assert_eq!(account::appearance(&pool, maya.id).await.unwrap(), Appearance::default());
    let look = Appearance { scheme: ColorScheme::Dark, theme: Theme::Dune, text_size: TextSize::Large };
    account::set_appearance(&pool, maya.id, look).await.unwrap();
    assert_eq!(account::work_items_layout(&pool, maya.id).await.unwrap(), WorkItemsLayout::Kanban);
    account::set_work_items_layout(&pool, maya.id, WorkItemsLayout::List).await.unwrap();
    assert_eq!(account::appearance(&pool, maya.id).await.unwrap(), look);
    assert_eq!(account::work_items_layout(&pool, maya.id).await.unwrap(), WorkItemsLayout::List);

    // An older app's light-or-dark alone keeps the rest.
    account::set_color_scheme(&pool, maya.id, ColorScheme::Light).await.unwrap();
    assert_eq!(account::appearance(&pool, maya.id).await.unwrap(), Appearance { scheme: ColorScheme::Light, ..look });
}

#[sqlx::test]
async fn an_unknown_theme_reads_as_the_default(pool: PgPool) {
    let maya = user(&pool, "maya").await;
    sqlx::query("INSERT INTO user_settings (user_id, color_theme, text_size) VALUES ($1, 'gone', 'huge')")
        .bind(maya.id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(account::appearance(&pool, maya.id).await.unwrap(), Appearance::default());
}
