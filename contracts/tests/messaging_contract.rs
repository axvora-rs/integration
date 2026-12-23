//! Messaging provider contracts: job queues, outbox and dead letters.
//!
//! The SQL providers run against an in-memory SQLite pool, which exercises the
//! same generated backend code as the durable drivers. PostgreSQL, MySQL and
//! Redis are covered by the repository's live provider suites.

#![allow(clippy::expect_used, clippy::unwrap_used)]

use axvora_contracts::{dead_letter_queue_contract, job_queue_contract, outbox_contract};
use axvora_jobs::{MemoryJobQueue, sql::sqlite::Store as JobStore};
use axvora_messaging::{MemoryDeadLetterQueue, MemoryOutbox, sql::sqlite::Store as MessageStore};

async fn pool() -> sqlx::SqlitePool {
    sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .expect("in-memory sqlite pool")
}

#[tokio::test]
async fn memory_job_queue_satisfies_contract() -> Result<(), Box<dyn std::error::Error>> {
    job_queue_contract(&MemoryJobQueue::new()).await
}

#[tokio::test]
async fn sqlite_job_queue_satisfies_contract() -> Result<(), Box<dyn std::error::Error>> {
    let store = JobStore::new(pool().await);
    store.install().await?;
    job_queue_contract(&store).await
}

#[tokio::test]
async fn memory_outbox_satisfies_contract() -> Result<(), Box<dyn std::error::Error>> {
    outbox_contract(&MemoryOutbox::new()).await
}

#[tokio::test]
async fn sqlite_outbox_satisfies_contract() -> Result<(), Box<dyn std::error::Error>> {
    let store = MessageStore::new(pool().await);
    store.install().await?;
    outbox_contract(&store).await
}

#[tokio::test]
async fn memory_dead_letter_queue_satisfies_contract() -> Result<(), Box<dyn std::error::Error>> {
    let queue = MemoryDeadLetterQueue::new();
    let outbox = MemoryOutbox::new();
    dead_letter_queue_contract(&queue, &outbox).await
}

#[tokio::test]
async fn sqlite_dead_letter_queue_satisfies_contract() -> Result<(), Box<dyn std::error::Error>> {
    let store = MessageStore::new(pool().await);
    store.install().await?;
    dead_letter_queue_contract(&store, &store).await
}
