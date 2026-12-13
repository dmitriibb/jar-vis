//! Explicit personal memory; corrections replace active text, forgetting deletes it.
//! Search combines keyword rank and local-embedding similarity (reciprocal rank
//! fusion); without an embedding model it falls back to keywords alone.
use crate::{embed, store::Store};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

/// Columns of a fact as returned to callers. The vector columns stay inside.
const FACT_COLUMNS: &str =
    "id, key, text, source_reference, updated_at, tags, created_at::text AS created_at";

#[derive(Debug, Deserialize, Serialize, FromRow)]
pub struct Fact {
    pub id: Uuid,
    pub key: String,
    pub text: String,
    pub source_reference: String,
    pub updated_at: String,
    pub tags: Vec<String>,
    pub created_at: String,
}

#[derive(Debug, Serialize, FromRow)]
pub struct MemoryHit {
    pub key: String,
    pub text: String,
    pub tags: Vec<String>,
    pub source_reference: String,
    pub updated_at: String,
    /// Days since the fact was last written.
    pub age_days: i32,
    /// Higher is better; only meaningful within one result list.
    pub score: f64,
    /// "keyword", "meaning" or "both".
    pub matched_by: String,
}

pub fn validate(key: &str, text: &str, source: &str) -> Result<()> {
    for (name, value, max) in [
        ("key", key, 200),
        ("text", text, 4000),
        ("source_reference", source, 500),
    ] {
        ensure!(
            !value.trim().is_empty() && value.len() <= max && !value.contains('\0'),
            "{name} must contain 1–{max} bytes"
        );
    }
    Ok(())
}

fn check_query(query: &str, limit: i64) -> Result<&str> {
    let query = query.trim();
    ensure!(
        !query.is_empty() && query.len() <= 500,
        "query must contain 1–500 bytes"
    );
    ensure!((1..=20).contains(&limit), "limit must be between 1 and 20");
    Ok(query)
}

pub fn validate_tags(tags: &[String]) -> Result<Vec<String>> {
    ensure!(tags.len() <= 10, "at most 10 tags");
    let mut out = Vec::new();
    for tag in tags {
        let tag = tag.trim().to_lowercase();
        ensure!(
            !tag.is_empty() && tag.len() <= 50 && !tag.contains('\0'),
            "tags must contain 1–50 bytes"
        );
        if !out.contains(&tag) {
            out.push(tag);
        }
    }
    Ok(out)
}

/// A stable key from the first words, for a fact saved without one:
/// "Team Atlas owns billing-service" -> "team-atlas-owns-billing-service".
pub fn key_from_text(text: &str) -> String {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(6)
        .map(str::to_lowercase)
        .collect();
    let key = words.join("-");
    let key: String = key.chars().take(60).collect();
    if key.is_empty() {
        format!("note-{}", &Uuid::new_v4().simple().to_string()[..8])
    } else {
        key
    }
}

impl Store {
    pub async fn remember(&self, key: &str, text: &str, source: &str) -> Result<Fact> {
        self.remember_tagged(key, text, &[], source).await
    }

    /// Save or correct a fact under `key`. Tags replace the old ones.
    pub async fn remember_tagged(
        &self,
        key: &str,
        text: &str,
        tags: &[String],
        source: &str,
    ) -> Result<Fact> {
        validate(key, text, source)?;
        let tags = validate_tags(tags)?;
        let sql = format!(
            "INSERT INTO facts(id,key,text,source_reference,updated_at,tags) VALUES ($1,$2,$3,$4,now()::text,$5) \
             ON CONFLICT(key) DO UPDATE SET text=excluded.text,source_reference=excluded.source_reference,\
             updated_at=excluded.updated_at,tags=excluded.tags,embedding=NULL,embedding_model=NULL \
             RETURNING {FACT_COLUMNS}"
        );
        let fact = sqlx::query_as::<_, Fact>(&sql)
            .bind(Uuid::new_v4())
            .bind(key.trim().to_lowercase())
            .bind(text.trim())
            .bind(source.trim())
            .bind(&tags)
            .fetch_one(&self.pool)
            .await?;
        // The fact is saved either way; a missing embedding is filled in later.
        if let Err(e) = self.embed_fact(fact.id, &fact.key, &fact.text).await {
            tracing::warn!(%e, "fact saved without an embedding");
        }
        Ok(fact)
    }

