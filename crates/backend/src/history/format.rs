//! How a snapshot is kept in the file store: a manifest and the packs it
//! reads.
//!
//! - A **pack** is rows (each `to_jsonb(row)` as text) one after another,
//!   compressed with zstd: the rows one snapshot added.
//! - A **manifest** (JSON, zstd) lists every row of the snapshot, table by
//!   table: its key, the hash of its text, and where its text is (which
//!   pack, where in it). A row that hasn't changed since the snapshot a new
//!   one builds on keeps pointing where it was, so a snapshot only writes
//!   what changed.
//!
//! Rows are kept as Postgres writes them, column names and all, so a
//! snapshot outlives schema changes: see `restore` for how an old one is
//! read into today's tables.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

/// This layout's version, in every manifest. A new one needs reading the
/// old ones still.
pub const FORMAT: u32 = 1;

/// The most a pack or manifest may unpack to, so a broken one can't ask
/// for all the memory there is.
const MAX_UNPACKED: usize = 512 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    pub board: Uuid,
    pub taken_at: DateTime<Utc>,
    /// The latest migration when it was taken (`schema_version`).
    pub schema_version: i64,
    /// The keys of the packs its rows are in; `Entry::pack` indexes this.
    pub packs: Vec<String>,
    /// Each table's rows, by table name.
    pub tables: BTreeMap<String, Vec<Entry>>,
    /// The uploaded files its rows point at (LaTeX files' objects).
    pub objects: Vec<String>,
}

/// One row: its key (the primary key's columns as a JSON array), the hash
/// of its text, and where its text is: pack, offset, length.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry(pub String, pub String, pub u32, pub u64, pub u32);

impl Entry {
    pub fn key(&self) -> &str {
        &self.0
    }

    pub fn hash(&self) -> &str {
        &self.1
    }
}

/// A row as read: its key and its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub key: String,
    pub json: String,
}

/// A board's space rows, table by table: what a snapshot holds.
pub type Rows = BTreeMap<String, Vec<Row>>;

/// A row's hash: the first half of its text's SHA-256, in hex. Only for
/// telling rows apart, never for trust.
pub fn hash(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    digest[..16].iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn compress(bytes: &[u8]) -> std::io::Result<Vec<u8>> {
    zstd::bulk::compress(bytes, 3)
}

pub fn decompress(bytes: &[u8]) -> std::io::Result<Vec<u8>> {
    use std::io::Read;

    let mut out = Vec::new();
    zstd::stream::read::Decoder::new(bytes)?.take(MAX_UNPACKED as u64 + 1).read_to_end(&mut out)?;
    if out.len() > MAX_UNPACKED {
        return Err(std::io::Error::other("unpacks to more than it may"));
    }
    Ok(out)
}

pub fn encode_manifest(manifest: &Manifest) -> std::io::Result<Vec<u8>> {
    compress(&serde_json::to_vec(manifest)?)
}

pub fn decode_manifest(bytes: &[u8]) -> std::io::Result<Manifest> {
    let manifest: Manifest = serde_json::from_slice(&decompress(bytes)?)?;
    if manifest.format > FORMAT {
        return Err(std::io::Error::other(format!("made by a newer server (format {})", manifest.format)));
    }
    Ok(manifest)
}

/// Rows not yet in any pack, gathered into one.
#[derive(Default)]
pub struct PackWriter {
    bytes: Vec<u8>,
}

impl PackWriter {
    /// Adds `text`; returns where it is.
    pub fn add(&mut self, text: &str) -> (u64, u32) {
        let offset = self.bytes.len() as u64;
        self.bytes.extend_from_slice(text.as_bytes());
        (offset, text.len() as u32)
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    pub fn finish(self) -> std::io::Result<Vec<u8>> {
        compress(&self.bytes)
    }
}

/// The text of `entry` in its pack, unpacked; an error if it isn't there
/// or isn't what its hash says.
pub fn read_row<'a>(pack: &'a [u8], entry: &Entry) -> std::io::Result<&'a str> {
    let start = entry.3 as usize;
    let end = start + entry.4 as usize;
    let text = pack
        .get(start..end)
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .ok_or_else(|| std::io::Error::other(format!("row {} isn't in its pack", entry.key())))?;
    if hash(text) != entry.hash() {
        return Err(std::io::Error::other(format!("row {} doesn't match its hash", entry.key())));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_come_back_out_of_their_pack() {
        let mut pack = PackWriter::default();
        let one = r#"{"id": 1, "title": "One"}"#;
        let two = r#"{"id": 2, "title": "Twö"}"#;
        let (a, a_len) = pack.add(one);
        let (b, b_len) = pack.add(two);
        let packed = decompress(&pack.finish().unwrap()).unwrap();
        let entry = |key: &str, text: &str, offset, len| Entry(key.into(), hash(text), 0, offset, len);
        assert_eq!(read_row(&packed, &entry("[1]", one, a, a_len)).unwrap(), one);
        assert_eq!(read_row(&packed, &entry("[2]", two, b, b_len)).unwrap(), two);
        // Wrong place, or not what was hashed: refused.
        assert!(read_row(&packed, &entry("[2]", two, a, a_len)).is_err());
        assert!(read_row(&packed, &entry("[3]", one, 1000, 4)).is_err());
    }

    #[test]
    fn manifests_round_trip_and_newer_ones_are_refused() {
        let mut manifest = Manifest {
            format: FORMAT,
            board: Uuid::nil(),
            taken_at: Utc::now(),
            schema_version: 1,
            packs: vec!["p".into()],
            tables: BTreeMap::from([("spaces".into(), vec![Entry("[1]".into(), hash("x"), 0, 0, 1)])]),
            objects: vec![],
        };
        assert_eq!(decode_manifest(&encode_manifest(&manifest).unwrap()).unwrap(), manifest);
        manifest.format = FORMAT + 1;
        assert!(decode_manifest(&encode_manifest(&manifest).unwrap()).is_err());
    }

    #[test]
    fn hashes_are_short_and_tell_rows_apart() {
        assert_eq!(hash("a").len(), 32);
        assert_ne!(hash("a"), hash("b"));
        assert_eq!(hash("a"), hash("a"));
    }
}
