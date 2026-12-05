//! LaTeX spaces: documents and their files through `actions::latex` (who
//! may do what, the limits on paths), text files edited together (in the
//! document, a space document), the space's library of references, the
//! trash, and documents as linkable items.

use backend::{
    actions::{self, ActionError, Actor},
    db::{
        self, boards,
        latex::{Contents, Stored},
        space_docs::{self, FOLD_AFTER},
    },
};
use models::{
    board::{Role, RoleRef},
    collab::{PageDoc, TextAt},
    item::{ItemKind, ItemRef, Preview},
    latex::LATEX,
    space::SpaceKind,
    space_doc,
    sync::Pushed,
};
use sqlx::{PgPool, types::Uuid};

use crate::{
    actions::{board_with, forbidden, signed_in, state},
    space_of, user,
};

fn refused<T: std::fmt::Debug>(result: Result<T, ActionError>) -> String {
    match result {
        Err(ActionError::BadRequest(why)) => why,
        other => panic!("expected a bad request, got {other:?}"),
    }
}

fn not_found<T: std::fmt::Debug>(result: Result<T, ActionError>) {
    assert!(matches!(result, Err(ActionError::NotFound(_))), "{result:?}");
}

async fn text(pool: &PgPool, board: Uuid, doc: Uuid, path: &str) -> String {
    match db::latex::read(pool, board, doc, path).await.unwrap().unwrap().1 {
        Stored::Text(text) => text,
        Stored::Object { .. } => panic!("{path} isn't text"),
    }
}

