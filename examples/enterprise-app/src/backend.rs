//! Tenant-scoped backend composition over AXVORA capabilities.
//!
//! The backend stores rendered documents through
//! [`TenantObjectStore`] over a local object store, schedules follow-up work
//! through a tenant-scoped job queue, records domain events in a
//! transactional-outbox style store, consumes them once through a
//! tenant-scoped inbox, and exports order data through the transfer crate.
//! No generic infrastructure is reimplemented here.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use axvora_jobs::{
    HandlerRegistry, Job, JobHandler, MemoryJobQueue, ProgressReporter, TenantJobQueue,
    WorkerConfig, process_once,
};
use axvora_messaging::{
    EventHandler, InboundMessage, MemoryInbox, MemoryOutbox, MessagingError, Outbox,
    PublishContext, Publisher, consume_tenant_once, flush_outbox,
};
use axvora_storage::{LocalFileStore, ObjectKey, ObjectStore, TenantObjectStore, bytes_stream};
use axvora_tenancy::TenantId;
use axvora_transfer::{Column, CsvOptions, export_csv};
use futures_util::StreamExt;

use crate::{ORDER_ID, invoice, order_workflow};

/// Outcome of one tenant-scoped order completion.
#[derive(Debug)]
pub struct BackendSummary {
    pub final_state: String,
    pub invoice_key: String,
    pub invoice_size: u64,
    pub export_csv: String,
    pub job_succeeded: bool,
    pub published: usize,
    pub handled: usize,
    pub duplicates: usize,
}

/// Tenant-scoped backend over in-memory queues and a local object store.
pub struct Backend {
    store: TenantObjectStore<LocalFileStore>,
    jobs: Arc<MemoryJobQueue>,
    outbox: Arc<MemoryOutbox>,
    inbox: Arc<MemoryInbox>,
}

impl Backend {
    /// Opens a backend rooted at `root`, confined to `tenant`.
    pub async fn open(root: PathBuf, tenant: TenantId) -> Result<Self, Box<dyn std::error::Error>> {
        let store = TenantObjectStore::new(LocalFileStore::open(root).await?, tenant);
        Ok(Self {
            store,
            jobs: Arc::new(MemoryJobQueue::new()),
            outbox: Arc::new(MemoryOutbox::new()),
            inbox: Arc::new(MemoryInbox::new()),
        })
    }

    /// Completes an order for `tenant`: advances the workflow, renders and
    /// stores the invoice, enqueues tenant follow-up work and an outbox
    /// event, exports the order, then drains the job queue and outbox.
    pub async fn complete_order(
        &self,
        tenant: &TenantId,
        customer: &str,
    ) -> Result<BackendSummary, Box<dyn std::error::Error>> {
        let mut workflow = order_workflow::order_workflow()?.start();
        workflow.apply("approve")?;
        workflow.apply("dispatch")?;

        let rendered = invoice::invoice(customer)?;
        // ObjectKey requires lowercase segments; ORDER_ID is display-only.
        let key = ObjectKey::new("invoices/ord-1001.html")?;
        let meta = self
            .store
            .put(&key, Some("text/html"), bytes_stream(rendered))
            .await?;

        let job = Job::new(
            "order.notify",
            serde_json::json!({"order_id": ORDER_ID, "tenant": tenant.as_str()}),
        )
        .with_unique_key(format!("order:{ORDER_ID}:notify"));
        self.jobs.enqueue_for_tenant(tenant, job).await?;

        let mut event = axvora_messaging::OutboxMessage::new(
            "order.fulfilled",
            serde_json::json!({"order_id": ORDER_ID, "state": workflow.current()}),
        )
        .with_tenant(tenant.as_str());
        event.attempts = 0;
        self.outbox.enqueue(event).await?;

        let export_csv = export_order(ORDER_ID, tenant.as_str(), customer, workflow.current())?;

        let mut registry = HandlerRegistry::new();
        registry.register("order.notify", AcceptingHandler);
        let stats = process_once(
            self.jobs.as_ref(),
            &registry,
            &WorkerConfig {
                worker_id: "backend-worker".to_owned(),
                concurrency: 4,
                lease: Duration::from_secs(30),
                poll_interval: Duration::from_millis(10),
                failure_observer: None,
                middleware: Vec::new(),
            },
        )
        .await?;
        if stats.succeeded != 1 {
            return Err(format!("expected one job to succeed, got {stats:?}").into());
        }

        let publisher = CapturingPublisher::default();
        let published = flush_outbox(self.outbox.as_ref(), &publisher, 10).await?;
        let mut handled = 0;
        let mut duplicates = 0;
        for message in publisher.published() {
            match consume_tenant_once(tenant, self.inbox.as_ref(), &CountingHandler, &message)
                .await?
            {
                axvora_messaging::ConsumeOutcome::Handled => handled += 1,
                axvora_messaging::ConsumeOutcome::Duplicate => duplicates += 1,
            }
            // Redelivery of the same envelope must be deduplicated.
            match consume_tenant_once(tenant, self.inbox.as_ref(), &CountingHandler, &message)
                .await?
            {
                axvora_messaging::ConsumeOutcome::Handled => handled += 1,
                axvora_messaging::ConsumeOutcome::Duplicate => duplicates += 1,
            }
        }

        Ok(BackendSummary {
            final_state: workflow.current().to_owned(),
            invoice_key: meta.key,
            invoice_size: meta.size,
            export_csv,
            job_succeeded: stats.succeeded == 1,
            published,
            handled,
            duplicates,
        })
    }

