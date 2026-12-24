//! Master data: the SQLite-backed article store.
//!
//! Every statement is parameterized and tenant-scoped. There is no query that
//! can return another tenant's row, so cross-tenant access is indistinguishable
//! from a missing id at the persistence boundary.

use async_trait::async_trait;
use sqlx::SqlitePool;

use crate::{
    contracts::ArticleStatus,
    store::{ArticleRow, ArticleStore, MAX_PAGE_SIZE, map_row},
};

#[derive(Clone)]
pub struct ArticleRepository {
    pool: SqlitePool,
}

impl ArticleRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl ArticleStore for ArticleRepository {
    async fn create(
        &self,
        tenant: &str,
        author: &str,
        title: &str,
        body: &str,
    ) -> Result<crate::contracts::Article, sqlx::Error> {
        let result = sqlx::query(
            "INSERT INTO articles (tenant, author, title, body, status, created_at)
             VALUES (?, ?, ?, ?, ?, CAST(strftime('%s', 'now') AS INTEGER))",
        )
        .bind(tenant)
        .bind(author)
        .bind(title)
        .bind(body)
        .bind(ArticleStatus::Draft.as_str())
        .execute(&self.pool)
        .await?;
        self.find(tenant, result.last_insert_rowid())
            .await?
            .ok_or(sqlx::Error::RowNotFound)
    }

    async fn find(
        &self,
        tenant: &str,
        id: i64,
    ) -> Result<Option<crate::contracts::Article>, sqlx::Error> {
        let row = sqlx::query_as::<_, ArticleRow>(
            "SELECT id, tenant, author, title, body, status
             FROM articles WHERE tenant = ? AND id = ?",
        )
        .bind(tenant)
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        row.map(map_row).transpose()
    }

    async fn list(
        &self,
        tenant: &str,
        limit: i64,
    ) -> Result<Vec<crate::contracts::Article>, sqlx::Error> {
        let limit = limit.clamp(1, MAX_PAGE_SIZE);
        let rows = sqlx::query_as::<_, ArticleRow>(
            "SELECT id, tenant, author, title, body, status
             FROM articles WHERE tenant = ? ORDER BY id DESC LIMIT ?",
        )
        .bind(tenant)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(map_row).collect()
    }

    async fn transition(
        &self,
        tenant: &str,
        id: i64,
        expected: ArticleStatus,
        next: ArticleStatus,
    ) -> Result<bool, sqlx::Error> {
        let result = sqlx::query(
            "UPDATE articles SET status = ? WHERE tenant = ? AND id = ? AND status = ?",
        )
        .bind(next.as_str())
        .bind(tenant)
        .bind(id)
        .bind(expected.as_str())
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    async fn transition_tx(
        &self,
        tenant: &str,
        id: i64,
        expected: ArticleStatus,
        next: ArticleStatus,
    ) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let result = sqlx::query(
            "UPDATE articles SET status = ? WHERE tenant = ? AND id = ? AND status = ?",
        )
        .bind(next.as_str())
        .bind(tenant)
        .bind(id)
        .bind(expected.as_str())
        .execute(&mut *tx)
        .await?;
        let applied = result.rows_affected() == 1;
        if applied {
            tx.commit().await?;
        } else {
            tx.rollback().await?;
        }
        Ok(applied)
    }

    async fn create_then_rollback(
        &self,
        tenant: &str,
        author: &str,
        title: &str,
        body: &str,
    ) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO articles (tenant, author, title, body, status, created_at)
             VALUES (?, ?, ?, ?, ?, CAST(strftime('%s', 'now') AS INTEGER))",
        )
        .bind(tenant)
        .bind(author)
        .bind(title)
        .bind(body)
        .bind(ArticleStatus::Draft.as_str())
        .execute(&mut *tx)
        .await?;
        tx.rollback().await?;
        Ok(())
    }
}
