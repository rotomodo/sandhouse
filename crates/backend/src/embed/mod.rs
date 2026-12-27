//! Text embeddings for discovery: EmbeddingGemma-300m (int8 ONNX export),
//! run in-process on the CPU. build/dev/fetch-model.sh puts the files in
//! `EMBED_MODEL_DIR`; without them the server runs without embeddings and
//! search falls back to keywords.
//!
//! The model turns a text into 768 numbers, so texts about similar things
//! land close together. Posts and people go through the same model (see
//! `text` for exactly what's embedded), so a person can be compared with a
//! post. The worker keeps the stored vectors up to date.

pub mod text;
pub mod worker;

/// How vectors are stored (halfvec), for code outside `backend` that makes
/// some, like the tests.
pub use pgvector::HalfVector;

use std::{
    env,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use anyhow::{Context, anyhow};
use ort::{
    session::{Session, builder::GraphOptimizationLevel},
    value::Tensor,
};
use tokenizers::{PaddingParams, PaddingStrategy, Tokenizer, TruncationParams};

/// Stored with every vector. Vectors are only comparable with others made
/// the same way, so this changes whenever anything that shapes them does:
/// the model, its precision, the prompts in `text`, `MAX_TOKENS`. A new id
/// makes the worker embed everything again beside the old rows.
pub const MODEL_ID: &str = "embeddinggemma-300m-q8/v1";

/// The model's output size, and the column's (`HALFVEC(768)`).
pub const DIMS: usize = 768;

/// Texts are cut to this many tokens. The model takes 2048, but the start
/// of a post says what it's about, and attention costs grow with the square
/// of the length.
const MAX_TOKENS: usize = 512;

/// Where the files are when `EMBED_MODEL_DIR` isn't set: where the fetch
/// script puts them on the host.
const DEFAULT_DIR: &str = "models/embeddinggemma-300m";
const ONNX_FILE: &str = "onnx/model_quantized.onnx";

pub struct Embedder {
    // `Session::run` takes `&mut`, so one inference at a time per copy of
    // the model: `EMBED_SESSIONS` copies (1 unless set), each a few hundred
    // MB, so that many embed at once. One is also what keeps embedding from
    // crowding out requests on an app that runs the jobs.
    sessions: Vec<Mutex<Session>>,
    /// Where the next call starts looking for a free copy.
    next: AtomicUsize,
    tokenizer: Tokenizer,
}

impl Embedder {
    /// The embedder, if the model files are there. Loading takes a few
    /// seconds and a few hundred MB, so it runs off the async threads.
    pub async fn from_env() -> Option<Arc<Embedder>> {
        let dir = PathBuf::from(env::var("EMBED_MODEL_DIR").unwrap_or_else(|_| DEFAULT_DIR.into()));
        if !dir.join(ONNX_FILE).exists() {
            tracing::warn!(dir = %dir.display(), "no embedding model; search uses keywords only (see build/dev/fetch-model.sh)");
            return None;
        }
        let loaded = tokio::task::spawn_blocking(move || Embedder::load(&dir)).await;
        match loaded {
            Ok(Ok(embedder)) => {
                tracing::info!(model = MODEL_ID, "embedding model loaded");
                Some(Arc::new(embedder))
            }
            Ok(Err(err)) => {
                tracing::error!("couldn't load the embedding model: {err:#}");
                None
            }
            Err(err) => {
                tracing::error!("embedding model loader panicked: {err}");
                None
            }
        }
    }

    pub fn load(dir: &Path) -> anyhow::Result<Embedder> {
        let mut tokenizer =
            Tokenizer::from_file(dir.join("tokenizer.json")).map_err(|err| anyhow!("tokenizer: {err}"))?;
        let pad_token = "<pad>";
        let pad_id = tokenizer.token_to_id(pad_token).context("tokenizer has no <pad> token")?;
        tokenizer
            .with_truncation(Some(TruncationParams { max_length: MAX_TOKENS, ..Default::default() }))
            .map_err(|err| anyhow!("tokenizer truncation: {err}"))?;
        tokenizer.with_padding(Some(PaddingParams {
            strategy: PaddingStrategy::BatchLongest,
            pad_id,
            pad_token: pad_token.into(),
            ..Default::default()
        }));

        // A couple of cores per copy: enough to embed a post in well under
        // a second, while leaving the rest for serving pages. Copies times
        // threads should stay within the machine's cores.
        let threads = env::var("EMBED_THREADS").ok().and_then(|n| n.parse().ok()).unwrap_or(2);
        let copies = env::var("EMBED_SESSIONS").ok().and_then(|n| n.parse().ok()).unwrap_or(1usize).max(1);
        let options = |err: ort::Error<_>| anyhow!("onnx session options: {err}");
        let mut sessions = Vec::with_capacity(copies);
        for _ in 0..copies {
            let session = Session::builder()
                .map_err(|err| anyhow!("onnx session: {err}"))?
                .with_optimization_level(GraphOptimizationLevel::Level3)
                .map_err(options)?
                .with_intra_threads(threads)
                .map_err(options)?
                .commit_from_file(dir.join(ONNX_FILE))
                .map_err(|err| anyhow!("loading {ONNX_FILE}: {err}"))?;
            sessions.push(Mutex::new(session));
        }

        Ok(Embedder { sessions, next: AtomicUsize::new(0), tokenizer })
    }

    /// How many texts it can embed at once: one per copy of the model.
    pub fn copies(&self) -> usize {
        self.sessions.len()
    }

    /// Embeds texts already wrapped in their prompts (see `text`), as unit
    /// vectors, in order.
    pub async fn embed(self: &Arc<Self>, texts: Vec<String>) -> anyhow::Result<Vec<HalfVector>> {
        let this = Arc::clone(self);
        let vectors = tokio::task::spawn_blocking(move || this.embed_now(&texts)).await??;
        Ok(vectors.iter().map(|v| HalfVector::from_f32_slice(v)).collect())
    }

    /// One text, e.g. a search query.
    pub async fn embed_one(self: &Arc<Self>, text: String) -> anyhow::Result<HalfVector> {
        self.embed(vec![text]).await?.pop().context("no vector for the text")
    }

    pub fn embed_now(&self, texts: &[String]) -> anyhow::Result<Vec<Vec<f32>>> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let encodings =
            self.tokenizer.encode_batch(texts.to_vec(), true).map_err(|err| anyhow!("tokenizing: {err}"))?;
        let batch = encodings.len();
        let len = encodings.first().map_or(0, |e| e.get_ids().len());
        let mut ids = Vec::with_capacity(batch * len);
        let mut mask = Vec::with_capacity(batch * len);
        for encoding in &encodings {
            ids.extend(encoding.get_ids().iter().map(|&id| i64::from(id)));
            mask.extend(encoding.get_attention_mask().iter().map(|&m| i64::from(m)));
        }

        let ids = Tensor::from_array(([batch, len], ids))?;
        let mask = Tensor::from_array(([batch, len], mask))?;
        // A free copy if there is one, else wait for the next in turn.
        let start = self.next.fetch_add(1, Ordering::Relaxed) % self.sessions.len();
        let free = (0..self.sessions.len())
            .map(|i| &self.sessions[(start + i) % self.sessions.len()])
            .find_map(|session| session.try_lock().ok());
        let mut session = match free {
            Some(session) => session,
            None => self.sessions[start].lock().map_err(|_| anyhow!("embedding session poisoned"))?,
        };
        let outputs = session.run(ort::inputs!["input_ids" => ids, "attention_mask" => mask])?;
        let (shape, data) = outputs["sentence_embedding"].try_extract_tensor::<f32>()?;
        anyhow::ensure!(
            shape.len() == 2 && shape[0] as usize == batch && shape[1] as usize == DIMS,
            "unexpected embedding shape {shape:?}"
        );
        Ok(data.as_chunks::<DIMS>().0.iter().map(|v| normalized(v)).collect())
    }
}

