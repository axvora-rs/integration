use std::{error::Error, net::SocketAddr, process::Stdio, time::Duration};

use axvora::communication::{
    BearerToken, HttpServiceEndpoint, HttpServiceTransport, ServiceCall, ServiceCallError,
    ServiceClient, TransportError,
};
use serde::{Deserialize, Serialize};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, Command},
    time::timeout,
};

const CATALOG_SERVICE_ID: &str = "catalog";

#[derive(Debug, Deserialize, Serialize)]
struct CatalogLookup {
    sku: String,
}

#[derive(Debug, Deserialize, Serialize)]
struct CatalogItem {
    sku: String,
    name: String,
}

impl ServiceCall for CatalogLookup {
    type Response = CatalogItem;

    const SERVICE_ID: &'static str = CATALOG_SERVICE_ID;
    const PATH: &'static str = "v1/catalog/items";
}

async fn spawn_role(
    role: &str,
    token: &str,
    remote_catalog: Option<&str>,
) -> Result<(Child, SocketAddr), Box<dyn Error>> {
    let bind_address: SocketAddr = "127.0.0.1:0".parse()?;

    let mut command = Command::new(env!("CARGO_BIN_EXE_example-hybrid"));
    command
        .env_clear()
        .arg(role)
        .arg(bind_address.to_string())
        .env("AXVORA_CATALOG_TOKEN", token)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    if let Some(remote_catalog) = remote_catalog {
        command.arg(remote_catalog);
    }
    let mut child = command.spawn()?;
    let stdout = child.stdout.take().ok_or("child stdout was not captured")?;
    let mut lines = BufReader::new(stdout).lines();
    let ready = timeout(Duration::from_secs(5), lines.next_line())
        .await??
        .ok_or("child exited before reporting readiness")?;
    let address = ready
        .strip_prefix("READY ")
        .ok_or("child readiness line has no address")?
        .parse::<SocketAddr>()?;
    if !address.ip().is_loopback() || address.port() == 0 {
        return Err(format!("unexpected readiness line: {ready}").into());
    }
    Ok((child, address))
}

async fn get_order(address: SocketAddr, sku: &str) -> Result<String, Box<dyn Error>> {
    let mut stream = timeout(
        Duration::from_secs(3),
        tokio::net::TcpStream::connect(address),
    )
    .await??;
    let request =
        format!("GET /orders/{sku} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await?;
    let mut response = String::new();
    stream.read_to_string(&mut response).await?;
    Ok(response)
}

fn unauthorized_client(base_url: &str) -> Result<ServiceClient, Box<dyn Error>> {
    let endpoint =
        HttpServiceEndpoint::new(base_url, BearerToken::new("invalid-local-test-token")?)?;
    let transport = HttpServiceTransport::builder()
        .endpoint(axvora::ServiceId::new(CATALOG_SERVICE_ID)?, endpoint)?
        .build()?;
    Ok(ServiceClient::new(transport))
}

#[tokio::test]
async fn hybrid_authentication_dependency_failure_and_recovery() -> Result<(), Box<dyn Error>> {
    let token = "synthetic-local-test-token";
    let (mut catalog, catalog_address) = spawn_role("catalog", token, None).await?;
    let catalog_url = format!("http://{catalog_address}/");

    let unauthorized = unauthorized_client(&catalog_url)?
        .call(&CatalogLookup {
            sku: "AX-42".to_owned(),
        })
        .await
        .err()
        .ok_or("catalog must reject an invalid bearer token")?;
    assert!(matches!(
        unauthorized,
        ServiceCallError::Transport(TransportError::Rejected { status: 401, .. })
    ));
    assert!(!format!("{unauthorized:?}").contains("invalid-local-test-token"));

    let (mut orders, orders_address) = spawn_role("orders", token, Some(&catalog_url)).await?;
    let response = get_order(orders_address, "AX-42").await?;
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(response.contains("\"sku\":\"AX-42\""), "{response}");
    assert!(response.contains("\"name\":\"Item AX-42\""), "{response}");

    catalog.kill().await?;
    let failed_response = get_order(orders_address, "AX-42").await?;
    assert!(
        failed_response.starts_with("HTTP/1.1 502"),
        "{failed_response}"
    );

    orders.kill().await?;
    let (mut recovered_catalog, recovered_catalog_address) =
        spawn_role("catalog", token, None).await?;
    let recovered_catalog_url = format!("http://{recovered_catalog_address}/");
    let (mut recovered_orders, recovered_orders_address) =
        spawn_role("orders", token, Some(&recovered_catalog_url)).await?;
    let recovered_response = get_order(recovered_orders_address, "AX-42").await?;
    assert!(
        recovered_response.starts_with("HTTP/1.1 200"),
        "{recovered_response}"
    );

    recovered_orders.kill().await?;
    recovered_catalog.kill().await?;
    Ok(())
}
