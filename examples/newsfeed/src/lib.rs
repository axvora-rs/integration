//! Reference newsfeed: OIDC authentication, explicit authorization, and mail.
//!
//! Modules are split by responsibility:
//! - [`contracts`] - domain and wire types, independent of storage and HTTP
//! - [`master_data`] - tenant-scoped SQLite persistence
//! - [`feed`] - use cases and lifecycle rules
//! - [`auth`] - OIDC verification and login initiation
//! - [`authz`] - deny-by-default role policy and tenant checks
//! - [`mail`] - notifications through the replaceable `Transport` trait
//! - [`http`] - routing, extraction, and error mapping

pub mod auth;
pub mod authz;
pub mod contracts;
pub mod feed;
pub mod http;
pub mod mail;
pub mod master_data;

pub use auth::{Authenticator, OidcSettings, SharedTokenTransport, UnavailableTokenTransport};
pub use feed::FeedService;
pub use http::{AppState, build_router};
pub use mail::Mailer;

use async_trait::async_trait;
use axvora::{HttpService, Service, ServiceDescriptor, ServiceId, axum::Router};

/// Host service wrapping the example router.
pub struct AppService {
    state: AppState,
}

impl AppService {
    pub fn new(state: AppState) -> Self {
        Self { state }
    }
}

#[async_trait]
impl Service for AppService {
    fn descriptor(&self) -> ServiceDescriptor {
        let id = ServiceId::new("newsfeed")
            .unwrap_or_else(|error| panic!("static service id is valid: {error}"));
        ServiceDescriptor::new(id, env!("CARGO_PKG_VERSION"))
    }
}

impl HttpService for AppService {
    fn router(&self) -> Router {
        build_router(self.state.clone())
    }
}
