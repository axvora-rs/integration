//! Transactional mail through the replaceable [`Transport`] contract.
//!
//! The application depends only on the trait: tests inject the in-memory
//! transport, the default binary uses it too, and SMTP/Mailgun are compiled in
//! only behind the `smtp`/`mailgun` features.

use std::sync::Arc;

use async_trait::async_trait;
use axvora::notifications::{
    Channel, Notification, NotificationError, NotificationRouter, RecipientPreferences, Template,
    TemplateCatalog, Transport,
};

use crate::contracts::Article;

pub const ARTICLE_PUBLISHED_TEMPLATE: &str = "article-published";

/// Object-safe adapter so one `Arc<dyn Transport>` can back the router.
#[derive(Clone)]
struct ArcTransport(Arc<dyn Transport>);

#[async_trait]
impl Transport for ArcTransport {
    async fn deliver(
        &self,
        channel: Channel,
        recipient: &str,
        rendered: &axvora::notifications::Rendered,
        tenant: Option<&str>,
    ) -> Result<(), NotificationError> {
        self.0.deliver(channel, recipient, rendered, tenant).await
    }
}

/// Renders and delivers newsfeed notifications.
#[derive(Clone)]
pub struct Mailer {
    router: Arc<NotificationRouter<ArcTransport>>,
}

impl Mailer {
    pub fn new(transport: Arc<dyn Transport>) -> Self {
        Self {
            router: Arc::new(NotificationRouter::new(catalog(), ArcTransport(transport))),
        }
    }

    /// Sends exactly one email when an article is published. Reads and drafts
    /// send nothing.
    pub async fn article_published(
        &self,
        article: &Article,
        recipient: &str,
    ) -> Result<(), NotificationError> {
        let notification = Notification::new(recipient, ARTICLE_PUBLISHED_TEMPLATE)
            .with_tenant(article.tenant.clone())
            .with_variable("title", article.title.clone())
            .with_variable("author", article.author.clone())
            .on(vec![Channel::Email]);
        let preferences = RecipientPreferences::new(vec![Channel::Email]);
        self.router.dispatch(&notification, &preferences).await?;
        Ok(())
    }
}

fn catalog() -> TemplateCatalog {
    let mut catalog = TemplateCatalog::new();
    catalog.insert(
        Template::new(
            ARTICLE_PUBLISHED_TEMPLATE,
            Channel::Email,
            "{{author}} published \"{{title}}\".",
        )
        .with_subject("New article: {{title}}"),
    );
    catalog
}
