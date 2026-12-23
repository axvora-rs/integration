//! Integration test: a minimal AXVORA HTTP service starts without databases,
//! brokers, or Docker, answers a real HTTP request, and shuts down cleanly.

use axvora::AxvoraBuilder;
use axvora_service_catalog::CatalogService;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[tokio::test]
async fn minimal_http_service_round_trips_without_infrastructure() {
    let app = AxvoraBuilder::new()
        .application_name("minimal-integration")
        .register_http(CatalogService::new())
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
    let request = format!("GET /catalog HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n");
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
        response.contains("catalog service"),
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
