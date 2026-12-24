//! Full-trust composition: Real OIDC → AuthN → Identity → AuthZ → Tenant →
//! Use case → Repository → Transaction → Real PostgreSQL.
//!
//! Ignored by default. Requires disposable services and:
//! - `AXVORA_TEST_POSTGRES_URL`
//! - `AXVORA_DATABASE_TLS_MODE=disabled` (loopback throwaway only)
//! - `AXVORA_TEST_OIDC_ISSUER`, `AXVORA_TEST_OIDC_AUDIENCE`
//! - Either pre-issued tokens:
//!   - `AXVORA_TEST_OIDC_TOKEN_AUTHOR` (tenant A, roles include author)
//!   - `AXVORA_TEST_OIDC_TOKEN_READER` (tenant A, reader)
//!   - `AXVORA_TEST_OIDC_TOKEN_TENANT_B` (tenant B, author)
//!   - `AXVORA_TEST_OIDC_JWKS_JSON` (or discovery via oidc-http + issuer)
//! - Or Keycloak password-grant credentials (see `scripts/run-live-trust-chain.sh`)
//!   that mint the tokens above before the suite runs.
//!
//! Run:
//! ```sh
//! cargo test -p example-newsfeed --features postgres,oidc-http \
//!   --test live_trust_chain -- --ignored --test-threads=1
//! ```

#![cfg(all(feature = "postgres", feature = "oidc-http"))]

use std::{path::Path, sync::Arc, time::Duration};

use sqlx::Acquire;

use axvora::{
    axum::{
        Router,
        body::Body,
        http::{Method, Request, StatusCode},
    },
    database::{
        DatabaseConfig, DatabaseHandle, DatabaseId, DatabaseTlsMode, DatabaseTransaction,
        ProviderRegistry,
        postgres::{PostgresDatabase, PostgresProvider},
    },
    notifications::{MemoryTransport, Transport},
};
use example_newsfeed::{
    AppState, Authenticator, FeedService, Mailer, OidcSettings, SharedTokenTransport,
    UnavailableTokenTransport, authz, build_router,
    master_data_postgres::PostgresArticleRepository,
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

fn required(name: &str) -> Result<String, String> {
    std::env::var(name).map_err(|_| format!("{name} must be set for live_trust_chain"))
}

fn optional(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

async fn jwks_for_issuer(issuer: &str) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
    if let Some(json) = optional("AXVORA_TEST_OIDC_JWKS_JSON") {
        return Ok(json);
    }
    let discovery_url = format!(
        "{}/.well-known/openid-configuration",
        issuer.trim_end_matches('/')
    );
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()?;
    let discovery: Value = client
        .get(&discovery_url)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let jwks_uri = discovery
        .get("jwks_uri")
        .and_then(Value::as_str)
        .ok_or("discovery missing jwks_uri")?;
    let jwks: Value = client
        .get(jwks_uri)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(jwks.to_string())
}

struct LiveApp {
    router: Router,
    feed: FeedService,
    handle: DatabaseHandle,
}

async fn live_app() -> Result<LiveApp, Box<dyn std::error::Error + Send + Sync>> {
    let postgres_url = required("AXVORA_TEST_POSTGRES_URL")?;
    let issuer = required("AXVORA_TEST_OIDC_ISSUER")?;
    let audience = required("AXVORA_TEST_OIDC_AUDIENCE")?;
    let jwks_json = jwks_for_issuer(&issuer).await?;

    let mut registry = ProviderRegistry::new();
    registry.register(PostgresProvider)?;
    let mut config = DatabaseConfig::new(DatabaseId::new("newsfeed-live")?, postgres_url)?;
    config.max_connections = 5;
    config.tls_mode = match optional("AXVORA_DATABASE_TLS_MODE")
        .as_deref()
        .unwrap_or("disabled")
    {
        "disabled" => DatabaseTlsMode::Disabled,
        "prefer" => DatabaseTlsMode::Prefer,
        "require" => DatabaseTlsMode::Require,
        "verify-ca" => DatabaseTlsMode::VerifyCertificate,
        _ => DatabaseTlsMode::DriverDefault,
    };
    let engine = registry.connect(&config).await?;
    engine.health_check().await?;
    let handle = DatabaseHandle::new(engine);
    let pool = handle
        .engine()
        .native_handle()
        .downcast_ref::<PostgresDatabase>()
        .ok_or("expected postgres engine")?
        .pool()
        .clone();

    let migrations = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations/postgres");
    axvora::database::postgres::run_migrations(&pool, &migrations).await?;

    // Isolate this run: wipe articles so assertions are deterministic.
    sqlx::query("DELETE FROM articles").execute(&pool).await?;

    let auth = Arc::new(Authenticator::new(OidcSettings {
        issuer: issuer.clone(),
        audience: audience.clone(),
        jwks_json,
        client_id: optional("AXVORA_TEST_OIDC_CLIENT_ID").unwrap_or_else(|| "newsfeed".into()),
        redirect_uri: "https://app.example.test/callback".into(),
        authorization_endpoint: format!(
            "{}/protocol/openid-connect/auth",
            issuer.trim_end_matches('/')
        ),
        token_endpoint: format!(
            "{}/protocol/openid-connect/token",
            issuer.trim_end_matches('/')
        ),
    })?);

    let transport = Arc::new(MemoryTransport::new());
    let feed = FeedService::new(Arc::new(PostgresArticleRepository::new(
        pool,
        handle.clone(),
    )));
    let state = AppState::new(
        auth,
        authz::policy(),
        feed.clone(),
        Mailer::new(Arc::clone(&transport) as Arc<dyn Transport>),
        SharedTokenTransport::new(Arc::new(UnavailableTokenTransport)),
    );
    Ok(LiveApp {
        router: build_router(state),
        feed,
        handle,
    })
}

async fn send(
    app: &LiveApp,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> Result<(StatusCode, Value), Box<dyn std::error::Error + Send + Sync>> {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    let body = match body {
        Some(value) => {
            builder = builder.header("content-type", "application/json");
            Body::from(value.to_string())
        }
        None => Body::empty(),
    };
    let request = builder.body(body)?;
    let response = app.router.clone().oneshot(request).await?;
    let status = response.status();
    let bytes = response.into_body().collect().await?.to_bytes();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()))
    };
    Ok((status, value))
}

