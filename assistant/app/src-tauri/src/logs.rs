//! Reading Jar-vis's own log files back for Settings → Logs.
//!
//! The files are written by `tracing` (see `init_logging`): one per day, `jarvis.<date>.log`, lines like
//! `2026-12-15T22:05:42.205740Z  WARN jar_vis_lib::backend::opencode: the message`.

use std::path::Path;

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LogEntry {
    /// RFC 3339, UTC.
    pub time: String,
    /// `error`, `warn`, `info`, `debug` or `trace`.
    pub level: String,
    /// The part of Jar-vis that wrote it, such as `backend::opencode`.
    pub source: String,
    pub text: String,
}

const LEVELS: [&str; 5] = ["ERROR", "WARN", "INFO", "DEBUG", "TRACE"];

/// One log line, or None for a line that continues the one before it.
fn parse_line(line: &str) -> Option<LogEntry> {
    let (time, rest) = line.split_once(' ')?;
    if !(time.len() > 10 && time.as_bytes()[0].is_ascii_digit() && time.contains('T')) {
        return None;
    }
    let rest = rest.trim_start();
    let (level, rest) = rest.split_once(' ')?;
    if !LEVELS.contains(&level) {
        return None;
    }
    let rest = rest.trim_start();
    let (source, text) = match rest.split_once(": ") {
        Some((source, text)) if !source.contains(' ') => (source, text),
        _ => ("", rest),
    };
    Some(LogEntry {
        time: time.to_string(),
        level: level.to_ascii_lowercase(),
        source: source.strip_prefix("jar_vis_lib::").unwrap_or(source).to_string(),
        text: text.to_string(),
    })
}

/// Entries of one file's text, in order.
fn parse(text: &str) -> Vec<LogEntry> {
    let mut out: Vec<LogEntry> = Vec::new();
    for line in text.lines() {
        match parse_line(line) {
            Some(entry) => out.push(entry),
            None => {
                if let Some(last) = out.last_mut() {
                    if !line.trim().is_empty() {
                        last.text.push('\n');
                        last.text.push_str(line);
                    }
                }
            }
        }
    }
    out
}

/// The newest `limit` entries in `dir`, newest first. With `all` false, only warnings and errors.
pub fn read(dir: &Path, all: bool, limit: usize) -> Vec<LogEntry> {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("jarvis") && n.ends_with(".log")))
        .collect();
    files.sort();
    let mut out = Vec::new();
    for file in files.iter().rev() {
        let Ok(bytes) = std::fs::read(file) else { continue };
        let entries = parse(&String::from_utf8_lossy(&bytes));
        out.extend(entries.into_iter().rev().filter(|e| all || e.level == "warn" || e.level == "error"));
        if out.len() >= limit {
            break;
        }
    }
    out.truncate(limit);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_parsed_with_their_continuations() {
        let text = "2026-12-15T22:05:42.205740Z  WARN jar_vis_lib::backend::opencode: stream ended: oops\n\
                    2026-12-15T22:05:43.000000Z  INFO jar_vis_lib::memory: memory: Running\n\
                    2026-12-15T22:05:44.000000Z ERROR jar_vis_lib::orchestrator: failed\n  caused by: disk\n\n\
                    not a log line at the start\n";
        let entries = parse(text);
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].level, "warn");
        assert_eq!(entries[0].source, "backend::opencode");
        assert_eq!(entries[0].text, "stream ended: oops");
        assert_eq!(entries[2].text, "failed\n  caused by: disk\nnot a log line at the start");
    }

    #[test]
    fn newest_first_across_files() {
        let dir = std::env::temp_dir().join(format!("jarvis-logs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("jarvis.2026-12-14.log"), "2026-12-14T10:00:00Z  WARN jar_vis_lib::a: old\n").unwrap();
        std::fs::write(
            dir.join("jarvis.2026-12-15.log"),
            "2026-12-15T10:00:00Z  INFO jar_vis_lib::a: info\n2026-12-15T11:00:00Z ERROR jar_vis_lib::a: new\n",
        )
        .unwrap();
        std::fs::write(dir.join("other.txt"), "ignored").unwrap();
        let texts = |all, limit| read(&dir, all, limit).into_iter().map(|e| e.text).collect::<Vec<_>>();
        assert_eq!(texts(false, 10), ["new", "old"]);
        assert_eq!(texts(true, 10), ["new", "info", "old"]);
        assert_eq!(texts(true, 2), ["new", "info"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
