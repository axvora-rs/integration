use std::error::Error;

use axvora_db::{DatabaseConfig, DatabaseId, DatabaseProvider, sqlite::SqliteProvider};

#[tokio::test]
async fn sqlite_provider_executes_real_isolated_database_operations() -> Result<(), Box<dyn Error>>
{
    let mut config = DatabaseConfig::new(DatabaseId::new("integration")?, "sqlite::memory:")?;
    config.max_connections = 1;
    let engine = SqliteProvider.connect(&config).await?;
    engine.health_check().await?;

    let database = engine
        .native_handle()
        .downcast_ref::<axvora_db::sqlite::SqliteDatabase>()
        .ok_or("SQLite provider returned an unexpected native handle")?;
    sqlx::query("CREATE TABLE orders (id TEXT PRIMARY KEY, tenant TEXT NOT NULL)")
        .execute(database.pool())
        .await?;
    sqlx::query("INSERT INTO orders (id, tenant) VALUES (?, ?)")
        .bind("ORD-1001")
        .bind("tenant-a")
        .execute(database.pool())
        .await?;

    let (tenant,): (String,) = sqlx::query_as("SELECT tenant FROM orders WHERE id = ?")
        .bind("ORD-1001")
        .fetch_one(database.pool())
        .await?;
    assert_eq!(tenant, "tenant-a");

    engine.shutdown().await;
    Ok(())
}
