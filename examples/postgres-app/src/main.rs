//! AXVORA PostgreSQL starter (published crates.io 0.1.0 path).
//!
//! Demonstrates only verified, published capabilities:
//! - `axvora-db` ProviderRegistry + PostgresProvider connect + health_check
//! - SQLx migrations via `axvora::database::postgres::run_migrations`
//! - Transactional insert through `DatabaseHandle::begin_transaction`
//!   (provider-native connection escape hatch, rollback on error)
//! - AXVORA host HTTP service with graceful shutdown (host-provided
//!   `/health/live`; custom `/ready/db` checks the database)
//!
//! Configuration: `DATABASE_URL` (required, no default credentials),
//! `AXVORA_LISTEN_ADDR` (default `127.0.0.1:3000`, via the host).


use async_trait::async_trait;
use axum::{
    Json, Router,
    extract::Query,
    http::StatusCode,
    response::IntoResponse,
    routing::{get, post},
};
use axvora::{
    AxvoraBuilder, HttpService, Service, ServiceDescriptor, ServiceId, axum as axvora_axum,
};
use axvora::database::{
    DatabaseConfig, DatabaseHandle, DatabaseId, ProviderRegistry,
    postgres::{PostgresDatabase, PostgresProvider},
};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

#[derive(Clone)]
struct PgService {
    pool: PgPool,
    handle: DatabaseHandle,
}

#[derive(Deserialize)]
struct CreateItem {
    name: String,
}

#[derive(Serialize)]
struct Item {
    id: i64,
    name: String,
}

#[derive(Deserialize)]
struct ListQuery {
    limit: Option<i64>,
}

fn err(status: StatusCode, msg: &str) -> axum::response::Response {
    (
        status,
        Json(serde_json::json!({"error": msg, "status": status.as_u16()})),
    )
        .into_response()
}

#[async_trait]
impl Service for PgService {
    fn descriptor(&self) -> ServiceDescriptor {
        let id = ServiceId::new("postgres-starter")
            .unwrap_or_else(|e| panic!("static id is valid: {e}"));
        ServiceDescriptor::new(id, env!("CARGO_PKG_VERSION"))
    }
}

impl HttpService for PgService {
    fn router(&self) -> Router {
        let pool = self.pool.clone();
        let handle = self.handle.clone();
        Router::new()
            .route(
                "/ready/db",
                get({
                    let pool = pool.clone();
                    move || {
                        let pool = pool.clone();
                        async move {
                            match sqlx::query_scalar::<_, i32>("SELECT 1")
                                .fetch_one(&pool)
                                .await
                            {
                                Ok(_) => (
                                    StatusCode::OK,
                                    Json(serde_json::json!({"status": "ready"})),
                                )
                                    .into_response(),
                                Err(_) => err(StatusCode::SERVICE_UNAVAILABLE, "database not ready"),
                            }
                        }
                    }
                }),
            )
            .route(
                "/items",
                post({
                    let handle = handle.clone();
                    move |Json(payload): Json<CreateItem>| {
                        let handle = handle.clone();
                        async move { create_item(handle, payload).await }
                    }
                })
                .get({
                    let pool = pool.clone();
                    move |Query(q): Query<ListQuery>| {
                        let pool = pool.clone();
                        async move { list_items(pool, q).await }
                    }
                }),
            )
    }
}

async fn create_item(
    handle: DatabaseHandle,
    payload: CreateItem,
) -> axum::response::Response {
    let name = payload.name.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "name must be 1..=100 characters",
        );
    }
    let mut tx = match handle.begin_transaction().await {
        Ok(tx) => tx,
        Err(_) => return err(StatusCode::SERVICE_UNAVAILABLE, "database unavailable"),
    };
    let Some(conn) = tx
        .native_connection()
        .downcast_mut::<sqlx::PgConnection>()
    else {
        let _ = tx.rollback().await;
        return err(StatusCode::INTERNAL_SERVER_ERROR, "provider connection mismatch");
    };
    let row: Result<(i64,), _> =
        sqlx::query_as("INSERT INTO items (name) VALUES ($1) RETURNING id")
            .bind(name)
            .fetch_one(&mut *conn)
            .await;
    match row {
        Ok((id,)) => match tx.commit().await {
            Ok(()) => (
                StatusCode::CREATED,
                Json(Item {
                    id,
                    name: name.to_owned(),
                }),
            )
                .into_response(),
            Err(_) => err(StatusCode::INTERNAL_SERVER_ERROR, "commit failed"),
        },
        Err(_) => {
            let _ = tx.rollback().await;
            err(StatusCode::INTERNAL_SERVER_ERROR, "insert failed")
        }
    }
}

async fn list_items(pool: PgPool, q: ListQuery) -> axum::response::Response {
    let limit = q.limit.unwrap_or(50).clamp(1, 500);
    match sqlx::query_as::<_, (i64, String)>("SELECT id, name FROM items ORDER BY id LIMIT $1")
        .bind(limit)
        .fetch_all(&pool)
        .await
    {
        Ok(rows) => (
            StatusCode::OK,
            Json(
                rows.into_iter()
                    .map(|(id, name)| Item { id, name })
                    .collect::<Vec<_>>(),
            ),
        )
            .into_response(),
        Err(_) => err(StatusCode::SERVICE_UNAVAILABLE, "database unavailable"),
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let url = std::env::var("DATABASE_URL").map_err(|_| {
        "DATABASE_URL is required (e.g. postgres://user:pass@localhost:5432/db) — no default credentials"
    })?;

    let mut registry = ProviderRegistry::new();
    registry.register(PostgresProvider)?;
    let mut config = DatabaseConfig::new(DatabaseId::new("main")?, url)?;
    // Secure by default (DriverDefault = verify identity). For a throwaway
    // loopback PostgreSQL without a certificate (local Docker demos), set
    // AXVORA_DATABASE_TLS_MODE=disabled explicitly — never in production.
    config.tls_mode = match std::env::var("AXVORA_DATABASE_TLS_MODE")
        .as_deref()
        .unwrap_or("verify-identity")
    {
        "disabled" => axvora::database::DatabaseTlsMode::Disabled,
        "prefer" => axvora::database::DatabaseTlsMode::Prefer,
        "require" => axvora::database::DatabaseTlsMode::Require,
        "verify-ca" => axvora::database::DatabaseTlsMode::VerifyCertificate,
        _ => axvora::database::DatabaseTlsMode::DriverDefault,
    };
    let engine = registry.connect(&config).await?;
    let handle = DatabaseHandle::new(engine);
    handle.engine().health_check().await?;
    let pool = handle
        .engine()
        .native_handle()
        .downcast_ref::<PostgresDatabase>()
        .map(|db| db.pool().clone())
        .ok_or("postgres provider returned an unexpected engine type")?;

    let migrations = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    axvora::database::postgres::run_migrations(&pool, &migrations).await?;
    tracing::info!(migrations = %migrations.display(), "migrations applied");

    AxvoraBuilder::new()
        .application_name("postgres-starter")
        .register_http(PgService { pool, handle })
        .build()?
        .run()
        .await?;
    Ok(())
}

// Keep the axvora re-export referenced so the facade path is exercised.
#[allow(dead_code)]
fn _facade_axum_router_type(_: axvora_axum::Router) {}