#[sqlx::test]
async fn documents_and_their_files(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let cole = user(&pool, "cole").await;
    let vic = user(&pool, "vic").await;
    let board = board_with(&pool, maya.id, &[cole.id, vic.id]).await;
    assert!(boards::set_role(&pool, board, vic.id, RoleRef::Builtin(Role::Viewer)).await.unwrap());
    let space = space_of(&pool, board, SpaceKind::Latex).await;
    let (owner, collaborator, viewer) = (
        Actor::app(&state, &signed_in(maya.clone())),
        Actor::app(&state, &signed_in(cole)),
        Actor::app(&state, &signed_in(vic)),
    );

    // A new one starts from a small article, titled.
    let doc = crate::latex_doc(&collaborator, board, space, " R&D notes ").await.unwrap();
    assert_eq!((doc.title.as_str(), doc.main_file.as_str()), ("R&D notes", "main.tex"));
    assert!(text(&pool, board, doc.id, "main.tex").await.contains(r"\title{R\&D notes}"));
    forbidden(crate::latex_doc(&viewer, board, space, "Mine").await);
    // Not in another kind of space.
    let pages = space_of(&pool, board, SpaceKind::Pages).await;
    refused(crate::latex_doc(&owner, board, pages, "Nope").await);

    // Files: text, and bytes for anything else.
    let at = actions::latex::write_file(&collaborator, board, doc.id, "./chapters\\intro.tex", b"Hello".to_vec())
        .await
        .unwrap();
    assert_eq!(at, "chapters/intro.tex");
    actions::latex::write_file(&collaborator, board, doc.id, "figures/plot.png", vec![0x89, b'P', b'N', b'G', 0, 1])
        .await
        .unwrap();
    let plot = vec![0x89, b'P', b'N', b'G', 0, 1];
    let Stored::Object { key, size } =
        db::latex::read(&pool, board, doc.id, "figures/plot.png").await.unwrap().unwrap().1
    else {
        panic!("a picture is kept as an object");
    };
    assert!(key.starts_with(&format!("boards/{board}/latex/{}/files/", doc.id)), "{key}");
    assert_eq!(size, plot.len() as i64);
    assert_eq!(crate::latex_file(&owner, board, doc.id, "figures/plot.png").await.unwrap(), Contents::Bytes(plot));
    forbidden(actions::latex::write_file(&viewer, board, doc.id, "x.tex", b"x".to_vec()).await);
    refused(actions::latex::write_file(&owner, board, doc.id, "../escape.tex", b"x".to_vec()).await);
    refused(actions::latex::write_file(&owner, board, doc.id, "chapters", b"x".to_vec()).await);
    refused(actions::latex::write_file(&owner, board, doc.id, "main.tex/inner.tex", b"x".to_vec()).await);
    let files = actions::latex::get(&viewer, board, doc.id).await.unwrap().files;
    assert_eq!(
        files.iter().map(|file| (file.path.as_str(), file.text)).collect::<Vec<_>>(),
        [("chapters/intro.tex", true), ("figures/plot.png", false), ("main.tex", true)]
    );

    // Renaming, and which one's compiled.
    actions::latex::rename_file(&collaborator, board, doc.id, "chapters/intro.tex", "chapters/one.tex").await.unwrap();
    refused(actions::latex::rename_file(&collaborator, board, doc.id, "chapters/one.tex", "main.tex").await);
    refused(actions::latex::rename_file(&collaborator, board, doc.id, "nothing.tex", "x.tex").await);
    refused(actions::latex::delete_file(&collaborator, board, doc.id, "main.tex").await);
    // The main file is the document's, set on the device (or written
    // whole, as here).
    let mut read = actions::space_docs::read(&collaborator, board, doc.id).await.unwrap();
    read.value["main"] = "chapters/one.tex".into();
    actions::space_docs::write(&collaborator, board, doc.id, Some(&read.version), read.value).await.unwrap();
    actions::latex::rename_file(&collaborator, board, doc.id, "chapters/one.tex", "thesis.tex").await.unwrap();
    assert_eq!(
        actions::latex::get(&owner, board, doc.id).await.unwrap().main_file,
        "thesis.tex",
        "the main file moves with it"
    );
    actions::latex::delete_file(&collaborator, board, doc.id, "main.tex").await.unwrap();
    not_found(actions::latex::delete_file(&collaborator, board, doc.id, "main.tex").await);

    // Compiling, without the LaTeX service here, says so.
    let why = refused(actions::latex::compile(&owner, board, doc.id).await);
    assert!(why.contains("LATEX_URL"), "{why}");
    forbidden(actions::latex::compile(&viewer, board, doc.id).await);

    // Listed in its space, and counted.
    let listed = actions::latex::list(&viewer, board, space).await.unwrap();
    assert_eq!(listed.iter().map(|it| (it.title.as_str(), it.files)).collect::<Vec<_>>(), [("R&D notes", 2)]);
    let counted = db::spaces::list(&pool, board, maya.id).await.unwrap();
    assert_eq!(counted.iter().find(|it| it.id == space).unwrap().count, 1);

    // The trash: not for those who can't edit (who else may is
    // `actions::what_only_you_have_worked_on_you_may_trash_without_delete`);
    // then nothing changes it.
    forbidden(actions::space_docs::trash(&viewer, board, doc.id).await);
    actions::space_docs::trash(&owner, board, doc.id).await.unwrap();
    not_found(actions::latex::write_file(&owner, board, doc.id, "a.tex", b"a".to_vec()).await);
    let trashed = crate::trashed(&pool, board, &LATEX, maya.id).await;
    assert_eq!(trashed.iter().map(|it| it.id).collect::<Vec<_>>(), [doc.id]);
    assert!(actions::latex::list(&owner, board, space).await.unwrap().is_empty());
    actions::space_docs::restore(&owner, board, doc.id).await.unwrap();
    actions::latex::write_file(&owner, board, doc.id, "a.tex", b"a".to_vec()).await.unwrap();
    // Deleted for good only from the trash, files and all.
    assert!(!db::space_docs::delete(&pool, board, doc.id, &LATEX).await.unwrap());
    actions::space_docs::trash(&owner, board, doc.id).await.unwrap();
    assert!(db::space_docs::delete(&pool, board, doc.id, &LATEX).await.unwrap());
    assert!(db::latex::all_contents(&pool, board, doc.id).await.unwrap().is_empty());
    assert!(db::latex::uploads(&pool, doc.id).await.unwrap().is_empty());
}

