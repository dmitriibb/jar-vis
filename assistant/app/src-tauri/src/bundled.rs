//! The personalities, skills and pets that ship with Jar-vis.
//!
//! Release builds use the copies embedded at compile time. Debug builds started from
//! a checkout read `assistant/{agents,skills,pets}` from the repository instead, so
//! edits there take effect on Re-sync without a rebuild.

use std::collections::BTreeMap;
use std::path::Path;

/// Paths are relative to `assistant/` and use `/`.
const EMBEDDED: &[(&str, &[u8])] = &[
    ("agents/_voice-rules.md", include_bytes!("../../../agents/_voice-rules.md")),
    ("agents/_schedule-rules.md", include_bytes!("../../../agents/_schedule-rules.md")),
    ("agents/jarvis.md", include_bytes!("../../../agents/jarvis.md")),
    ("agents/pixel.md", include_bytes!("../../../agents/pixel.md")),
    ("skills/quick-note/SKILL.md", include_bytes!("../../../skills/quick-note/SKILL.md")),
    ("skills/jarvis-session/SKILL.md", include_bytes!("../../../skills/jarvis-session/SKILL.md")),
    ("pets/default/pet.json", include_bytes!("../../../pets/default/pet.json")),
];

/// Every bundled file, keyed by its path relative to `assistant/`. Text files have
/// LF line endings whatever the checkout used, so every build installs the same bytes.
pub fn files() -> BTreeMap<String, Vec<u8>> {
    if cfg!(debug_assertions) {
        if let Some(repo) = crate::config::detect_repo() {
            let files = read_tree(&repo.join("assistant"), &["agents", "skills", "pets"]);
            if !files.is_empty() {
                return lf(files);
            }
        }
    }
    lf(embedded())
}

fn lf(files: BTreeMap<String, Vec<u8>>) -> BTreeMap<String, Vec<u8>> {
    files
        .into_iter()
        .map(|(rel, bytes)| {
            let text = rel.ends_with(".md") || rel.ends_with(".json");
            let bytes = if text { bytes.into_iter().filter(|b| *b != b'\r').collect() } else { bytes };
            (rel, bytes)
        })
        .collect()
}

pub fn embedded() -> BTreeMap<String, Vec<u8>> {
    EMBEDDED.iter().map(|(rel, bytes)| (rel.to_string(), bytes.to_vec())).collect()
}

/// The text of one bundled file.
pub fn text(rel: &str) -> Option<String> {
    files().remove(rel).and_then(|b| String::from_utf8(b).ok())
}

/// All files under `root/<top>` for each top-level folder, keyed `top/…` with `/`.
pub fn read_tree(root: &Path, tops: &[&str]) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    for top in tops {
        let base = root.join(top);
        let mut stack = vec![base.clone()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if let (Ok(rel), Ok(bytes)) = (path.strip_prefix(&base), std::fs::read(&path)) {
                    let rel = rel.to_string_lossy().replace('\\', "/");
                    out.insert(format!("{top}/{rel}"), bytes);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_files_have_lf_endings() {
        let mut crlf = BTreeMap::new();
        crlf.insert("agents/x.md".to_string(), b"a\r\nb\r\n".to_vec());
        crlf.insert("pets/x.png".to_string(), vec![b'\r', b'\n']);
        let out = lf(crlf);
        assert_eq!(out["agents/x.md"], b"a\nb\n");
        assert_eq!(out["pets/x.png"], vec![b'\r', b'\n'], "binary files are left alone");
        assert!(files().iter().filter(|(rel, _)| rel.ends_with(".md")).all(|(_, b)| !b.contains(&b'\r')));
    }

    #[test]
    fn embedded_matches_the_repository() {
        // Every file in the repo's assistant folders must be embedded, or release
        // builds would silently lack it.
        let repo = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../assistant");
        let on_disk = read_tree(&repo, &["agents", "skills", "pets"]);
        let embedded = embedded();
        assert_eq!(on_disk.keys().collect::<Vec<_>>(), embedded.keys().collect::<Vec<_>>());
        for (rel, bytes) in &on_disk {
            assert_eq!(&embedded[rel], bytes, "{rel} differs from its embedded copy");
        }
    }
}
