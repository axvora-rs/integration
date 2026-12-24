//! Shared article persistence contract.
//!
//! SQLite (`master_data`) and optional PostgreSQL (`master_data_postgres`) both
//! implement this trait so use cases stay dialect-agnostic. Publish/moderate
//! prefer [`ArticleStore::transition_tx`] so the status CAS runs inside a SQL
//! transaction that commits or rolls back as a unit.

use async_trait::async_trait;

use crate::contracts::{Article, ArticleStatus};

/// Upper bound for list responses; larger requests are clamped.
pub const MAX_PAGE_SIZE: i64 = 100;

#[async_trait]
pub trait ArticleStore: Send + Sync {
    async fn create(
        &self,
        tenant: &str,
        author: &str,
        title: &str,
        body: &str,
    ) -> Result<Article, sqlx::Error>;

    async fn find(&self, tenant: &str, id: i64) -> Result<Option<Article>, sqlx::Error>;

    async fn list(&self, tenant: &str, limit: i64) -> Result<Vec<Article>, sqlx::Error>;

    /// Compare-and-set status transition outside an explicit transaction.
    async fn transition(
        &self,
        tenant: &str,
        id: i64,
        expected: ArticleStatus,
        next: ArticleStatus,
    ) -> Result<bool, sqlx::Error>;

    /// Same CAS as [`Self::transition`], executed inside a SQL transaction.
    /// On success the transaction commits; on storage error it rolls back.
    async fn transition_tx(
        &self,
        tenant: &str,
        id: i64,
        expected: ArticleStatus,
        next: ArticleStatus,
    ) -> Result<bool, sqlx::Error>;

    /// Begins a transaction, inserts a draft, then rolls back. Used to prove
    /// that a failed unit of work leaves no durable row.
    async fn create_then_rollback(
        &self,
        tenant: &str,
        author: &str,
        title: &str,
        body: &str,
    ) -> Result<(), sqlx::Error>;
}

pub(crate) type ArticleRow = (i64, String, String, String, String, String);

pub(crate) fn map_row(row: ArticleRow) -> Result<Article, sqlx::Error> {
    let (id, tenant, author, title, body, status) = row;
    let status = ArticleStatus::parse(&status)
        .ok_or_else(|| sqlx::Error::Decode("unknown article status".into()))?;
    Ok(Article {
        id,
        tenant,
        author,
        title,
        body,
        status,
    })
}