#[sqlx::test]
async fn a_path_is_a_text_file_or_an_upload(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let space = space_of(&pool, board, SpaceKind::Latex).await;
    let owner = Actor::app(&state, &signed_in(maya.clone()));
    let doc = crate::latex_doc(&owner, board, space, "Paper").await.unwrap();

    // Text that isn't UTF-8 is uploaded, and text over it takes its place.
    actions::latex::write_file(&owner, board, doc.id, "refs.bib", vec![0xff, 0xfe]).await.unwrap();
    assert!(matches!(
        db::latex::read(&pool, board, doc.id, "refs.bib").await.unwrap().unwrap().1,
        Stored::Object { .. }
    ));
    actions::latex::write_file(&owner, board, doc.id, "refs.bib", b"@misc{a}".to_vec()).await.unwrap();
    assert_eq!(text(&pool, board, doc.id, "refs.bib").await, "@misc{a}");
    assert!(db::latex::uploads(&pool, doc.id).await.unwrap().is_empty());
    // And the other way round, but not over the main file.
    actions::latex::write_file(&owner, board, doc.id, "refs.bib", vec![0xff]).await.unwrap();
    let found = actions::latex::get(&owner, board, doc.id).await.unwrap();
    assert_eq!(
        found.files.iter().map(|file| (file.path.as_str(), file.text)).collect::<Vec<_>>(),
        [("main.tex", true), ("refs.bib", false)]
    );
    refused(actions::latex::write_file(&owner, board, doc.id, "main.tex", vec![0xff]).await);
    // Names differing only in case are one name; renaming checks both kinds.
    refused(actions::latex::write_file(&owner, board, doc.id, "Main.tex", b"x".to_vec()).await);
    refused(actions::latex::write_file(&owner, board, doc.id, "REFS.bib", vec![0xff]).await);
    refused(actions::latex::rename_file(&owner, board, doc.id, "main.tex", "refs.bib").await);
    refused(actions::latex::rename_file(&owner, board, doc.id, "refs.bib", "main.tex").await);
    actions::latex::rename_file(&owner, board, doc.id, "refs.bib", "old/refs.bib").await.unwrap();
    assert_eq!(db::latex::uploads(&pool, doc.id).await.unwrap()[0].path, "old/refs.bib");
    // A text file can't move to a name that isn't one.
    actions::latex::write_file(&owner, board, doc.id, "intro.tex", b"Hi".to_vec()).await.unwrap();
    refused(actions::latex::rename_file(&owner, board, doc.id, "intro.tex", "intro.png").await);
    // Renaming the document is a new title, its files left be.
    crate::retitle(&owner, board, doc.id, "Thesis").await.unwrap();
    let found = actions::latex::get(&owner, board, doc.id).await.unwrap();
    assert_eq!((found.title.as_str(), found.files.len()), ("Thesis", 3));
}

#[sqlx::test]
async fn documents_are_items_with_an_excerpt(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let space = space_of(&pool, board, SpaceKind::Latex).await;
    let owner = Actor::app(&state, &signed_in(maya.clone()));
    let doc = crate::latex_doc(&owner, board, space, "Paper").await.unwrap();
    actions::latex::write_file(&owner, board, doc.id, "fig.png", vec![1, 2, 3]).await.unwrap();
    let source =
        "\\documentclass{article}\\begin{document}\\begin{abstract}We sort \\emph{fast}.\\end{abstract}\\end{document}";
    actions::latex::write_file(&owner, board, doc.id, "main.tex", source.as_bytes().to_vec()).await.unwrap();

    let item = ItemRef::new(ItemKind::Latex, doc.id);
    let found = db::items::find(&pool, item).await.unwrap().unwrap();
    assert_eq!((found.target.title.as_str(), found.target.space_id, found.live), ("Paper", space, true));
    // Embedded in a page, it shows its abstract.
    let pages = space_of(&pool, board, SpaceKind::Pages).await;
    let page = db::pages::create(&pool, board, pages, None, maya.id, "Notes", "").await.unwrap().unwrap();
    let from = db::items::find(&pool, ItemRef::new(ItemKind::Page, page)).await.unwrap().unwrap();
    let linked = db::items::resolve(&pool, &from, &[item], &[item]).await.unwrap();
    assert_eq!(linked[0].preview, Some(Preview::Latex { excerpt: "We sort fast.".into(), files: 2, compiled: false }));
}

