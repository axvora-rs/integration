//! PostgreSQL-backed article store (feature `postgres`).
//!
//! Uses `$n` placeholders and `DatabaseHandle::begin_transaction` for the
//! transactional publish path so pool identity and AXVORA transaction
//! ownership are exercised together with tenant-scoped SQL.

use async_trait::async_trait;
use axvora::database::{DatabaseError, DatabaseHandle, DatabaseTransaction};
use sqlx::{PgConnection, PgPool};

use crate::{
    contracts::ArticleStatus,
    store::{ArticleRow, ArticleStore, MAX_PAGE_SIZE, map_row},
};

#[derive(Clone)]
pub struct PostgresArticleRepository {
    pool: PgPool,
    handle: DatabaseHandle,
}

impl PostgresArticleRepository {
    pub fn new(pool: PgPool, handle: DatabaseHandle) -> Self {
        Self { pool, handle }
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    pub fn handle(&self) -> &DatabaseHandle {
        &self.handle
    }
}

fn map_db(error: DatabaseError) -> sqlx::Error {
    sqlx::Error::Protocol(error.to_string())
}

async fn begin_pg(handle: &DatabaseHandle) -> Result<Box<dyn DatabaseTransaction>, sqlx::Error> {
    handle.begin_transaction().await.map_err(map_db)
}

fn pg_conn(tx: &mut dyn DatabaseTransaction) -> Result<&mut PgConnection, sqlx::Error> {
    tx.native_connection()
        .downcast_mut::<PgConnection>()
        .ok_or_else(|| sqlx::Error::Protocol("postgres connection mismatch".into()))
}

#[async_trait]
impl ArticleStore for PostgresArticleRepository {
    async fn create(
        &self,
        tenant: &str,
        author: &str,
        title: &str,
        body: &str,
    ) -> Result<crate::contracts::Article, sqlx::Error> {
        let row = sqlx::query_as::<_, ArticleRow>(
            "INSERT INTO articles (tenant, author, title, body, status, created_at)
             VALUES ($1, $2, $3, $4, $5, EXTRACT(EPOCH FROM NOW())::BIGINT)
             RETURNING id, tenant, author, title, body, status",
        )
        .bind(tenant)
        .bind(author)
        .bind(title)
        .bind(body)
        .bind(ArticleStatus::Draft.as_str())
        .fetch_one(&self.pool)
        .await?;
        map_row(row)
    }

    async fn find(
        &self,
        tenant: &str,
        id: i64,
    ) -> Result<Option<crate::contracts::Article>, sqlx::Error> {
        let row = sqlx::query_as::<_, ArticleRow>(
            "SELECT id, tenant, author, title, body, status
             FROM articles WHERE tenant = $1 AND id = $2",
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
             FROM articles WHERE tenant = $1 ORDER BY id DESC LIMIT $2",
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
            "UPDATE articles SET status = $1 WHERE tenant = $2 AND id = $3 AND status = $4",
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
        let mut tx = begin_pg(&self.handle).await?;
        let conn = match pg_conn(tx.as_mut()) {
            Ok(conn) => conn,
            Err(error) => {
                let _ = tx.rollback().await;
                return Err(error);
            }
        };
        let result = sqlx::query(
            "UPDATE articles SET status = $1 WHERE tenant = $2 AND id = $3 AND status = $4",
        )
        .bind(next.as_str())
        .bind(tenant)
        .bind(id)
        .bind(expected.as_str())
        .execute(&mut *conn)
        .await;
        match result {
            Ok(result) => {
                let applied = result.rows_affected() == 1;
                if applied {
                    tx.commit().await.map_err(map_db)?;
                } else {
                    tx.rollback().await.map_err(map_db)?;
                }
                Ok(applied)
            }
            Err(error) => {
                let _ = tx.rollback().await;
                Err(error)
            }
        }
    }

    async fn create_then_rollback(
        &self,
        tenant: &str,
        author: &str,
        title: &str,
        body: &str,
    ) -> Result<(), sqlx::Error> {
        let mut tx = begin_pg(&self.handle).await?;
        let conn = match pg_conn(tx.as_mut()) {
            Ok(conn) => conn,
            Err(error) => {
                let _ = tx.rollback().await;
                return Err(error);
            }
        };
        let insert = sqlx::query(
            "INSERT INTO articles (tenant, author, title, body, status, created_at)
             VALUES ($1, $2, $3, $4, $5, EXTRACT(EPOCH FROM NOW())::BIGINT)",
        )
        .bind(tenant)
        .bind(author)
        .bind(title)
        .bind(body)
        .bind(ArticleStatus::Draft.as_str())
        .execute(&mut *conn)
        .await;
        match insert {
            Ok(_) => tx.rollback().await.map_err(map_db),
            Err(error) => {
                let _ = tx.rollback().await;
                Err(error)
            }
        }
    }
}
