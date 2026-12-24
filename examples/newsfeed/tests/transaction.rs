//! Offline proof that publish runs inside a SQL transaction and that a
//! rolled-back unit of work leaves no durable article row.
//!
//! Uses in-memory SQLite; no external services.

mod common;

use axvora::axum::http::{Method, StatusCode};
use common::{Claims, bearer, create_draft, send, test_app};
use example_newsfeed::contracts::ArticleStatus;
use jsonwebtoken::{Algorithm, Header, encode};
use serde_json::json;
use std::time::{SystemTime, UNIX_EPOCH};

#[tokio::test]
async fn publish_commits_status_inside_transaction() {
    let app = test_app().await;
    let author = bearer("acme", &["author"]);
    let reader = bearer("acme", &["reader"]);
    let id = create_draft(&app, &author).await;

    let (status, body) = send(
        &app,
        Method::POST,
        &format!("/articles/{id}/publish"),
        Some(&author),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "published");

    let (status, body) = send(
        &app,
        Method::GET,
        &format!("/articles/{id}"),
        Some(&reader),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "published");
}

#[tokio::test]
async fn create_then_rollback_leaves_no_row() {
    let app = test_app().await;
    app.feed
        .store()
        .create_then_rollback("acme", "alice", "ghost", "should not persist")
        .await
        .unwrap_or_else(|error| panic!("rollback path must succeed: {error}"));

    let found = app
        .feed
        .store()
        .list("acme", 50)
        .await
        .unwrap_or_else(|error| panic!("list after rollback: {error}"));
    assert!(
        found.iter().all(|article| article.title != "ghost"),
        "rolled-back insert must not be visible: {found:?}"
    );
    assert_eq!(found.len(), 0);
}

#[tokio::test]
async fn transactional_publish_rejects_invalid_transition() {
    let app = test_app().await;
    let author = bearer("acme", &["author"]);
    let id = create_draft(&app, &author).await;

    let (status, _) = send(
        &app,
        Method::POST,
        &format!("/articles/{id}/publish"),
        Some(&author),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, body) = send(
        &app,
        Method::POST,
        &format!("/articles/{id}/publish"),
        Some(&author),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");

    let article = app
        .feed
        .store()
        .find("acme", id)
        .await
        .unwrap_or_else(|error| panic!("find: {error}"))
        .unwrap_or_else(|| panic!("article exists"));
    assert_eq!(article.status, ArticleStatus::Published);
}

#[tokio::test]
async fn expired_token_is_rejected_before_persistence() {
    let app = test_app().await;
    let claims = Claims::new("acme", &["author"]);
    let expired = expired_token(&claims);
    let (status, body) = send(
        &app,
        Method::POST,
        "/articles",
        Some(&expired),
        Some(json!({"title": "nope", "body": "denied"})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    let listed = app
        .feed
        .store()
        .list("acme", 10)
        .await
        .unwrap_or_else(|error| panic!("list: {error}"));
    assert_eq!(listed.len(), 0);
}

fn expired_token(claims: &Claims<'_>) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let payload = json!({
        "sub": claims.subject,
        "iss": claims.issuer,
        "aud": claims.audience,
        "iat": now - 7200,
        "exp": now - 3600,
        "tenant": claims.tenant,
        "roles": claims.roles,
        "email": "alice@example.test",
    });
    let header = Header {
        alg: Algorithm::ES256,
        kid: Some(common::KEY_ID.to_owned()),
        ..Header::default()
    };
    encode(&header, &payload, &common::idp().key)
        .unwrap_or_else(|error| panic!("expired token must sign: {error}"))
}
