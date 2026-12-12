//! Mirror the notes folder into the memory service, so `search_memory` finds
//! notes too. Desktop uploads a note whenever its text changes and removes
//! notes deleted from the folder. Blocking (HTTP); call from a blocking task.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use serde::Deserialize;

use crate::config::Config;
use crate::memory::Secrets;

/// The service refuses larger notes; such files are left out.
const MAX_NOTE_BYTES: u64 = 1024 * 1024;
const MAX_NAME_BYTES: usize = 300;

#[derive(Debug, Default, PartialEq)]
pub struct Report {
    /// Notes in the folder that are indexed now.
    pub indexed: usize,
    pub uploaded: usize,
    pub removed: usize,
    /// Notes left out (too large, or a name the service refuses), with why.
    pub skipped: Vec<String>,
}

/// The service's hash of a note: SHA-256 of its text.
pub fn hash(text: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// `.md` files under `dir`, by their path inside it with `/` separators.
/// Hidden files and folders (such as `.obsidian`) are skipped.
pub fn local_notes(dir: &Path) -> (BTreeMap<String, std::path::PathBuf>, Vec<String>) {
    let mut found = BTreeMap::new();
    let mut skipped = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(folder) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let path = entry.path();
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                stack.push(path);
                continue;
            }
            if !kind.is_file() || !name.to_lowercase().ends_with(".md") {
                continue;
            }
            let Ok(rel) = path.strip_prefix(dir) else { continue };
            let rel: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
            let rel = rel.join("/");
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            if size > MAX_NOTE_BYTES {
                skipped.push(format!("{rel} (larger than 1 MB)"));
            } else if rel.len() > MAX_NAME_BYTES || !rel.ends_with(".md") || rel.contains('\\') {
                skipped.push(format!("{rel} (name too long or not .md)"));
            } else {
                found.insert(rel, path);
            }
        }
    }
    (found, skipped)
}

/// Which notes to upload (new or changed) and which to remove (gone locally).
pub fn plan(local: &BTreeMap<String, String>, remote: &BTreeMap<String, String>) -> (Vec<String>, Vec<String>) {
    let upload = local.iter().filter(|(name, hash)| remote.get(*name) != Some(hash)).map(|(n, _)| n.clone()).collect();
    let remove = remote.keys().filter(|name| !local.contains_key(*name)).cloned().collect();
    (upload, remove)
}

#[derive(Deserialize)]
struct RemoteNote {
    file: String,
    hash: String,
}

struct Service {
    client: reqwest::blocking::Client,
    base: String,
    token: String,
}

impl Service {
    fn new(secrets: &Secrets) -> Result<Self> {
        let client = reqwest::blocking::Client::builder().timeout(Duration::from_secs(60)).build()?;
        Ok(Self { client, base: format!("http://127.0.0.1:{}", secrets.port), token: secrets.token.clone() })
    }

    fn get(&self, path: &str) -> Result<serde_json::Value> {
        let res = self.client.get(format!("{}{path}", self.base)).bearer_auth(&self.token).send()?;
        if !res.status().is_success() {
            bail!("memory answered {} for {path}", res.status());
        }
        Ok(res.json()?)
    }

    fn post(&self, path: &str, body: serde_json::Value) -> Result<()> {
        let res = self.client.post(format!("{}{path}", self.base)).bearer_auth(&self.token).json(&body).send()?;
        if !res.status().is_success() {
            let status = res.status();
            let detail = res.json::<serde_json::Value>().ok().and_then(|v| v["error"].as_str().map(str::to_string));
            bail!("memory answered {status} for {path}: {}", detail.unwrap_or_default());
        }
        Ok(())
    }

    /// True when the service can index notes (an older image cannot).
    fn has_notes(&self) -> Result<bool> {
        Ok(self.get("/v1/capabilities")?["notes"].as_bool().unwrap_or(false))
    }

