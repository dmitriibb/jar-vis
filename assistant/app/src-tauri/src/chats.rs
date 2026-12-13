//! Jarvis chats: the OpenCode sessions Jar-vis creates for talking to Jarvis.
//!
//! They carry the session metadata `{"jarvis": {"role": "chat"}}` and the title prefix `jarvis - `, so they are
//! easy to tell apart in OpenCode and OpenChamber. Inside Jar-vis the prefix is dropped.

use serde_json::{Map, Value};

use crate::backend::{chat_metadata, display_title, prefixed_title, AgentBackend, SessionSummary};

/// `metadata` with `patch`'s keys merged into its `jarvis` object. Other keys are kept.
pub fn with_jarvis(metadata: &Value, patch: &Value) -> Value {
    let mut root = metadata.as_object().cloned().unwrap_or_default();
    let mut jarvis = root.get("jarvis").and_then(Value::as_object).cloned().unwrap_or_else(Map::new);
    if let Some(patch) = patch.as_object() {
        for (k, v) in patch {
            if v.is_null() {
                jarvis.remove(k);
            } else {
                jarvis.insert(k.clone(), v.clone());
            }
        }
    }
    root.insert("jarvis".into(), Value::Object(jarvis));
    Value::Object(root)
}

/// The Jarvis chats among `sessions`, with the prefix dropped from their titles.
pub fn chats_only(sessions: Vec<SessionSummary>) -> Vec<SessionSummary> {
    sessions
        .into_iter()
        .filter(SessionSummary::is_jarvis_chat)
        .map(|mut s| {
            s.title = s.title.as_deref().map(display_title).filter(|t| !t.is_empty()).map(str::to_string);
            s
        })
        .collect()
}

pub async fn list(backend: &dyn AgentBackend) -> anyhow::Result<Vec<SessionSummary>> {
    Ok(chats_only(backend.list_all_sessions().await?))
}

/// OpenCode named a session: if it is a Jarvis chat, put the prefix in front.
pub async fn prefix_if_chat(backend: &dyn AgentBackend, id: &str, title: &str) {
    let Some(prefixed) = prefixed_title(title) else { return };
    match backend.get_session(id).await {
        Ok(Some(s)) if s.is_jarvis_chat() => {
            if let Err(e) = backend.update_session(id, Some(&prefixed), None).await {
                tracing::warn!("could not prefix the title of chat {id}: {e:#}");
            }
        }
        Ok(_) => {}
        Err(e) => tracing::warn!("could not read session {id}: {e:#}"),
    }
}

/// Chats from before the mark existed (the `jarvis` agent, no Jarvis metadata) get the mark and the prefix.
pub async fn mark_old_chats(backend: &dyn AgentBackend) -> usize {
    let sessions = match backend.list_all_sessions().await {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!("could not list sessions to mark old chats: {e:#}");
            return 0;
        }
    };
    let mark = chat_metadata()["jarvis"].clone();
    let mut marked = 0;
    for s in sessions.iter().filter(|s| s.needs_chat_mark()) {
        let metadata = with_jarvis(&s.metadata, &mark);
        let title = s.title.as_deref().and_then(prefixed_title);
        match backend.update_session(&s.id, title.as_deref(), Some(&metadata)).await {
            Ok(()) => marked += 1,
            Err(e) => tracing::warn!("could not mark chat {}: {e:#}", s.id),
        }
    }
    if marked > 0 {
        tracing::info!("marked {marked} older Jarvis chats");
    }
    marked
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::PathBuf;

    #[test]
    fn merges_into_the_jarvis_key_only() {
        let base = json!({"other": {"x": 1}, "jarvis": {"managedBy": "ses_a"}});
        assert_eq!(
            with_jarvis(&base, &json!({"role": "chat"})),
            json!({"other": {"x": 1}, "jarvis": {"managedBy": "ses_a", "role": "chat"}})
        );
        assert_eq!(with_jarvis(&base, &json!({"managedBy": null})), json!({"other": {"x": 1}, "jarvis": {}}));
        assert_eq!(with_jarvis(&Value::Null, &json!({"role": "chat"})), chat_metadata());
    }

    #[test]
    fn lists_only_chats_without_the_prefix() {
        let s = |id: &str, title: Option<&str>, metadata: Value| SessionSummary {
            id: id.into(),
            title: title.map(str::to_string),
            directory: PathBuf::from("projects"),
            agent: Some("build".into()),
            model: None,
            updated: 0,
            metadata,
        };
        let out = chats_only(vec![
            s("a", Some("jarvis - investigating bug 123"), chat_metadata()),
            s("b", Some("fix the flaky test"), Value::Null),
            s("c", Some("jarvis - "), chat_metadata()),
            s("d", None, chat_metadata()),
            s("e", Some("billing work"), json!({"jarvis": {"managedBy": "a"}})),
        ]);
        let got: Vec<_> = out.iter().map(|s| (s.id.as_str(), s.title.as_deref())).collect();
        assert_eq!(got, vec![("a", Some("investigating bug 123")), ("c", None), ("d", None)]);
    }
}
