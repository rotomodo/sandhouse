//! References for LaTeX spaces' libraries (`models::latex::LatexRef`):
//! looking one up by DOI (Crossref) or arXiv id (arXiv's API), searching
//! for them by title or words (OpenAlex), and reading BibTeX people paste.
//! Each comes out as one BibTeX entry, with its key, title, authors, year
//! and DOI read back out of it (`read_bibtex`), so a looked-up reference
//! and a pasted one are stored the same way.
//!
//! These go out to public scholarly APIs, with what someone typed in the
//! "add a reference" box and nothing else.

use std::time::Duration;

use biblatex::{Bibliography, ChunksExt};
use models::latex::{FoundRef, MAX_ENTRY, MAX_KEY};
use openidconnect::reqwest;
use serde_json::Value;

/// How many search results to offer.
const SEARCH_RESULTS: usize = 8;

#[derive(Clone)]
pub struct CitationClient {
    http: reqwest::Client,
}

#[derive(Debug)]
pub enum CitationError {
    /// Nothing by that DOI or arXiv id.
    NotFound,
    /// The service didn't answer, or answered something else.
    Failed(String),
}

impl CitationClient {
    pub fn new() -> reqwest::Result<Self> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(15))
            // Crossref and OpenAlex ask to be told who's asking.
            .user_agent("SandHouse/1 (https://sandhouse.app; mailto:hello@sandhouse.app)")
            .build()?;
        Ok(Self { http })
    }

    /// What `query` finds: the reference with that DOI or arXiv id (a bare
    /// one, or in an address), or else up to `SEARCH_RESULTS` whose title
    /// or text match it.
    pub async fn find(&self, query: &str) -> Result<Vec<FoundRef>, CitationError> {
        let query = query.trim();
        if let Some(doi) = doi_in(query) {
            return Ok(vec![self.by_doi(&doi).await?]);
        }
        if let Some(id) = arxiv_in(query) {
            return Ok(vec![self.by_arxiv(&id).await?]);
        }
        self.search(query).await
    }

    async fn get_json(&self, url: &str) -> Result<Value, CitationError> {
        let response = self.http.get(url).send().await.map_err(|err| CitationError::Failed(err.to_string()))?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Err(CitationError::NotFound);
        }
        if !response.status().is_success() {
            return Err(CitationError::Failed(format!("status {}", response.status())));
        }
        response.json().await.map_err(|err| CitationError::Failed(err.to_string()))
    }

    async fn by_doi(&self, doi: &str) -> Result<FoundRef, CitationError> {
        let url = format!("https://api.crossref.org/works/{}", url_escape(doi));
        let json = self.get_json(&url).await?;
        crossref(&json["message"]).ok_or(CitationError::NotFound)
    }

    async fn by_arxiv(&self, id: &str) -> Result<FoundRef, CitationError> {
        let url = format!("https://export.arxiv.org/api/query?id_list={}", url_escape(id));
        let response = self.http.get(&url).send().await.map_err(|err| CitationError::Failed(err.to_string()))?;
        if !response.status().is_success() {
            return Err(CitationError::Failed(format!("status {}", response.status())));
        }
        let xml = response.text().await.map_err(|err| CitationError::Failed(err.to_string()))?;
        arxiv(&xml, id).ok_or(CitationError::NotFound)
    }

    async fn search(&self, words: &str) -> Result<Vec<FoundRef>, CitationError> {
        if words.chars().count() < 3 {
            return Ok(Vec::new());
        }
        let url = format!("https://api.openalex.org/works?search={}&per-page={SEARCH_RESULTS}", url_escape(words));
        let json = self.get_json(&url).await?;
        Ok(json["results"].as_array().map(|works| works.iter().filter_map(openalex).collect()).unwrap_or_default())
    }
}

/// A DOI in `text`: `10.` then a registrant and a suffix, bare or in a
/// `doi.org` address or `doi:`-prefixed.
pub fn doi_in(text: &str) -> Option<String> {
    let start = text.find("10.")?;
    let doi = &text[start..];
    let doi = doi.split(|c: char| c.is_whitespace()).next()?.trim_end_matches(['.', ',', ';']);
    let (prefix, suffix) = doi.split_once('/')?;
    let registrant = prefix.strip_prefix("10.")?;
    (registrant.len() >= 4 && registrant.chars().all(|c| c.is_ascii_digit() || c == '.') && !suffix.is_empty())
        .then(|| doi.to_owned())
}

