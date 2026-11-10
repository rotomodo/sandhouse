//! The dev seed (`backend::seed`): rows, then documents from files, then
//! what points into them, once however often it runs.

use std::path::PathBuf;

use backend::{db::space_docs, seed};
use sqlx::{PgPool, Row, types::Uuid};

const USER: &str = "00000000-0000-4000-8000-000000000001";
const BOARD: &str = "00000000-0000-4000-8000-000000000002";
const SPACE: &str = "00000000-0000-4000-8000-000000000003";
const HOME: &str = "00000000-0000-4000-8000-00000000000a";
const CHILD: &str = "00000000-0000-4000-8000-00000000000b";
const TRASHED: &str = "00000000-0000-4000-8000-00000000000c";
const FOLDER: &str = "00000000-0000-4000-8000-00000000000d";
const FILED: &str = "00000000-0000-4000-8000-00000000000e";

/// A seed directory: a board with a wiki, its home page (with an earlier
/// version and a page under it), a page in the trash, and a folder with a
/// page in it.
fn fixture() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ant-seed-{}", Uuid::new_v4()));
    let wiki = dir.join("files").join(BOARD).join("wiki");
    let write = |path: PathBuf, text: String| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        dir.join("seed.sql"),
        format!(
            "INSERT INTO users (id, username, email) VALUES ('{USER}', 'seeder', 'seeder@test.invalid') ON CONFLICT DO NOTHING;
             INSERT INTO boards (id, owner_id, name) VALUES ('{BOARD}', '{USER}', 'Seeded') ON CONFLICT DO NOTHING;
             INSERT INTO spaces (id, board_id, kind, title, created_by)
             VALUES ('{SPACE}', '{BOARD}', 'wiki', 'Guide', '{USER}') ON CONFLICT DO NOTHING;"
        ),
    );
    write(
        dir.join("after.sql"),
        format!("UPDATE spaces SET home_page_id = '{HOME}' WHERE id = '{SPACE}' AND home_page_id IS NULL;"),
    );
    write(wiki.join(format!("{HOME}.1.smd")), "---\ntitle: \"Start\"\n---\nFirst draft.\n".into());
    write(wiki.join(format!("{HOME}.smd")), "---\ntitle: \"Start here\"\nemoji: \"📖\"\n---\nWelcome.\n".into());
    write(wiki.join(HOME).join(format!("{CHILD}.smd")), "---\ntitle: \"Rules\"\n---\nBe kind.\n".into());
    write(wiki.join(".trash").join(format!("{TRASHED}.smd")), "---\ntitle: \"Old\"\n---\nGone.\n".into());
    write(wiki.join(format!("{FOLDER}.folder")), "Archive\n".into());
    write(wiki.join(FOLDER).join(format!("{FILED}.smd")), "---\ntitle: \"Minutes\"\n---\n".into());
    dir
}

/// Every seeded document's place, title and history, for comparing runs.
async fn state(pool: &PgPool) -> Vec<String> {
    sqlx::query(
        "SELECT d.id::text || ' ' || d.space_id || ' ' || coalesce(d.parent_id::text, '-') || ' ' || d.title || ' '
                || (d.trashed_at IS NOT NULL) || ' ' || d.head || ' '
                || (SELECT count(*) FROM space_doc_versions v WHERE v.doc_id = d.id) AS line
         FROM space_docs d ORDER BY d.id",
    )
    .fetch_all(pool)
    .await
    .unwrap()
    .iter()
    .map(|row| row.get("line"))
    .collect()
}

fn id(text: &str) -> Uuid {
    Uuid::parse_str(text).unwrap()
}

#[sqlx::test]
async fn seeds_documents_from_files_once(pool: PgPool) {
    let dir = fixture();
    let report = seed::run(&pool, &dir).await.unwrap();
    assert!(report.contains("5 documents made (1 earlier versions, 1 in the trash)"), "{report}");

    let (board, space) = (id(BOARD), id(SPACE));
    let home = space_docs::read(&pool, board, id(HOME)).await.unwrap().expect("the home page");
    assert_eq!(home.value["title"], "Start here");
    assert_eq!(home.value["emoji"], "📖");
    // The earlier version first, then the file as it is now.
    let versions = space_docs::versions(&pool, board, id(HOME)).await.unwrap().unwrap();
    assert_eq!(versions.len(), 2);
    assert!(versions.iter().all(|v| v.edited_by.as_ref().is_some_and(|by| by.id == id(USER))));
    let (_, first, _) = space_docs::at_version(&pool, board, id(HOME), versions[1].id).await.unwrap().unwrap();
    assert_eq!(first["body"], "First draft.\n");

    let listed = space_docs::listed(&pool, board, &[space]).await.unwrap();
    let mut places: Vec<(Uuid, Option<Uuid>)> = listed.iter().map(|doc| (doc.id, doc.parent)).collect();
    places.sort();
    let filed = (id(FILED), Some(id(FOLDER)));
    assert_eq!(
        places,
        [(id(HOME), None), (id(CHILD), Some(id(HOME))), (id(FOLDER), None), filed],
        "the trashed page isn't listed"
    );
    let folder = space_docs::read(&pool, board, id(FOLDER)).await.unwrap().expect("the folder");
    assert_eq!((folder.kind.name(), folder.value["title"].as_str()), ("folder", Some("Archive")));
    let trashed: bool = sqlx::query_scalar("SELECT trashed_at IS NOT NULL FROM space_docs WHERE id = $1")
        .bind(id(TRASHED))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(trashed);
    // after.sql ran once the pages were there.
    let home_page: Option<Uuid> =
        sqlx::query_scalar("SELECT home_page_id FROM spaces WHERE id = $1").bind(space).fetch_one(&pool).await.unwrap();
    assert_eq!(home_page, Some(id(HOME)));

    // Again: nothing changes.
    let before = state(&pool).await;
    let report = seed::run(&pool, &dir).await.unwrap();
    assert!(report.contains("0 documents made"), "{report}");
    assert_eq!(state(&pool).await, before);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[sqlx::test]
async fn refuses_files_that_dont_fit_and_makes_nothing(pool: PgPool) {
    let dir = fixture();
    let wiki = dir.join("files").join(BOARD).join("wiki");
    // A deck isn't made in a wiki.
    std::fs::write(wiki.join(format!("{CHILD}.sdek")), r#"{"title": "Cards", "cards": []}"#).unwrap();
    let err = seed::run(&pool, &dir).await.unwrap_err().to_string();
    assert!(err.contains("isn't made in a wiki space"), "{err}");
    assert_nothing(&pool).await;

    std::fs::remove_file(wiki.join(format!("{CHILD}.sdek"))).unwrap();
    std::fs::write(wiki.join("notes.smd"), "Not named after an id.").unwrap();
    let err = seed::run(&pool, &dir).await.unwrap_err().to_string();
    assert!(err.contains("not <uuid>.<extension>"), "{err}");
    assert_nothing(&pool).await;
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Not even seed.sql's rows: it's all one transaction.
async fn assert_nothing(pool: &PgPool) {
    let docs: i64 = sqlx::query_scalar("SELECT count(*) FROM space_docs").fetch_one(pool).await.unwrap();
    let boards: i64 =
        sqlx::query_scalar("SELECT count(*) FROM boards WHERE id = $1").bind(id(BOARD)).fetch_one(pool).await.unwrap();
    assert_eq!((docs, boards), (0, 0));
}