    async fn embed_fact(&self, id: Uuid, key: &str, text: &str) -> Result<()> {
        let Some(embedder) = self.embedder.get() else { return Ok(()) };
        let mut vectors = embedder.passages(vec![format!("{key}: {text}")]).await?;
        let vector = vectors.pop().ok_or_else(|| anyhow::anyhow!("no embedding"))?;
        sqlx::query("UPDATE facts SET embedding=$2::vector, embedding_model=$3 WHERE id=$1")
            .bind(id)
            .bind(embed::literal(&vector))
            .bind(embed::MODEL_NAME)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Embed facts written before the model was ready, or by another model.
    pub async fn backfill_embeddings(&self) -> Result<usize> {
        if self.embedder.get().is_none() {
            return Ok(0);
        }
        let rows: Vec<(Uuid, String, String)> = sqlx::query_as(
            "SELECT id, key, text FROM facts WHERE embedding_model IS DISTINCT FROM $1 LIMIT 500",
        )
        .bind(embed::MODEL_NAME)
        .fetch_all(&self.pool)
        .await?;
        for (id, key, text) in &rows {
            self.embed_fact(*id, key, text).await?;
        }
        Ok(rows.len())
    }

    pub async fn facts(&self, query: &str) -> Result<Vec<Fact>> {
        ensure!(query.len() <= 500, "query must be at most 500 bytes");
        let sql = format!(
            "SELECT {FACT_COLUMNS} FROM facts WHERE $1 = '' OR strpos(lower(key || ' ' || text),lower($1)) > 0 ORDER BY key LIMIT 100"
        );
        Ok(sqlx::query_as::<_, Fact>(&sql)
            .bind(query.trim())
            .fetch_all(&self.pool)
            .await?)
    }

    /// Facts with a tag, or all of them, newest first.
    pub async fn list_memory(&self, tag: Option<&str>) -> Result<Vec<Fact>> {
        let tag = tag.map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty());
        let sql = format!(
            "SELECT {FACT_COLUMNS} FROM facts WHERE $1::text IS NULL OR $1 = ANY(tags) ORDER BY updated_at DESC LIMIT 100"
        );
        Ok(sqlx::query_as::<_, Fact>(&sql)
            .bind(tag)
            .fetch_all(&self.pool)
            .await?)
    }