/// An arXiv id in `text`: new style (`2301.01234`, with a version or not)
/// or old (`hep-th/9901001`), bare, `arXiv:`-prefixed or in an address.
pub fn arxiv_in(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let rest = match lower.find("arxiv.org/abs/").or_else(|| lower.find("arxiv.org/pdf/")) {
        Some(at) => &text[at + "arxiv.org/abs/".len()..],
        None => {
            text.trim().strip_prefix("arXiv:").or_else(|| text.trim().strip_prefix("arxiv:")).unwrap_or(text.trim())
        }
    };
    let id = rest.trim().trim_end_matches(".pdf").trim_end_matches('/');
    let new_style = {
        let (head, tail) = id.split_once('.').unwrap_or(("", ""));
        let tail = tail.split('v').next().unwrap_or("");
        head.len() == 4
            && head.chars().all(|c| c.is_ascii_digit())
            && (4..=5).contains(&tail.len())
            && tail.chars().all(|c| c.is_ascii_digit())
    };
    let old_style = id.split_once('/').is_some_and(|(archive, number)| {
        archive.chars().all(|c| c.is_ascii_lowercase() || c == '-' || c == '.')
            && !archive.is_empty()
            && number.len() >= 7
            && number.chars().take(7).all(|c| c.is_ascii_digit())
    });
    (new_style || old_style).then(|| id.to_owned())
}

/// `text` for a URL's query or path.
fn url_escape(text: &str) -> String {
    url::form_urlencoded::byte_serialize(text.as_bytes()).collect()
}