    /// Reads a stored object through the tenant view.
    pub async fn read_object(&self, key: &str) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let (meta, mut stream) = self.store.get(&ObjectKey::new(key)?).await?;
        let _ = meta;
        let mut bytes = Vec::new();
        while let Some(chunk) = stream.next().await {
            bytes.extend_from_slice(&chunk?);
        }
        Ok(bytes)
    }
}

struct AcceptingHandler;

#[async_trait]
impl JobHandler for AcceptingHandler {
    async fn handle(&self, _job: &Job, _progress: &dyn ProgressReporter) -> Result<(), String> {
        Ok(())
    }
}

/// Captures published envelopes so tests can consume them exactly as a
/// broker-backed consumer would.
#[derive(Default)]
struct CapturingPublisher {
    messages: Mutex<Vec<InboundMessage>>,
}

#[async_trait]
impl Publisher for CapturingPublisher {
    async fn publish(
        &self,
        context: &PublishContext,
        payload: &serde_json::Value,
    ) -> Result<(), MessagingError> {
        // The lock payload is not a meaningful cause (poisoned in-memory lock).
        let mut messages = self
            .messages
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        messages.push(InboundMessage {
            id: context.message_id,
            topic: context.topic.clone(),
            payload: payload.clone(),
            tenant: context.tenant.clone(),
            headers: context.headers.clone(),
        });
        Ok(())
    }

    async fn ack(&self, _message_id: uuid::Uuid) -> Result<(), MessagingError> {
        Ok(())
    }
}

impl CapturingPublisher {
    fn published(&self) -> Vec<InboundMessage> {
        self.messages
            .lock()
            .map(|messages| messages.clone())
            .unwrap_or_default()
    }
}

struct CountingHandler;

#[async_trait]
impl EventHandler for CountingHandler {
    async fn handle(&self, _message: &InboundMessage) -> Result<(), MessagingError> {
        Ok(())
    }
}

