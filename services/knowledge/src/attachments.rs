//! Chat originals and metadata. No inference, arbitrary paths, or URL downloads.
use crate::{
    api::{bad, missing, ApiError},
    store::{ImportMetadata, Store},
    MAX_UPLOAD,
};
use axum::{
    body::Body,
    extract::{Multipart, Path, State},
    http::{header, StatusCode},
    response::Response,
    routing::get,
    Json, Router,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::FromRow;
use uuid::Uuid;

#[derive(Debug, Serialize, FromRow)]
pub struct Attachment {
    pub id: Uuid,
    pub session_id: String,
    pub filename: String,
    pub content_type: String,
    #[serde(skip)]
    pub storage_extension: String,
    pub byte_size: i64,
    pub checksum: String,
    pub document_id: Option<Uuid>,
    pub job_id: Option<Uuid>,
    pub created_at: i64,
    pub index_state: Option<String>,
    pub index_error: Option<String>,
}

const COLUMNS: &str = "a.id,a.session_id,a.filename,a.content_type,a.storage_extension,a.byte_size,a.checksum,a.document_id,a.job_id,a.created_at,j.state AS index_state,j.error AS index_error";

pub fn router<S: Clone + Send + Sync + 'static>(store: Store) -> Router<S> {
    Router::new()
        .route("/sessions/{session}/attachments", get(list).post(upload))
        .route("/sessions/{session}/attachments/{id}", get(original))
        .with_state(store)
}

fn valid_session(session: &str) -> Result<(), ApiError> {
    if !session.starts_with("ses")
        || session.len() > 120
        || !session
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
    {
        return Err(bad("Invalid chat session"));
    }
    Ok(())
}

pub fn format(filename: &str, bytes: &[u8]) -> anyhow::Result<(&'static str, &'static str)> {
    anyhow::ensure!(
        !filename.is_empty()
            && filename.len() <= 240
            && !filename.chars().any(char::is_control)
            && !filename.contains(['/', '\\']),
        "Invalid attachment filename"
    );
    anyhow::ensure!(
        !bytes.is_empty() && bytes.len() <= MAX_UPLOAD,
        "File must contain 1–10 MiB of data"
    );
    let ext = filename
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "md" | "txt" => {
            let text = std::str::from_utf8(bytes)?;
            anyhow::ensure!(!text.contains('\0'), "Text attachments must be UTF-8 without NUL bytes");
            if ext == "md" { Ok(("md", "text/markdown")) } else { Ok(("txt", "text/plain")) }
        }
        "pdf" if bytes.starts_with(b"%PDF-") => Ok(("pdf", "application/pdf")),
        "png" if bytes.starts_with(b"\x89PNG\r\n\x1a\n") => Ok(("png", "image/png")),
        "jpg" | "jpeg" if bytes.starts_with(b"\xff\xd8\xff") => Ok(("jpg", "image/jpeg")),
        "webp" if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") => Ok(("webp", "image/webp")),
        _ => anyhow::bail!("Attach PNG, JPEG, WebP, PDF, Markdown or UTF-8 text; file content must match its extension"),
    }
}

async fn list(
    State(store): State<Store>,
    Path(session): Path<String>,
) -> Result<Json<Vec<Attachment>>, ApiError> {
    valid_session(&session)?;
    let rows = sqlx::query_as::<_, Attachment>(&format!("SELECT {COLUMNS} FROM chat_attachments a LEFT JOIN ingestion_jobs j ON j.id=a.job_id WHERE a.session_id=$1 ORDER BY a.created_at,a.id"))
        .bind(session).fetch_all(&store.pool).await.map_err(anyhow::Error::from)?;
    Ok(Json(rows))
}

