//! Memory with real PostgreSQL and the local embedding model. Creates and drops
//! only a uniquely named test database. The model is cached in `.data/embed`
//! (or JARVIS_KNOWLEDGE_EMBED_DIR) and downloaded on the first run.
//! Run with: cargo test --test memory -- --ignored --nocapture
use std::path::PathBuf;

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
};
use jarvis_knowledge::{api, embed::Embedder, store::Store};
use serde_json::{json, Value};
use sqlx::{postgres::PgPoolOptions, Executor};
use tower::ServiceExt;
use uuid::Uuid;

const TOKEN: &str = "test-owner-token-at-least-24-characters";

fn keys(hits: &[jarvis_knowledge::memory::MemoryHit]) -> Vec<&str> {
    hits.iter().map(|h| h.key.as_str()).collect()
}

#[tokio::test]
#[ignore = "requires the development PostgreSQL container and downloads the embedding model once"]
async fn remember_search_by_meaning_correct_and_forget() {
    if let Err(error) = dotenvy::from_path(".env") {
        assert!(error.not_found(), "Could not load .env");
    }
    let admin_url = std::env::var("JARVIS_KNOWLEDGE_TEST_DATABASE_URL")
        .or_else(|_| std::env::var("JARVIS_KNOWLEDGE_DATABASE_URL"))
        .unwrap_or_else(|_| "postgres://jarvis:jarvis-dev-only@127.0.0.1:55432/jarvis_knowledge".into());
    let admin = PgPoolOptions::new()
        .max_connections(2)
        .connect(&admin_url)
        .await
        .expect("start docker compose up -d --wait first");
    let name = format!("jarvis_test_{}", Uuid::new_v4().simple());
    admin.execute(format!("CREATE DATABASE {name}").as_str()).await.unwrap();
    let mut url = reqwest::Url::parse(&admin_url).unwrap();
    url.set_path(&name);
    let temporary = tempfile::tempdir().unwrap();

    // Keywords only, before any model: a saved fact is found by its words.
    let plain = Store::connect(url.as_str(), temporary.path().into()).await.unwrap();
    plain
        .remember_tagged("team.billing-service", "Team Atlas owns the billing-service.", &["team".into()], "test")
        .await
        .unwrap();
    let hits = plain.search_memory("billing", 5, None).await.unwrap();
    assert_eq!(keys(&hits), ["team.billing-service"]);
    assert_eq!(hits[0].matched_by, "keyword");

    // With the model: the old fact is embedded and paraphrases find it.
    let dir = std::env::var("JARVIS_KNOWLEDGE_EMBED_DIR").map(PathBuf::from).unwrap_or_else(|_| ".data/embed".into());
    let embedder = tokio::task::spawn_blocking(move || Embedder::load(dir)).await.unwrap().unwrap();
    let store = Store::connect(url.as_str(), temporary.path().into()).await.unwrap();
    store.embedder.set(embedder).ok().unwrap();
    assert_eq!(store.backfill_embeddings().await.unwrap(), 1);
    store
        .remember_tagged("staging.refresh", "The staging database is refreshed every Monday night.", &[], "test")
        .await
        .unwrap();
    store
        .remember_tagged("preference.answers", "I prefer short answers that name their source.", &[], "test")
        .await
        .unwrap();

    let hits = store.search_memory("which group maintains the invoicing system?", 5, None).await.unwrap();
    println!("invoicing: {:?}", hits.iter().map(|h| (&h.key, h.score, &h.matched_by)).collect::<Vec<_>>());
    assert_eq!(hits.first().map(|h| h.key.as_str()), Some("team.billing-service"));
    assert_eq!(hits[0].matched_by, "meaning");

    let hits = store.search_memory("when does the test data get reset?", 5, None).await.unwrap();
    println!("reset: {:?}", hits.iter().map(|h| (&h.key, h.score, &h.matched_by)).collect::<Vec<_>>());
    assert_eq!(hits.first().map(|h| h.key.as_str()), Some("staging.refresh"));

    let hits = store.search_memory("what is the weather in Lisbon?", 5, None).await.unwrap();
    println!("unrelated: {:?}", hits.iter().map(|h| (&h.key, h.score, &h.matched_by)).collect::<Vec<_>>());
    assert!(hits.is_empty(), "an unrelated question finds nothing");

    let tagged = store.search_memory("billing", 5, Some("team")).await.unwrap();
    assert_eq!(keys(&tagged), ["team.billing-service"]);
    assert!(store.search_memory("staging", 5, Some("team")).await.unwrap().is_empty());

    // A correction replaces the fact under the same key.
    store
        .remember_tagged("team.billing-service", "Team Borealis owns the billing-service.", &["team".into()], "test")
        .await
        .unwrap();
    let hits = store.search_memory("who owns billing?", 5, None).await.unwrap();
    assert!(hits[0].text.contains("Borealis"));
    assert_eq!(store.list_memory(Some("team")).await.unwrap().len(), 1);

    // The memory MCP endpoint lists exactly the four memory tools.
    let router = api::router(store.clone(), TOKEN).unwrap();
    let rpc = |id: i32, method: &str, params: Value| {
        Request::builder()
            .method("POST")
            .uri("/memory/mcp")
            .header("Host", "127.0.0.1:47831")
            .header("Authorization", format!("Bearer {TOKEN}"))
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2025-03-26")
            .body(Body::from(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}).to_string()))
            .unwrap()
    };
    let init = json!({"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"jarvis-test","version":"1"}});
    assert_eq!(router.clone().oneshot(rpc(1, "initialize", init)).await.unwrap().status(), StatusCode::OK);
    let response = router.clone().oneshot(rpc(2, "tools/list", json!({}))).await.unwrap();
    let value: Value = serde_json::from_slice(&to_bytes(response.into_body(), 100_000).await.unwrap()).unwrap();
    let mut names: Vec<&str> = value["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    names.sort();
    assert_eq!(names, ["forget", "list_memory", "remember", "search_memory"]);
    let response = router
        .clone()
        .oneshot(rpc(3, "tools/call", json!({"name":"remember","arguments":{"text":"The on-call rotation changes on Wednesdays."}})))
        .await
        .unwrap();
    let value: Value = serde_json::from_slice(&to_bytes(response.into_body(), 100_000).await.unwrap()).unwrap();
    let saved: Value = serde_json::from_str(value["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(saved["key"], "the-on-call-rotation-changes-on");

    // Forgetting deletes it.
    assert!(store.forget_key("team.billing-service").await.unwrap());
    assert!(store.search_memory("who owns billing?", 5, None).await.unwrap().iter().all(|h| h.key != "team.billing-service"));
    assert!(!store.forget_key("team.billing-service").await.unwrap());

    plain.pool.close().await;
    store.pool.close().await;
    admin.execute(format!("DROP DATABASE {name} WITH (FORCE)").as_str()).await.unwrap();
    admin.close().await;
}

#[tokio::test]
#[ignore = "requires the development PostgreSQL container"]
async fn migrations_applied_with_other_line_endings_are_accepted() {
    use sha2::{Digest, Sha384};
    if let Err(error) = dotenvy::from_path(".env") {
        assert!(error.not_found(), "Could not load .env");
    }
    let admin_url = std::env::var("JARVIS_KNOWLEDGE_TEST_DATABASE_URL")
        .or_else(|_| std::env::var("JARVIS_KNOWLEDGE_DATABASE_URL"))
        .unwrap_or_else(|_| "postgres://jarvis:jarvis-dev-only@127.0.0.1:55432/jarvis_knowledge".into());
    let admin = PgPoolOptions::new().max_connections(2).connect(&admin_url).await.expect("start docker compose up -d --wait first");
    let name = format!("jarvis_test_{}", Uuid::new_v4().simple());
    admin.execute(format!("CREATE DATABASE {name}").as_str()).await.unwrap();
    let mut url = reqwest::Url::parse(&admin_url).unwrap();
    url.set_path(&name);
    let temporary = tempfile::tempdir().unwrap();
    let store = Store::connect(url.as_str(), temporary.path().into()).await.unwrap();

    // As if migration 2 had been applied from a checkout with the other line endings.
    let migration = sqlx::migrate!().iter().find(|m| m.version == 2).unwrap().sql.to_string();
    let other = if migration.contains("\r\n") { migration.replace("\r\n", "\n") } else { migration.replace('\n', "\r\n") };
    sqlx::query("UPDATE _sqlx_migrations SET checksum=$1 WHERE version=2")
        .bind(Sha384::digest(other.as_bytes()).as_slice())
        .execute(&store.pool)
        .await
        .unwrap();
    store.pool.close().await;
    let again = Store::connect(url.as_str(), temporary.path().into()).await.expect("the line-ending change is accepted");

    // A real change is still refused.
    sqlx::query("UPDATE _sqlx_migrations SET checksum=$1 WHERE version=2")
        .bind(Sha384::digest(b"something else").as_slice())
        .execute(&again.pool)
        .await
        .unwrap();
    again.pool.close().await;
    assert!(Store::connect(url.as_str(), temporary.path().into()).await.is_err());

    admin.execute(format!("DROP DATABASE {name} WITH (FORCE)").as_str()).await.unwrap();
    admin.close().await;
}

#[tokio::test]
#[ignore = "requires the development PostgreSQL container and downloads the embedding model once"]
async fn notes_are_searchable_and_follow_changes() {
    if let Err(error) = dotenvy::from_path(".env") {
        assert!(error.not_found(), "Could not load .env");
    }
    let admin_url = std::env::var("JARVIS_KNOWLEDGE_TEST_DATABASE_URL")
        .or_else(|_| std::env::var("JARVIS_KNOWLEDGE_DATABASE_URL"))
        .unwrap_or_else(|_| "postgres://jarvis:jarvis-dev-only@127.0.0.1:55432/jarvis_knowledge".into());
    let admin = PgPoolOptions::new().max_connections(2).connect(&admin_url).await.expect("start docker compose up -d --wait first");
    let name = format!("jarvis_test_{}", Uuid::new_v4().simple());
    admin.execute(format!("CREATE DATABASE {name}").as_str()).await.unwrap();
    let mut url = reqwest::Url::parse(&admin_url).unwrap();
    url.set_path(&name);
    let temporary = tempfile::tempdir().unwrap();
    let dir = std::env::var("JARVIS_KNOWLEDGE_EMBED_DIR").map(PathBuf::from).unwrap_or_else(|_| ".data/embed".into());
    let embedder = tokio::task::spawn_blocking(move || Embedder::load(dir)).await.unwrap().unwrap();
    let store = Store::connect(url.as_str(), temporary.path().into()).await.unwrap();
    store.embedder.set(embedder).ok().unwrap();

    let note = "# Monday\n- 09:10 — The order-service deploys only on Thursdays.\n- 11:30 — Lunch with Priya about the roadmap.\n";
    let stored = store.put_note("2026-12-07.md", note).await.unwrap();
    assert_eq!(stored.entries, 2);
    assert_eq!(store.note_files().await.unwrap()[0].hash, stored.hash);

    // By meaning, next to facts; a tag filter leaves notes out.
    let (facts, notes) = store.search_memory_and_notes("when can we release the ordering system?", 5, None).await.unwrap();
    println!("release: {:?}", notes.iter().map(|n| (&n.text, n.score, &n.matched_by)).collect::<Vec<_>>());
    assert!(facts.is_empty());
    assert!(notes.first().is_some_and(|n| n.text.contains("Thursdays") && n.file == "2026-12-07.md"));
    assert_eq!(notes[0].heading.as_deref(), Some("Monday"));
    let (_, notes) = store.search_memory_and_notes("Priya", 5, None).await.unwrap();
    assert!(notes.first().is_some_and(|n| n.text.contains("Priya") && n.matched_by != "meaning"));
    let (_, notes) = store.search_memory_and_notes("Priya", 5, Some("team")).await.unwrap();
    assert!(notes.is_empty());

    // Through the API, as Desktop syncs it: a changed note replaces its entries.
    let router = api::router(store.clone(), TOKEN).unwrap();
    let call = |method: &str, uri: &str, body: Value| {
        Request::builder()
            .method(method)
            .uri(uri)
            .header("Authorization", format!("Bearer {TOKEN}"))
            .header("Content-Type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    let changed = "- 09:10 — The order-service deploys on Tuesdays now.\n";
    let response = router.clone().oneshot(call("POST", "/v1/notes", json!({"file":"2026-12-07.md","text":changed}))).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let (_, notes) = store.search_memory_and_notes("order-service deploy day", 5, None).await.unwrap();
    assert_eq!(notes.len(), 1);
    assert!(notes[0].text.contains("Tuesdays"));
    let response = router.clone().oneshot(call("POST", "/v1/notes", json!({"file":"../escape.md","text":"x"}))).await.unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let response = router.clone().oneshot(call("GET", "/v1/notes", Value::Null)).await.unwrap();
    let list: Value = serde_json::from_slice(&to_bytes(response.into_body(), 100_000).await.unwrap()).unwrap();
    assert_eq!(list[0]["file"], "2026-12-07.md");
    assert_eq!(list[0]["entries"], 1);

    // Deleting the file removes its entries.
    let response = router.clone().oneshot(call("POST", "/v1/notes/delete", json!({"file":"2026-12-07.md"}))).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let (_, notes) = store.search_memory_and_notes("order-service", 5, None).await.unwrap();
    assert!(notes.is_empty());
    assert!(store.note_files().await.unwrap().is_empty());

    store.pool.close().await;
    admin.execute(format!("DROP DATABASE {name} WITH (FORCE)").as_str()).await.unwrap();
    admin.close().await;
}

#[tokio::test]
#[ignore = "requires the development PostgreSQL container and downloads the embedding model once"]
async fn memory_api_lists_searches_and_forgets() {
    if let Err(error) = dotenvy::from_path(".env") {
        assert!(error.not_found(), "Could not load .env");
    }
    let admin_url = std::env::var("JARVIS_KNOWLEDGE_TEST_DATABASE_URL")
        .or_else(|_| std::env::var("JARVIS_KNOWLEDGE_DATABASE_URL"))
        .unwrap_or_else(|_| "postgres://jarvis:jarvis-dev-only@127.0.0.1:55432/jarvis_knowledge".into());
    let admin = PgPoolOptions::new().max_connections(2).connect(&admin_url).await.expect("start docker compose up -d --wait first");
    let name = format!("jarvis_test_{}", Uuid::new_v4().simple());
    admin.execute(format!("CREATE DATABASE {name}").as_str()).await.unwrap();
    let mut url = reqwest::Url::parse(&admin_url).unwrap();
    url.set_path(&name);
    let temporary = tempfile::tempdir().unwrap();
    let dir = std::env::var("JARVIS_KNOWLEDGE_EMBED_DIR").map(PathBuf::from).unwrap_or_else(|_| ".data/embed".into());
    let embedder = tokio::task::spawn_blocking(move || Embedder::load(dir)).await.unwrap().unwrap();
    let store = Store::connect(url.as_str(), temporary.path().into()).await.unwrap();
    store.embedder.set(embedder).ok().unwrap();
    store.remember_tagged("billing-owner", "Team Atlas owns the billing-service.", &["team".into()], "test").await.unwrap();
    store.remember("standup", "The daily standup is at 09:30.", "test").await.unwrap();

    let router = api::router(store.clone(), TOKEN).unwrap();
    let call = |method: &str, uri: &str, body: Value| {
        Request::builder()
            .method(method)
            .uri(uri)
            .header("Authorization", format!("Bearer {TOKEN}"))
            .header("Content-Type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    let json_of = |response: axum::response::Response| async move {
        serde_json::from_slice::<Value>(&to_bytes(response.into_body(), 100_000).await.unwrap()).unwrap()
    };

    // All facts, newest first, with the total; a tag narrows the list.
    let list = json_of(router.clone().oneshot(call("GET", "/v1/memory", Value::Null)).await.unwrap()).await;
    assert_eq!(list["total"], 2);
    assert_eq!(list["facts"][0]["key"], "standup");
    let tagged = json_of(router.clone().oneshot(call("GET", "/v1/memory?tag=team", Value::Null)).await.unwrap()).await;
    assert_eq!(tagged["facts"].as_array().unwrap().len(), 1);
    assert_eq!(tagged["facts"][0]["tags"][0], "team");

    // Search by meaning, as the agent does.
    let found = json_of(router.clone().oneshot(call("POST", "/v1/memory/search", json!({"query":"who is responsible for invoices?"}))).await.unwrap()).await;
    assert_eq!(found["facts"][0]["key"], "billing-owner");
    let response = router.clone().oneshot(call("POST", "/v1/memory/search", json!({"query":"  "}))).await.unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    // Edit: new text and tags under the same key, found by the new meaning; an unknown key is not created.
    let edited = json_of(router.clone().oneshot(call("POST", "/v1/memory/update", json!({"key":"standup","text":"The daily standup moved to 10:00.","tags":["Team","routine"]}))).await.unwrap()).await;
    assert_eq!(edited["updated"], true);
    assert_eq!(edited["fact"]["text"], "The daily standup moved to 10:00.");
    assert_eq!(edited["fact"]["tags"], json!(["team", "routine"]));
    let found = json_of(router.clone().oneshot(call("POST", "/v1/memory/search", json!({"query":"what time is the morning meeting now?"}))).await.unwrap()).await;
    assert_eq!(found["facts"][0]["text"], "The daily standup moved to 10:00.");
    let missing = json_of(router.clone().oneshot(call("POST", "/v1/memory/update", json!({"key":"nope","text":"x"}))).await.unwrap()).await;
    assert_eq!(missing["updated"], false);
    let response = router.clone().oneshot(call("POST", "/v1/memory/update", json!({"key":"standup","text":"  "}))).await.unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(store.count_facts().await.unwrap(), 2);

    // Forget by key; a second time finds nothing.
    let forgot = json_of(router.clone().oneshot(call("POST", "/v1/memory/forget", json!({"key":"billing-owner"}))).await.unwrap()).await;
    assert_eq!(forgot["forgotten"], true);
    let forgot = json_of(router.clone().oneshot(call("POST", "/v1/memory/forget", json!({"key":"billing-owner"}))).await.unwrap()).await;
    assert_eq!(forgot["forgotten"], false);
    let list = json_of(router.clone().oneshot(call("GET", "/v1/memory", Value::Null)).await.unwrap()).await;
    assert_eq!(list["total"], 1);

    // The token is required.
    let response = router
        .clone()
        .oneshot(Request::builder().uri("/v1/memory").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    store.pool.close().await;
    admin.execute(format!("DROP DATABASE {name} WITH (FORCE)").as_str()).await.unwrap();
    admin.close().await;
}
