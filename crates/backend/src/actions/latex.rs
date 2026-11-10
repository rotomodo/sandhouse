//! LaTeX spaces (`api::latex`; MCP's file tools with a `path`, and
//! `compile_latex_doc` and the references tools): documents and their
//! files, compiling them, and the space's library of references. Reading
//! takes being able to see the space; changing anything (files, the main
//! file, compiling, the library) takes `Edit`, and the trash `Delete`.
//!
//! A document is a space document (`models::latex::LATEX`): its text
//! files are edited live through it (`api::docs`, with
//! `DocOf::LatexFile`); `write_file` here replaces a file whole, merged
//! with what people are typing. Uploaded files are kept beside it
//! (`db::latex`).

use std::collections::BTreeSet;

use base64::{Engine, engine::general_purpose::STANDARD};
use uuid::Uuid;

use super::{ActionError, ActionResult, Actor, Found, Need, invalid};
use crate::{
    citations::{self, CitationError},
    db::{
        self,
        latex::{Contents, Stored},
        space_docs::Changed,
        spaces::Holder,
    },
    files::keys,
    latex::LatexError,
};
use models::{
    board::Permission,
    latex::{
        Build, BuildResult, CompileRequest, CompileStatus, FileContents, FoundRef, LATEX, LIBRARY_BIB, LatexDoc,
        LatexDocSummary, LatexProject, LatexRef, MAX_FILES, MAX_PROJECT_BYTES, MAX_REFS, MAX_TEXT_FILE, MAX_UPLOAD,
        ProjectFile, ProjectText, STARTER, check_path, clean_path, is_text_path,
    },
    space::SpaceKind,
};

/// Compiles one person may start in an hour.
pub const COMPILES_PER_HOUR: i64 = 240;
/// Reference lookups one person may make in an hour.
pub const LOOKUPS_PER_HOUR: i64 = 120;

fn gone(actor: &Actor<'_>) -> ActionError {
    ActionError::NotFound(actor.say("no such document, or it's in the trash", "that document is gone or in the trash"))
}

/// What a change to a document came to, as an answer.
fn changed<T>(actor: &Actor<'_>, changed: Changed<T>) -> ActionResult<T> {
    match changed {
        Changed::Done(answer) => Ok(answer),
        Changed::Gone => Err(gone(actor)),
        Changed::Refused(why) => Err(invalid(why)),
    }
}

/// A LaTeX space the caller can see, out of the trash.
async fn latex_space(actor: &Actor<'_>, board: Uuid, space: Uuid, need: Need) -> ActionResult<()> {
    actor.within(board, Holder::Space(space), need).await?;
    match db::spaces::find(&actor.state.db, board, space).await? {
        Some((found, None)) if found.kind == SpaceKind::Latex => Ok(()),
        Some((found, None)) => Err(invalid(format!("that's a {} space, not a LaTeX one", found.kind.label()))),
        _ => Err(ActionError::NotFound("no such space, or it's in the trash".into())),
    }
}

/// The documents in a LaTeX space.
pub async fn list(actor: &Actor<'_>, board: Uuid, space: Uuid) -> ActionResult<Vec<LatexDocSummary>> {
    latex_space(actor, board, space, Need::Read).await?;
    Ok(db::latex::list(&actor.state.db, board, space).await?)
}

/// Adds a document to a LaTeX space, starting from a small article
/// (`STARTER`), and returns it.
pub async fn create(actor: &Actor<'_>, board: Uuid, space: Uuid, title: &str) -> ActionResult<LatexDoc> {
    actor.require_verified()?;
    latex_space(actor, board, space, Need::Write(Permission::Edit)).await?;
    let title = checked_title(title)?;
    let starter = STARTER.replace("\\title{Untitled}", &format!("\\title{{{}}}", tex_text(&title)));
    let main = "main.tex".to_owned();
    let project = LatexProject {
        title,
        main: main.clone(),
        files: vec![ProjectText { id: Uuid::new_v4().to_string(), path: main, body: starter }],
    };
    let value = serde_json::to_value(project).map_err(|err| ActionError::Internal(sqlx::Error::Decode(err.into())))?;
    let id = super::space_docs::create(actor, board, space, None, &LATEX, value).await?;
    tracing::info!(board = %board, doc = %id, "LaTeX document made");
    db::latex::find(&actor.state.db, board, id).await?.found("no such document".into())
}

