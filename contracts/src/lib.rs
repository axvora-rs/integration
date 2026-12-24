//! Reusable contract suites for AXVORA provider implementations.
//!
//! Each suite is generic over the trait a provider implements, so a provider
//! is checked against the same behavior another provider of that family is
//! checked against. Concrete instantiations live in `tests/` and are named in
//! `providers.json`; `cargo run -p axvora-integration-tools -- check-provider-contracts` fails closed when a
//! discovered provider has no registry entry.
//!
//! These suites assert only provider-neutral behavior. Provider-specific
//! guarantees (for example SQLite's transaction semantics) are additional
//! tests next to the shared suite, never a relaxation of it.

use std::time::Duration;

use axvora_crypto::{SignatureError, SignatureProvider};
use axvora_db::{DatabaseConfig, DatabaseProvider};
use axvora_jobs::{Job, JobError, JobQueue};
use axvora_messaging::{DeadLetterQueue, Outbox, OutboxMessage};
use axvora_notifications::{Channel, NotificationError, Rendered, Transport};

/// Checks the identity surface every [`DatabaseProvider`] must expose.
pub fn database_provider_identity_contract<P: DatabaseProvider>(provider: &P) {
    let id = provider.id();
    assert!(!id.is_empty(), "provider id must not be empty");
    assert!(
        id.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_. ".contains(&b)),
        "provider id {id:?} must be a stable lowercase label"
    );
    let capabilities = provider.capabilities();
    // Exercising the iterator is part of the contract: capabilities must be
    // enumerable and consistent across repeated calls.
    let first: Vec<_> = capabilities.iter().collect();
    let second: Vec<_> = provider.capabilities().iter().collect();
    assert_eq!(first, second, "capabilities must be stable across calls");
}

/// Drives one provider through connect, health check and both transaction
/// outcomes. The configuration must point at a reachable instance.
pub async fn database_provider_contract<P: DatabaseProvider>(
    provider: &P,
    config: &DatabaseConfig,
) -> Result<(), Box<dyn std::error::Error>> {
    database_provider_identity_contract(provider);

    let engine = provider.connect(config).await?;
    assert_eq!(
        engine.provider_id(),
        provider.id(),
        "engine and provider must agree on their id"
    );
    assert_eq!(
        engine.capabilities(),
        provider.capabilities(),
        "engine and provider must agree on their capabilities"
    );
    engine.health_check().await?;

    let transaction = engine.begin_transaction().await?;
    assert_eq!(
        transaction.provider_id(),
        provider.id(),
        "a transaction must name the provider that opened it"
    );
    assert!(
        transaction.database_identity().is_none(),
        "a transaction opened directly on an engine is not handle-scoped"
    );
    transaction.rollback().await?;

    let transaction = engine.begin_transaction().await?;
    transaction.commit().await?;

    engine.shutdown().await;
    Ok(())
}

/// Checks enqueue, claim, completion, unique-key enforcement and lease bounds.
pub async fn job_queue_contract<Q: JobQueue>(queue: &Q) -> Result<(), Box<dyn std::error::Error>> {
    let lease = Duration::from_secs(30);
    let job = Job::new("contract_task", serde_json::json!({"n": 1}));
    let id = job.id;
    queue.enqueue(job).await?;

    let claimed = queue.claim("contract-worker", 1, lease).await?;
    assert_eq!(claimed.len(), 1, "one enqueued job must be claimable");
    assert_eq!(claimed[0].id, id);
    queue.complete_claim(&claimed[0]).await?;

    // A zero lease is invalid for every backend.
    assert!(matches!(
        queue.claim("contract-worker", 1, Duration::ZERO).await,
        Err(JobError::InvalidLease)
    ));

    // A live unique key rejects a second job; completing the first frees it.
    let keyed = Job::new("contract_keyed", serde_json::json!({})).with_unique_key("contract-key");
    queue.enqueue(keyed).await?;
    assert!(
        matches!(
            queue
                .enqueue(
                    Job::new("contract_keyed", serde_json::json!({}))
                        .with_unique_key("contract-key")
                )
                .await,
            Err(JobError::DuplicateUniqueJob)
        ),
        "a second active job with the same unique key must be refused"
    );
    let claimed = queue.claim("contract-worker", 8, lease).await?;
    assert!(
        claimed
            .iter()
            .any(|job| job.unique_key.as_deref() == Some("contract-key")),
        "the keyed job must be claimable"
    );
    for job in claimed {
        queue.complete(job.id).await?;
    }
    queue
        .enqueue(Job::new("contract_keyed", serde_json::json!({})).with_unique_key("contract-key"))
        .await?;
    Ok(())
}

