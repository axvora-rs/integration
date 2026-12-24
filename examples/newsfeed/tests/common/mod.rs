//! Shared harness for the newsfeed integration tests.
//!
//! Tokens are signed with an ephemeral in-process EC key and verified by the
//! real `OidcVerifier`; persistence is SQLite in memory and mail is captured by
//! `MemoryTransport`. No network or external services.
//!
//! Each test binary compiles its own copy of this module and uses a subset of
//! the helpers, so unused items are expected here.
#![allow(dead_code)]

use std::{
    path::Path,
    sync::{Arc, LazyLock},
    time::{SystemTime, UNIX_EPOCH},
};

use aws_lc_rs::{
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair},
};
use axvora::{
    auth::TokenTransport,
    axum::{
        Router,
        body::Body,
        http::{Method, Request, StatusCode},
    },
    database::{
        DatabaseConfig, DatabaseId, ProviderRegistry,
        sqlite::{SqliteDatabase, SqliteProvider},
    },
    notifications::{MemoryTransport, Transport},
};
use base64ct::{Base64UrlUnpadded, Encoding};
use example_newsfeed::{
    AppState, Authenticator, FeedService, Mailer, OidcSettings, SharedTokenTransport,
    UnavailableTokenTransport, authz, build_router, master_data::ArticleRepository,
};
use http_body_util::BodyExt;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use serde_json::{Value, json};
use tower::ServiceExt;

pub const ISSUER: &str = "https://issuer.example.test";
pub const AUDIENCE: &str = "newsfeed-api";
pub const KEY_ID: &str = "test-key";

pub struct TestIdp {
    pub key: EncodingKey,
    pub jwks: String,
}

static IDP: LazyLock<TestIdp> = LazyLock::new(|| {
    let rng = SystemRandom::new();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng)
        .unwrap_or_else(|error| panic!("ephemeral EC key must be generated: {error:?}"));
    let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8.as_ref())
        .unwrap_or_else(|error| panic!("ephemeral EC key must load: {error:?}"));
    let public = pair.public_key().as_ref();
    let x = Base64UrlUnpadded::encode_string(&public[1..33]);
    let y = Base64UrlUnpadded::encode_string(&public[33..65]);
    TestIdp {
        key: EncodingKey::from_ec_der(pkcs8.as_ref()),
        jwks: format!(
            r#"{{"keys":[{{"kty":"EC","kid":"{KEY_ID}","use":"sig","alg":"ES256","crv":"P-256","x":"{x}","y":"{y}"}}]}}"#
        ),
    }
});

pub fn idp() -> &'static TestIdp {
    &IDP
}

pub struct Claims<'a> {
    pub tenant: &'a str,
    pub roles: &'a [&'a str],
    pub issuer: &'a str,
    pub audience: &'a str,
    pub subject: &'a str,
    pub nonce: Option<&'a str>,
}

impl<'a> Claims<'a> {
    pub fn new(tenant: &'a str, roles: &'a [&'a str]) -> Self {
        Self {
            tenant,
            roles,
            issuer: ISSUER,
            audience: AUDIENCE,
            subject: "alice",
            nonce: None,
        }
    }
}

pub fn token(claims: &Claims<'_>) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let mut payload = json!({
        "sub": claims.subject,
        "iss": claims.issuer,
        "aud": claims.audience,
        "iat": now,
        "exp": now + 3600,
        "tenant": claims.tenant,
        "roles": claims.roles,
        "email": "alice@example.test",
    });
    if let Some(nonce) = claims.nonce {
        payload["nonce"] = json!(nonce);
    }
    let header = Header {
        alg: Algorithm::ES256,
        kid: Some(KEY_ID.to_owned()),
        ..Header::default()
    };
    encode(&header, &payload, &idp().key)
        .unwrap_or_else(|error| panic!("test token must be signed: {error}"))
}

pub fn bearer(tenant: &str, roles: &[&str]) -> String {
    token(&Claims::new(tenant, roles))
}

pub struct TestApp {
    pub router: Router,
    pub transport: Arc<MemoryTransport>,
    pub feed: FeedService,
}

pub async fn test_app() -> TestApp {
    test_app_with(Arc::new(UnavailableTokenTransport)).await
}

pub async fn test_app_with(token_transport: Arc<dyn TokenTransport>) -> TestApp {
    let mut registry = ProviderRegistry::new();
    registry
        .register(SqliteProvider)
        .unwrap_or_else(|error| panic!("sqlite provider must register: {error}"));
    let mut config = DatabaseConfig::new(
        DatabaseId::new("newsfeed-test").unwrap_or_else(|error| panic!("valid id: {error}")),
        "sqlite::memory:",
    )
    .unwrap_or_else(|error| panic!("sqlite config must be valid: {error}"));
    config.max_connections = 1;
    let engine = registry
        .connect(&config)
        .await
        .unwrap_or_else(|error| panic!("in-memory sqlite must connect: {error}"));
    let pool = engine
        .native_handle()
        .downcast_ref::<SqliteDatabase>()
        .unwrap_or_else(|| panic!("expected a sqlite engine"))
        .pool()
        .clone();
    let migrations = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    axvora::database::sqlite::run_migrations(&pool, &migrations)
        .await
        .unwrap_or_else(|error| panic!("migrations must apply: {error}"));

    let auth = Arc::new(
        Authenticator::new(OidcSettings {
            issuer: ISSUER.to_owned(),
            audience: AUDIENCE.to_owned(),
            jwks_json: idp().jwks.clone(),
            client_id: "newsfeed".to_owned(),
            redirect_uri: "https://app.example.test/callback".to_owned(),
            authorization_endpoint: "https://issuer.example.test/authorize".to_owned(),
            token_endpoint: "https://issuer.example.test/token".to_owned(),
        })
        .unwrap_or_else(|error| panic!("authenticator must build: {error}")),
    );

    let transport = Arc::new(MemoryTransport::new());
    let mailer = Mailer::new(Arc::clone(&transport) as Arc<dyn Transport>);
    let feed = FeedService::new(Arc::new(ArticleRepository::new(pool)));
    let state = AppState::new(
        auth,
        authz::policy(),
        feed.clone(),
        mailer,
        SharedTokenTransport::new(token_transport),
    );
    TestApp {
        router: build_router(state),
        transport,
        feed,
    }
}

pub async fn send(
    app: &TestApp,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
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
    let request = builder
        .body(body)
        .unwrap_or_else(|error| panic!("request must build: {error}"));
    let response = app
        .router
        .clone()
        .oneshot(request)
        .await
        .unwrap_or_else(|error| panic!("router must answer: {error}"));
    let status = response.status();
    let bytes = response
        .into_body()
        .collect()
        .await
        .unwrap_or_else(|error| panic!("body must be readable: {error}"))
        .to_bytes();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()))
    };
    (status, value)
}

pub fn id_of(article: &Value) -> i64 {
    article["id"]
        .as_i64()
        .unwrap_or_else(|| panic!("article response must contain an id: {article}"))
}

pub async fn create_draft(app: &TestApp, author: &str) -> i64 {
    let (status, article) = send(
        app,
        Method::POST,
        "/articles",
        Some(author),
        Some(json!({"title": "Release notes", "body": "First draft"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{article}");
    id_of(&article)
}
