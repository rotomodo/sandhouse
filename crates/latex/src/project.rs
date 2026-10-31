//! Checking a compile request's files and writing them into the job's
//! folder. People name these files, so a path is only accepted if it plainly
//! stays inside the project: relative, no `..`, no hidden or empty parts,
//! a short list of characters (no parentheses either, which would confuse
//! reading the log, see `log`).

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use models::latex::{CompileRequest, FileContents, MAX_FILES, MAX_PATH, MAX_PROJECT_BYTES};
use tokio::io::AsyncWriteExt;

/// Folders deep, and characters in one part of a path.
const MAX_DEPTH: usize = 10;
const MAX_PART: usize = 100;

/// A request's files, checked and decoded.
#[derive(Debug)]
pub struct Project {
    pub main: String,
    pub files: Vec<(String, Vec<u8>)>,
}

impl Project {
    pub fn from_request(request: &CompileRequest) -> Result<Self, String> {
        if request.files.len() > MAX_FILES {
            return Err(format!("A document can have at most {MAX_FILES} files."));
        }
        let mut seen = HashSet::new();
        let mut folders = HashSet::new();
        let mut total = 0;
        let mut files = Vec::with_capacity(request.files.len());
        for file in &request.files {
            check_path(&file.path)?;
            if !seen.insert(file.path.as_str()) {
                return Err(format!("`{}` is in the document twice.", file.path));
            }
            let mut parts: Vec<&str> = file.path.split('/').collect();
            parts.pop();
            for end in 1..=parts.len() {
                folders.insert(parts[..end].join("/"));
            }
            let data = match &file.contents {
                FileContents::Text(text) => text.as_bytes().to_vec(),
                FileContents::Base64(data) => {
                    STANDARD.decode(data).map_err(|_| format!("`{}` isn't valid base64.", file.path))?
                }
            };
            total += data.len();
            if total > MAX_PROJECT_BYTES {
                return Err(format!(
                    "A document's files can add up to at most {} MB.",
                    MAX_PROJECT_BYTES / 1024 / 1024
                ));
            }
            files.push((file.path.clone(), data));
        }
        if let Some(clash) = files.iter().find(|(path, _)| folders.contains(path)) {
            return Err(format!("`{}` is both a file and a folder.", clash.0));
        }
        if !request.main.ends_with(".tex") {
            return Err(format!("The main file `{}` should be a .tex file.", request.main));
        }
        if !seen.contains(request.main.as_str()) {
            return Err(format!("The main file `{}` isn't among the document's files.", request.main));
        }
        Ok(Self { main: request.main.clone(), files })
    }

    /// Writes every file under `root` (a new, empty folder).
    pub async fn write(&self, root: &Path) -> std::io::Result<()> {
        for (path, data) in &self.files {
            let full = root.join(path);
            if let Some(parent) = full.parent() {
                tokio::fs::create_dir_all(parent).await?;
            }
            let mut file = tokio::fs::OpenOptions::new().write(true).create_new(true).open(&full).await?;
            file.write_all(data).await?;
            // tokio writes in the background; finish before the job starts.
            file.flush().await?;
        }
        Ok(())
    }

    pub fn paths(&self) -> HashSet<String> {
        self.files.iter().map(|(path, _)| path.clone()).collect()
    }

    /// The main file's name without `.tex`: what Tectonic names its PDF and
    /// log after.
    pub fn stem(&self) -> PathBuf {
        Path::new(&self.main).file_stem().map(PathBuf::from).unwrap_or_default()
    }
}

fn check_path(path: &str) -> Result<(), String> {
    let bad = |why: &str| Err(format!("`{path}` can't be a file name: {why}."));
    if path.is_empty() || path.len() > MAX_PATH {
        return bad(&format!("it should be 1 to {MAX_PATH} characters"));
    }
    let parts: Vec<&str> = path.split('/').collect();
    if parts.len() > MAX_DEPTH {
        return bad(&format!("at most {MAX_DEPTH} folders deep"));
    }
    for part in parts {
        if part.is_empty() {
            return bad("no empty parts, or `/` at the start or end");
        }
        if part.starts_with('.') {
            return bad("no parts starting with `.`");
        }
        if part.chars().count() > MAX_PART {
            return bad(&format!("each part at most {MAX_PART} characters"));
        }
        if !part.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '+' | ' ')) {
            return bad("only letters, digits, spaces and - _ . +");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use models::latex::ProjectFile;

    use super::*;

    fn text(path: &str) -> ProjectFile {
        ProjectFile { path: path.into(), contents: FileContents::Text("x".into()) }
    }

    fn request(main: &str, files: Vec<ProjectFile>) -> CompileRequest {
        CompileRequest { main: main.into(), files, ..Default::default() }
    }

    #[test]
    fn accepts_a_normal_project() {
        let project = Project::from_request(&request(
            "main.tex",
            vec![
                text("main.tex"),
                text("chapters/01 intro.tex"),
                text("refs.bib"),
                text("journal.cls"),
                ProjectFile {
                    path: "figures/plot-1.png".into(),
                    contents: FileContents::Base64("iVBORw0KGgo=".into()),
                },
            ],
        ))
        .unwrap();
        assert_eq!(project.files[4].1, b"\x89PNG\r\n\x1a\n");
        assert_eq!(project.stem(), PathBuf::from("main"));
        let dotted = Project::from_request(&request("paper.v2.tex", vec![text("paper.v2.tex")])).unwrap();
        assert_eq!(dotted.stem(), PathBuf::from("paper.v2"));
    }

    #[test]
    fn refuses_paths_that_leave_the_project() {
        for path in [
            "../etc/passwd",
            "/etc/passwd",
            "a/../../b.tex",
            "./main.tex",
            ".hidden.tex",
            "a//b.tex",
            "a/",
            "a\\b.tex",
            "a\0.tex",
            "main(1).tex",
            "~/x.tex",
            "",
        ] {
            assert!(check_path(path).is_err(), "{path:?} should be refused");
        }
        assert!(check_path("Kapitel/Einführung.tex").is_ok());
    }

    #[test]
    fn refuses_bad_projects() {
        assert!(Project::from_request(&request("main.tex", vec![text("other.tex")])).is_err());
        assert!(Project::from_request(&request("refs.bib", vec![text("refs.bib")])).is_err());
        assert!(Project::from_request(&request("main.tex", vec![text("main.tex"), text("main.tex")])).is_err());
        assert!(
            Project::from_request(&request("main.tex", vec![text("main.tex"), text("a"), text("a/b.tex")])).is_err()
        );
        let bad_base64 = ProjectFile { path: "f.png".into(), contents: FileContents::Base64("%%%".into()) };
        assert!(Project::from_request(&request("main.tex", vec![text("main.tex"), bad_base64])).is_err());
        let too_many = (0..=MAX_FILES).map(|i| text(&format!("f{i}.tex"))).collect();
        assert!(Project::from_request(&request("f0.tex", too_many)).is_err());
    }

    #[tokio::test]
    async fn writes_files_into_folders() {
        let dir = tempfile::tempdir().unwrap();
        let project = Project::from_request(&request("main.tex", vec![text("main.tex"), text("a/b/c.tex")])).unwrap();
        project.write(dir.path()).await.unwrap();
        assert_eq!(std::fs::read(dir.path().join("a/b/c.tex")).unwrap(), b"x");
    }
}
