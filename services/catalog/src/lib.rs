//! Reusable catalog service used across the deployment-topology examples.
//!
//! One service implementation is embedded in a monolith, run standalone, and
//! called over HTTP in the hybrid example.

use axvora::{
    HttpService, RouteContract, Service, ServiceDescriptor, ServiceId,
    axum::{
        Json, Router,
        http::{HeaderMap, StatusCode, header::AUTHORIZATION},
        response::{IntoResponse, Response},
        routing::{get, post},
    },
    communication::ServiceCall,
};
use serde::{Deserialize, Serialize};

/// Stable logical service identifier.
pub const SERVICE_ID: &str = "catalog";
/// Operation path for a catalog lookup.
pub const LOOKUP_PATH: &str = "v1/catalog/items";

/// Request for one catalog item.
#[derive(Debug, Deserialize, Serialize)]
pub struct CatalogLookup {
    pub sku: String,
}

/// Resolved catalog item.
#[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CatalogItem {
    pub sku: String,
    pub name: String,
}

impl ServiceCall for CatalogLookup {
    type Response = CatalogItem;

    const SERVICE_ID: &'static str = crate::SERVICE_ID;
    const PATH: &'static str = crate::LOOKUP_PATH;
}

/// Catalog HTTP service with optional bearer authentication.
#[derive(Default)]
pub struct CatalogService {
    bearer_token: Option<String>,
}

impl CatalogService {
    pub fn new() -> Self {
        Self::default()
    }

    /// Requires the exact bearer token on the lookup endpoint. The public
    /// `/catalog` route remains a liveness-style example.
    pub fn with_bearer_token(token: impl Into<String>) -> Self {
        Self {
            bearer_token: Some(token.into()),
        }
    }
}

#[async_trait::async_trait]
impl Service for CatalogService {
    fn descriptor(&self) -> ServiceDescriptor {
        let id = ServiceId::new(SERVICE_ID)
            .unwrap_or_else(|error| panic!("generated service id is valid: {error}"));
        let mut descriptor = ServiceDescriptor::new(id, env!("CARGO_PKG_VERSION"));
        descriptor.routes.push(RouteContract {
            method: "GET".to_owned(),
            path: "/catalog".to_owned(),
        });
        descriptor.routes.push(RouteContract {
            method: "POST".to_owned(),
            path: format!("/{LOOKUP_PATH}"),
        });
        descriptor
    }
}

impl HttpService for CatalogService {
    fn router(&self) -> Router {
        let expected = self.bearer_token.clone();
        Router::new()
            .route("/catalog", get(|| async { "catalog service" }))
            .route(
                &format!("/{LOOKUP_PATH}"),
                post(
                    move |headers: HeaderMap, Json(lookup): Json<CatalogLookup>| {
                        let expected = expected.clone();
                        async move { lookup_response(expected.as_deref(), &headers, lookup) }
                    },
                ),
            )
    }
}

fn lookup_response(expected: Option<&str>, headers: &HeaderMap, lookup: CatalogLookup) -> Response {
    if let Some(expected) = expected {
        let supplied = headers
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok());
        if supplied != Some(&format!("Bearer {expected}")) {
            return StatusCode::UNAUTHORIZED.into_response();
        }
    }
    Json(CatalogItem {
        name: format!("Item {}", lookup.sku),
        sku: lookup.sku,
    })
    .into_response()
}
