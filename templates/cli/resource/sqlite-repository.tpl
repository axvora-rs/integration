
use crate::{database::{DatabaseHandle, sqlite::SqliteDatabase}, ServiceContext};
use std::sync::{Arc, OnceLock};
use sqlx::SqlitePool;

#[derive(Clone, Default)]
struct Repository(Arc<OnceLock<SqlitePool>>);

impl Repository {
    fn pool(&self) -> Result<&SqlitePool, sqlx::Error> {
        self.0.get().ok_or(sqlx::Error::PoolClosed)
    }

    async fn list(&self) -> Result<Vec<@TYPE@Record>, sqlx::Error> {
        let rows: Vec<(i64, String)> = sqlx::query_as("SELECT id,name FROM \"@NAME@\" ORDER BY id LIMIT 500")
            .fetch_all(self.pool()?).await?;
        Ok(rows.into_iter().map(|(id, name)| @TYPE@Record { id, name }).collect())
    }

    async fn get(&self, id: i64) -> Result<Option<@TYPE@Record>, sqlx::Error> {
        let name = sqlx::query_scalar("SELECT name FROM \"@NAME@\" WHERE id = ?")
            .bind(id).fetch_optional(self.pool()?).await?;
        Ok(name.map(|name| @TYPE@Record { id, name }))
    }

    async fn create(&self, name: String) -> Result<@TYPE@Record, sqlx::Error> {
        let id = sqlx::query("INSERT INTO \"@NAME@\" (name) VALUES (?)")
            .bind(&name).execute(self.pool()?).await?.last_insert_rowid();
        Ok(@TYPE@Record { id, name })
    }

    async fn update(&self, id: i64, name: String) -> Result<Option<@TYPE@Record>, sqlx::Error> {
        let result = sqlx::query("UPDATE \"@NAME@\" SET name = ? WHERE id = ?")
            .bind(&name).bind(id).execute(self.pool()?).await?;
        Ok((result.rows_affected() == 1).then_some(@TYPE@Record { id, name }))
    }

    async fn delete(&self, id: i64) -> Result<bool, sqlx::Error> {
        Ok(sqlx::query("DELETE FROM \"@NAME@\" WHERE id = ?")
            .bind(id).execute(self.pool()?).await?.rows_affected() == 1)
    }
}