/// A title as TeX text: its special characters escaped.
fn tex_text(title: &str) -> String {
    title
        .chars()
        .flat_map(|c| match c {
            '&' | '%' | '#' | '_' | '$' | '{' | '}' => vec!['\\', c],
            '\\' | '^' | '~' => vec![' '],
            c => vec![c],
        })
        .collect()
}

fn checked_title(title: &str) -> ActionResult<String> {
    let title = title.trim().to_owned();
    LatexDoc::validate_title(&title).map_err(invalid)?;
    Ok(title)
}

/// A document with its files (not what's in them) and its last compile.
pub async fn get(actor: &Actor<'_>, board: Uuid, doc: Uuid) -> ActionResult<LatexDoc> {
    actor.within(board, Holder::LatexDoc(doc), Need::Read).await?;
    db::latex::find(&actor.state.db, board, doc).await?.ok_or_else(|| gone(actor))
}

/// The document, if the caller may `need` in it and it's out of the trash.
async fn live_doc(actor: &Actor<'_>, board: Uuid, doc: Uuid, need: Need) -> ActionResult<LatexDoc> {
    actor.within(board, Holder::LatexDoc(doc), need).await?;
    match db::latex::find(&actor.state.db, board, doc).await? {
        Some(found) if found.trashed_at.is_none() => Ok(found),
        _ => Err(gone(actor)),
    }
}

pub async fn rename(actor: &Actor<'_>, board: Uuid, doc: Uuid, title: &str) -> ActionResult<()> {
    actor.within(board, Holder::LatexDoc(doc), Need::Write(Permission::Edit)).await?;
    let title = checked_title(title)?;
    super::space_docs::retitle(actor, board, doc, &LATEX, &title).await
}

pub async fn trash(actor: &Actor<'_>, board: Uuid, doc: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::LatexDoc(doc), Need::Write(Permission::Delete)).await?;
    db::latex::trash(&actor.state.db, board, doc, actor.user)
        .await?
        .found("no such document, or it's in the trash already".into())
}

pub async fn restore(actor: &Actor<'_>, board: Uuid, doc: Uuid) -> ActionResult<()> {
    actor.within(board, Holder::LatexDoc(doc), Need::Write(Permission::Delete)).await?;
    db::latex::restore(&actor.state.db, board, doc).await?.found("no such document in the trash".into())
}

/// What's in one of a document's files.
pub async fn read_file(actor: &Actor<'_>, board: Uuid, doc: Uuid, path: &str) -> ActionResult<Contents> {
    let stored = read_stored(actor, board, doc, path).await?;
    read_object(actor, stored).await
}

/// One of a document's files as kept: its text, or the object its bytes
/// are, for a route to serve (`FileStore::serve`).
pub async fn read_stored(actor: &Actor<'_>, board: Uuid, doc: Uuid, path: &str) -> ActionResult<Stored> {
    actor.within(board, Holder::LatexDoc(doc), Need::Read).await?;
    let path = clean_path(path);
    let (_, stored) = db::latex::read(&actor.state.db, board, doc, &path)
        .await?
        .ok_or_else(|| ActionError::NotFound(format!("there's no `{path}` in this document").into()))?;
    Ok(stored)
}

/// What's in a file: its text, or its object's bytes.
async fn read_object(actor: &Actor<'_>, stored: Stored) -> ActionResult<Contents> {
    match stored {
        Stored::Text(text) => Ok(Contents::Text(text)),
        Stored::Object { key, .. } => Ok(Contents::Bytes(object_bytes(actor, &key).await?)),
    }
}

/// An object's bytes; one that's missing is an internal error, since its
/// row says it's there.
async fn object_bytes(actor: &Actor<'_>, key: &str) -> ActionResult<Vec<u8>> {
    let found = actor.state.files.get(key).await?;
    found.ok_or_else(|| ActionError::Internal(sqlx::Error::Protocol(format!("{key} is missing from the file store"))))
}