    fn remote(&self) -> Result<BTreeMap<String, String>> {
        let list: Vec<RemoteNote> = serde_json::from_value(self.get("/v1/notes")?)?;
        Ok(list.into_iter().map(|n| (n.file, n.hash)).collect())
    }
}

/// Bring the service's copy of the notes folder up to date. None when the
/// running memory service is too old to index notes.
pub fn sync(config: &Config, secrets: &Secrets) -> Result<Option<Report>> {
    let service = Service::new(secrets)?;
    if !service.has_notes()? {
        return Ok(None);
    }
    let (files, skipped) = local_notes(&config.notes_dir());
    let mut texts = BTreeMap::new();
    let mut hashes = BTreeMap::new();
    for (name, path) in &files {
        // Read as text; invalid UTF-8 is replaced rather than skipped.
        let Ok(bytes) = std::fs::read(path) else { continue };
        let text = String::from_utf8_lossy(&bytes).into_owned();
        hashes.insert(name.clone(), hash(&text));
        texts.insert(name.clone(), text);
    }
    let remote = service.remote()?;
    let (upload, remove) = plan(&hashes, &remote);
    let mut report = Report { skipped, ..Default::default() };
    for name in &upload {
        service
            .post("/v1/notes", serde_json::json!({"file": name, "text": texts[name]}))
            .with_context(|| format!("indexing the note {name}"))?;
        report.uploaded += 1;
    }
    for name in &remove {
        service.post("/v1/notes/delete", serde_json::json!({"file": name})).with_context(|| format!("removing the note {name}"))?;
        report.removed += 1;
    }
    report.indexed = hashes.len();
    Ok(Some(report))
}

/// How many notes in the folder the service has not indexed in their current
/// form, without changing anything. None when the service cannot index notes.
pub fn pending(config: &Config, secrets: &Secrets) -> Result<Option<(usize, usize)>> {
    let service = Service::new(secrets)?;
    if !service.has_notes()? {
        return Ok(None);
    }
    let (files, _) = local_notes(&config.notes_dir());
    let hashes: BTreeMap<String, String> = files
        .iter()
        .filter_map(|(name, path)| Some((name.clone(), hash(&String::from_utf8_lossy(&std::fs::read(path).ok()?)))))
        .collect();
    let (upload, _) = plan(&hashes, &service.remote()?);
    Ok(Some((hashes.len(), upload.len())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn plans_uploads_and_removals() {
        let local = map(&[("a.md", "1"), ("b.md", "2"), ("c.md", "3")]);
        let remote = map(&[("a.md", "1"), ("b.md", "old"), ("gone.md", "9")]);
        let (upload, remove) = plan(&local, &remote);
        assert_eq!(upload, ["b.md", "c.md"]);
        assert_eq!(remove, ["gone.md"]);
        assert_eq!(plan(&local, &local), (vec![], vec![]));
    }

    #[test]
    fn finds_markdown_notes_and_skips_hidden_ones() {
        let dir = std::env::temp_dir().join(format!("jarvis-notes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("work")).unwrap();
        std::fs::create_dir_all(dir.join(".obsidian")).unwrap();
        std::fs::write(dir.join("2026-12-12.md"), "- one").unwrap();
        std::fs::write(dir.join("work").join("order-service.md"), "- two").unwrap();
        std::fs::write(dir.join(".obsidian").join("x.md"), "hidden").unwrap();
        std::fs::write(dir.join("picture.png"), "not a note").unwrap();
        std::fs::write(dir.join("huge.md"), vec![b'x'; (MAX_NOTE_BYTES + 1) as usize]).unwrap();
        let (found, skipped) = local_notes(&dir);
        assert_eq!(found.keys().collect::<Vec<_>>(), ["2026-12-12.md", "work/order-service.md"]);
        assert_eq!(skipped, ["huge.md (larger than 1 MB)"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hash_matches_the_service() {
        // The same value the knowledge service's notes::hash test expects.
        assert_eq!(hash("a"), "ca978112ca1bbdcafac231b39a23dc4da786eff8147c4e72b9807785afee48bb");
    }
}
