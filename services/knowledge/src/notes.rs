//! The user's notes folder, mirrored by Jarvis Desktop so memory search finds
//! notes too. Desktop uploads a whole note when it changes; each list item or
//! paragraph becomes one entry, searched like facts (keywords plus meaning).
use anyhow::{ensure, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::FromRow;
use uuid::Uuid;

use crate::{embed, store::Store};

pub const MAX_NOTE_BYTES: usize = 1024 * 1024;
const MAX_ENTRIES: usize = 2000;
const MAX_ENTRY_CHARS: usize = 2000;

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// The nearest heading above the entry, as context.
    pub heading: Option<String>,
    pub text: String,
}

#[derive(Debug, Serialize, FromRow)]
pub struct NoteFile {
    pub file: String,
    pub hash: String,
    pub entries: i64,
}

#[derive(Debug, Serialize, FromRow)]
pub struct NoteHit {
    /// The note's path inside the notes folder, e.g. `2026-12-12.md`.
    pub file: String,
    pub heading: Option<String>,
    pub text: String,
    /// Higher is better; only meaningful within one result list.
    pub score: f64,
    /// "keyword", "meaning" or "both".
    pub matched_by: String,
}

/// A relative `.md` path with forward slashes, inside the notes folder.
pub fn validate_name(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty() && name.len() <= 300 && !name.contains('\0') && !name.contains('\\'),
        "note names must contain 1–300 bytes and use forward slashes"
    );
    ensure!(name.ends_with(".md"), "notes must be .md files");
    ensure!(
        name.split('/').all(|part| !part.is_empty() && part != "." && part != ".."),
        "note names must be relative paths inside the notes folder"
    );
    Ok(())
}

/// What Desktop compares to decide whether a note changed: SHA-256 of its text.
pub fn hash(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// The text of a list item (`- x`, `* x`, `1. x`, `- [ ] x`), else None.
fn list_item(line: &str) -> Option<&str> {
    let rest = if let Some(rest) = line.strip_prefix(['-', '*', '+']) {
        rest.strip_prefix(' ')?
    } else {
        let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        if digits == 0 {
            return None;
        }
        line[digits..].strip_prefix(['.', ')'])?.strip_prefix(' ')?
    };
    let rest = rest.trim();
    let rest = ["[ ] ", "[x] ", "[X] "].iter().find_map(|b| rest.strip_prefix(b)).unwrap_or(rest).trim();
    (!rest.is_empty()).then_some(rest)
}

/// Split a note into entries: list items and paragraphs. Headings are context
/// for the entries below them; indented lines continue the item above;
/// front matter is skipped.
pub fn split(text: &str) -> Vec<Entry> {
    let mut lines = text.lines().peekable();
    if lines.peek().map(|l| l.trim()) == Some("---") {
        lines.next();
        for line in lines.by_ref() {
            if line.trim() == "---" {
                break;
            }
        }
    }
    let mut entries: Vec<Entry> = Vec::new();
    let mut heading: Option<String> = None;
    let mut paragraph: Vec<String> = Vec::new();
    let mut in_item = false;
    let flush = |paragraph: &mut Vec<String>, entries: &mut Vec<Entry>, heading: &Option<String>| {
        if !paragraph.is_empty() {
            entries.push(Entry { heading: heading.clone(), text: paragraph.join(" ") });
            paragraph.clear();
        }
    };
    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            flush(&mut paragraph, &mut entries, &heading);
            in_item = false;
            continue;
        }
        if trimmed.starts_with('#') {
            flush(&mut paragraph, &mut entries, &heading);
            let title = trimmed.trim_start_matches('#').trim();
            heading = (!title.is_empty()).then(|| title.to_string());
            in_item = false;
            continue;
        }
        if matches!(trimmed, "-" | "*" | "+" | "- [ ]" | "- [x]") {
            // An empty list item.
            flush(&mut paragraph, &mut entries, &heading);
            in_item = false;
            continue;
        }
        if let Some(item) = list_item(trimmed) {
            flush(&mut paragraph, &mut entries, &heading);
            entries.push(Entry { heading: heading.clone(), text: item.to_string() });
            in_item = true;
            continue;
        }
        if in_item && line.starts_with([' ', '\t']) {
            if let Some(last) = entries.last_mut() {
                last.text.push(' ');
                last.text.push_str(trimmed);
            }
            continue;
        }
        in_item = false;
        paragraph.push(trimmed.to_string());
    }
    flush(&mut paragraph, &mut entries, &heading);
    entries.truncate(MAX_ENTRIES);
    for entry in &mut entries {
        if entry.text.chars().count() > MAX_ENTRY_CHARS {
            entry.text = entry.text.chars().take(MAX_ENTRY_CHARS).collect();
        }
    }
    entries
}