/// Writes a file whole, making it if there's none at `path`. Text for
/// source files (`is_text_path`) that are valid UTF-8; bytes otherwise.
/// Returns the path as kept.
pub async fn write_file(actor: &Actor<'_>, board: Uuid, doc: Uuid, path: &str, bytes: Vec<u8>) -> ActionResult<String> {
    actor.require_verified()?;
    let found = live_doc(actor, board, doc, Need::Write(Permission::Edit)).await?;
    let path = clean_path(path);
    check_path(&path).map_err(invalid)?;
    let contents = match String::from_utf8(bytes) {
        Ok(text) if is_text_path(&path) => {
            if text.len() > MAX_TEXT_FILE {
                return Err(invalid(format!("a text file can be at most {} MB", MAX_TEXT_FILE / 1024 / 1024)));
            }
            Contents::Text(text)
        }
        Ok(text) => Contents::Bytes(text.into_bytes()),
        Err(err) => Contents::Bytes(err.into_bytes()),
    };
    let size = match &contents {
        Contents::Text(text) => text.len(),
        Contents::Bytes(bytes) => bytes.len(),
    };
    if size > MAX_UPLOAD {
        return Err(invalid(format!("a file can be at most {} MB", MAX_UPLOAD / 1024 / 1024)));
    }
    if found.file(&path).is_none() {
        if found.files.len() >= MAX_FILES {
            return Err(invalid(format!("a document can have at most {MAX_FILES} files")));
        }
        if found
            .files
            .iter()
            .any(|file| file.path.starts_with(&format!("{path}/")) || path.starts_with(&format!("{}/", file.path)))
        {
            return Err(invalid(format!("`{path}` would be both a file and a folder")));
        }
        if let Some(other) = found.files.iter().find(|file| file.path.to_lowercase() == path.to_lowercase()) {
            return Err(invalid(format!("there's a `{}` already", other.path)));
        }
    }
    let others: i64 = found.files.iter().filter(|file| file.path != path).map(|file| file.size).sum();
    if others as usize + size > MAX_PROJECT_BYTES {
        return Err(invalid(format!(
            "a document's files can add up to at most {} MB",
            MAX_PROJECT_BYTES / 1024 / 1024
        )));
    }
    let stored = match contents {
        Contents::Text(text) => Stored::Text(text),
        Contents::Bytes(bytes) => {
            let key = keys::latex_file(board, doc);
            actor.state.files.put(&key, "application/octet-stream", bytes).await?;
            Stored::Object { key, size: size as i64 }
        }
    };
    let written = db::latex::write(&actor.state.db, board, doc, &path, &stored, actor.user).await;
    if !matches!(written, Ok(Changed::Done(_)))
        && let Stored::Object { key, .. } = &stored
    {
        actor.state.files.discard(key).await;
    }
    changed(actor, written?)?;
    Ok(path)
}

/// Whether paths `a` and `b` can't both be files: the same but for case,
/// or one a folder the other is in.
fn clashes(a: &str, b: &str) -> bool {
    let (a, b) = (a.to_lowercase(), b.to_lowercase());
    a == b || a.starts_with(&format!("{b}/")) || b.starts_with(&format!("{a}/"))
}

/// Refuses `value`, a LaTeX document written whole (`space_docs::write`,
/// putting back a version), if one of its text files would be where one of
/// its uploaded files is (`clashes`): a path is one or the other. Nothing
/// to check for a document without uploads, as every other kind is.
pub(super) async fn check_texts_clear(actor: &Actor<'_>, doc: Uuid, value: &serde_json::Value) -> ActionResult<()> {
    let uploads = db::latex::uploads(&actor.state.db, doc).await?;
    if uploads.is_empty() {
        return Ok(());
    }
    for file in value["files"].as_array().into_iter().flatten() {
        let path = clean_path(file["path"].as_str().unwrap_or_default());
        if let Some(upload) = uploads.iter().find(|upload| clashes(&path, &upload.path)) {
            return Err(invalid(format!(
                "`{path}` would clash with the uploaded file `{}`: give the text file another path",
                upload.path
            )));
        }
    }
    Ok(())
}

