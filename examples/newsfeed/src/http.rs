//! HTTP boundary: extraction, explicit authorization, and error mapping.
//!
//! Each article route performs the same three steps in order: authenticate the
//! bearer token, resolve the tenant, authorize the named action. Nothing is
//! read or written before the authorization check succeeds.

use std::sync::Arc;

use axvora::auth::Principal;
use axvora::authz::RbacPolicy;
use axvora::axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header::AUTHORIZATION},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;

use crate::{
    auth::{Authenticator, SharedTokenTransport},
    authz::{self, Action, AuthzError},
    contracts::{ArticleView, CreateArticle, ErrorBody, LoginView, SessionView},
    feed::{FeedError, FeedService},
    mail::Mailer,
};

#[derive(Clone)]
pub struct AppState {
    pub auth: Arc<Authenticator>,
    pub policy: Arc<RbacPolicy>,
    pub feed: FeedService,
    pub mailer: Mailer,
    pub token_transport: SharedTokenTransport,
}

impl AppState {
    pub fn new(
        auth: Arc<Authenticator>,
        policy: RbacPolicy,
        feed: FeedService,
        mailer: Mailer,
        token_transport: SharedTokenTransport,
    ) -> Self {
        Self {
            auth,
            policy: Arc::new(policy),
            feed,
            mailer,
            token_transport,
        }
    }
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/login", get(login))
        .route("/callback", get(callback))
        .route("/articles", post(create_article).get(list_articles))
        .route("/articles/{id}", get(read_article))
        .route("/articles/{id}/publish", post(publish_article))
        .route("/articles/{id}/moderate", post(moderate_article))
        .with_state(state)
}

#[derive(Debug)]
pub enum ApiError {
    Unauthorized,
    Forbidden,
    NotFound,
    BadRequest(&'static str),
    Conflict,
    BadGateway,
    ServiceUnavailable,
    Storage(sqlx::Error),
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, error) = match self {
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, "unauthorized"),
            Self::Forbidden => (StatusCode::FORBIDDEN, "forbidden"),
            Self::NotFound => (StatusCode::NOT_FOUND, "not found"),
            Self::BadRequest(message) => (StatusCode::BAD_REQUEST, message),
            Self::Conflict => (StatusCode::CONFLICT, "invalid article state"),
            Self::BadGateway => (StatusCode::BAD_GATEWAY, "mail delivery failed"),
            Self::ServiceUnavailable => (StatusCode::SERVICE_UNAVAILABLE, "service unavailable"),
            Self::Storage(_) => (StatusCode::SERVICE_UNAVAILABLE, "storage unavailable"),
        };
        (status, Json(ErrorBody { error })).into_response()
    }
}

impl From<AuthzError> for ApiError {
    fn from(_: AuthzError) -> Self {
        Self::Forbidden
    }
}

impl From<FeedError> for ApiError {
    fn from(error: FeedError) -> Self {
        match error {
            FeedError::Invalid(message) => Self::BadRequest(message),
            FeedError::NotFound => Self::NotFound,
            FeedError::InvalidTransition { .. } => Self::Conflict,
            FeedError::Storage(source) => Self::Storage(source),
        }
    }
}

fn authenticate(state: &AppState, headers: &HeaderMap) -> Result<Principal, ApiError> {
    let authorization = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok());
    state
        .auth
        .authenticate(authorization)
        .map_err(|_| ApiError::Unauthorized)
}

fn tenant(principal: &Principal) -> Result<&str, ApiError> {
    authz::principal_tenant(principal).map_err(ApiError::from)
}

fn recipient(principal: &Principal) -> String {
    principal
        .attributes
        .get("email")
        .and_then(serde_json::Value::as_str)
        .filter(|email| !email.is_empty())
        .unwrap_or(&principal.subject)
        .to_owned()
}

async fn login(State(state): State<AppState>) -> Result<Json<LoginView>, ApiError> {
    let request = state
        .auth
        .login_request()
        .map_err(|_| ApiError::ServiceUnavailable)?;
    Ok(Json(LoginView {
        authorization_url: request.url,
    }))
}

async fn callback(
    State(state): State<AppState>,
    Query(query): Query<CallbackQuery>,
) -> Result<Json<SessionView>, ApiError> {
    let completion = state
        .auth
        .complete_login(&state.token_transport, &query.code, Some(&query.state))
        .await
        .map_err(|_| ApiError::Unauthorized)?;
    let principal = completion.principal;
    Ok(Json(SessionView {
        subject: principal.subject,
        tenant: principal.tenant,
        roles: principal.roles.into_iter().collect(),
    }))
}

async fn create_article(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<CreateArticle>,
) -> Result<(StatusCode, Json<ArticleView>), ApiError> {
    let principal = authenticate(&state, &headers)?;
    let tenant = tenant(&principal)?;
    authz::authorize(&state.policy, &principal, Action::Write, tenant, None)?;
    let article = state
        .feed
        .create(tenant, &principal.subject, &payload)
        .await?;
    Ok((StatusCode::CREATED, Json(article.into())))
}

async fn list_articles(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<ArticleView>>, ApiError> {
    let principal = authenticate(&state, &headers)?;
    let tenant = tenant(&principal)?;
    authz::authorize(&state.policy, &principal, Action::Read, tenant, None)?;
    let articles = state.feed.list(tenant, query.limit.unwrap_or(20)).await?;
    Ok(Json(articles.into_iter().map(ArticleView::from).collect()))
}

async fn read_article(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<ArticleView>, ApiError> {
    let principal = authenticate(&state, &headers)?;
    let tenant = tenant(&principal)?;
    authz::authorize(&state.policy, &principal, Action::Read, tenant, Some(id))?;
    let article = state.feed.read(tenant, id).await?;
    Ok(Json(article.into()))
}

async fn publish_article(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<ArticleView>, ApiError> {
    let principal = authenticate(&state, &headers)?;
    let tenant = tenant(&principal)?;
    authz::authorize(&state.policy, &principal, Action::Publish, tenant, Some(id))?;
    let article = state.feed.publish(tenant, id).await?;
    state
        .mailer
        .article_published(&article, &recipient(&principal))
        .await
        .map_err(|_| ApiError::BadGateway)?;
    Ok(Json(article.into()))
}

async fn moderate_article(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(action): Json<ModerateAction>,
) -> Result<Json<ArticleView>, ApiError> {
    let principal = authenticate(&state, &headers)?;
    let tenant = tenant(&principal)?;
    authz::authorize(
        &state.policy,
        &principal,
        Action::Moderate,
        tenant,
        Some(id),
    )?;
    let article = state.feed.moderate(tenant, id, action.hide).await?;
    Ok(Json(article.into()))
}

#[derive(Debug, Deserialize)]
pub struct ListQuery {
    pub limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct CallbackQuery {
    pub code: String,
    pub state: String,
}

#[derive(Debug, Deserialize)]
pub struct ModerateAction {
    pub hide: bool,
}
