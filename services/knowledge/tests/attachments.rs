use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
};
use jarvis_knowledge::{api, store::Store};
use sqlx::{postgres::PgPoolOptions, Executor};
use tower::ServiceExt;
use uuid::Uuid;

#[tokio::test]
#[ignore = "requires the isolated PostgreSQL test runner"]
async fn chat_files_persist_and_cannot_cross_sessions() {
    let admin_url = std::env::var("JARVIS_KNOWLEDGE_TEST_DATABASE_URL").unwrap();
    let admin = PgPoolOptions::new()
        .max_connections(2)
        .connect(&admin_url)
        .await
        .unwrap();
    let name = format!("jarvis_attachment_test_{}", Uuid::new_v4().simple());
    admin
        .execute(format!("CREATE DATABASE {name}").as_str())
        .await
        .unwrap();
    let mut url = reqwest::Url::parse(&admin_url).unwrap();
    url.set_path(&name);
    let directory = tempfile::tempdir().unwrap();
    let store = Store::connect(url.as_str(), directory.path().into())
        .await
        .unwrap();
    let token = "attachment-test-token-at-least-24-characters";
    let router = api::router(store.clone(), token).unwrap();
    let bytes = b"# Fixture\nAttachment copper lantern evidence.";
    let form = format!("--fixture\r\nContent-Disposition: form-data; name=\"file\"; filename=\"Fixture.MD\"\r\nContent-Type: text/markdown\r\n\r\n{}\r\n--fixture--\r\n",std::str::from_utf8(bytes).unwrap());
    let response = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/chat/sessions/ses_fixture/attachments")
                .method("POST")
                .header("Authorization", format!("Bearer {token}"))
                .header("Content-Type", "multipart/form-data; boundary=fixture")
                .body(Body::from(form))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let row: serde_json::Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 65536).await.unwrap()).unwrap();
    assert_eq!(row["filename"], "Fixture.MD");
    assert!(!row["document_id"].is_null());
    let id = row["id"].as_str().unwrap();
    assert!(directory
        .path()
        .join("sessions/ses_fixture")
        .join(format!("{id}.md"))
        .is_file());
    for (session, status) in [
        ("ses_fixture", StatusCode::OK),
        ("ses_other", StatusCode::NOT_FOUND),
    ] {
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/v1/chat/sessions/{session}/attachments/{id}"))
                    .header("Authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), status);
        if status == StatusCode::OK {
            assert_eq!(
                &to_bytes(response.into_body(), 65536).await.unwrap()[..],
                bytes
            );
        }
    }
    let second = Store::connect(url.as_str(), directory.path().into())
        .await
        .unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM chat_attachments")
            .fetch_one(&second.pool)
            .await
            .unwrap(),
        1
    );
    second.pool.close().await;
    store.pool.close().await;
    admin
        .execute(format!("DROP DATABASE {name} WITH (FORCE)").as_str())
        .await
        .unwrap();
}
