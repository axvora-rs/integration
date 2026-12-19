use std::{collections::BTreeMap, error::Error};

use axvora_audit::{AuditChain, AuditOutcome, AuditRecord};
use axvora_authz::{
    AuthorizationRequest, Authorizer, Permission, RbacPolicy, Resource, Role, Subject,
};
use axvora_documents::{Block, Document, OutputFormat};
use axvora_notifications::{
    Channel, MemoryTransport, Notification, NotificationRouter, RecipientPreferences, Template,
    TemplateCatalog,
};
use axvora_workflow::{Transition, WorkflowDefinition};

const TENANT: &str = "tenant-a";
const ORDER_ID: &str = "ORD-1001";

struct DemoSummary {
    final_state: String,
    rendered_document: String,
    delivery_count: usize,
    audit: AuditChain,
}

fn order_approval_policy() -> Result<RbacPolicy, Box<dyn Error>> {
    let mut policy = RbacPolicy::new();
    policy.add_role(
        Role::new("order-approver")
            .scoped_to(TENANT)
            .grant(Permission::new("orders:approve")?),
    );
    Ok(policy)
}

fn authorize_approval(policy: &RbacPolicy, subject: Subject, tenant: &str) -> bool {
    policy
        .authorize(&AuthorizationRequest::new(
            subject,
            "approve",
            Resource::new("orders")
                .with_id(ORDER_ID)
                .with_tenant(tenant),
        ))
        .decision
        .is_allowed()
}

fn order_workflow() -> Result<WorkflowDefinition, Box<dyn Error>> {
    Ok(
        WorkflowDefinition::builder("order-fulfillment", "submitted")
            .transition(Transition::new("approve", "submitted", "approved"))
            .transition(Transition::new("dispatch", "approved", "fulfilled"))
            .terminal("fulfilled")
            .build()?,
    )
}

fn invoice(customer: &str) -> Result<String, Box<dyn Error>> {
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

fn notification_catalog() -> TemplateCatalog {
    let mut catalog = TemplateCatalog::new();
    catalog.insert(
        Template::new(
            "order-approved",
            Channel::Email,
            "Order {{order_id}} for {{customer}} is approved.",
        )
        .with_subject("Order {{order_id}} approved"),
    );
    catalog
}

async fn run_demo() -> Result<DemoSummary, Box<dyn Error>> {
    let policy = order_approval_policy()?;
    let approver = Subject::new("user-17")
        .with_tenant(TENANT)
        .with_role("order-approver");
    let mut audit = AuditChain::new();

    if !authorize_approval(&policy, approver.clone(), TENANT) {
        audit.append(
            AuditRecord::new("order.approve", ORDER_ID, AuditOutcome::Denied)
                .with_actor(&approver.id)
                .with_tenant(TENANT),
        );
        return Err("authorized synthetic order approval was denied".into());
    }

    let mut workflow = order_workflow()?.start();
    workflow.apply("approve")?;
    audit.append(
        AuditRecord::new("order.approve", ORDER_ID, AuditOutcome::Success)
            .with_actor(&approver.id)
            .with_tenant(TENANT),
    );
    workflow.apply("dispatch")?;
    audit.append(
        AuditRecord::new("order.dispatch", ORDER_ID, AuditOutcome::Success)
            .with_actor(&approver.id)
            .with_tenant(TENANT),
    );

    let customer = "Synthetic Customer <script>alert(1)</script>";
    let rendered_document = invoice(customer)?;
    let mut variables = BTreeMap::new();
    variables.insert("order_id".to_owned(), ORDER_ID.to_owned());
    variables.insert("customer".to_owned(), customer.to_owned());
    let notification = Notification::new("customer@example.invalid", "order-approved")
        .with_tenant(TENANT)
        .on(vec![Channel::Email]);
    let notification = Notification {
        variables,
        ..notification
    };
    let router = NotificationRouter::new(notification_catalog(), MemoryTransport::new());
    let receipts = router
        .dispatch(
            &notification,
            &RecipientPreferences::new(vec![Channel::Email]),
        )
        .await?;

    audit.verify()?;
    Ok(DemoSummary {
        final_state: workflow.current().to_owned(),
        rendered_document,
        delivery_count: receipts.len(),
        audit,
    })
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn synthetic_enterprise_flow_composes_security_workflow_audit_documents_and_notifications()
    -> Result<(), Box<dyn Error>> {
        let summary = run_demo().await?;

        assert_eq!(summary.final_state, "fulfilled");
        assert_eq!(summary.delivery_count, 1);
        assert_eq!(summary.audit.len(), 2);
        summary.audit.verify()?;
        assert!(summary.rendered_document.contains("&lt;script&gt;"));
        assert!(!summary.rendered_document.contains("<script>"));
        Ok(())
    }

    #[test]
    fn authorization_denies_cross_tenant_access_by_default() -> Result<(), Box<dyn Error>> {
        let policy = order_approval_policy()?;
        let approver = Subject::new("user-17")
            .with_tenant(TENANT)
            .with_role("order-approver");

        assert!(authorize_approval(&policy, approver.clone(), TENANT));
        assert!(!authorize_approval(&policy, approver, "tenant-b"));
        assert!(!authorize_approval(&policy, Subject::anonymous(), TENANT));
        Ok(())
    }

    #[test]
    fn rejected_workflow_event_leaves_order_state_unchanged() -> Result<(), Box<dyn Error>> {
        let mut workflow = order_workflow()?.start();

        assert!(workflow.apply("dispatch").is_err());
        assert_eq!(workflow.current(), "submitted");
        assert!(workflow.history().is_empty());
        Ok(())
    }
}