fn token(name: &str) -> Result<String, String> {
    required(name)
}

#[tokio::test]
#[ignore = "requires disposable Keycloak + PostgreSQL (see scripts/run-live-trust-chain.sh)"]
async fn happy_path_oidc_to_postgres_publish()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let app = live_app().await?;
    let author = token("AXVORA_TEST_OIDC_TOKEN_AUTHOR")?;
    let reader = token("AXVORA_TEST_OIDC_TOKEN_READER")?;

    let (status, article) = send(
        &app,
        Method::POST,
        "/articles",
        Some(&author),
        Some(json!({"title": "Trust chain", "body": "OIDC to Postgres"})),
    )
    .await?;
    assert_eq!(status, StatusCode::CREATED, "{article}");
    let id = article["id"].as_i64().ok_or("missing id")?;

    let (status, published) = send(
        &app,
        Method::POST,
        &format!("/articles/{id}/publish"),
        Some(&author),
        None,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "{published}");
    assert_eq!(published["status"], "published");

    let (status, viewed) = send(
        &app,
        Method::GET,
        &format!("/articles/{id}"),
        Some(&reader),
        None,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "{viewed}");
    assert_eq!(viewed["title"], "Trust chain");
    Ok(())
}

#[tokio::test]
#[ignore = "requires disposable Keycloak + PostgreSQL"]
async fn live_rejects_wrong_audience_token() -> Result<(), Box<dyn std::error::Error + Send + Sync>>
{
    let app = live_app().await?;
    // Require an explicitly minted wrong-audience token. An unset env var must
    // not count as PASS (zero-assertion skip is not evidence).
    let bad = required("AXVORA_TEST_OIDC_TOKEN_WRONG_AUD")?;
    let (status, body) = send(
        &app,
        Method::POST,
        "/articles",
        Some(&bad),
        Some(json!({"title": "nope", "body": "denied"})),
    )
    .await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    Ok(())
}