/// A Crossref work as a reference.
fn crossref(work: &Value) -> Option<FoundRef> {
    let title = work["title"][0].as_str()?.to_owned();
    let authors: Vec<String> = work["author"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|author| {
                    match (author["family"].as_str(), author["given"].as_str(), author["name"].as_str()) {
                        (Some(family), Some(given), _) => Some(format!("{family}, {given}")),
                        (Some(family), None, _) => Some(family.to_owned()),
                        (None, _, Some(name)) => Some(format!("{{{name}}}")),
                        _ => None,
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let year = ["published-print", "published-online", "issued", "created"]
        .iter()
        .find_map(|field| work[field]["date-parts"][0][0].as_i64())
        .map(|year| year.to_string())
        .unwrap_or_default();
    let doi = work["DOI"].as_str().map(str::to_owned);
    let container = work["container-title"][0].as_str();
    let kind = match work["type"].as_str() {
        Some("journal-article") => "article",
        Some("proceedings-article") => "inproceedings",
        Some("book") | Some("monograph") | Some("edited-book") => "book",
        Some("book-chapter") | Some("book-section") => "incollection",
        Some("posted-content") => "misc",
        Some("dissertation") => "phdthesis",
        Some("report") => "techreport",
        _ => "misc",
    };
    let container_field = match kind {
        "article" => "journal",
        "inproceedings" | "incollection" => "booktitle",
        _ => "howpublished",
    };
    let mut fields = vec![("title", title.clone()), ("author", authors.join(" and ")), ("year", year.clone())];
    if let Some(container) = container {
        fields.push((container_field, container.to_owned()));
    }
    for (field, key) in [("volume", "volume"), ("number", "issue"), ("pages", "page"), ("publisher", "publisher")] {
        if let Some(value) = work[key].as_str() {
            fields.push((field, value.replace('-', "--")));
        }
    }
    if let Some(doi) = &doi {
        fields.push(("doi", doi.clone()));
    }
    Some(made(kind, &title, &authors, &year, doi, fields, "Crossref"))
}

/// An OpenAlex work as a reference.
fn openalex(work: &Value) -> Option<FoundRef> {
    let title = work["display_name"].as_str().or_else(|| work["title"].as_str())?.to_owned();
    let authors: Vec<String> = work["authorships"]
        .as_array()
        .map(|list| list.iter().filter_map(|it| it["author"]["display_name"].as_str()).map(family_first).collect())
        .unwrap_or_default();
    let year = work["publication_year"].as_i64().map(|year| year.to_string()).unwrap_or_default();
    let doi = work["doi"].as_str().map(|doi| doi.trim_start_matches("https://doi.org/").to_owned());
    let venue = work["primary_location"]["source"]["display_name"].as_str();
    let kind = match work["type"].as_str() {
        Some("article") if venue.is_some() => "article",
        Some("book") => "book",
        Some("book-chapter") => "incollection",
        Some("dissertation") => "phdthesis",
        _ => "misc",
    };
    let mut fields = vec![("title", title.clone()), ("author", authors.join(" and ")), ("year", year.clone())];
    if let Some(venue) = venue {
        fields.push((if kind == "article" { "journal" } else { "howpublished" }, venue.to_owned()));
    }
    let biblio = &work["biblio"];
    if let Some(volume) = biblio["volume"].as_str() {
        fields.push(("volume", volume.to_owned()));
    }
    if let Some(issue) = biblio["issue"].as_str() {
        fields.push(("number", issue.to_owned()));
    }
    if let (Some(first), last) = (biblio["first_page"].as_str(), biblio["last_page"].as_str()) {
        fields.push((
            "pages",
            match last {
                Some(last) if last != first => format!("{first}--{last}"),
                _ => first.to_owned(),
            },
        ));
    }
    if let Some(doi) = &doi {
        fields.push(("doi", doi.clone()));
    }
    Some(made(kind, &title, &authors, &year, doi, fields, "OpenAlex"))
}

/// "Ada Lovelace" as "Lovelace, Ada".
fn family_first(name: &str) -> String {
    match name.trim().rsplit_once(' ') {
        Some((given, family)) => format!("{family}, {given}"),
        None => name.trim().to_owned(),
    }
}

/// An arXiv API answer (Atom) for `id` as a reference.
fn arxiv(xml: &str, id: &str) -> Option<FoundRef> {
    let entry = between(xml, "<entry>", "</entry>")?;
    let title = squash(&unescape_xml(between(entry, "<title>", "</title>")?));
    if title.is_empty() || title.eq_ignore_ascii_case("error") {
        return None;
    }
    let mut authors = Vec::new();
    let mut rest = entry;
    while let Some(at) = rest.find("<author>") {
        rest = &rest[at + "<author>".len()..];
        if let Some(name) = between(rest, "<name>", "</name>") {
            authors.push(family_first(&unescape_xml(name)));
        }
    }
    let year: String =
        between(entry, "<published>", "</published>").map(|date| date.chars().take(4).collect()).unwrap_or_default();
    let doi = between(entry, "<arxiv:doi", "</arxiv:doi>")
        .and_then(|tail| tail.split_once('>').map(|(_, doi)| doi.trim().to_owned()));
    let bare = id.split('v').next().unwrap_or(id);
    let mut fields = vec![
        ("title", title.clone()),
        ("author", authors.join(" and ")),
        ("year", year.clone()),
        ("eprint", bare.to_owned()),
        ("archiveprefix", "arXiv".to_owned()),
        ("howpublished", format!("arXiv:{bare}")),
    ];
    if let Some(doi) = &doi {
        fields.push(("doi", doi.clone()));
    }
    Some(made("misc", &title, &authors, &year, doi, fields, "arXiv"))
}

fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let start = text.find(open)? + open.len();
    let end = text[start..].find(close)? + start;
    Some(&text[start..end])
}

fn unescape_xml(text: &str) -> String {
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// Runs of whitespace as one space.
fn squash(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A found reference, its entry written from `fields` under a key made
/// from it.
fn made(
    kind: &str,
    title: &str,
    authors: &[String],
    year: &str,
    doi: Option<String>,
    fields: Vec<(&str, String)>,
    source: &str,
) -> FoundRef {
    let key = make_key(authors.first().map(String::as_str), year, title);
    let entry = write_bibtex(kind, &key, &fields);
    FoundRef {
        key,
        entry,
        title: title.to_owned(),
        authors: authors.join(" and "),
        year: year.to_owned(),
        doi,
        source: source.into(),
    }
}

/// A citation key: the first author's family name, the year and the
/// title's first longer word, lowercase ASCII (`lovelace1843notes`).
pub fn make_key(first_author: Option<&str>, year: &str, title: &str) -> String {
    let ascii = |text: &str| -> String {
        text.chars()
            .filter_map(|c| match c {
                'à'..='å' | 'À'..='Å' => Some('a'),
                'è'..='ë' | 'È'..='Ë' => Some('e'),
                'ì'..='ï' | 'Ì'..='Ï' => Some('i'),
                'ò'..='ö' | 'ø' | 'Ò'..='Ö' | 'Ø' => Some('o'),
                'ù'..='ü' | 'Ù'..='Ü' => Some('u'),
                'ç' | 'Ç' => Some('c'),
                'ñ' | 'Ñ' => Some('n'),
                'ß' => Some('s'),
                c if c.is_ascii_alphanumeric() => Some(c.to_ascii_lowercase()),
                _ => None,
            })
            .collect()
    };
    let family = first_author.map(|author| author.split(',').next().unwrap_or(author)).unwrap_or("");
    let family = ascii(family.rsplit(' ').next().unwrap_or(family));
    let word = title
        .split(|c: char| !c.is_alphanumeric())
        .find(|word| {
            word.chars().count() > 3
                && !matches!(
                    word.to_lowercase().as_str(),
                    "with" | "from" | "into" | "about" | "their" | "this" | "that"
                )
        })
        .map(ascii)
        .unwrap_or_default();
    let key = format!("{}{}{}", if family.is_empty() { "ref" } else { &family }, year, word);
    key.chars().take(MAX_KEY).collect()
}

/// A BibTeX entry: `@kind{key,` and a field a line, the values in braces
/// with TeX's special characters escaped (but in `doi` and `url`).
pub fn write_bibtex(kind: &str, key: &str, fields: &[(&str, String)]) -> String {
    let mut out = format!("@{kind}{{{key},\n");
    for (name, value) in fields {
        if value.trim().is_empty() {
            continue;
        }
        let value = if matches!(*name, "doi" | "url" | "eprint") { value.clone() } else { escape_tex(value) };
        out.push_str(&format!("  {name} = {{{value}}},\n"));
    }
    out.push('}');
    out
}

/// `&`, `%`, `#` and `_` escaped, and braces left balanced (unbalanced ones
/// dropped), so a value can't break out of its field.
fn escape_tex(value: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    for c in value.chars() {
        match c {
            '&' | '%' | '#' | '_' => {
                out.push('\\');
                out.push(c);
            }
            '{' => {
                depth += 1;
                out.push(c);
            }
            '}' if depth > 0 => {
                depth -= 1;
                out.push(c);
            }
            '}' => {}
            '\n' | '\r' => out.push(' '),
            c => out.push(c),
        }
    }
    out.extend(std::iter::repeat_n('}', depth));
    out
}

/// The entries in `text` (pasted BibTeX, or one this module wrote): each
/// as BibTeX again, with its key, title, authors, year and DOI read out.
/// Entries too big to keep are left out; an error if it isn't BibTeX.
pub fn read_bibtex(text: &str) -> Result<Vec<FoundRef>, String> {
    let bibliography = Bibliography::parse(text).map_err(|err| format!("that isn't BibTeX: {err}"))?;
    let mut out = Vec::new();
    for entry in bibliography.iter() {
        let field = |name: &str| entry.get(name).map(|chunks| squash(&chunks.format_verbatim())).unwrap_or_default();
        let year = match field("year") {
            year if !year.is_empty() => year,
            _ => field("date").chars().take(4).collect(),
        };
        let written = entry.to_bibtex_string().unwrap_or_else(|_| entry.to_biblatex_string());
        if written.len() > MAX_ENTRY || entry.key.is_empty() || entry.key.chars().count() > MAX_KEY {
            continue;
        }
        let doi = Some(field("doi")).filter(|doi| !doi.is_empty());
        out.push(FoundRef {
            key: entry.key.clone(),
            entry: written,
            title: field("title"),
            authors: field("author"),
            year,
            doi,
            source: "BibTeX".into(),
        });
    }
    if out.is_empty() {
        return Err("there's no BibTeX entry in that".into());
    }
    Ok(out)
}

/// The citation keys in a .bib file's text, for `\cite{` to offer.
pub fn keys_in(bib: &str) -> Vec<String> {
    Bibliography::parse(bib).map(|bibliography| bibliography.keys().map(str::to_owned).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dois_and_arxiv_ids_are_found_in_what_people_paste() {
        assert_eq!(doi_in("https://doi.org/10.1145/3290605.3300233").as_deref(), Some("10.1145/3290605.3300233"));
        assert_eq!(doi_in("doi:10.1038/nature14539.").as_deref(), Some("10.1038/nature14539"));
        assert_eq!(doi_in("attention is all you need"), None);
        assert_eq!(arxiv_in("https://arxiv.org/abs/1706.03762v7").as_deref(), Some("1706.03762v7"));
        assert_eq!(arxiv_in("arXiv:2301.01234").as_deref(), Some("2301.01234"));
        assert_eq!(arxiv_in("hep-th/9901001").as_deref(), Some("hep-th/9901001"));
        assert_eq!(arxiv_in("deep learning"), None);
    }

    #[test]
    fn keys_come_from_author_year_and_title() {
        assert_eq!(make_key(Some("Vaswani, Ashish"), "2017", "Attention Is All You Need"), "vaswani2017attention");
        assert_eq!(make_key(Some("Gödel, Kurt"), "1931", "Über formal unentscheidbare Sätze"), "godel1931uber");
        assert_eq!(make_key(None, "", "On"), "ref");
    }

    #[test]
    fn written_entries_escape_and_read_back() {
        let entry = write_bibtex(
            "article",
            "smith2020fish",
            &[
                ("title", "Fish & chips_{2}".into()),
                ("author", "Smith, Jo and Lee, Al".into()),
                ("year", "2020".into()),
                ("doi", "10.1/a_b".into()),
            ],
        );
        assert!(entry.contains(r"Fish \& chips\_{2}"));
        assert!(entry.contains("doi = {10.1/a_b}"));
        let read = read_bibtex(&entry).unwrap();
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].key, "smith2020fish");
        assert_eq!(read[0].year, "2020");
        assert_eq!(read[0].authors, "Smith, Jo and Lee, Al");
        assert_eq!(read[0].doi.as_deref(), Some("10.1/a_b"));
        // A stray closing brace can't end the field.
        assert_eq!(escape_tex("a}b{c"), "ab{c}");
    }

    #[test]
    fn pasted_bibtex_comes_in_entry_by_entry() {
        let pasted = "@book{knuth1984, title={The {\\TeX}book}, author={Knuth, Donald E.}, year={1984}}\n\
                      @misc{x, title={Y}, date={2021-03-04}}";
        let read = read_bibtex(pasted).unwrap();
        assert_eq!(read.iter().map(|it| it.key.as_str()).collect::<Vec<_>>(), ["knuth1984", "x"]);
        assert_eq!(read[1].year, "2021");
        assert_eq!(keys_in(pasted), ["knuth1984", "x"]);
        assert!(read_bibtex("not bibtex at all").is_err());
    }

    #[test]
    fn crossref_and_arxiv_answers_become_entries() {
        let work = serde_json::json!({
            "title": ["Deep learning"], "type": "journal-article", "DOI": "10.1038/nature14539",
            "author": [{"family": "LeCun", "given": "Yann"}, {"family": "Bengio", "given": "Yoshua"}],
            "issued": {"date-parts": [[2015, 5]]}, "container-title": ["Nature"], "volume": "521", "page": "436-444"
        });
        let found = crossref(&work).unwrap();
        assert_eq!(found.key, "lecun2015deep");
        assert!(found.entry.starts_with("@article{lecun2015deep,"));
        assert!(found.entry.contains("pages = {436--444}"));
        let xml = "<feed><entry><id>http://arxiv.org/abs/1706.03762v7</id><published>2017-06-12T17:57:34Z</published>\
                   <title>Attention Is All\n  You Need</title><author><name>Ashish Vaswani</name></author></entry></feed>";
        let found = arxiv(xml, "1706.03762v7").unwrap();
        assert_eq!(found.title, "Attention Is All You Need");
        assert_eq!(found.key, "vaswani2017attention");
        assert!(found.entry.contains("eprint = {1706.03762}"));
    }
}
