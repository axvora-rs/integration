use async_trait::async_trait;
use axvora::{
    AxvoraBuilder, HttpService, Service, ServiceDescriptor, ServiceId,
    axum::{Router, routing::get},
};

struct HelloService;

#[async_trait]
impl Service for HelloService {
    fn descriptor(&self) -> ServiceDescriptor {
        let id =
            ServiceId::new("hello").unwrap_or_else(|error| panic!("static id is valid: {error}"));
        ServiceDescriptor::new(id, env!("CARGO_PKG_VERSION"))
    }
}

impl HttpService for HelloService {
    fn router(&self) -> Router {
        Router::new().route("/hello", get(|| async { "hello from AXVORA" }))
    }
}

#[tokio::main]
async fn main() -> Result<(), axvora::HostError> {
    AxvoraBuilder::new()
        .application_name("minimal")
        .register_http(HelloService)
        .build()?
        .run()
        .await
}
