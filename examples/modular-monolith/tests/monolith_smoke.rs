//! Integration test: modular monolith runs as one process with multiple dependent services.

use async_trait::async_trait;
use axvora::{
    Axvora, HttpService, Service, ServiceDependency, ServiceDescriptor, ServiceId,
    axum::{Router, routing::get},
};
use axvora_service_catalog::CatalogService;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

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

#[tokio::test]
async fn modular_monolith_runs_multiple_services_in_one_process()
-> Result<(), Box<dyn std::error::Error>> {
    let app = Axvora::builder()
        .application_name("shop-monolith")
        .register_http(OrdersService)
        .register_http(UsersService)
        .register_http(CatalogService::new())
        .build()?;

    #[cfg(axvora_local_source)]
    let mut app = app;
    let running = app.start().await?;

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let address = listener.local_addr()?;
    let router = running.router();
    let server = tokio::spawn(async move {
        let _ = axvora::axum::serve(listener, router).await;
    });

    // Test /users endpoint
    {
        let mut stream = tokio::net::TcpStream::connect(address).await?;
        let request =
            format!("GET /users HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n");
        stream.write_all(request.as_bytes()).await?;
        let mut response = Vec::new();
        stream.read_to_end(&mut response).await?;
        let response = String::from_utf8_lossy(&response);
        assert!(response.starts_with("HTTP/1.1 200"));
        assert!(response.contains("users service"));
    }

    // Test /orders endpoint
    {
        let mut stream = tokio::net::TcpStream::connect(address).await?;
        let request =
            format!("GET /orders HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n");
        stream.write_all(request.as_bytes()).await?;
        let mut response = Vec::new();
        stream.read_to_end(&mut response).await?;
        let response = String::from_utf8_lossy(&response);
        assert!(response.starts_with("HTTP/1.1 200"));
        assert!(response.contains("orders service"));
    }

    // Test /catalog endpoint from the shared service crate
    {
        let mut stream = tokio::net::TcpStream::connect(address).await?;
        let request =
            format!("GET /catalog HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n");
        stream.write_all(request.as_bytes()).await?;
        let mut response = Vec::new();
        stream.read_to_end(&mut response).await?;
        let response = String::from_utf8_lossy(&response);
        assert!(response.starts_with("HTTP/1.1 200"));
        assert!(response.contains("catalog service"));
    }

    server.abort();
    #[cfg(axvora_local_source)]
    let mut running = running;
    running.shutdown().await?;
    Ok(())
}
