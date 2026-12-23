//! Authentication and explicit-authorization scenarios.

mod common;

use axvora::axum::http::{Method, StatusCode};
use common::{Claims, bearer, create_draft, send, test_app, token};
use serde_json::json;

#[tokio::test]
async fn authenticated_author_publishes_and_reader_reads() {
    let app = test_app().await;
    let author = bearer("acme", &["author"]);
    let id = create_draft(&app, &author).await;

    let (status, published) = send(
        &app,
        Method::POST,
        &format!("/articles/{id}/publish"),
        Some(&author),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{published}");
    assert_eq!(published["status"], "published");

    let reader = bearer("acme", &["reader"]);
    let (status, read) = send(
        &app,
        Method::GET,
        &format!("/articles/{id}"),
        Some(&reader),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{read}");
    assert_eq!(read["title"], "Release notes");
}

#[tokio::test]
async fn unauthenticated_and_invalid_tokens_are_rejected() {
    let app = test_app().await;

    let (status, _) = send(&app, Method::GET, "/articles", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _) = send(&app, Method::GET, "/articles", Some("garbage"), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Valid signature, wrong issuer and audience: still rejected.
    let wrong_issuer = token(&Claims {
        issuer: "https://attacker.example.test",
        ..Claims::new("acme", &["reader"])
    });
    let (status, _) = send(&app, Method::GET, "/articles", Some(&wrong_issuer), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let wrong_audience = token(&Claims {
        audience: "some-other-api",
        ..Claims::new("acme", &["reader"])
    });
    let (status, _) = send(&app, Method::GET, "/articles", Some(&wrong_audience), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn unauthorized_roles_are_denied_by_default() {
    let app = test_app().await;
    let author = bearer("acme", &["author"]);
    let id = create_draft(&app, &author).await;

    // A reader may read but not publish or write.
    let reader = bearer("acme", &["reader"]);
    let (status, _) = send(
        &app,
        Method::POST,
        &format!("/articles/{id}/publish"),
        Some(&reader),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _) = send(
        &app,
        Method::POST,
        "/articles",
        Some(&reader),
        Some(json!({"title": "Nope", "body": "Nope"})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // A principal with no known role is denied even for reads.
    let unknown = bearer("acme", &["contractor"]);
    let (status, _) = send(&app, Method::GET, "/articles", Some(&unknown), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn cross_tenant_access_is_rejected_without_leaking() {
    let app = test_app().await;
    let acme_author = bearer("acme", &["author"]);
    let id = create_draft(&app, &acme_author).await;

    let globex_reader = bearer("globex", &["reader"]);
    let (status, body) = send(
        &app,
        Method::GET,
        &format!("/articles/{id}"),
        Some(&globex_reader),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

    let globex_author = bearer("globex", &["author"]);
    let (status, _) = send(
        &app,
        Method::POST,
        &format!("/articles/{id}/publish"),
        Some(&globex_author),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, listed) = send(&app, Method::GET, "/articles", Some(&globex_reader), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listed, json!([]), "another tenant's rows must not appear");

    // No tenant claim: fail closed instead of using a default scope.
    let tenantless = token(&Claims {
        tenant: "",
        ..Claims::new("", &["author"])
    });
    let (status, _) = send(&app, Method::GET, "/articles", Some(&tenantless), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn moderator_can_hide_and_restore_but_author_cannot_moderate() {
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

    let (status, _) = send(
        &app,
        Method::POST,
        &format!("/articles/{id}/moderate"),
        Some(&author),
        Some(json!({"hide": true})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let moderator = bearer("acme", &["moderator"]);
    let (status, hidden) = send(
        &app,
        Method::POST,
        &format!("/articles/{id}/moderate"),
        Some(&moderator),
        Some(json!({"hide": true})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{hidden}");
    assert_eq!(hidden["status"], "hidden");

    let (status, restored) = send(
        &app,
        Method::POST,
        &format!("/articles/{id}/moderate"),
        Some(&moderator),
        Some(json!({"hide": false})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{restored}");
    assert_eq!(restored["status"], "published");
}