#[tokio::test]
#[ignore = "requires disposable Keycloak + PostgreSQL"]
async fn live_cross_tenant_read_is_not_found()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let app = live_app().await?;
    let author_a = token("AXVORA_TEST_OIDC_TOKEN_AUTHOR")?;
    let author_b = token("AXVORA_TEST_OIDC_TOKEN_TENANT_B")?;

    let (status, article) = send(
        &app,
        Method::POST,
        "/articles",
        Some(&author_a),
        Some(json!({"title": "tenant-a only", "body": "secret"})),
    )
    .await?;
    assert_eq!(status, StatusCode::CREATED, "{article}");
    let id = article["id"].as_i64().ok_or("missing id")?;

    let (status, body) = send(
        &app,
        Method::GET,
        &format!("/articles/{id}"),
        Some(&author_b),
        None,
    )
    .await?;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    Ok(())
}

#[tokio::test]
#[ignore = "requires disposable Keycloak + PostgreSQL"]
async fn live_transaction_rollback_leaves_no_row()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let app = live_app().await?;
    let before = app.feed.store().list("acme", 100).await?.len();

    app.feed
        .store()
        .create_then_rollback("acme", "alice", "rolled-back", "must not persist")
        .await?;

    let after = app.feed.store().list("acme", 100).await?;
    assert_eq!(after.len(), before);
    assert!(after.iter().all(|row| row.title != "rolled-back"));

    // Pool identity is stable across transactional work.
    let identity = app.handle.identity();
    let tx = app.handle.begin_transaction().await?;
    assert_eq!(
        DatabaseTransaction::database_identity(tx.as_ref()),
        Some(identity)
    );
    tx.rollback().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires disposable Keycloak + PostgreSQL"]
async fn live_resource_authz_denies_reader_publish()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let app = live_app().await?;
    let author = token("AXVORA_TEST_OIDC_TOKEN_AUTHOR")?;
    let reader = token("AXVORA_TEST_OIDC_TOKEN_READER")?;

    let (status, article) = send(
        &app,
        Method::POST,
        "/articles",
        Some(&author),
        Some(json!({"title": "draft", "body": "body"})),
    )
    .await?;
    assert_eq!(status, StatusCode::CREATED, "{article}");
    let id = article["id"].as_i64().ok_or("missing id")?;

    let (status, body) = send(
        &app,
        Method::POST,
        &format!("/articles/{id}/publish"),
        Some(&reader),
        None,
    )
    .await?;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    Ok(())
}

