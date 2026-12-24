//! Reference newsfeed binary.
//!
//! Configuration (no defaults for identity or credentials):
//! - `AXVORA_DATABASE_URL` - SQLite URL (`sqlite://…`) or, with `--features postgres`,
//!   a PostgreSQL URL (`postgres://…` / `postgresql://…`)
//! - `AXVORA_DATABASE_TLS_MODE` - required semantics for non-loopback Postgres
//!   (default `verify-identity`; use `disabled` only for throwaway loopback demos)
//! - `AXVORA_OIDC_ISSUER`, `AXVORA_OIDC_AUDIENCE`
//! - `AXVORA_OIDC_JWKS_JSON` or `AXVORA_OIDC_JWKS_FILE`
//! - `AXVORA_OIDC_CLIENT_ID`, `AXVORA_OIDC_REDIRECT_URI`
//! - `AXVORA_OIDC_AUTHORIZATION_ENDPOINT`, `AXVORA_OIDC_TOKEN_ENDPOINT`
//!
//! With the `smtp` feature enabled: `AXVORA_SMTP_HOST`, `AXVORA_SMTP_PORT`,
//! `AXVORA_SMTP_FROM`. With `mailgun`: `AXVORA_MAILGUN_DOMAIN`,
//! `AXVORA_MAILGUN_API_KEY`, `AXVORA_MAILGUN_FROM`. Otherwise mail is captured
//! by the in-memory transport.

use std::{error::Error, path::Path, sync::Arc};

use axvora::AxvoraBuilder;
use axvora::database::{DatabaseConfig, DatabaseId, ProviderRegistry};
use axvora::notifications::Transport;
use example_newsfeed::{
    AppService, AppState, Authenticator, FeedService, Mailer, OidcSettings, SharedTokenTransport,
    authz,
};

type BoxError = Box<dyn Error + Send + Sync>;

fn required_env(name: &str) -> Result<String, BoxError> {
    std::env::var(name).map_err(|_| format!("{name} must be set").into())
}

fn oidc_settings() -> Result<OidcSettings, BoxError> {
    let jwks_json = match std::env::var("AXVORA_OIDC_JWKS_JSON") {
        Ok(value) => value,
        Err(_) => std::fs::read_to_string(required_env("AXVORA_OIDC_JWKS_FILE")?)?,
    };
    Ok(OidcSettings {
        issuer: required_env("AXVORA_OIDC_ISSUER")?,
        audience: required_env("AXVORA_OIDC_AUDIENCE")?,
        jwks_json,
        client_id: required_env("AXVORA_OIDC_CLIENT_ID")?,
        redirect_uri: required_env("AXVORA_OIDC_REDIRECT_URI")?,
        authorization_endpoint: required_env("AXVORA_OIDC_AUTHORIZATION_ENDPOINT")?,
        token_endpoint: required_env("AXVORA_OIDC_TOKEN_ENDPOINT")?,
    })
}

#[cfg(feature = "smtp")]
fn mail_transport() -> Result<Arc<dyn Transport>, BoxError> {
    let host = required_env("AXVORA_SMTP_HOST")?;
    let port = required_env("AXVORA_SMTP_PORT")?.parse::<u16>()?;
    let from = required_env("AXVORA_SMTP_FROM")?;
    Ok(Arc::new(axvora::notifications::smtp::SmtpTransport::new(
        axvora::notifications::smtp::SmtpConfig::new(host, port, from),
    )))
}

#[cfg(all(not(feature = "smtp"), feature = "mailgun"))]
fn mail_transport() -> Result<Arc<dyn Transport>, BoxError> {
    let domain = required_env("AXVORA_MAILGUN_DOMAIN")?;
    let api_key = required_env("AXVORA_MAILGUN_API_KEY")?;
    let from = required_env("AXVORA_MAILGUN_FROM")?;
    let transport = axvora_notifications::mailgun::MailgunTransport::new(
        axvora_notifications::mailgun::MailgunConfig::new(domain, api_key, from),
    )?;
    Ok(Arc::new(transport))
}

