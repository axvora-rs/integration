//! Synthetic tenant-aware enterprise order workflow composed from independent libraries.
//!
//! Module boundaries separate authz policy, workflow definition, invoice rendering,
//! and notification catalog so each seam can evolve independently.

use std::{collections::BTreeMap, error::Error};

use axvora_audit::{AuditChain, AuditOutcome, AuditRecord};
use axvora_authz::Subject;
use axvora_notifications::{
    Channel, MemoryTransport, Notification, NotificationRouter, RecipientPreferences,
};

mod authz_policy;
pub mod backend;
mod invoice;
mod notify;
mod order_workflow;

pub const TENANT: &str = "tenant-a";
pub const ORDER_ID: &str = "ORD-1001";

pub struct DemoSummary {
    pub final_state: String,
    pub rendered_document: String,
    pub delivery_count: usize,
    pub audit: AuditChain,
}

pub async fn run_demo() -> Result<DemoSummary, Box<dyn Error>> {
    let policy = authz_policy::order_approval_policy()?;
    let approver = Subject::new("user-17")
        .with_tenant(TENANT)
        .with_role("order-approver");
    let mut audit = AuditChain::new();

    if !authz_policy::authorize_approval(&policy, approver.clone(), TENANT) {
        audit
            .append(
                AuditRecord::new("order.approve", ORDER_ID, AuditOutcome::Denied)
                    .with_actor(&approver.id)
                    .with_tenant(TENANT),
            )
            .map_err(|error| format!("append audit record: {error}"))?;
        return Err("authorized synthetic order approval was denied".into());
    }

    let mut workflow = order_workflow::order_workflow()?.start();
    workflow.apply("approve")?;
    audit
        .append(
            AuditRecord::new("order.approve", ORDER_ID, AuditOutcome::Success)
                .with_actor(&approver.id)
                .with_tenant(TENANT),
        )
        .map_err(|error| format!("append audit record: {error}"))?;
    workflow.apply("dispatch")?;
    audit
        .append(
            AuditRecord::new("order.dispatch", ORDER_ID, AuditOutcome::Success)
                .with_actor(&approver.id)
                .with_tenant(TENANT),
        )
        .map_err(|error| format!("append audit record: {error}"))?;

    let customer = "Synthetic Customer <script>alert(1)</script>";
    let rendered_document = invoice::invoice(customer)?;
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
    let router = NotificationRouter::new(notify::notification_catalog(), MemoryTransport::new());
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

#[cfg(test)]
mod tests {
    use super::*;
    use axvora_authz::Subject;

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
        let policy = authz_policy::order_approval_policy()?;
        let approver = Subject::new("user-17")
            .with_tenant(TENANT)
            .with_role("order-approver");

        assert!(authz_policy::authorize_approval(
            &policy,
            approver.clone(),
            TENANT
        ));
        assert!(!authz_policy::authorize_approval(
            &policy, approver, "tenant-b"
        ));
        assert!(!authz_policy::authorize_approval(
            &policy,
            Subject::anonymous(),
            TENANT
        ));
        Ok(())
    }

    #[test]
    fn rejected_workflow_event_leaves_order_state_unchanged() -> Result<(), Box<dyn Error>> {
        let mut workflow = order_workflow::order_workflow()?.start();

        assert!(workflow.apply("dispatch").is_err());
        assert_eq!(workflow.current(), "submitted");
        assert!(workflow.history().is_empty());
        Ok(())
    }
}
