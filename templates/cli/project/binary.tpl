#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {{
    {logging}
    {crate_name}::run().await
}}