/// An editor, opened on a file as the server has it.
async fn editor(pool: &PgPool, board: Uuid, doc: Uuid, file: Uuid) -> (PageDoc, i64) {
    let state = space_docs::state(pool, board, doc, None).await.unwrap().unwrap();
    (PageDoc::from_state_at(&space_doc::whole(&state).unwrap(), TextAt::File(file)).unwrap(), state.head)
}

async fn catch_up(pool: &PgPool, board: Uuid, doc: Uuid, editor: &mut PageDoc, head: i64) -> i64 {
    let state = space_docs::state(pool, board, doc, Some(head)).await.unwrap().unwrap();
    match &state.snapshot {
        None => {
            for edit in &state.edits {
                editor.apply(&edit.0).unwrap();
            }
        }
        Some(_) => editor.apply(&space_doc::whole(&state).unwrap()).unwrap(),
    }
    state.head
}

#[sqlx::test]
async fn text_files_are_edited_together(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let board = board_with(&pool, maya.id, &[]).await;
    let space = space_of(&pool, board, SpaceKind::Latex).await;
    let owner = Actor::app(&state, &signed_in(maya.clone()));
    let doc = crate::latex_doc(&owner, board, space, "Paper").await.unwrap();
    actions::latex::write_file(&owner, board, doc.id, "intro.tex", b"One\nTwo\n".to_vec()).await.unwrap();
    actions::latex::write_file(&owner, board, doc.id, "fig.png", vec![1, 2, 3]).await.unwrap();
    let files = db::latex::files(&pool, board, doc.id).await.unwrap();
    let file = files.iter().find(|it| it.path == "intro.tex").unwrap().id;
    let picture = files.iter().find(|it| it.path == "fig.png").unwrap().id;
    let push = |edit: Vec<u8>| {
        let pool = pool.clone();
        async move { crate::push_edit(&pool, board, doc.id, &edit, maya.id).await.unwrap() }
    };
    let kept = |saved: Pushed| assert!(matches!(saved, Pushed::Kept { .. }), "{saved:?}");

    // Not a text file: nothing to edit.
    let whole = space_doc::whole(&space_docs::state(&pool, board, doc.id, None).await.unwrap().unwrap()).unwrap();
    assert!(PageDoc::from_state_at(&whole, TextAt::File(picture)).is_err());

    let (mut a, head_a) = editor(&pool, board, doc.id, file).await;
    let (mut b, _) = editor(&pool, board, doc.id, file).await;
    kept(push(a.edit_to("One, by A\nTwo\n").unwrap()).await);
    kept(push(b.edit_to("One\nTwo, by B\n").unwrap()).await);
    assert_eq!(text(&pool, board, doc.id, "intro.tex").await, "One, by A\nTwo, by B\n");

    // Written whole (an assistant, say) while A types: both stay.
    actions::latex::write_file(&owner, board, doc.id, "intro.tex", b"Zero\nOne, by A\nTwo, by B\n".to_vec())
        .await
        .unwrap();
    let head_a = catch_up(&pool, board, doc.id, &mut a, head_a).await;
    kept(push(a.edit_to("Zero\nOne, by A\nTwo, by B\nThree\n").unwrap()).await);
    assert_eq!(text(&pool, board, doc.id, "intro.tex").await, "Zero\nOne, by A\nTwo, by B\nThree\n");

    // Renamed while A types: the file keeps its id, and A's typing.
    actions::latex::rename_file(&owner, board, doc.id, "intro.tex", "chapters/intro.tex").await.unwrap();
    kept(push(a.edit_to("Zero\nOne, by A\nTwo, by B\nThree\nFour\n").unwrap()).await);
    assert_eq!(text(&pool, board, doc.id, "chapters/intro.tex").await, "Zero\nOne, by A\nTwo, by B\nThree\nFour\n");
    let renamed = db::latex::files(&pool, board, doc.id).await.unwrap();
    assert_eq!(renamed.iter().find(|it| it.path == "chapters/intro.tex").unwrap().id, file);
    catch_up(&pool, board, doc.id, &mut a, head_a).await;

    // Only deleting (an edit that writes nothing): kept all the same.
    let (mut d, _) = editor(&pool, board, doc.id, file).await;
    kept(push(d.edit_to("Zero\nOne, by A\nFour\n").unwrap()).await);
    assert_eq!(text(&pool, board, doc.id, "chapters/intro.tex").await, "Zero\nOne, by A\nFour\n");

    // Refused: not an edit.
    assert!(matches!(push(b"junk".to_vec()).await, Pushed::Refused(_)));

    // Folding keeps it all.
    let (mut c, behind) = editor(&pool, board, doc.id, file).await;
    let mut body = c.text();
    for i in 0..=FOLD_AFTER {
        body.push_str(&format!("{i}\n"));
        kept(push(c.edit_to(&body).unwrap()).await);
    }
    assert_eq!(space_docs::fold(&pool).await.unwrap(), 1);
    assert_eq!(text(&pool, board, doc.id, "chapters/intro.tex").await, body);
    assert_eq!(editor(&pool, board, doc.id, file).await.0.text(), body);
    // D, at C's start, catches up past the fold.
    catch_up(&pool, board, doc.id, &mut d, behind).await;
    assert_eq!(d.text(), body);

    // In the trash: gone.
    actions::space_docs::trash(&owner, board, doc.id).await.unwrap();
    assert!(matches!(push(c.edit_to("gone").unwrap()).await, Pushed::Gone));
}

