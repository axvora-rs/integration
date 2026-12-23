use async_trait::async_trait;
use axvora::{
    Axvora, HttpService, Service, ServiceDependency, ServiceDescriptor, ServiceId,
    axum::{Router, routing::get},
};
use axvora_service_catalog::CatalogService;

struct UsersService;

#[async_trait]
impl Service for UsersService {
    fn descriptor(&self) -> ServiceDescriptor {
        let id =
            ServiceId::new("users").unwrap_or_else(|error| panic!("static id is valid: {error}"));
        ServiceDescriptor::new(id, env!("CARGO_PKG_VERSION"))
    }
}

impl HttpService for UsersService {
    fn router(&self) -> Router {
        Router::new().route("/users", get(|| async { "users service" }))
    }
}

struct OrdersService;

#[async_trait]
impl Service for OrdersService {
    fn descriptor(&self) -> ServiceDescriptor {
        let id =
            ServiceId::new("orders").unwrap_or_else(|error| panic!("static id is valid: {error}"));
        let users =
            ServiceId::new("users").unwrap_or_else(|error| panic!("static id is valid: {error}"));
        let mut descriptor = ServiceDescriptor::new(id, env!("CARGO_PKG_VERSION"));
        descriptor
            .dependencies
            .push(ServiceDependency::required(users));
        descriptor
    }
}

impl HttpService for OrdersService {
    fn router(&self) -> Router {
        Router::new().route("/orders", get(|| async { "orders service" }))
    }
}

#[tokio::main]
async fn main() -> Result<(), axvora::HostError> {
    Axvora::builder()
        .application_name("shop")
        .register_http(OrdersService)
        .register_http(UsersService)
        .register_http(CatalogService::new())
        .build()?
        .run()
        .await
}
