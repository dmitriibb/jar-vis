//! Choosing, moving and migrating the Jar-vis data folder.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use crate::config::Config;
use crate::personas;

/// File count and total size of a folder tree.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TreeStats {
    pub files: u64,
    pub bytes: u64,
}

pub fn tree_stats(root: &Path) -> TreeStats {
    let mut stats = TreeStats::default();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                stack.push(entry.path());
            } else {
                stats.files += 1;
                stats.bytes += meta.len();
            }
        }
    }
    stats
}

/// Copy `src` into `dst`. With `skip_existing`, files already in `dst` are kept.
pub fn copy_tree(src: &Path, dst: &Path, skip_existing: bool) -> Result<TreeStats> {
    let mut copied = TreeStats::default();
    let mut stack = vec![src.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let rel = dir.strip_prefix(src).unwrap_or(Path::new(""));
        std::fs::create_dir_all(dst.join(rel)).with_context(|| format!("create {}", dst.join(rel).display()))?;
        for entry in std::fs::read_dir(&dir).with_context(|| format!("read {}", dir.display()))? {
            let entry = entry?;
            let path = entry.path();
            let meta = entry.metadata()?;
            let target = dst.join(path.strip_prefix(src).unwrap_or(&path));
            if meta.is_dir() {
                stack.push(path);
            } else if !(skip_existing && target.exists()) {
                std::fs::copy(&path, &target)
                    .with_context(|| format!("copy {} to {}", path.display(), target.display()))?;
                copied.files += 1;
                copied.bytes += meta.len();
            }
        }
    }
    Ok(copied)
}

/// True for a Jar-vis source checkout. Notes and memories must never land in the
/// public repository, where they could be committed.
pub fn is_checkout(dir: &Path) -> bool {
    let mut d = Some(dir);
    while let Some(p) = d {
        if p.join("assistant").join("app").join("src-tauri").is_dir() {
            return true;
        }
        d = p.parent();
    }
    false
}

fn refuse_checkout(dir: &Path) -> Result<()> {
    if is_checkout(dir) {
        bail!("{} is inside the Jar-vis source code; choose a folder outside the repository", dir.display());
    }
    Ok(())
}

fn is_empty_or_missing(dir: &Path) -> bool {
    std::fs::read_dir(dir).map(|mut e| e.next().is_none()).unwrap_or(true)
}

/// Absolute and without `.`/`..`, for comparing folders that may not exist yet.
fn normalized(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().map(|d| d.join(path)).unwrap_or_else(|_| path.to_path_buf())
    };
    let mut out = PathBuf::new();
    for part in abs.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

fn same_or_inside(path: &Path, base: &Path) -> bool {
    let (p, b) = (normalized(path), normalized(base));
    let lower = |x: &Path| x.to_string_lossy().to_lowercase().replace('\\', "/");
    if cfg!(windows) {
        let (p, b) = (lower(&p), lower(&b));
        p == b || p.starts_with(&format!("{}/", b.trim_end_matches('/')))
    } else {
        p.starts_with(&b)
    }
}

/// If `path` is inside `old`, the same place inside `new`.
fn rebase(path: &str, old: &Path, new: &Path) -> Option<String> {
    let p = Path::new(path.trim());
    if path.trim().is_empty() || !same_or_inside(p, old) {
        return None;
    }
    let rel = normalized(p).strip_prefix(normalized(old)).ok().map(Path::to_path_buf).or_else(|| {
        // Case-insensitive match on Windows: strip by component count.
        let skip = normalized(old).components().count();
        Some(normalized(p).components().skip(skip).collect())
    })?;
    Some(new.join(rel).to_string_lossy().into_owned())
}

/// Use `dir` as the data folder, creating it if needed. Copies models and notes from a
/// v1 home folder the first time. Returns the config to save.
pub fn use_dir(config: &Config, dir: &Path) -> Result<Config> {
    if dir.as_os_str().is_empty() {
        bail!("choose a folder");
    }
    refuse_checkout(dir)?;
    personas::ensure_data_dir(dir)?;
    let mut new = config.clone();
    new.data_dir = dir.to_string_lossy().into_owned();
    if !config.home.trim().is_empty() {
        migrate_v1_home(&new, Path::new(config.home.trim()))?;
        new.home.clear();
    }
    Ok(new)
}

/// Copy the current data folder to `dest`, check the copy, and return the config that
/// points at it. The old folder is left in place for the user to delete.
pub fn move_to(config: &Config, dest: &Path) -> Result<(Config, TreeStats)> {
    if !config.has_data_dir() {
        bail!("there is no data folder to move yet");
    }
    let old = config.data_dir();
    if same_or_inside(dest, &old) {
        bail!("the new folder must not be inside the current data folder");
    }
    if same_or_inside(&old, dest) {
        bail!("the new folder must not contain the current data folder");
    }
    refuse_checkout(dest)?;
    if !is_empty_or_missing(dest) {
        bail!("{} is not empty; choose an empty or new folder", dest.display());
    }
    let before = tree_stats(&old);
    copy_tree(&old, dest, false)?;
    let after = tree_stats(dest);
    if after != before {
        bail!(
            "the copy in {} does not match: {} files / {} bytes instead of {} / {}. The data folder was not changed",
            dest.display(),
            after.files,
            after.bytes,
            before.files,
            before.bytes
        );
    }
    let mut new = config.clone();
    new.data_dir = dest.to_string_lossy().into_owned();
    if let Some(models) = rebase(&config.models.dir, &old, dest) {
        new.models.dir = models;
    }
    if let Some(ws) = rebase(&config.opencode.workspace_dir, &old, dest) {
        new.opencode.workspace_dir = ws;
    }
    personas::ensure_data_dir(dest)?;
    Ok((new, after))
}

