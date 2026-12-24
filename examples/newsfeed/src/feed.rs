//! Feed use cases.
//!
//! The service owns business rules (validation and lifecycle transitions) and
//! the tenant passed by the caller. It never decides authorization; the HTTP
//! layer performs an explicit [`crate::authz`] check before calling in.
//! Publish and moderate run the status CAS inside a SQL transaction.

use std::sync::Arc;

use crate::{
    contracts::{Article, ArticleStatus, CreateArticle},
    store::ArticleStore,
};

#[derive(Clone)]
pub struct FeedService {
    articles: Arc<dyn ArticleStore>,
}

impl FeedService {
    pub fn new(articles: Arc<dyn ArticleStore>) -> Self {
        Self { articles }
    }

    /// Direct access for composition tests that need repository-level proofs
    /// (transaction rollback, pool identity) without going through HTTP.
    pub fn store(&self) -> &Arc<dyn ArticleStore> {
        &self.articles
    }

    pub async fn create(
        &self,
        tenant: &str,
        author: &str,
        payload: &CreateArticle,
    ) -> Result<Article, FeedError> {
        let (title, body) = payload.validate().map_err(FeedError::Invalid)?;
        self.articles
            .create(tenant, author, &title, &body)
            .await
            .map_err(FeedError::Storage)
    }

    pub async fn read(&self, tenant: &str, id: i64) -> Result<Article, FeedError> {
        self.articles
            .find(tenant, id)
            .await
            .map_err(FeedError::Storage)?
            .ok_or(FeedError::NotFound)
    }

    pub async fn list(&self, tenant: &str, limit: i64) -> Result<Vec<Article>, FeedError> {
        self.articles
            .list(tenant, limit)
            .await
            .map_err(FeedError::Storage)
    }

    /// Publishes a draft inside a SQL transaction.
    pub async fn publish(&self, tenant: &str, id: i64) -> Result<Article, FeedError> {
        self.transition_tx(tenant, id, ArticleStatus::Draft, ArticleStatus::Published)
            .await
    }

    /// Hides a published article or restores a hidden one inside a SQL transaction.
    pub async fn moderate(&self, tenant: &str, id: i64, hide: bool) -> Result<Article, FeedError> {
        let (expected, next) = if hide {
            (ArticleStatus::Published, ArticleStatus::Hidden)
        } else {
            (ArticleStatus::Hidden, ArticleStatus::Published)
        };
        self.transition_tx(tenant, id, expected, next).await
    }

    async fn transition_tx(
        &self,
        tenant: &str,
        id: i64,
        expected: ArticleStatus,
        next: ArticleStatus,
    ) -> Result<Article, FeedError> {
        let current = self.read(tenant, id).await?;
        if current.status != expected {
            return Err(FeedError::InvalidTransition {
                current: current.status,
                expected,
            });
        }
        let applied = self
            .articles
            .transition_tx(tenant, id, expected, next)
            .await
            .map_err(FeedError::Storage)?;
        if !applied {
            return Err(FeedError::InvalidTransition {
                current: expected,
                expected,
            });
        }
        self.read(tenant, id).await
    }
}

#[derive(Debug)]
pub enum FeedError {
    Invalid(&'static str),
    NotFound,
    InvalidTransition {
        current: ArticleStatus,
        expected: ArticleStatus,
    },
    Storage(sqlx::Error),
}
