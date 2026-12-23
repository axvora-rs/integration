use std::{error::Error, net::SocketAddr, sync::Arc};

use async_trait::async_trait;
use axvora::{
    HttpService, Service, ServiceContext, ServiceDescriptor, ServiceId,
    axum::{Json, Router, extract::Path, http::StatusCode, response::IntoResponse, routing::get},
    communication::{
        BearerToken, HttpServiceEndpoint, HttpServiceTransport, SERVICE_CLIENT_CAPABILITY,
        SERVICE_CLIENT_RESOURCE, ServiceClient,
    },
};
use axvora_service_catalog::{CatalogLookup, CatalogService};
use tokio::{net::TcpListener, sync::RwLock};

const CATALOG_SERVICE_ID: &str = axvora_service_catalog::SERVICE_ID;
const CATALOG_TOKEN_ENV: &str = "AXVORA_CATALOG_TOKEN";

type SharedClient = Arc<RwLock<Option<Arc<ServiceClient>>>>;

struct OrdersService {
    client: SharedClient,
}

#[async_trait]
impl Service for OrdersService {
    fn descriptor(&self) -> ServiceDescriptor {
        let mut descriptor =
            ServiceDescriptor::new(service_id("orders"), env!("CARGO_PKG_VERSION"));
        descriptor
            .required_capabilities
            .push(SERVICE_CLIENT_CAPABILITY.to_owned());
        descriptor
    }

    async fn start(
        &mut self,
        context: &ServiceContext,
    ) -> Result<(), Box<dyn Error + Send + Sync>> {
        let client = context
            .resource::<ServiceClient>(SERVICE_CLIENT_RESOURCE)
            .ok_or_else(|| std::io::Error::other("service client was not injected"))?;
        *self.client.write().await = Some(client);
        Ok(())
    }
}

impl HttpService for OrdersService {
    fn router(&self) -> Router {
        let client = Arc::clone(&self.client);
        Router::new().route(
            "/orders/{sku}",
            get(move |Path(sku): Path<String>| {
                let client = Arc::clone(&client);
                async move {
                    let client = client.read().await.clone();
                    let Some(client) = client else {
                        return (
                            StatusCode::SERVICE_UNAVAILABLE,
                            "service client is not ready",
                        )
                            .into_response();
                    };
                    match client.call(&CatalogLookup { sku }).await {
                        Ok(item) => Json(item).into_response(),
                        Err(_) => {
                            (StatusCode::BAD_GATEWAY, "catalog service unavailable").into_response()
                        }
                    }
                }
            }),
        )
    }
}

fn service_id(name: &str) -> ServiceId {
    ServiceId::new(name).unwrap_or_else(|error| panic!("static service id is valid: {error}"))
}

fn required_env(name: &str) -> Result<String, Box<dyn Error>> {
    std::env::var(name).map_err(|_| format!("{name} must be set").into())
}

fn http_transport(base_url: &str, bearer_token: &str) -> Result<ServiceClient, Box<dyn Error>> {
    let endpoint = HttpServiceEndpoint::new(base_url, BearerToken::new(bearer_token)?)?;
    let transport = HttpServiceTransport::builder()
        .endpoint(service_id(CATALOG_SERVICE_ID), endpoint)?
        .build()?;
    Ok(ServiceClient::new(transport))
}

async fn run(
    role: &str,
    address: SocketAddr,
    remote_catalog: Option<&str>,
) -> Result<(), Box<dyn Error>> {
    let app = match role {
        "catalog" => axvora::Axvora::builder()
            .application_name("standalone-catalog")
            .register_http(CatalogService::with_bearer_token(required_env(
                CATALOG_TOKEN_ENV,
            )?))
            .build()?,
        "orders" => {
            let endpoint = remote_catalog.ok_or("orders role requires a catalog base URL")?;
            axvora::Axvora::builder()
                .application_name("hybrid-orders")
                .service_client(http_transport(endpoint, &required_env(CATALOG_TOKEN_ENV)?)?)
                .register_http(OrdersService {
                    client: Arc::new(RwLock::new(None)),
                })
                .build()?
        }
        _ => return Err("role must be `catalog` or `orders`".into()),
    };
    #[cfg(axvora_local_source)]
    let mut app = app;
    let running = app.start().await?;
    let listener = TcpListener::bind(address).await?;
    println!("READY {}", listener.local_addr()?);
    axvora::axum::serve(listener, running.router())
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    #[cfg(axvora_local_source)]
    let mut running = running;
    running.shutdown().await?;
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let role = args
        .next()
        .ok_or("usage: example-hybrid <catalog|orders> <bind-address> [catalog-base-url]")?;
    let address: SocketAddr = args.next().ok_or("bind-address is required")?.parse()?;
    let remote_catalog = args.next();
    run(&role, address, remote_catalog.as_deref()).await
}