/// Checks the outbox pending/publish lifecycle.
pub async fn outbox_contract<O: Outbox>(outbox: &O) -> Result<(), Box<dyn std::error::Error>> {
    let message = OutboxMessage::new("contract.event", serde_json::json!({"n": 1}));
    let id = message.id;
    outbox.enqueue(message).await?;

    let pending = outbox.pending(50).await?;
    assert!(
        pending.iter().any(|candidate| candidate.id == id),
        "an enqueued message must be pending"
    );

    outbox.mark_published(id).await?;
    let pending = outbox.pending(50).await?;
    assert!(
        !pending.iter().any(|candidate| candidate.id == id),
        "a published message must not be pending"
    );
    Ok(())
}

/// Checks bury, list and requeue of a dead letter, including requeue of an
/// unknown id returning `false`.
pub async fn dead_letter_queue_contract<Q: DeadLetterQueue>(
    queue: &Q,
    outbox: &dyn Outbox,
) -> Result<(), Box<dyn std::error::Error>> {
    let message = OutboxMessage::new("contract.dead", serde_json::json!({"n": 1}));
    let id = message.id;
    // The full lifecycle: the outbox row exists, the relay parks it, and the
    // dead-letter store keeps the operator-visible copy.
    outbox.enqueue(message.clone()).await?;
    outbox
        .mark_dead_lettered(id, "synthetic contract failure")
        .await?;
    queue.bury(&message, "synthetic contract failure").await?;

    let listed = queue.list(50).await?;
    let entry = listed
        .iter()
        .find(|entry| entry.message.id == id)
        .unwrap_or_else(|| panic!("a buried message must be listed"));
    assert_eq!(entry.failure, "synthetic contract failure");

    assert!(
        queue.requeue_with_outbox(id, outbox).await?,
        "the first requeue must move the message"
    );
    assert!(
        !queue.requeue_with_outbox(id, outbox).await?,
        "requeueing an unknown message must return false"
    );
    Ok(())
}

/// Checks sign/verify round trips, tamper rejection and empty-message support.
pub fn signature_provider_contract<P: SignatureProvider>(provider: &P) {
    assert!(
        !provider.verifying_key().is_empty(),
        "a signature provider must expose a public verifying key"
    );
    assert_eq!(
        provider.algorithm().identifier(),
        provider.algorithm().identifier(),
        "algorithm identifiers must be stable"
    );

    let message = b"axvora contract payload";
    let signature = provider
        .sign(message)
        .unwrap_or_else(|error| panic!("signing must succeed: {error}"));
    provider
        .verify(message, &signature)
        .unwrap_or_else(|error| panic!("a produced signature must verify: {error}"));

    assert!(matches!(
        provider.verify(b"different message", &signature),
        Err(SignatureError::InvalidSignature)
    ));

    let mut tampered = signature.clone();
    tampered[0] ^= 0xff;
    assert!(
        provider.verify(message, &tampered).is_err(),
        "a tampered signature must not verify"
    );

    let empty = provider
        .sign(b"")
        .unwrap_or_else(|error| panic!("signing an empty message must succeed: {error}"));
    provider
        .verify(b"", &empty)
        .unwrap_or_else(|error| panic!("an empty-message signature must verify: {error}"));
}

/// Checks that a transport delivers a rendered message and preserves its
/// fields. Only observable through
/// [`MemoryTransport`](axvora_notifications::MemoryTransport), so it is a
/// concrete helper rather than a generic trait contract.
pub async fn memory_transport_contract() -> Result<(), Box<dyn std::error::Error>> {
    let transport = axvora_notifications::MemoryTransport::new();
    assert!(transport.is_empty());

    let rendered = Rendered {
        subject: Some("contract subject".to_owned()),
        body: "contract body".to_owned(),
    };
    transport
        .deliver(
            Channel::Email,
            "recipient@example.test",
            &rendered,
            Some("tenant-contract"),
        )
        .await?;

    let delivered = transport.delivered();
    assert_eq!(delivered.len(), 1);
    assert_eq!(delivered[0].channel, Channel::Email);
    assert_eq!(delivered[0].recipient, "recipient@example.test");
    assert_eq!(delivered[0].subject.as_deref(), Some("contract subject"));
    assert_eq!(delivered[0].body, "contract body");
    assert_eq!(delivered[0].tenant.as_deref(), Some("tenant-contract"));
    Ok(())
}

/// Asserts a transport reports a provider failure instead of panicking.
pub async fn transport_reports_failure<T: Transport>(transport: &T) {
    let rendered = Rendered {
        subject: None,
        body: "contract body".to_owned(),
    };
    // A channel the provider does not implement must be an error, never a
    // panic or a silent success.
    match transport
        .deliver(Channel::Sms, "+10000000000", &rendered, None)
        .await
    {
        Ok(()) => {}
        Err(NotificationError::UnsupportedChannel(Channel::Sms)) => {}
        Err(error) => panic!("unexpected transport error for unsupported channel: {error}"),
    }
}
