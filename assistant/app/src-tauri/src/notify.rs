//! Notifications about managed work sessions: finished, failed, or waiting for a permission.
//!
//! Shown under the panel's bell and as a number on the pet. Kept in the settings folder, so they survive a restart.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

const MAX_KEPT: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Finished,
    Failed,
    Permission,
    /// A permission request Jarvis or a never-allow rule answered.
    Decision,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Notification {
    pub id: u64,
    pub kind: Kind,
    /// The work session it is about.
    pub session: String,
    pub session_title: String,
    /// The Jarvis chat that manages the session.
    pub chat: String,
    /// What happened, in a few words: the error, the permission asked for, or "finished".
    pub text: String,
    /// Jarvis's short summary, once it has answered the work update.
    #[serde(default)]
    pub summary: Option<String>,
    /// The permission request, for `Permission`.
    #[serde(default)]
    pub request: Option<String>,
    /// Milliseconds since the Unix epoch.
    pub time: i64,
    pub read: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Store {
    next: u64,
    items: Vec<Notification>,
    #[serde(skip)]
    path: Option<PathBuf>,
}

impl Store {
    pub fn path() -> PathBuf {
        crate::config::config_dir().join("notifications.json")
    }

    pub fn load() -> Self {
        let path = Self::path();
        let mut store: Store = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        store.path = Some(path);
        store
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        match serde_json::to_string_pretty(self) {
            Ok(text) => {
                if let Err(e) = std::fs::write(path, text) {
                    tracing::warn!("could not save notifications: {e}");
                }
            }
            Err(e) => tracing::warn!("could not save notifications: {e}"),
        }
    }

    /// Newest first.
    pub fn items(&self) -> Vec<Notification> {
        self.items.iter().rev().cloned().collect()
    }

    pub fn unread(&self) -> usize {
        self.items.iter().filter(|n| !n.read).count()
    }

    /// Add a notification. An unread one of the same kind for the same session is replaced, so a session that
    /// finishes twice before the user looks shows once.
    pub fn add(&mut self, mut n: Notification) -> u64 {
        // Each decision stays; other kinds replace an unread one of the same session.
        if n.kind != Kind::Decision {
            self.items.retain(|o| !(o.session == n.session && o.kind == n.kind && !o.read));
        }
        self.next += 1;
        n.id = self.next;
        self.items.push(n);
        if self.items.len() > MAX_KEPT {
            let extra = self.items.len() - MAX_KEPT;
            self.items.drain(..extra);
        }
        self.save();
        self.next
    }

    /// Jarvis's summary for the newest "finished" or "failed" notification of a session.
    pub fn set_summary(&mut self, session: &str, summary: &str) {
        let summary = summary.trim();
        if summary.is_empty() {
            return;
        }
        if let Some(n) = self.items.iter_mut().rev().find(|n| n.session == session && matches!(n.kind, Kind::Finished | Kind::Failed)) {
            n.summary = Some(summary.to_string());
            self.save();
        }
    }

    /// Mark these as read; `None` marks all.
    pub fn mark_read(&mut self, ids: Option<&[u64]>) {
        let mut changed = false;
        for n in self.items.iter_mut().filter(|n| !n.read && ids.map_or(true, |ids| ids.contains(&n.id))) {
            n.read = true;
            changed = true;
        }
        if changed {
            self.save();
        }
    }

    /// A permission was answered (here or in OpenChamber): its notification is no longer needed.
    pub fn resolve_permission(&mut self, request: &str) -> bool {
        let before = self.items.len();
        self.items.retain(|n| n.request.as_deref() != Some(request));
        let changed = self.items.len() != before;
        if changed {
            self.save();
        }
        changed
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(kind: Kind, session: &str) -> Notification {
        Notification {
            id: 0,
            kind,
            session: session.into(),
            session_title: "billing-service work".into(),
            chat: "ses_chat".into(),
            text: "finished".into(),
            summary: None,
            request: (kind == Kind::Permission).then(|| format!("per_{session}")),
            time: 1,
            read: false,
        }
    }

    #[test]
    fn adds_replaces_reads_and_resolves() {
        let mut s = Store::default();
        let a = s.add(n(Kind::Finished, "a"));
        s.add(n(Kind::Permission, "b"));
        assert_eq!(s.unread(), 2);
        // A second finish of the same session replaces the unread one.
        let a2 = s.add(n(Kind::Finished, "a"));
        assert_ne!(a, a2);
        assert_eq!(s.items().len(), 2);
        assert_eq!(s.items()[0].id, a2, "newest first");

        s.set_summary("a", " Retries are configured per client. ");
        assert_eq!(s.items()[0].summary.as_deref(), Some("Retries are configured per client."));

        s.mark_read(Some(&[a2]));
        assert_eq!(s.unread(), 1);
        // Read ones are kept when the session finishes again.
        s.add(n(Kind::Finished, "a"));
        assert_eq!(s.items().len(), 3);

        assert!(s.resolve_permission("per_b"));
        assert!(!s.resolve_permission("per_b"));
        s.mark_read(None);
        assert_eq!(s.unread(), 0);
    }

    #[test]
    fn keeps_the_newest_fifty() {
        let mut s = Store::default();
        for i in 0..60 {
            s.add(n(Kind::Failed, &format!("s{i}")));
        }
        assert_eq!(s.items().len(), MAX_KEPT);
        assert_eq!(s.items()[0].session, "s59");
    }
}
