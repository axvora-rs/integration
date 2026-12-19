use axvora::{
    HttpService, RouteContract, Service, ServiceDescriptor, ServiceId,
    axum::{Router, routing::get},
};

#[derive(Default)]
pub struct CatalogService;

#[async_trait::async_trait]
impl Service for CatalogService {
    fn descriptor(&self) -> ServiceDescriptor {
        let id = ServiceId::new("catalog")
            .unwrap_or_else(|error| panic!("generated service id is valid: {error}"));
        let mut descriptor = ServiceDescriptor::new(id, env!("CARGO_PKG_VERSION"));
        descriptor.routes.push(RouteContract {
            method: "GET".to_owned(),
            path: "/catalog".to_owned(),
        });
        descriptor
    }
}

impl HttpService for CatalogService {
    fn router(&self) -> Router {
        Router::new().route("/catalog", get(|| async { "catalog service" }))
    }
}
