//! Master data: the SQLite-backed article store.
//!
//! Every statement is parameterized and tenant-scoped. There is no query that
//! can return another tenant's row, so cross-tenant access is indistinguishable
//! from a missing id at the persistence boundary.

use sqlx::SqlitePool;

use crate::contracts::{Article, ArticleStatus};

/// Upper bound for list responses; larger requests are clamped, never silently
/// unbounded.
pub const MAX_PAGE_SIZE: i64 = 100;

#[derive(Clone)]
pub struct ArticleRepository {
    pool: SqlitePool,
}

impl ArticleRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    /// Inserts a draft and returns the stored row.
    pub async fn create(
        &self,
        tenant: &str,
        author: &str,
        title: &str,
        body: &str,
    ) -> Result<Article, sqlx::Error> {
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

    /// Tenant-scoped lookup. A row owned by another tenant is reported as
    /// absent.
    pub async fn find(&self, tenant: &str, id: i64) -> Result<Option<Article>, sqlx::Error> {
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

    /// Tenant-scoped, bounded listing (newest first).
    pub async fn list(&self, tenant: &str, limit: i64) -> Result<Vec<Article>, sqlx::Error> {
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

    /// Compare-and-set status transition scoped to one tenant. Returns
    /// `false` when no row matched (missing id or an unexpected current
    /// status), so callers never apply an invalid transition.
    pub async fn transition(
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
}

type ArticleRow = (i64, String, String, String, String, String);

fn map_row(row: ArticleRow) -> Result<Article, sqlx::Error> {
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
