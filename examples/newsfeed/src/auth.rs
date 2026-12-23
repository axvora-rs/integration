//! OIDC authentication.
//!
//! Tokens are verified by [`OidcVerifier`] against a JWKS with the expected
//! issuer and audience. Login uses the provider-neutral [`OidcLogin`]
//! (Authorization Code + PKCE): the state/nonce/verifier correlation values are
//! kept server-side between the redirect and the callback. Every failure
//! collapses to a generic error at the HTTP boundary so callers cannot probe
//! why a token was rejected.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

use async_trait::async_trait;
use axvora::auth::oauth2::AuthorizationRequest;
use axvora::auth::{
    AuthError, BearerToken, JwkSet, LoginCompletion, OAuth2Client, OidcLogin, OidcVerifier,
    Principal, StaticJwks, TokenTransport, TokenVerifier,
};

/// Bound on outstanding login attempts so an unauthenticated caller cannot
/// grow the pending map without limit.
const MAX_PENDING_LOGINS: usize = 1024;

/// Everything the example needs to trust one OIDC provider.
#[derive(Clone, Debug)]
pub struct OidcSettings {
    pub issuer: String,
    pub audience: String,
    pub jwks_json: String,
    pub client_id: String,
    pub redirect_uri: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
}

#[derive(Clone)]
struct PendingLogin {
    nonce: String,
    code_verifier: String,
}

/// Object-safe token-endpoint transport used by the callback.
#[derive(Clone)]
pub struct SharedTokenTransport(Arc<dyn TokenTransport>);

impl SharedTokenTransport {
    pub fn new(inner: Arc<dyn TokenTransport>) -> Self {
        Self(inner)
    }
}

#[async_trait]
impl TokenTransport for SharedTokenTransport {
    async fn post_form(
        &self,
        url: &str,
        body: &str,
        max_response_bytes: usize,
    ) -> Result<(u16, String), AuthError> {
        self.0.post_form(url, body, max_response_bytes).await
    }
}

/// Transport used when no HTTP client feature is enabled. The callback fails
/// closed instead of attempting an exchange.
pub struct UnavailableTokenTransport;

#[async_trait]
impl TokenTransport for UnavailableTokenTransport {
    async fn post_form(
        &self,
        _url: &str,
        _body: &str,
        _max_response_bytes: usize,
    ) -> Result<(u16, String), AuthError> {
        Err(AuthError::NotConfigured)
    }
}

pub struct Authenticator {
    verifier: Arc<dyn TokenVerifier>,
    login: OidcLogin<Arc<dyn TokenVerifier>>,
    pending: Mutex<HashMap<String, PendingLogin>>,
}

impl Authenticator {
    pub fn new(settings: OidcSettings) -> Result<Self, AuthError> {
        let jwks = JwkSet::from_json(&settings.jwks_json)?;
        let verifier: Arc<dyn TokenVerifier> = Arc::new(OidcVerifier::new(
            settings.issuer,
            &[settings.audience.as_str()],
            StaticJwks(jwks),
        )?);
        let client = OAuth2Client::new(
            settings.client_id,
            settings.redirect_uri,
            settings.authorization_endpoint,
            settings.token_endpoint,
        )?;
        let login = OidcLogin::new(client, Arc::clone(&verifier));
        Ok(Self {
            verifier,
            login,
            pending: Mutex::new(HashMap::new()),
        })
    }

    /// Parses `Authorization: Bearer <token>` and verifies the JWT.
    pub fn authenticate(&self, authorization: Option<&str>) -> Result<Principal, AuthError> {
        let header = authorization.ok_or(AuthError::MalformedCredentials)?;
        let token = BearerToken::parse(header)?;
        self.verifier.verify(token.as_str())
    }

    /// Builds the authorization URL and remembers its correlation values.
    pub fn login_request(&self) -> Result<AuthorizationRequest, AuthError> {
        let request = self.login.start()?;
        let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        if pending.len() >= MAX_PENDING_LOGINS
            && let Some(oldest) = pending.keys().next().cloned()
        {
            pending.remove(&oldest);
        }
        pending.insert(
            request.state.clone(),
            PendingLogin {
                nonce: request.nonce.clone(),
                code_verifier: request.code_verifier.clone(),
            },
        );
        Ok(request)
    }

    /// Validates the callback state, exchanges the code, and verifies the ID
    /// token (signature, issuer, audience, expiry, nonce).
    pub async fn complete_login<T: TokenTransport>(
        &self,
        transport: &T,
        code: &str,
        returned_state: Option<&str>,
    ) -> Result<LoginCompletion, AuthError> {
        let state = returned_state.ok_or(AuthError::InvalidCredentials)?;
        let pending = self
            .pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(state)
            .ok_or(AuthError::InvalidCredentials)?;
        self.login
            .complete(
                transport,
                code,
                Some(state),
                state,
                &pending.nonce,
                &pending.code_verifier,
            )
            .await
    }
}