#[sqlx::test]
async fn a_space_has_one_library(pool: PgPool) {
    let state = state(&pool);
    let maya = user(&pool, "maya").await;
    let vic = user(&pool, "vic").await;
    let board = board_with(&pool, maya.id, &[vic.id]).await;
    assert!(boards::set_role(&pool, board, vic.id, RoleRef::Builtin(Role::Viewer)).await.unwrap());
    let space = space_of(&pool, board, SpaceKind::Latex).await;
    let (owner, viewer) = (Actor::app(&state, &signed_in(maya)), Actor::app(&state, &signed_in(vic)));

    let bib = "@article{knuth1984, title={Literate Programming}, author={Knuth, Donald E.}, year={1984}, doi={10.1093/comjnl/27.2.97}}\n\
               @book{lamport1994, title={LaTeX}, author={Lamport, Leslie}, year={1994}}";
    let added = actions::latex::add_refs(&owner, board, space, bib, false).await.unwrap();
    assert_eq!(added.iter().map(|it| it.key.as_str()).collect::<Vec<_>>(), ["knuth1984", "lamport1994"]);
    assert_eq!(added[0].doi.as_deref(), Some("10.1093/comjnl/27.2.97"));
    forbidden(actions::latex::add_refs(&viewer, board, space, bib, false).await);
    refused(actions::latex::add_refs(&owner, board, space, "not bibtex", false).await);

    // The same key again gets a letter, unless it's to replace it.
    let again = actions::latex::add_refs(&owner, board, space, "@misc{knuth1984, title={Other}}", false).await.unwrap();
    assert_eq!(again[0].key, "knuth1984a");
    assert!(again[0].entry.contains("knuth1984a"));
    let mut keys = backend::db::latex::ref_keys(&pool, space).await.unwrap();
    keys.sort();
    assert_eq!(keys, ["knuth1984", "knuth1984a", "lamport1994"]);
    actions::latex::add_refs(&owner, board, space, "@misc{lamport1994, title={LaTeX, 2nd ed.}}", true).await.unwrap();
    let library = actions::latex::refs(&viewer, board, space).await.unwrap();
    assert_eq!(
        library.iter().map(|it| (it.key.as_str(), it.title.as_str())).collect::<Vec<_>>(),
        [("knuth1984", "Literate Programming"), ("knuth1984a", "Other"), ("lamport1994", "LaTeX, 2nd ed."),]
    );

    forbidden(actions::latex::remove_ref(&viewer, board, space, library[1].id).await);
    actions::latex::remove_ref(&owner, board, space, library[1].id).await.unwrap();
    not_found(actions::latex::remove_ref(&owner, board, space, library[1].id).await);
    assert_eq!(actions::latex::refs(&owner, board, space).await.unwrap().len(), 2);
    // Only LaTeX spaces have one.
    let pages = space_of(&pool, board, SpaceKind::Pages).await;
    refused(actions::latex::refs(&owner, board, pages).await);
}
