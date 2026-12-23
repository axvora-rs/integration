use axvora::AxvoraBuilder;
use axvora_service_catalog::CatalogService;

#[tokio::main]
async fn main() -> Result<(), axvora::HostError> {
    AxvoraBuilder::new()
        .application_name("minimal")
        .register_http(CatalogService::new())
        .build()?
        .run()
        .await
}
