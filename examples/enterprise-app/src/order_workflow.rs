use std::error::Error;

use axvora_workflow::{Transition, WorkflowDefinition};

pub(crate) fn order_workflow() -> Result<WorkflowDefinition, Box<dyn Error>> {
    Ok(
        WorkflowDefinition::builder("order-fulfillment", "submitted")
            .transition(Transition::new("approve", "submitted", "approved"))
            .transition(Transition::new("dispatch", "approved", "fulfilled"))
            .terminal("fulfilled")
            .build()?,
    )
}