/// Moves (renames) a file.
pub async fn rename_file(actor: &Actor<'_>, board: Uuid, doc: Uuid, from: &str, to: &str) -> ActionResult<String> {
    let found = live_doc(actor, board, doc, Need::Write(Permission::Edit)).await?;
    let (from, to) = (clean_path(from), clean_path(to));
    check_path(&to).map_err(invalid)?;
    if found.files.iter().any(|file| {
        file.path != from && (file.path.starts_with(&format!("{to}/")) || to.starts_with(&format!("{}/", file.path)))
    }) {
        return Err(invalid(format!("`{to}` would be both a file and a folder")));
    }
    if let Some(other) =
        found.files.iter().find(|file| file.path != from && file.path.to_lowercase() == to.to_lowercase())
    {
        return Err(invalid(format!("there's a `{}` already", other.path)));
    }
    let moved = db::latex::rename(&actor.state.db, board, doc, &from, &to, actor.user).await?;
    changed(actor, moved)?;
    Ok(to)
}

/// Removes a file. Not the main file: make another the main file first.
pub async fn delete_file(actor: &Actor<'_>, board: Uuid, doc: Uuid, path: &str) -> ActionResult<()> {
    live_doc(actor, board, doc, Need::Write(Permission::Edit)).await?;
    let path = clean_path(path);
    let removed = db::latex::remove(&actor.state.db, board, doc, &path, actor.user).await?;
    changed(actor, removed)?.found(format!("there's no `{path}` in this document").into())
}

/// Makes `path`, one of its .tex files, the one that's compiled.
pub async fn set_main(actor: &Actor<'_>, board: Uuid, doc: Uuid, path: &str) -> ActionResult<()> {
    live_doc(actor, board, doc, Need::Write(Permission::Edit)).await?;
    let path = clean_path(path);
    if !path.ends_with(".tex") {
        return Err(invalid("the main file should be a .tex file".into()));
    }
    let set = db::latex::set_main(&actor.state.db, board, doc, &path, actor.user).await?;
    changed(actor, set)?.found(format!("there's no `{path}` in this document").into())
}

/// Compiles the document as it is now, with the space's library as
/// `references.bib` (unless it has a file of that name itself), keeps the
/// outcome as its last compile, and returns it.
pub async fn compile(actor: &Actor<'_>, board: Uuid, doc: Uuid) -> ActionResult<Build> {
    actor.require_verified()?;
    let found = live_doc(actor, board, doc, Need::Write(Permission::Edit)).await?;
    let state = actor.state;
    if !state.latex.set_up() {
        return Err(invalid("compiling isn't set up on this server (LATEX_URL)".into()));
    }
    if !db::rate_limits::allow(&state.db, "latex_compile", &actor.user.to_string(), COMPILES_PER_HOUR).await? {
        return Err(ActionError::TooMany("that's a lot of compiles for one hour; try again later".into()));
    }
    let stored = db::latex::all_contents(&state.db, board, doc).await?;
    let mut files: Vec<ProjectFile> =
        futures_util::future::try_join_all(stored.into_iter().map(|(path, stored)| async move {
            let contents = match read_object(actor, stored).await? {
                Contents::Text(text) => FileContents::Text(text),
                Contents::Bytes(bytes) => FileContents::Base64(STANDARD.encode(bytes)),
            };
            Ok::<_, ActionError>(ProjectFile { path, contents })
        }))
        .await?;
    if !files.iter().any(|file| file.path == LIBRARY_BIB) {
        let refs = db::latex::refs(&state.db, board, found.space_id).await?;
        if !refs.is_empty() {
            let bib = refs.iter().map(|it| it.entry.as_str()).collect::<Vec<_>>().join("\n\n");
            files.push(ProjectFile { path: LIBRARY_BIB.into(), contents: FileContents::Text(bib) });
        }
    }
    let request = CompileRequest { main: found.main_file.clone(), files, synctex: false, stop_on_first_error: false };
    let result = state.latex.compile(&request).await.map_err(|err| match err {
        LatexError::NotSetUp => invalid("compiling isn't set up on this server (LATEX_URL)".into()),
        // Said as it is, not as an "internal error": it's usually the
        // service still starting (its first start downloads the TeX files).
        LatexError::Failed(why) => {
            tracing::warn!(doc = %doc, "LaTeX service failed: {why}");
            invalid("the LaTeX service didn't answer; it may still be starting, so try again in a minute".into())
        }
    })?;
    let pdf = result.pdf.as_deref().and_then(|pdf| STANDARD.decode(pdf).ok());
    let kept = BuildResult {
        status: result.status,
        diagnostics: result.diagnostics,
        log: result.log,
        output: result.output,
        took_ms: result.took_ms,
    };
    let pdf_key = match pdf {
        Some(pdf) => {
            let key = keys::latex_pdf(board, doc);
            state.files.put(&key, "application/pdf", pdf).await?;
            Some(key)
        }
        None => None,
    };
    if let Err(err) = db::latex::save_build(&state.db, doc, pdf_key.as_deref(), &kept, actor.user).await {
        if let Some(key) = &pdf_key {
            state.files.discard(key).await;
        }
        return Err(err.into());
    }
    tracing::info!(doc = %doc, status = ?kept.status, ms = kept.took_ms, "compiled a LaTeX document");
    let build = db::latex::find(&state.db, board, doc).await?.and_then(|found| found.build);
    build.ok_or_else(|| ActionError::Internal(sqlx::Error::Protocol("the compile wasn't kept".into())))
}

