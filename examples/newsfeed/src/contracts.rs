//! Wire and domain contracts for the newsfeed example.
//!
//! Contracts are deliberately separate from persistence (`master_data`) and
//! from transport (`http`): the same `Article` shape is produced by the
//! repository, returned by the API, and consumed by the mail notifier.

use serde::{Deserialize, Serialize};

/// Article lifecycle. Only `draft` articles can be published and only
/// published/hidden articles can be moderated.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArticleStatus {
    Draft,
    Published,
    Hidden,
}

impl ArticleStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Published => "published",
            Self::Hidden => "hidden",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "draft" => Some(Self::Draft),
            "published" => Some(Self::Published),
            "hidden" => Some(Self::Hidden),
            _ => None,
        }
    }
}

/// A stored article. `tenant` is always populated; the repository never
/// returns an article outside the caller's tenant.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Article {
    pub id: i64,
    pub tenant: String,
    pub author: String,
    pub title: String,
    pub body: String,
    pub status: ArticleStatus,
}

/// Request body for creating a draft.
#[derive(Clone, Debug, Deserialize)]
pub struct CreateArticle {
    pub title: String,
    pub body: String,
}

impl CreateArticle {
    /// Trims and validates user input. Errors are static so they are safe to
    /// return to the caller.
    pub fn validate(&self) -> Result<(String, String), &'static str> {
        let title = self.title.trim();
        let body = self.body.trim();
        if title.is_empty() || title.chars().count() > 200 {
            return Err("title must be 1..=200 characters");
        }
        if body.is_empty() || body.chars().count() > 10_000 {
            return Err("body must be 1..=10000 characters");
        }
        Ok((title.to_owned(), body.to_owned()))
    }
}

/// Public representation returned by the API.
#[derive(Clone, Debug, Serialize)]
pub struct ArticleView {
    pub id: i64,
    pub author: String,
    pub title: String,
    pub body: String,
    pub status: ArticleStatus,
}

impl From<Article> for ArticleView {
    fn from(article: Article) -> Self {
        Self {
            id: article.id,
            author: article.author,
            title: article.title,
            body: article.body,
            status: article.status,
        }
    }
}

/// Response from the OIDC login initiation route.
#[derive(Clone, Debug, Serialize)]
pub struct LoginView {
    pub authorization_url: String,
}

/// Verified result of completing the authorization-code callback.
#[derive(Clone, Debug, Serialize)]
pub struct SessionView {
    pub subject: String,
    pub tenant: Option<String>,
    pub roles: Vec<String>,
}

/// Uniform error envelope. It never carries internal error details.
#[derive(Clone, Debug, Serialize)]
pub struct ErrorBody {
    pub error: &'static str,
}
