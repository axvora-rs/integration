//! Integration test: a minimal AXVORA HTTP service starts without databases,
//! brokers, or Docker, answers a real HTTP request, and shuts down cleanly.

use async_trait::async_trait;
use axvora::{
    AxvoraBuilder, HttpService, Service, ServiceDescriptor, ServiceId,
    axum::{Router, routing::get},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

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

#[tokio::test]
async fn minimal_http_service_round_trips_without_infrastructure() {
    let app = AxvoraBuilder::new()
        .application_name("minimal-integration")
        .register_http(HelloService)
        .build()
        .unwrap_or_else(|error| panic!("the minimal app must build: {error}"));
    #[cfg(axvora_local_source)]
    let mut app = app;
    let running = app
        .start()
        .await
        .unwrap_or_else(|error| panic!("services must start without infrastructure: {error}"));

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap_or_else(|error| panic!("ephemeral bind must succeed: {error}"));
    let address = listener
        .local_addr()
        .unwrap_or_else(|error| panic!("listener must have an address: {error}"));
    let router = running.router();
    let server = tokio::spawn(async move {
        let _ = axvora::axum::serve(listener, router).await;
    });

    let mut stream = tokio::net::TcpStream::connect(address)
        .await
        .unwrap_or_else(|error| panic!("client must connect: {error}"));
    let request = format!("GET /hello HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n");
    stream
        .write_all(request.as_bytes())
        .await
        .unwrap_or_else(|error| panic!("request must be written: {error}"));
    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .await
        .unwrap_or_else(|error| panic!("response must be readable: {error}"));
    let response = String::from_utf8_lossy(&response);

    assert!(
        response.starts_with("HTTP/1.1 200"),
        "expected a 200 response, got: {response}"
    );
    assert!(
        response.contains("hello from AXVORA"),
        "expected the service body, got: {response}"
    );

    server.abort();
    #[cfg(axvora_local_source)]
    let mut running = running;
    running
        .shutdown()
        .await
        .unwrap_or_else(|error| panic!("services must stop cleanly: {error}"));
}
