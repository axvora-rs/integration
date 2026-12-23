//! Database provider contracts.
//!
//! The shared suite runs against SQLite (in-memory). PostgreSQL and MySQL are
//! covered by their repository's live relational suite, which the provider
//! registry points at.

#![allow(clippy::expect_used, clippy::unwrap_used)]

use axvora_contracts::database_provider_contract;
use axvora_db::{
    DatabaseConfig, DatabaseId, DatabaseProvider,
    sqlite::{SqliteDatabase, SqliteProvider},
};

fn config() -> DatabaseConfig {
    let id = DatabaseId::new("contracts").expect("valid database id");
    DatabaseConfig::new(id, "sqlite::memory:").expect("valid sqlite config")
}

#[tokio::test]
async fn sqlite_provider_satisfies_database_contract() -> Result<(), Box<dyn std::error::Error>> {
    database_provider_contract(&SqliteProvider, &config()).await
}

#[tokio::test]
async fn sqlite_engine_rolls_back_and_commits_native_work() -> Result<(), Box<dyn std::error::Error>>
{
    let engine = SqliteProvider.connect(&config()).await?;
    let database = engine
        .native_handle()
        .downcast_ref::<SqliteDatabase>()
        .ok_or("expected a sqlite database handle")?;
    sqlx::query("CREATE TABLE contract_items (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")
        .execute(database.pool())
        .await?;

    let mut transaction = engine.begin_transaction().await?;
    let connection = transaction
        .native_connection()
        .downcast_mut::<sqlx::SqliteConnection>()
        .ok_or("expected a sqlite transaction connection")?;
    sqlx::query("INSERT INTO contract_items (name) VALUES (?)")
        .bind("rolled-back")
        .execute(&mut *connection)
        .await?;
    transaction.rollback().await?;

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM contract_items")
        .fetch_one(database.pool())
        .await?;
    assert_eq!(count, 0, "a rolled-back insert must not be visible");

    let mut transaction = engine.begin_transaction().await?;
    let connection = transaction
        .native_connection()
        .downcast_mut::<sqlx::SqliteConnection>()
        .ok_or("expected a sqlite transaction connection")?;
    sqlx::query("INSERT INTO contract_items (name) VALUES (?)")
        .bind("committed")
        .execute(&mut *connection)
        .await?;
    transaction.commit().await?;

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM contract_items")
        .fetch_one(database.pool())
        .await?;
    assert_eq!(count, 1, "a committed insert must be visible");

    engine.shutdown().await;
    Ok(())
}