async fn upload(
    State(store): State<Store>,
    Path(session): Path<String>,
    mut multipart: Multipart,
) -> Result<(StatusCode, Json<Attachment>), ApiError> {
    valid_session(&session)?;
    let mut file = None;
    while let Some(field) = multipart.next_field().await.map_err(bad)? {
        if field.name() != Some("file") || file.is_some() {
            return Err(bad("Expected exactly one file"));
        }
        let name = field
            .file_name()
            .ok_or_else(|| bad("Missing filename"))?
            .to_owned();
        let bytes = field.bytes().await.map_err(bad)?;
        format(&name, &bytes).map_err(bad)?;
        file = Some((name, bytes));
    }
    let (filename, bytes) = file.ok_or_else(|| bad("Missing file"))?;
    let (ext, mime) = format(&filename, &bytes).map_err(bad)?;
    let id = Uuid::new_v4();
    let folder = store.root.join("sessions").join(&session);
    tokio::fs::create_dir_all(&folder)
        .await
        .map_err(anyhow::Error::from)?;
    let path = folder.join(format!("{id}.{ext}"));
    tokio::fs::write(&path, &bytes)
        .await
        .map_err(anyhow::Error::from)?;
    let checksum = format!("{:x}", Sha256::digest(&bytes));
    // Commit identity first, so a retry of indexing never needs another upload.
    // A process crash before this insert can leave an unreferenced original;
    // recovery must not blindly delete files (same contract as document imports).
    sqlx::query("INSERT INTO chat_attachments(id,session_id,filename,content_type,storage_extension,byte_size,checksum,created_at) VALUES($1,$2,$3,$4,$5,$6,$7,(extract(epoch from clock_timestamp())*1000)::bigint)")
        .bind(id).bind(&session).bind(&filename).bind(mime).bind(ext).bind(bytes.len() as i64).bind(&checksum)
        .execute(&store.pool).await.map_err(anyhow::Error::from)?;
    if matches!(ext, "md" | "txt" | "pdf") {
        let metadata = ImportMetadata {
            source_key: format!("chat/{session}/{id}"),
            title: filename.clone(),
            game: None,
            edition: None,
        };
        if let Ok(job) = store
            .enqueue(metadata, &format!("attachment.{ext}"), &bytes)
            .await
        {
            sqlx::query("UPDATE chat_attachments SET document_id=$2,job_id=$3 WHERE id=$1")
                .bind(id)
                .bind(job.document_id)
                .bind(job.id)
                .execute(&store.pool)
                .await
                .map_err(anyhow::Error::from)?;
        } else {
            // The original remains usable in chat even when indexing is unavailable.
            tracing::warn!(attachment=%id, "Attachment saved; document indexing could not be queued");
        }
    }
    let row = sqlx::query_as::<_, Attachment>(&format!("SELECT {COLUMNS} FROM chat_attachments a LEFT JOIN ingestion_jobs j ON j.id=a.job_id WHERE a.id=$1"))
        .bind(id).fetch_one(&store.pool).await.map_err(anyhow::Error::from)?;
    Ok((StatusCode::CREATED, Json(row)))
}

async fn original(
    State(store): State<Store>,
    Path((session, id)): Path<(String, Uuid)>,
) -> Result<Response, ApiError> {
    valid_session(&session)?;
    let row = sqlx::query_as::<_, Attachment>(&format!("SELECT {COLUMNS} FROM chat_attachments a LEFT JOIN ingestion_jobs j ON j.id=a.job_id WHERE a.id=$1 AND a.session_id=$2"))
        .bind(id).bind(&session).fetch_optional(&store.pool).await.map_err(anyhow::Error::from)?.ok_or_else(missing)?;
    let path = store
        .root
        .join("sessions")
        .join(session)
        .join(format!("{id}.{}", row.storage_extension));
    let bytes = tokio::fs::read(path).await.map_err(anyhow::Error::from)?;
    let mut response = Response::new(Body::from(bytes));
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, row.content_type.parse().unwrap());
    response.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        format!("attachment; filename=\"{id}.{}\"", row.storage_extension)
            .parse()
            .unwrap(),
    );
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accepts_only_bounded_files_and_safe_names() {
        assert_eq!(format("Notes.MD", b"# Hello").unwrap().0, "md");
        assert_eq!(
            format("image.png", b"\x89PNG\r\n\x1a\nfixture").unwrap().1,
            "image/png"
        );
        for (name, data) in [
            ("../note.md", b"hi".as_slice()),
            ("fake.png", b"<script>"),
            ("file.svg", b"<svg/>"),
            ("bad.pdf", b"hello"),
            ("empty.md", b""),
            ("bad.md", b"\xff"),
        ] {
            assert!(format(name, data).is_err(), "accepted {name}");
        }
        assert!(valid_session("../secret").is_err());
    }
}
