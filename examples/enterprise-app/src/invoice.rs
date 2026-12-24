use std::error::Error;

use axvora_documents::{Block, Document, OutputFormat};

use crate::{ORDER_ID, TENANT};

pub(crate) fn invoice(customer: &str) -> Result<String, Box<dyn Error>> {
    let document = Document::new("Order {{order_id}}")
        .with_value("order_id", ORDER_ID)
        .with_value("customer", customer)
        .with_block(Block::heading(2, "Fulfillment summary"))
        .with_block(Block::key_value(vec![
            ("Tenant".to_owned(), TENANT.to_owned()),
            ("Customer".to_owned(), "{{customer}}".to_owned()),
            ("Order".to_owned(), ORDER_ID.to_owned()),
        ]))
        .with_footer("Synthetic AXVORA integration example");
    document.validate()?;
    Ok(document.render(OutputFormat::Html)?)
}
