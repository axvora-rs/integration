
    async fn start(&mut self, context: &ServiceContext) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let handle = context.resource::<DatabaseHandle>(@DATABASE@).ok_or("missing database handle")?;
        let pool = handle.engine().native_handle().downcast_ref::<SqliteDatabase>()
            .ok_or("expected SQLite provider")?.pool();
        sqlx::query("SELECT id,name FROM \"@NAME@\" LIMIT 0").execute(pool).await?;
        self.repository.0.set(pool.clone()).map_err(|_| "repository already started")?;
        Ok(())
    }