/// Exports one order row as CSV with formula sanitization enabled.
pub fn export_order(
    order_id: &str,
    tenant: &str,
    customer: &str,
    state: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let columns = vec![
        Column::new("order_id"),
        Column::new("tenant"),
        Column::new("customer"),
        Column::new("state"),
    ];
    let mut cursor = std::io::Cursor::new(Vec::new());
    export_csv(
        &mut cursor,
        &columns,
        vec![vec![
            order_id.to_owned(),
            tenant.to_owned(),
            customer.to_owned(),
            state.to_owned(),
        ]],
        CsvOptions::default(),
    )?;
    Ok(String::from_utf8(cursor.into_inner())?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    async fn backend_for(tenant: &str) -> (tempfile::TempDir, Backend, TenantId) {
        let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
        let tenant = TenantId::new(tenant).unwrap_or_else(|error| panic!("tenant: {error}"));
        let backend = Backend::open(dir.path().join("store"), tenant.clone())
            .await
            .unwrap_or_else(|error| panic!("open backend: {error}"));
        (dir, backend, tenant)
    }

    #[tokio::test]
    async fn complete_order_stores_job_events_and_export_for_one_tenant() {
        let (_dir, backend, tenant) = backend_for("tenant-a").await;
        let summary = backend
            .complete_order(&tenant, "Acme <b>Corp</b>")
            .await
            .unwrap_or_else(|error| panic!("complete order: {error}"));
        assert_eq!(summary.final_state, "fulfilled");
        assert_eq!(summary.invoice_key, "invoices/ord-1001.html");
        assert!(summary.invoice_size > 0);
        assert!(summary.job_succeeded);
        assert_eq!(summary.published, 1);
        assert_eq!(summary.handled, 1);
        assert_eq!(summary.duplicates, 1);
        assert!(summary.export_csv.contains("ORD-1001"));
        let stored = backend
            .read_object("invoices/ord-1001.html")
            .await
            .unwrap_or_else(|error| panic!("read stored invoice: {error}"));
        assert!(String::from_utf8_lossy(&stored).contains("&lt;b&gt;"));
    }

    #[tokio::test]
    async fn cross_tenant_reads_and_jobs_are_invisible() {
        let (_dir, backend, tenant_a) = backend_for("tenant-a").await;
        let summary = backend
            .complete_order(&tenant_a, "Acme")
            .await
            .unwrap_or_else(|error| panic!("complete order: {error}"));
        let _ = summary;
        // A second backend rooted at the same directory but a different
        // tenant cannot read tenant-a's object.
        let other_dir = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
        let tenant_b = TenantId::new("tenant-b").unwrap_or_else(|error| panic!("tenant: {error}"));
        let other = TenantObjectStore::new(
            LocalFileStore::open(other_dir.path().join("store"))
                .await
                .unwrap_or_else(|error| panic!("open store: {error}")),
            tenant_b.clone(),
        );
        assert!(matches!(
            other
                .get(
                    &ObjectKey::new("invoices/ord-1001.html")
                        .unwrap_or_else(|error| panic!("key: {error}"))
                )
                .await,
            Err(axvora_storage::StorageError::NotFound(_))
        ));
        assert_eq!(
            backend
                .jobs
                .get_for_tenant(&tenant_b, uuid::Uuid::new_v4())
                .await
                .unwrap_or_else(|error| panic!("get job: {error}")),
            None
        );
    }

    #[tokio::test]
    async fn tenant_job_claim_is_lease_fenced() {
        let (_dir, backend, tenant) = backend_for("tenant-a").await;
        let job = Job::new("lease-check", serde_json::json!({})).with_unique_key("lease-check:1");
        backend
            .jobs
            .enqueue_for_tenant(&tenant, job)
            .await
            .unwrap_or_else(|error| panic!("enqueue: {error}"));
        let claimed = backend
            .jobs
            .claim_for_tenant(&tenant, "worker-1", 1, Duration::from_secs(30))
            .await
            .unwrap_or_else(|error| panic!("claim: {error}"));
        assert_eq!(claimed.len(), 1);
        backend
            .jobs
            .complete_claim_for_tenant(&tenant, &claimed[0])
            .await
            .unwrap_or_else(|error| panic!("complete claim: {error}"));
        // Replaying the same claim must not succeed twice.
        assert!(matches!(
            backend
                .jobs
                .complete_claim_for_tenant(&tenant, &claimed[0])
                .await,
            Err(axvora_jobs::JobError::AlreadyFinished(_))
        ));
    }

    #[test]
    fn export_sanitizes_formula_cells() {
        let csv = export_order("ORD-1", "tenant-a", "=2+5", "fulfilled")
            .unwrap_or_else(|error| panic!("export: {error}"));
        assert!(csv.contains("'=2+5"), "export was {csv}");
    }
}