    /// Change an existing fact's text and tags, keeping its key. None when there is
    /// no fact with that key (it is not created).
    pub async fn update_fact(&self, key: &str, text: &str, tags: &[String], source: &str) -> Result<Option<Fact>> {
        let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM facts WHERE key=$1)")
            .bind(key.trim().to_lowercase())
            .fetch_one(&self.pool)
            .await?;
        if !exists {
            return Ok(None);
        }
        Ok(Some(self.remember_tagged(key, text, tags, source).await?))
    }

    pub async fn count_facts(&self) -> Result<i64> {
        Ok(sqlx::query_scalar("SELECT count(*) FROM facts").fetch_one(&self.pool).await?)
    }

    /// The query's embedding as a pgvector literal, when the model is loaded.
    async fn query_vector(&self, query: &str) -> Option<String> {
        match self.embedder.get()?.query(query).await {
            Ok(v) => Some(embed::literal(&v)),
            Err(e) => {
                tracing::warn!(%e, "searching memory by keywords only");
                None
            }
        }
    }

    /// Hybrid search: keyword rank and embedding similarity, fused by rank.
    pub async fn search_memory(
        &self,
        query: &str,
        limit: i64,
        tag: Option<&str>,
    ) -> Result<Vec<MemoryHit>> {
        let query = check_query(query, limit)?;
        let vector = self.query_vector(query).await;
        self.search_facts(query, vector.as_deref(), limit, tag).await
    }

    /// Facts and note entries for one query, each list ranked on its own.
    /// Notes have no tags, so a tag filter returns facts only.
    pub async fn search_memory_and_notes(
        &self,
        query: &str,
        limit: i64,
        tag: Option<&str>,
    ) -> Result<(Vec<MemoryHit>, Vec<crate::notes::NoteHit>)> {
        let query = check_query(query, limit)?;
        let vector = self.query_vector(query).await;
        let facts = self.search_facts(query, vector.as_deref(), limit, tag).await?;
        let has_tag = tag.is_some_and(|t| !t.trim().is_empty());
        let notes = if has_tag { Vec::new() } else { self.search_notes(query, vector.as_deref(), limit).await? };
        Ok((facts, notes))
    }

    async fn search_facts(
        &self,
        query: &str,
        vector: Option<&str>,
        limit: i64,
        tag: Option<&str>,
    ) -> Result<Vec<MemoryHit>> {
        let tag = tag.map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty());
        // Any word may match ("what team owns billing" should find "Atlas owns
        // billing-service"), so the keyword query ORs the stemmed words. The
        // meaning side keeps only reasonably close facts (cosine distance).
        let hits = sqlx::query_as::<_, MemoryHit>(
            "WITH q AS (
                 SELECT CASE WHEN plainto_tsquery('english', $1)::text = '' THEN NULL
                        ELSE replace(plainto_tsquery('english', $1)::text, '&', '|')::tsquery END AS ts
             ),
             kw AS (
                 SELECT f.id, row_number() OVER (ORDER BY ts_rank_cd(f.search_vector, q.ts) DESC) AS r
                 FROM facts f, q
                 WHERE q.ts IS NOT NULL AND f.search_vector @@ q.ts AND ($4::text IS NULL OR $4 = ANY(f.tags))
                 LIMIT 50
             ),
             mn AS (
                 SELECT f.id, row_number() OVER (ORDER BY f.embedding <=> $2::vector) AS r
                 FROM facts f
                 WHERE $2::text IS NOT NULL AND f.embedding_model = $3
                   AND f.embedding <=> $2::vector < 0.45
                   AND ($4::text IS NULL OR $4 = ANY(f.tags))
                 ORDER BY f.embedding <=> $2::vector
                 LIMIT 50
             )
             SELECT f.key, f.text, f.tags, f.source_reference, f.updated_at,
                    GREATEST(0, (now()::date - f.updated_at::timestamptz::date))::int AS age_days,
                    (COALESCE(1.0 / (60 + kw.r), 0) + COALESCE(1.0 / (60 + mn.r), 0))::float8 AS score,
                    CASE WHEN kw.id IS NOT NULL AND mn.id IS NOT NULL THEN 'both'
                         WHEN kw.id IS NOT NULL THEN 'keyword' ELSE 'meaning' END AS matched_by
             FROM facts f
             LEFT JOIN kw ON kw.id = f.id
             LEFT JOIN mn ON mn.id = f.id
             WHERE kw.id IS NOT NULL OR mn.id IS NOT NULL
             ORDER BY score DESC, f.updated_at DESC
             LIMIT $5",
        )
        .bind(query)
        .bind(vector)
        .bind(embed::MODEL_NAME)
        .bind(tag)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        Ok(hits)
    }

    pub async fn forget(&self, id: Uuid) -> Result<bool> {
        Ok(sqlx::query("DELETE FROM facts WHERE id=$1")
            .bind(id)
            .execute(&self.pool)
            .await?
            .rows_affected()
            > 0)
    }

    pub async fn forget_key(&self, key: &str) -> Result<bool> {
        Ok(sqlx::query("DELETE FROM facts WHERE key=$1")
            .bind(key.trim().to_lowercase())
            .execute(&self.pool)
            .await?
            .rows_affected()
            > 0)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn rejects_empty_and_oversized_memory() {
        assert!(super::validate("food", "Likes apples", "explicit user request").is_ok());
        assert!(super::validate("", "text", "user").is_err());
        assert!(super::validate("food", &"x".repeat(4001), "user").is_err());
    }

    #[test]
    fn keys_and_tags() {
        assert_eq!(
            super::key_from_text("Team Atlas owns billing-service, since May."),
            "team-atlas-owns-billing-service-since"
        );
        assert!(super::key_from_text("…").starts_with("note-"));
        let tags = super::validate_tags(&["Team".into(), "team".into(), " ops ".into()]).unwrap();
        assert_eq!(tags, ["team", "ops"]);
        assert!(super::validate_tags(&["".into()]).is_err());
    }
}