/// v1 kept models in `<home>/models`, notes in `<home>/sessions/notes`, and
/// generated agents in `<home>/sessions/.opencode`. Copy what the new folder lacks
/// and remove the generated agents, which would shadow the global ones there.
fn migrate_v1_home(config: &Config, home: &Path) -> Result<()> {
    if normalized(&config.data_dir()) == normalized(home) {
        return Ok(());
    }
    let models = home.join("models");
    if models.is_dir() && config.models.dir.trim().is_empty() {
        let copied = copy_tree(&models, &config.models_dir(), true)?;
        tracing::info!("copied {} model files from {}", copied.files, models.display());
    }
    let notes = home.join("sessions").join("notes");
    if notes.is_dir() {
        copy_tree(&notes, &config.notes_dir(), true)?;
    }
    let removed = personas::remove_legacy_workspace_agents(&home.join("sessions"));
    if removed > 0 {
        tracing::info!("removed {removed} generated v1 agents from {}", home.join("sessions").display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("jarvis-datadir-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn move_copies_verifies_and_rebases() {
        let root = temp("move");
        let old = root.join("old");
        personas::ensure_data_dir(&old).unwrap();
        std::fs::write(old.join("notes/2026-12-11.md"), "- a note").unwrap();
        std::fs::write(old.join("models/stt/m.bin"), vec![7u8; 1000]).unwrap();
        let mut config = Config::default();
        config.data_dir = old.to_string_lossy().into_owned();
        config.models.dir = old.join("models").to_string_lossy().into_owned();
        config.opencode.workspace_dir = "/elsewhere/projects".into();

        let dest = root.join("new");
        let (moved, stats) = move_to(&config, &dest).unwrap();
        assert_eq!(stats, tree_stats(&old));
        assert_eq!(moved.data_dir(), dest);
        assert_eq!(PathBuf::from(&moved.models.dir), dest.join("models"));
        assert_eq!(moved.opencode.workspace_dir, "/elsewhere/projects");
        assert_eq!(std::fs::read_to_string(dest.join("notes/2026-12-11.md")).unwrap(), "- a note");
        assert!(old.join("notes/2026-12-11.md").is_file(), "the old folder stays");

        // Refused: non-empty destination, and folders inside each other.
        assert!(move_to(&config, &dest).is_err());
        assert!(move_to(&config, &old.join("inner")).is_err());
        assert!(move_to(&config, &root).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn using_a_folder_migrates_a_v1_home_once() {
        let root = temp("use");
        let home = root.join("home");
        std::fs::create_dir_all(home.join("models/stt")).unwrap();
        std::fs::write(home.join("models/stt/base.bin"), "model").unwrap();
        std::fs::create_dir_all(home.join("sessions/notes")).unwrap();
        std::fs::write(home.join("sessions/notes/old.md"), "- old note").unwrap();
        std::fs::create_dir_all(home.join("sessions/.opencode/agents")).unwrap();
        std::fs::write(
            home.join("sessions/.opencode/agents/jarvis.md"),
            format!("{} from assistant/agents/jarvis.md -->", personas::GENERATED_MARK),
        )
        .unwrap();
        let mut config = Config::default();
        config.home = home.to_string_lossy().into_owned();

        let data = root.join("data");
        let new = use_dir(&config, &data).unwrap();
        assert_eq!(new.data_dir(), data);
        assert!(new.home.is_empty());
        assert_eq!(std::fs::read_to_string(data.join("models/stt/base.bin")).unwrap(), "model");
        assert_eq!(std::fs::read_to_string(data.join("notes/old.md")).unwrap(), "- old note");
        assert!(!home.join("sessions/.opencode/agents/jarvis.md").exists());
        assert!(home.join("models/stt/base.bin").is_file(), "v1 files are copied, not moved");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_repository_is_refused() {
        let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..");
        assert!(is_checkout(&repo));
        assert!(is_checkout(&repo.join("notes")));
        assert!(use_dir(&Config::default(), &repo).is_err());
        assert!(!is_checkout(&std::env::temp_dir()));
    }

    #[test]
    fn folder_relations() {
        assert!(same_or_inside(Path::new("/a/b/c"), Path::new("/a/b")));
        assert!(same_or_inside(Path::new("/a/b"), Path::new("/a/b/")));
        assert!(!same_or_inside(Path::new("/a/bc"), Path::new("/a/b")));
        assert_eq!(rebase("/a/b/models", Path::new("/a/b"), Path::new("/x")), Some(Path::new("/x").join("models").to_string_lossy().into_owned()));
        assert_eq!(rebase("/other/models", Path::new("/a/b"), Path::new("/x")), None);
        assert_eq!(rebase("", Path::new("/a/b"), Path::new("/x")), None);
    }
}