/// Scaled to length 1, so cosine distance is all that matters. The model's
/// output already is, give or take rounding; this makes sure.
fn normalized(v: &[f32]) -> Vec<f32> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm == 0.0 { v.to_vec() } else { v.iter().map(|x| x / norm).collect() }
}

/// What a search means, as a vector to rank by: `None` without the model,
/// or if embedding fails (logged), so the search goes on with words alone.
pub async fn search_vector(embedder: Option<&Arc<Embedder>>, text: &str) -> Option<HalfVector> {
    match embedder?.embed_one(text::query(text)).await {
        Ok(vector) => Some(vector),
        Err(err) => {
            tracing::warn!("couldn't embed a search, using words only: {err:#}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cosine(a: &[f32], b: &[f32]) -> f32 {
        a.iter().zip(b).map(|(x, y)| x * y).sum()
    }

    /// Needs the model (build/dev/fetch-model.sh); skipped without it.
    #[test]
    fn similar_texts_land_close() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(DEFAULT_DIR);
        if !dir.join(ONNX_FILE).exists() {
            eprintln!("skipping: no model in {}", dir.display());
            return;
        }
        let embedder = Embedder::load(&dir).unwrap();
        let texts = [
            text::query("someone to compose music for my video game"),
            text::document(
                "Composer wanted",
                "Looking for: Music, Sound design. Our pixel-art roguelike needs a soundtrack and sound effects.",
            ),
            text::document(
                "Cycling the Andes",
                "Looking for: Travel buddy. Riding from Quito to Santiago next spring, about four months on the road.",
            ),
        ];
        let vectors = embedder.embed_now(&texts).unwrap();
        assert_eq!(vectors.len(), 3);
        assert!(vectors.iter().all(|v| v.len() == DIMS));
        let (game, trip) = (cosine(&vectors[0], &vectors[1]), cosine(&vectors[0], &vectors[2]));
        assert!(game > trip + 0.1, "game {game} vs trip {trip}");

        // Batching (and its padding) mustn't change a text's vector.
        let alone = embedder.embed_now(&texts[1..2]).unwrap();
        assert!(cosine(&alone[0], &vectors[1]) > 0.999);
    }
}
