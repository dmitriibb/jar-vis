//! Local text embeddings for memory search. The model runs in-process through
//! ONNX; it is downloaded once into the cache folder and nothing else leaves
//! the computer.
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

use anyhow::{anyhow, Context, Result};
use fastembed::{EmbeddingModel, TextEmbedding, TextInitOptions};

/// Stored with every embedding, so a model change re-embeds instead of mixing.
pub const MODEL_NAME: &str = "bge-small-en-v1.5-q";

/// bge models expect this prefix on queries, not on stored passages.
const QUERY_PREFIX: &str = "Represent this sentence for searching relevant passages: ";

#[derive(Clone)]
pub struct Embedder {
    model: Arc<Mutex<TextEmbedding>>,
}

impl Embedder {
    /// Blocking: may download the model on first use.
    pub fn load(cache: PathBuf) -> Result<Self> {
        std::fs::create_dir_all(&cache).with_context(|| format!("cannot create {}", cache.display()))?;
        let options = TextInitOptions::new(EmbeddingModel::BGESmallENV15Q)
            .with_cache_dir(cache)
            .with_show_download_progress(false);
        let model = TextEmbedding::try_new(options).map_err(|e| anyhow!("cannot load the embedding model: {e}"))?;
        Ok(Self { model: Arc::new(Mutex::new(model)) })
    }

    /// Embed passages to store.
    pub async fn passages(&self, texts: Vec<String>) -> Result<Vec<Vec<f32>>> {
        self.run(texts).await
    }

    pub async fn query(&self, text: &str) -> Result<Vec<f32>> {
        let mut out = self.run(vec![format!("{QUERY_PREFIX}{text}")]).await?;
        out.pop().context("the embedding model returned nothing")
    }

    async fn run(&self, texts: Vec<String>) -> Result<Vec<Vec<f32>>> {
        let model = self.model.clone();
        tokio::task::spawn_blocking(move || {
            let mut model = model.lock().map_err(|_| anyhow!("embedding model lock poisoned"))?;
            model.embed(texts, None).map_err(|e| anyhow!("embedding failed: {e}"))
        })
        .await?
    }
}

/// pgvector's text form, bound as `$n::vector`.
pub fn literal(v: &[f32]) -> String {
    let parts: Vec<String> = v.iter().map(|x| x.to_string()).collect();
    format!("[{}]", parts.join(","))
}

#[cfg(test)]
mod tests {
    #[test]
    fn vector_literal() {
        assert_eq!(super::literal(&[1.0, -0.5]), "[1,-0.5]");
    }
}