/// Connection-pool isolation in the coherent OIDC→Postgres app:
/// 1. Distinct `DatabaseHandle` identities for independent pools.
/// 2. Uncommitted work on pool A is invisible to pool B (READ COMMITTED).
/// 3. Session `application_name` set on a checked-out connection does not leak
///    to the next checkout from the same pool after release.
#[tokio::test]
#[ignore = "requires disposable Keycloak + PostgreSQL"]
async fn live_pool_isolation_across_handles_and_checkouts()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let app = live_app().await?;
    let postgres_url = required("AXVORA_TEST_POSTGRES_URL")?;

    // Second independent pool/handle to the same database.
    let mut registry = ProviderRegistry::new();
    registry.register(PostgresProvider)?;
    let mut config =
        DatabaseConfig::new(DatabaseId::new("newsfeed-live-b")?, postgres_url.clone())?;
    config.max_connections = 2;
    config.tls_mode = DatabaseTlsMode::Disabled;
    let engine_b = registry.connect(&config).await?;
    let handle_b = DatabaseHandle::new(engine_b);
    let pool_b = handle_b
        .engine()
        .native_handle()
        .downcast_ref::<PostgresDatabase>()
        .ok_or("expected postgres engine B")?
        .pool()
        .clone();

    assert_ne!(
        app.handle.identity(),
        handle_b.identity(),
        "independent pools must have distinct DatabaseHandle identities"
    );

    let marker = format!("pool-isol-{}", uuid_lite());
    let mut tx_a = app.handle.begin_transaction().await?;
    let conn_a = tx_a
        .native_connection()
        .downcast_mut::<sqlx::PgConnection>()
        .ok_or("postgres connection mismatch on pool A")?;
    sqlx::query(
        "INSERT INTO articles (tenant, author, title, body, status, created_at)
         VALUES ($1, $2, $3, $4, $5, EXTRACT(EPOCH FROM NOW())::BIGINT)",
    )
    .bind("acme")
    .bind("pool-isol")
    .bind(&marker)
    .bind("uncommitted on pool A")
    .bind("draft")
    .execute(&mut *conn_a)
    .await?;

    // Pool B must not observe A's uncommitted insert.
    let visible: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::BIGINT FROM articles WHERE tenant = $1 AND title = $2",
    )
    .bind("acme")
    .bind(&marker)
    .fetch_one(&pool_b)
    .await?;
    assert_eq!(
        visible, 0,
        "pool B saw uncommitted insert from pool A (pool isolation broken)"
    );
    assert_eq!(
        DatabaseTransaction::database_identity(tx_a.as_ref()),
        Some(app.handle.identity())
    );
    assert_ne!(
        DatabaseTransaction::database_identity(tx_a.as_ref()),
        Some(handle_b.identity())
    );
    tx_a.rollback().await?;

    // Session state must not leak across checkouts on the same physical
    // connection. Use max_connections=1 so acquire/release cannot dodge
    // DISCARD ALL by handing out a different idle backend.
    let mut registry_s = ProviderRegistry::new();
    registry_s.register(PostgresProvider)?;
    let mut config_s =
        DatabaseConfig::new(DatabaseId::new("newsfeed-live-session")?, postgres_url)?;
    config_s.max_connections = 1;
    config_s.tls_mode = DatabaseTlsMode::Disabled;
    let engine_s = registry_s.connect(&config_s).await?;
    let pool_s = engine_s
        .native_handle()
        .downcast_ref::<PostgresDatabase>()
        .ok_or("expected postgres engine for session probe")?
        .pool()
        .clone();
    {
        let mut conn = pool_s.acquire().await?;
        sqlx::query("SELECT set_config('application_name', $1, false)")
            .bind("axvora-pool-isol-probe")
            .execute(&mut *conn)
            .await?;
        let name: String = sqlx::query_scalar("SELECT current_setting('application_name')")
            .fetch_one(&mut *conn)
            .await?;
        assert_eq!(name, "axvora-pool-isol-probe");
        // conn dropped → returned to pool → after_release DISCARD ALL
    }
    {
        let mut conn = pool_s.acquire().await?;
        let name: String = sqlx::query_scalar("SELECT current_setting('application_name')")
            .fetch_one(&mut *conn)
            .await?;
        assert_ne!(
            name, "axvora-pool-isol-probe",
            "application_name leaked across pool checkouts (session isolation broken): {name}"
        );
        // Previously prepared SQL must still work inside a transaction after
        // DISCARD ALL (requires client statement-cache clear on release).
        let mut tx = conn.begin().await?;
        let inside: String = sqlx::query_scalar("SELECT current_setting('application_name')")
            .fetch_one(&mut *tx)
            .await?;
        assert_ne!(inside, "axvora-pool-isol-probe");
        tx.rollback().await?;
    }
    engine_s.shutdown().await;

    // Still invisible after rollback.
    let after: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::BIGINT FROM articles WHERE tenant = $1 AND title = $2",
    )
    .bind("acme")
    .bind(&marker)
    .fetch_one(&pool_b)
    .await?;
    assert_eq!(after, 0);
    Ok(())
}

fn uuid_lite() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{nanos:x}")
}