/// What gets embedded: the file name and heading give an entry its context.
fn passage(file: &str, heading: Option<&str>, text: &str) -> String {
    let name = file.trim_end_matches(".md");
    match heading {
        Some(h) => format!("{name} — {h}: {text}"),
        None => format!("{name}: {text}"),
    }
}

impl Store {
    pub async fn note_files(&self) -> Result<Vec<NoteFile>> {
        Ok(sqlx::query_as::<_, NoteFile>(
            "SELECT f.file, f.hash, (SELECT count(*) FROM note_entries e WHERE e.file = f.file) AS entries \
             FROM note_files f ORDER BY f.file",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    /// Store a note, replacing its earlier entries. Unchanged text is a no-op.
    pub async fn put_note(&self, file: &str, text: &str) -> Result<NoteFile> {
        validate_name(file)?;
        ensure!(text.len() <= MAX_NOTE_BYTES, "notes must be at most 1 MiB");
        let hash = hash(text);
        let current: Option<String> = sqlx::query_scalar("SELECT hash FROM note_files WHERE file=$1")
            .bind(file)
            .fetch_optional(&self.pool)
            .await?;
        let entries = split(text);
        if current.as_deref() != Some(hash.as_str()) {
            let mut tx = self.pool.begin().await?;
            sqlx::query(
                "INSERT INTO note_files(file, hash) VALUES ($1, $2) \
                 ON CONFLICT(file) DO UPDATE SET hash=excluded.hash, updated_at=now()",
            )
            .bind(file)
            .bind(&hash)
            .execute(&mut *tx)
            .await?;
            sqlx::query("DELETE FROM note_entries WHERE file=$1").bind(file).execute(&mut *tx).await?;
            for (position, entry) in entries.iter().enumerate() {
                sqlx::query("INSERT INTO note_entries(id, file, position, heading, text) VALUES ($1,$2,$3,$4,$5)")
                    .bind(Uuid::new_v4())
                    .bind(file)
                    .bind(position as i32)
                    .bind(&entry.heading)
                    .bind(&entry.text)
                    .execute(&mut *tx)
                    .await?;
            }
            tx.commit().await?;
            // The note is saved either way; missing embeddings are filled in later.
            if let Err(e) = self.embed_notes(Some(file)).await {
                tracing::warn!(%e, "note saved without embeddings");
            }
        }
        Ok(NoteFile { file: file.to_string(), hash, entries: entries.len() as i64 })
    }

    pub async fn delete_note(&self, file: &str) -> Result<bool> {
        validate_name(file)?;
        Ok(sqlx::query("DELETE FROM note_files WHERE file=$1").bind(file).execute(&self.pool).await?.rows_affected() > 0)
    }

    /// Embed note entries that have no vector from the current model, for one
    /// file or (with None) up to 500 of them anywhere. Returns how many.
    pub async fn embed_notes(&self, file: Option<&str>) -> Result<usize> {
        let Some(embedder) = self.embedder.get() else { return Ok(0) };
        let rows: Vec<(Uuid, String, Option<String>, String)> = sqlx::query_as(
            "SELECT id, file, heading, text FROM note_entries \
             WHERE embedding_model IS DISTINCT FROM $1 AND ($2::text IS NULL OR file = $2) LIMIT 500",
        )
        .bind(embed::MODEL_NAME)
        .bind(file)
        .fetch_all(&self.pool)
        .await?;
        for chunk in rows.chunks(32) {
            let passages = chunk.iter().map(|(_, f, h, t)| passage(f, h.as_deref(), t)).collect();
            let vectors = embedder.passages(passages).await?;
            for ((id, ..), vector) in chunk.iter().zip(vectors) {
                sqlx::query("UPDATE note_entries SET embedding=$2::vector, embedding_model=$3 WHERE id=$1")
                    .bind(id)
                    .bind(embed::literal(&vector))
                    .bind(embed::MODEL_NAME)
                    .execute(&self.pool)
                    .await?;
            }
        }
        Ok(rows.len())
    }

    /// Hybrid search over note entries, like `search_memory` over facts.
    /// `vector` is the query's embedding literal, when the model is loaded.
    pub async fn search_notes(&self, query: &str, vector: Option<&str>, limit: i64) -> Result<Vec<NoteHit>> {
        Ok(sqlx::query_as::<_, NoteHit>(
            "WITH q AS (
                 SELECT CASE WHEN plainto_tsquery('english', $1)::text = '' THEN NULL
                        ELSE replace(plainto_tsquery('english', $1)::text, '&', '|')::tsquery END AS ts
             ),
             kw AS (
                 SELECT e.id, row_number() OVER (ORDER BY ts_rank_cd(e.search_vector, q.ts) DESC) AS r
                 FROM note_entries e, q
                 WHERE q.ts IS NOT NULL AND e.search_vector @@ q.ts
                 LIMIT 50
             ),
             mn AS (
                 SELECT e.id, row_number() OVER (ORDER BY e.embedding <=> $2::vector) AS r
                 FROM note_entries e
                 WHERE $2::text IS NOT NULL AND e.embedding_model = $3
                   AND e.embedding <=> $2::vector < 0.45
                 ORDER BY e.embedding <=> $2::vector
                 LIMIT 50
             )
             SELECT e.file, e.heading, e.text,
                    (COALESCE(1.0 / (60 + kw.r), 0) + COALESCE(1.0 / (60 + mn.r), 0))::float8 AS score,
                    CASE WHEN kw.id IS NOT NULL AND mn.id IS NOT NULL THEN 'both'
                         WHEN kw.id IS NOT NULL THEN 'keyword' ELSE 'meaning' END AS matched_by
             FROM note_entries e
             LEFT JOIN kw ON kw.id = e.id
             LEFT JOIN mn ON mn.id = e.id
             WHERE kw.id IS NOT NULL OR mn.id IS NOT NULL
             ORDER BY score DESC, e.file DESC, e.position
             LIMIT $4",
        )
        .bind(query)
        .bind(vector)
        .bind(embed::MODEL_NAME)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|e| e.text.as_str()).collect()
    }

    #[test]
    fn splits_items_paragraphs_and_headings() {
        let note = "---\ntags: [x]\n---\n# Monday\n- 09:10 — Team Atlas owns order-service.\n- [x] Ask about the\n  release date\n\nA longer paragraph\nover two lines.\n\n## Later\n1. First\n2) Second\n";
        let entries = split(note);
        assert_eq!(
            texts(&entries),
            [
                "09:10 — Team Atlas owns order-service.",
                "Ask about the release date",
                "A longer paragraph over two lines.",
                "First",
                "Second"
            ]
        );
        assert_eq!(entries[0].heading.as_deref(), Some("Monday"));
        assert_eq!(entries[2].heading.as_deref(), Some("Monday"));
        assert_eq!(entries[3].heading.as_deref(), Some("Later"));
    }

    #[test]
    fn plain_text_and_limits() {
        assert!(split("").is_empty());
        assert!(split("# Only a heading\n\n-\n").is_empty());
        assert_eq!(texts(&split("just one line")), ["just one line"]);
        assert_eq!(split(&"x".repeat(3000))[0].text.chars().count(), MAX_ENTRY_CHARS);
        // A dash without a space is text, not a list item.
        assert_eq!(texts(&split("-5 degrees today")), ["-5 degrees today"]);
    }

    #[test]
    fn names_stay_inside_the_folder() {
        assert!(validate_name("2026-12-12.md").is_ok());
        assert!(validate_name("work/order-service.md").is_ok());
        for bad in ["", "../x.md", "a/../x.md", "/x.md", "x.txt", "a\\b.md", "a//b.md"] {
            assert!(validate_name(bad).is_err(), "{bad} should be refused");
        }
    }

    #[test]
    fn hashes_the_text() {
        assert_eq!(hash("a"), "ca978112ca1bbdcafac231b39a23dc4da786eff8147c4e72b9807785afee48bb");
    }
}
