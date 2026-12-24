use std::error::Error;

use example_enterprise_app::{ORDER_ID, run_demo};

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let summary = run_demo().await?;
    println!(
        "Synthetic order {ORDER_ID}: state={}, notifications={}, audit_events={}",
        summary.final_state,
        summary.delivery_count,
        summary.audit.len()
    );
    println!("Invoice HTML bytes: {}", summary.rendered_document.len());
    Ok(())
}