/// The last compile's PDF. `NotFound` if there isn't one.
pub async fn pdf(actor: &Actor<'_>, board: Uuid, doc: Uuid) -> ActionResult<Vec<u8>> {
    actor.within(board, Holder::LatexDoc(doc), Need::Read).await?;
    let key = db::latex::pdf(&actor.state.db, doc)
        .await?
        .ok_or_else(|| ActionError::NotFound("it hasn't been compiled to a PDF yet".into()))?;
    object_bytes(actor, &key).await
}

/// Whether a compile came out with errors: what `CompileStatus` says, for
/// those who'd rather not match.
pub fn failed(status: CompileStatus) -> bool {
    !matches!(status, CompileStatus::Success)
}

/// A LaTeX space's library.
pub async fn refs(actor: &Actor<'_>, board: Uuid, space: Uuid) -> ActionResult<Vec<LatexRef>> {
    latex_space(actor, board, space, Need::Read).await?;
    Ok(db::latex::refs(&actor.state.db, board, space).await?)
}

/// What `query` finds to add to a space's library: the reference with
/// that DOI or arXiv id, or those a search finds.
pub async fn find_refs(actor: &Actor<'_>, board: Uuid, space: Uuid, query: &str) -> ActionResult<Vec<FoundRef>> {
    latex_space(actor, board, space, Need::Read).await?;
    let query = query.trim();
    if query.is_empty() {
        return Ok(Vec::new());
    }
    if query.chars().count() > 300 {
        return Err(invalid("that's too long to look up".into()));
    }
    if !db::rate_limits::allow(&actor.state.db, "latex_lookup", &actor.user.to_string(), LOOKUPS_PER_HOUR).await? {
        return Err(ActionError::TooMany("that's a lot of lookups for one hour; try again later".into()));
    }
    actor.state.citations.find(query).await.map_err(|err| match err {
        CitationError::NotFound => ActionError::NotFound("nothing found by that DOI or arXiv id".into()),
        CitationError::Failed(why) => {
            tracing::warn!("reference lookup failed: {why}");
            invalid("couldn't reach the reference services just now; try again in a moment".into())
        }
    })
}

