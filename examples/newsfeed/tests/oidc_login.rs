//! OIDC login initiation and callback completion.

mod common;

use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use axvora::{
    auth::{AuthError, TokenTransport},
    axum::http::{Method, StatusCode},
};
use common::{Claims, send, test_app, test_app_with, token};
use serde_json::json;

/// Offline token endpoint: returns whatever ID token the test staged.
struct FakeTokenTransport {
    id_token: Mutex<String>,
}

impl FakeTokenTransport {
    fn new() -> Self {
        Self {
            id_token: Mutex::new(String::new()),
        }
    }

    fn set(&self, id_token: String) {
        *self.id_token.lock().unwrap_or_else(PoisonError::into_inner) = id_token;
    }
}

#[async_trait]
impl TokenTransport for FakeTokenTransport {
    async fn post_form(
        &self,
        url: &str,
        _body: &str,
        _max_response_bytes: usize,
    ) -> Result<(u16, String), AuthError> {
        if url != "https://issuer.example.test/token" {
            return Err(AuthError::InvalidCredentials);
        }
        let id_token = self
            .id_token
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if id_token.is_empty() {
            return Err(AuthError::InvalidCredentials);
        }
        Ok((
            200,
            json!({
                "access_token": "access",
                "token_type": "Bearer",
                "id_token": id_token,
            })
            .to_string(),
        ))
    }
}

fn query_param(url: &str, name: &str) -> String {
    let query = url
        .split_once('?')
        .map(|(_, query)| query)
        .unwrap_or_default();
    query
        .split('&')
        .find_map(|pair| {
            let (key, value) = pair.split_once('=')?;
            (key == name).then(|| value.to_owned())
        })
        .unwrap_or_else(|| panic!("authorization URL is missing `{name}`: {url}"))
}

#[tokio::test]
async fn login_route_returns_a_pkce_authorization_url_without_a_token() {
    let app = test_app().await;
    let (status, body) = send(&app, Method::GET, "/login", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let url = body["authorization_url"]
        .as_str()
        .unwrap_or_else(|| panic!("login must return a URL: {body}"));
    assert!(url.starts_with("https://issuer.example.test/authorize?"));
    assert!(url.contains("code_challenge_method=S256"));
    assert!(url.contains("client_id=newsfeed"));
}

#[tokio::test]
async fn oidc_callback_exchanges_the_code_and_rejects_state_replay() {
    let token_endpoint = Arc::new(FakeTokenTransport::new());
    let app = test_app_with(Arc::clone(&token_endpoint) as Arc<dyn TokenTransport>).await;

    let (status, body) = send(&app, Method::GET, "/login", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let url = body["authorization_url"]
        .as_str()
        .unwrap_or_else(|| panic!("login must return a URL: {body}"));
    let state = query_param(url, "state");
    let nonce = query_param(url, "nonce");

    token_endpoint.set(token(&Claims {
        nonce: Some(&nonce),
        ..Claims::new("acme", &["author"])
    }));

    let (status, session) = send(
        &app,
        Method::GET,
        &format!("/callback?code=code-1&state={state}"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{session}");
    assert_eq!(session["subject"], "alice");
    assert_eq!(session["tenant"], "acme");
    assert_eq!(session["roles"], json!(["author"]));

    // The correlation state is single-use.
    let (status, _) = send(
        &app,
        Method::GET,
        &format!("/callback?code=code-1&state={state}"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn oidc_callback_rejects_a_mismatched_nonce() {
    let token_endpoint = Arc::new(FakeTokenTransport::new());
    let app = test_app_with(Arc::clone(&token_endpoint) as Arc<dyn TokenTransport>).await;

    let (_, body) = send(&app, Method::GET, "/login", None, None).await;
    let url = body["authorization_url"]
        .as_str()
        .unwrap_or_else(|| panic!("login must return a URL: {body}"));
    let state = query_param(url, "state");
    token_endpoint.set(token(&Claims {
        nonce: Some("replayed-nonce"),
        ..Claims::new("acme", &["author"])
    }));

    let (status, _) = send(
        &app,
        Method::GET,
        &format!("/callback?code=code-1&state={state}"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