#[cfg(not(any(feature = "smtp", feature = "mailgun")))]
fn mail_transport() -> Result<Arc<dyn Transport>, BoxError> {
    Ok(Arc::new(axvora::notifications::MemoryTransport::new()))
}

#[cfg(feature = "oidc-http")]
fn token_transport() -> Result<SharedTokenTransport, BoxError> {
    Ok(SharedTokenTransport::new(Arc::new(
        axvora::auth::HttpTokenTransport::new()?,
    )))
}

#[cfg(not(feature = "oidc-http"))]
fn token_transport() -> Result<SharedTokenTransport, BoxError> {
    Ok(SharedTokenTransport::new(Arc::new(
        example_newsfeed::UnavailableTokenTransport,
    )))
}

fn is_postgres_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("postgres://") || lower.starts_with("postgresql://")
}

#[cfg(feature = "postgres")]
async fn build_feed_postgres(url: &str) -> Result<FeedService, BoxError> {
    use axvora::database::{
        DatabaseHandle, DatabaseTlsMode,
        postgres::{PostgresDatabase, PostgresProvider},
    };
    use example_newsfeed::master_data_postgres::PostgresArticleRepository;

    let mut registry = ProviderRegistry::new();
    registry.register(PostgresProvider)?;
    let mut config = DatabaseConfig::new(DatabaseId::new("newsfeed")?, url.to_owned())?;
    config.max_connections = 5;
    config.tls_mode = match std::env::var("AXVORA_DATABASE_TLS_MODE")
        .as_deref()
        .unwrap_or("verify-identity")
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
        .ok_or("postgres provider returned an unexpected engine type")?
        .pool()
        .clone();

    let migrations = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations/postgres");
    axvora::database::postgres::run_migrations(&pool, &migrations).await?;

    Ok(FeedService::new(Arc::new(PostgresArticleRepository::new(
        pool, handle,
    ))))
}

async fn build_feed_sqlite(url: &str) -> Result<FeedService, BoxError> {
    use axvora::database::sqlite::{SqliteDatabase, SqliteProvider};
    use example_newsfeed::master_data::ArticleRepository;

    let mut registry = ProviderRegistry::new();
    registry.register(SqliteProvider)?;
    let mut config = DatabaseConfig::new(DatabaseId::new("newsfeed")?, url.to_owned())?;
    config.max_connections = 5;
    let engine = registry.connect(&config).await?;
    engine.health_check().await?;
    let pool = engine
        .native_handle()
        .downcast_ref::<SqliteDatabase>()
        .ok_or("sqlite provider returned an unexpected engine type")?
        .pool()
        .clone();

    let migrations = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    axvora::database::sqlite::run_migrations(&pool, &migrations).await?;

    Ok(FeedService::new(Arc::new(ArticleRepository::new(pool))))
}

#[tokio::main]
async fn main() -> Result<(), BoxError> {
    let database_url = required_env("AXVORA_DATABASE_URL")?;
    let feed = if is_postgres_url(&database_url) {
        #[cfg(feature = "postgres")]
        {
            build_feed_postgres(&database_url).await?
        }
        #[cfg(not(feature = "postgres"))]
        {
            return Err(
                "AXVORA_DATABASE_URL is PostgreSQL but the binary was built without `--features postgres`"
                    .into(),
            );
        }
    } else {
        build_feed_sqlite(&database_url).await?
    };

    let auth = Arc::new(Authenticator::new(oidc_settings()?)?);
    let state = AppState::new(
        auth,
        authz::policy(),
        feed,
        Mailer::new(mail_transport()?),
        token_transport()?,
    );

    AxvoraBuilder::new()
        .application_name("newsfeed")
        .register_http(AppService::new(state))
        .build()?
        .run()
        .await?;
    Ok(())
}