/// Adds BibTeX (one entry or several, pasted or as a lookup found it) to a
/// space's library. A key the library has already gets a letter after it
/// (`smith2020a`), unless `replace`, when the new entry takes its place.
/// Returns what was added.
pub async fn add_refs(
    actor: &Actor<'_>,
    board: Uuid,
    space: Uuid,
    bibtex: &str,
    replace: bool,
) -> ActionResult<Vec<LatexRef>> {
    actor.require_verified()?;
    latex_space(actor, board, space, Need::Write(Permission::Edit)).await?;
    let found = citations::read_bibtex(bibtex).map_err(invalid)?;
    let db = &actor.state.db;
    if db::latex::ref_count(db, space).await? + found.len() as i64 > MAX_REFS as i64 {
        return Err(invalid(format!("a library can hold at most {MAX_REFS} references")));
    }
    let mut added = Vec::new();
    let mut taken: BTreeSet<String> = BTreeSet::new();
    for found in found {
        let mut key = found.key.clone();
        if !replace {
            let mut n = 0u8;
            while taken.contains(&key) || db::latex::has_key(db, space, &key).await? {
                n += 1;
                if n > 26 {
                    break;
                }
                key = format!("{}{}", found.key, (b'a' + n - 1) as char);
            }
        }
        let entry = if key == found.key { found.entry.clone() } else { rekey(&found.entry, &found.key, &key) };
        taken.insert(key.clone());
        let reference = LatexRef {
            id: Uuid::nil(),
            key,
            entry,
            title: found.title,
            authors: found.authors,
            year: found.year,
            doi: found.doi,
        };
        added.push(db::latex::put_ref(db, board, space, actor.user, &reference).await?);
    }
    Ok(added)
}

/// `entry` with its key `from` changed to `to`.
fn rekey(entry: &str, from: &str, to: &str) -> String {
    match entry.find('{') {
        Some(open) if entry[open + 1..].trim_start().starts_with(from) => {
            let at = open + 1 + (entry[open + 1..].len() - entry[open + 1..].trim_start().len());
            format!("{}{}{}", &entry[..at], to, &entry[at + from.len()..])
        }
        _ => entry.to_owned(),
    }
}

/// Takes a reference out of a space's library.
pub async fn remove_ref(actor: &Actor<'_>, board: Uuid, space: Uuid, reference: Uuid) -> ActionResult<()> {
    latex_space(actor, board, space, Need::Write(Permission::Edit)).await?;
    db::latex::remove_ref(&actor.state.db, board, space, reference)
        .await?
        .found("no such reference in this library".into())
}

/// Copies document `from`'s uploads into `to` (its new copy), each into an
/// object of its own: a shared one would go when either copy dropped it.
pub(super) async fn copy_uploads(actor: &Actor<'_>, board: Uuid, from: Uuid, to: Uuid) -> ActionResult<()> {
    for upload in db::latex::uploads(&actor.state.db, from).await? {
        let Some(bytes) = actor.state.files.get(&upload.key).await? else { continue };
        let key = keys::latex_file(board, to);
        actor.state.files.put(&key, "application/octet-stream", bytes).await?;
        let stored = Stored::Object { key: key.clone(), size: upload.size };
        let written = db::latex::write(&actor.state.db, board, to, &upload.path, &stored, actor.user).await;
        if !matches!(written, Ok(Changed::Done(_))) {
            actor.state.files.discard(&key).await;
        }
        changed(actor, written?)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_go_into_tex_safely() {
        assert_eq!(tex_text("R&D: 100% of #1_x"), r"R\&D: 100\% of \#1\_x");
        assert_eq!(tex_text(r"a\b^c"), "a b c");
    }

    #[test]
    fn paths_clash_but_for_case_or_as_folders() {
        assert!(clashes("Figures/Plot.png", "figures/plot.png"));
        assert!(clashes("figures", "figures/plot.png"));
        assert!(clashes("figures/plot.png/x.tex", "figures/plot.png"));
        assert!(!clashes("figures/plot.tex", "figures/plot.png"));
        assert!(!clashes("fig", "figures/plot.png"));
    }

    #[test]
    fn a_key_taken_gets_a_letter() {
        assert_eq!(
            rekey("@article{smith2020,\n  title = {X},\n}", "smith2020", "smith2020a"),
            "@article{smith2020a,\n  title = {X},\n}"
        );
        assert_eq!(rekey("@misc{ k , t={y}}", "k", "ka"), "@misc{ ka , t={y}}");
    }
}
