//! Mail is delivered through the replaceable `Transport` contract.

mod common;

use axvora::axum::http::Method;
use common::{bearer, create_draft, send, test_app};

#[tokio::test]
async fn mail_is_captured_by_the_memory_transport_only_on_publish() {
    let app = test_app().await;
    let author = bearer("acme", &["author"]);
    let id = create_draft(&app, &author).await;
    assert!(app.transport.is_empty(), "drafts must not send mail");

    let reader = bearer("acme", &["reader"]);
    let _ = send(
        &app,
        Method::GET,
        &format!("/articles/{id}"),
        Some(&reader),
        None,
    )
    .await;
    assert!(app.transport.is_empty(), "reads must not send mail");

    let (status, _) = send(
        &app,
        Method::POST,
        &format!("/articles/{id}/publish"),
        Some(&author),
        None,
    )
    .await;
    assert_eq!(status, axvora::axum::http::StatusCode::OK);

    let deliveries = app.transport.delivered();
    assert_eq!(deliveries.len(), 1, "publishing sends exactly one email");
    let delivery = &deliveries[0];
    assert_eq!(delivery.recipient, "alice@example.test");
    assert_eq!(delivery.tenant.as_deref(), Some("acme"));
    assert!(
        delivery
            .subject
            .as_deref()
            .unwrap_or_default()
            .contains("Release notes")
    );
    assert!(delivery.body.contains("alice published"));
}
