//! Explicit personal memory; corrections replace active text, forgetting deletes it.
use crate::store::Store;
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

#[derive(Debug, Deserialize, Serialize, FromRow)]
pub struct Fact {
    pub id: Uuid,
    pub key: String,
    pub text: String,
    pub source_reference: String,
    pub updated_at: String,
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
impl Store {
    pub async fn remember(&self, key: &str, text: &str, source: &str) -> Result<Fact> {
        validate(key, text, source)?;
        Ok(sqlx::query_as::<_,Fact>("INSERT INTO facts(id,key,text,source_reference,updated_at) VALUES ($1,$2,$3,$4,now()::text) ON CONFLICT(key) DO UPDATE SET text=excluded.text,source_reference=excluded.source_reference,updated_at=excluded.updated_at RETURNING *")
   .bind(Uuid::new_v4()).bind(key.trim().to_lowercase()).bind(text.trim()).bind(source.trim()).fetch_one(&self.pool).await?)
    }
    pub async fn facts(&self, query: &str) -> Result<Vec<Fact>> {
        ensure!(query.len() <= 500, "query must be at most 500 bytes");
        Ok(sqlx::query_as::<_,Fact>("SELECT * FROM facts WHERE $1 = '' OR strpos(lower(key || ' ' || text),lower($1)) > 0 ORDER BY key LIMIT 100")
   .bind(query.trim()).fetch_all(&self.pool).await?)
    }
    pub async fn forget(&self, id: Uuid) -> Result<bool> {
        Ok(sqlx::query("DELETE FROM facts WHERE id=$1")
            .bind(id)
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
}
