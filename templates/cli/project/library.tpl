use async_trait::async_trait;
{imports}
use axum::{{Router, routing::get}};

mod resources;

struct {struct_name};

#[async_trait]
impl Service for {struct_name} {{
    fn descriptor(&self) -> ServiceDescriptor {{
        let id = ServiceId::new({name:?})
            .unwrap_or_else(|error| panic!("generated service identifier is valid: {{error}}"));
        let mut descriptor = ServiceDescriptor::new(id, env!("CARGO_PKG_VERSION"));
        descriptor.routes.push(RouteContract {{
            method: "GET".to_owned(),
            path: "/".to_owned(),
        }});
        descriptor
    }}
}}

impl HttpService for {struct_name} {{
    fn router(&self) -> Router {{
        Router::new().route("/", get(|| async {{ "{name} is running" }}))
    }}
}}

fn build_application() -> Result<Axvora, Box<dyn std::error::Error>> {{
    let source = std::fs::read_to_string("axvora.toml")?;
    compose(ApplicationConfig::parse(&source)?)
}}

fn compose(config: ApplicationConfig) -> Result<Axvora, Box<dyn std::error::Error>> {{
    let builder = AxvoraBuilder::new().configuration(config)?;
    {provider}
    let builder = resources::register(builder);
    Ok(builder.register_http({struct_name}).build()?)
}}

pub fn build_router() -> Result<Router, Box<dyn std::error::Error>> {{
    Ok(build_application()?.into_router())
}}

pub async fn run() -> Result<(), Box<dyn std::error::Error>> {{
    build_application()?.run().await?;
    Ok(())
}}
