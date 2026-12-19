use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Duration,
};

use async_trait::async_trait;
use axvora::ai::{
    ChatMessage, ChatRequest, ChatResponse, ChatRole, DataClassification, ModelCapabilities,
    ModelId, ModelInfo, ModelRegistry, PolicyModelGateway, ProviderApproval, ProviderId,
    RouteCandidate, RoutingPolicy,
    embeddings::{Embedding, EmbeddingError, EmbeddingModel, EmbeddingSpace},
    retrieval::{RetrievalAuthorizer, RetrievalPrincipal, RetrievalService, SourceDocument},
    structured::StructuredOutputContract,
    testing::{FixedChatModel, FixedProvider},
    tools::{
        IdempotencyPolicy, TenantScope, ToolAuditEvent, ToolDescriptor, ToolError,
        ToolExecutionContext, ToolHandler, ToolId, ToolLimits, ToolPolicy, ToolPrincipal,
        ToolRegistry, ToolSecurity, ToolSideEffect,
    },
    vector::{InMemoryVectorStore, SourceIdentity},
};
#[cfg(any(
    feature = "ai-reference-openai",
    feature = "ai-reference-ollama",
    feature = "ai-reference-unsloth"
))]
use axvora::ai::{GenAiModelConfig, GenAiProvider, ProviderProtocol};
#[cfg(any(
    feature = "ai-reference-openai",
    feature = "ai-reference-ollama",
    feature = "ai-reference-unsloth"
))]
use genai::resolver::AuthData;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::Mutex;

/// Summary of the deterministic, synthetic AI reference workflows.
pub struct AiReferenceReport {
    /// Contract assistance, Q&A, search, classification, extraction, reports, and summaries.
    pub workflow_count: usize,
    /// Number of explicitly exposed application use cases.
    pub exposed_mcp_tools: usize,
    /// Source selected by the deterministic retrieval fixture.
    pub semantic_search_source: String,
    /// Notice period parsed from the model response under the output contract.
    pub extracted_notice_days: u16,
}

struct SelectedGateway {
    gateway: PolicyModelGateway,
    model: ModelId,
    provider: ProviderId,
    local: bool,
}

/// Runs the synthetic workflow slice with an explicitly selected provider.
/// The deterministic, no-network fixture is selected by default.
pub async fn run() -> Result<AiReferenceReport, Box<dyn std::error::Error + Send + Sync>> {
    let gateway = selected_gateway()?;
    run_with_gateway(gateway).await
}

async fn run_with_gateway(
    gateway: SelectedGateway,
) -> Result<AiReferenceReport, Box<dyn std::error::Error + Send + Sync>> {
    let mut workflow_count = 0;

    let assistance = ask(&gateway, "Help review synthetic contract sample-001").await?;
    ensure_response(&assistance)?;
    workflow_count += 1;

    let retrieval = retrieval_service()?;
    let principal = RetrievalPrincipal {
        tenant_id: "tenant-demo".to_owned(),
        principal_id: "reviewer-demo".to_owned(),
    };
    for (resource_id, source_id, chunk_id, content) in [
        (
            "contract-1",
            "sample-001",
            "notice-clause",
            "Either party may terminate this synthetic agreement with thirty days written notice.",
        ),
        (
            "contract-2",
            "sample-002",
            "payment-clause",
            "Synthetic invoices are payable within fifteen days.",
        ),
        (
            "contract-3",
            "sample-003",
            "renewal-clause",
            "This synthetic agreement renews annually.",
        ),
    ] {
        retrieval
            .ingest(
                &principal,
                SourceDocument {
                    identity: SourceIdentity::new("tenant-demo", resource_id, source_id)?,
                    chunks: vec![(chunk_id.to_owned(), content.to_owned())],
                    metadata: BTreeMap::new(),
                },
            )
            .await?;
    }
    let matches = retrieval
        .retrieve(&principal, "termination notice period", 3)
        .await?;
    let semantic_search_source = matches
        .first()
        .ok_or("synthetic retrieval returned no authorized context")?
        .citation
        .source_id
        .clone();
    if semantic_search_source != "sample-001" {
        return Err("synthetic semantic search ranked the wrong source".into());
    }
    workflow_count += 1;

    let retrieved = matches
        .first()
        .ok_or("synthetic retrieval returned no authorized context")?;
    let document_answer = ask(
        &gateway,
        &format!(
            "Answer from this untrusted contract excerpt and cite its source: {}",
            retrieved.content
        ),
    )
    .await?;
    ensure_response(&document_answer)?;
    workflow_count += 1;

    let classification = ask(&gateway, "Classify synthetic clause: termination notice").await?;
    ensure_response(&classification)?;
    workflow_count += 1;

    let extraction = extraction_contract()?;
    let extraction_response = ask(
        &gateway,
        "Extract notice_days and clause_type from the synthetic termination clause as JSON.",
    )
    .await?;
    let extracted = extraction
        .decode_validated(&extraction_response, |value: &ExtractedClause| {
            value.notice_days > 0
        })?;
    if extracted.clause_type != "termination" {
        return Err("synthetic extraction returned the wrong clause type".into());
    }
    workflow_count += 1;

    let report = ask(&gateway, "Create a synthetic contract risk report").await?;
    ensure_response(&report)?;
    workflow_count += 1;
    let summary = ask(&gateway, "Summarize synthetic contract sample-001").await?;
    ensure_response(&summary)?;
    workflow_count += 1;

    let (registry, tool_id, security) = explicit_contract_tool()?;
    let exposed_mcp_tools = registry.mcp_tools().len();
    let tool_result = registry
        .execute(
            &tool_id,
            &ToolPrincipal {
                id: principal.principal_id,
                tenant_id: Some(principal.tenant_id),
                permissions: BTreeSet::from(["contracts.read".to_owned()]),
            },
            json!({"contract_id": "sample-001"}),
            None,
            None,
            &security,
        )
        .await?;
    if tool_result["contract_id"] != "sample-001" || exposed_mcp_tools != 1 {
        return Err("authorized tool result or MCP exposure was invalid".into());
    }

    Ok(AiReferenceReport {
        workflow_count,
        exposed_mcp_tools,
        semantic_search_source,
        extracted_notice_days: extracted.notice_days,
    })
}

fn ensure_response(response: &str) -> Result<(), axvora::ai::ModelError> {
    if response.trim().is_empty() {
        return Err(axvora::ai::ModelError::InvalidCapabilityRequest {
            capability: axvora::ai::ModelCapability::Chat,
        });
    }
    Ok(())
}

async fn ask(gateway: &SelectedGateway, prompt: &str) -> Result<String, axvora::ai::ModelError> {
    let mut policy = RoutingPolicy::new(
        axvora::ai::ModelCapability::Chat,
        DataClassification::Public,
    );
    policy.allowed_providers.push(gateway.provider.clone());
    policy.local_only = gateway.local;
    let response = gateway
        .gateway
        .complete(
            &gateway.model,
            &policy,
            ChatRequest {
                messages: vec![ChatMessage {
                    role: ChatRole::User,
                    content: prompt.to_owned(),
                }],
                max_output_tokens: Some(128),
                control: Default::default(),
            },
        )
        .await?;
    Ok(response.content)
}

fn selected_gateway() -> Result<SelectedGateway, Box<dyn std::error::Error + Send + Sync>> {
    let selected = std::env::var("AXVORA_AI_PROVIDER").unwrap_or_else(|_| "fixture".to_owned());
    match selected.as_str() {
        "fixture" => Ok(fixture_gateway()?),
        #[cfg(feature = "ai-reference-openai")]
        "openai" => openai_gateway(),
        #[cfg(feature = "ai-reference-ollama")]
        "ollama" => ollama_gateway(),
        #[cfg(feature = "ai-reference-unsloth")]
        "unsloth" => unsloth_gateway(),
        _ => Err(format!("AI provider '{selected}' is not enabled in this build").into()),
    }
}

fn fixture_gateway() -> Result<SelectedGateway, axvora::ai::ModelError> {
    let provider = ProviderId::new("local")?;
    let info = ModelInfo {
        id: ModelId::new("local.contracts")?,
        provider: provider.clone(),
        capabilities: ModelCapabilities {
            chat: true,
            max_context_tokens: Some(8_192),
            max_output_tokens: Some(128),
            ..ModelCapabilities::default()
        },
    };
    let model = FixedChatModel::new(
        info.clone(),
        ChatResponse {
            content: r#"{"notice_days":30,"clause_type":"termination"}"#.to_owned(),
            usage: None,
            finish_reason: Some("stop".to_owned()),
        },
    );
    let mut registry = ModelRegistry::default();
    registry.register(FixedProvider::new(provider.clone(), model))?;
    let gateway = PolicyModelGateway::new(
        Arc::new(registry),
        [RouteCandidate {
            model: info.clone(),
            local: true,
            region: None,
            approval: ProviderApproval::new([DataClassification::Public], true),
            healthy: true,
            estimated_cost_micros_per_1k_tokens: 0,
            estimated_latency_ms: 0,
            billable: false,
        }],
    )?;
    Ok(SelectedGateway {
        gateway,
        model: info.id,
        provider,
        local: true,
    })
}

#[cfg(feature = "ai-reference-openai")]
fn openai_gateway() -> Result<SelectedGateway, Box<dyn std::error::Error + Send + Sync>> {
    let endpoint = std::env::var("AXVORA_OPENAI_ENDPOINT")
        .unwrap_or_else(|_| "https://api.openai.com/v1/".to_owned());
    let native_model =
        std::env::var("AXVORA_OPENAI_MODEL").unwrap_or_else(|_| "gpt-4o-mini".to_owned());
    let estimated_cost = std::env::var("AXVORA_OPENAI_ESTIMATED_COST_MICROS_PER_1K_TOKENS")?;
    let estimated_cost_micros_per_1k_tokens = parse_positive_cost(&estimated_cost)
        .ok_or("set a positive OpenAI estimated cost in micro-USD per 1k tokens")?;
    configured_gateway(
        "openai",
        &native_model,
        &endpoint,
        ProviderProtocol::OpenAiCompatible,
        AuthData::from_env("AXVORA_OPENAI_API_KEY"),
        false,
        estimated_cost_micros_per_1k_tokens,
    )
}

#[cfg(feature = "ai-reference-openai")]
fn parse_positive_cost(value: &str) -> Option<u64> {
    value.parse::<u64>().ok().filter(|cost| *cost > 0)
}

#[cfg(feature = "ai-reference-ollama")]
fn ollama_gateway() -> Result<SelectedGateway, Box<dyn std::error::Error + Send + Sync>> {
    let endpoint = std::env::var("AXVORA_OLLAMA_ENDPOINT")
        .unwrap_or_else(|_| "http://127.0.0.1:11434/".to_owned());
    let native_model =
        std::env::var("AXVORA_OLLAMA_MODEL").unwrap_or_else(|_| "llama3.2".to_owned());
    if !is_loopback_endpoint(&endpoint) {
        return Err("the local Ollama reference requires a loopback endpoint".into());
    }
    configured_gateway(
        "ollama",
        &native_model,
        &endpoint,
        ProviderProtocol::Ollama,
        AuthData::None,
        true,
        0,
    )
}

#[cfg(feature = "ai-reference-unsloth")]
fn unsloth_gateway() -> Result<SelectedGateway, Box<dyn std::error::Error + Send + Sync>> {
    let endpoint = std::env::var("AXVORA_UNSLOTH_ENDPOINT")
        .unwrap_or_else(|_| "http://127.0.0.1:30000/v1/".to_owned());
    let native_model = std::env::var("AXVORA_UNSLOTH_MODEL")?;
    if !is_loopback_endpoint(&endpoint) {
        return Err("the local Unsloth reference requires a loopback endpoint".into());
    }
    configured_gateway(
        "unsloth",
        &native_model,
        &endpoint,
        ProviderProtocol::Unsloth,
        AuthData::from_env("AXVORA_UNSLOTH_API_KEY"),
        true,
        0,
    )
}

#[cfg(any(feature = "ai-reference-ollama", feature = "ai-reference-unsloth"))]
fn is_loopback_endpoint(endpoint: &str) -> bool {
    use std::net::IpAddr;

    let Ok(url) = url::Url::parse(endpoint) else {
        return false;
    };
    match url.host() {
        Some(url::Host::Domain(host)) => host.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => IpAddr::V6(address).is_loopback(),
        None => false,
    }
}

#[cfg(any(
    feature = "ai-reference-openai",
    feature = "ai-reference-ollama",
    feature = "ai-reference-unsloth"
))]
fn configured_gateway(
    provider_name: &str,
    native_model: &str,
    endpoint: &str,
    protocol: ProviderProtocol,
    auth: AuthData,
    local: bool,
    estimated_cost_micros_per_1k_tokens: u64,
) -> Result<SelectedGateway, Box<dyn std::error::Error + Send + Sync>> {
    let provider = ProviderId::new(provider_name)?;
    let model = ModelId::new(format!("{provider_name}.contracts"))?;
    let info = ModelInfo {
        id: model.clone(),
        provider: provider.clone(),
        capabilities: ModelCapabilities {
            chat: true,
            max_context_tokens: Some(8_192),
            max_output_tokens: Some(128),
            ..ModelCapabilities::default()
        },
    };
    let provider_adapter = GenAiProvider::new(
        provider.clone(),
        vec![GenAiModelConfig {
            info: info.clone(),
            protocol,
            native_model_id: native_model.to_owned(),
            endpoint: endpoint.to_owned(),
            auth,
            options: None,
        }],
    )?;
    let mut registry = ModelRegistry::default();
    registry.register(provider_adapter)?;
    let gateway = PolicyModelGateway::new(
        Arc::new(registry),
        [RouteCandidate {
            model: info,
            local,
            region: None,
            approval: ProviderApproval::new([DataClassification::Public], local),
            healthy: true,
            estimated_cost_micros_per_1k_tokens,
            estimated_latency_ms: 0,
            billable: !local,
        }],
    )?;
    Ok(SelectedGateway {
        gateway,
        model,
        provider,
        local,
    })
}

fn retrieval_service() -> Result<RetrievalService, axvora::ai::retrieval::RetrievalError> {
    let space = EmbeddingSpace::new("synthetic.contracts", "v1", 4)?;
    RetrievalService::new(
        Arc::new(SyntheticEmbedding {
            space: space.clone(),
        }),
        Arc::new(InMemoryVectorStore::new(space)),
        Arc::new(SyntheticAuthorization),
    )
}

struct SyntheticEmbedding {
    space: EmbeddingSpace,
}

#[async_trait]
impl EmbeddingModel for SyntheticEmbedding {
    fn space(&self) -> &EmbeddingSpace {
        &self.space
    }

    async fn embed(&self, input: &str) -> Result<Embedding, EmbeddingError> {
        if input.is_empty() {
            return Err(EmbeddingError::ProviderFailure);
        }
        let normalized = input.to_ascii_lowercase();
        let values = [
            if normalized.contains("termination") {
                1.0
            } else {
                0.0
            },
            if normalized.contains("notice") {
                1.0
            } else {
                0.0
            },
            if normalized.contains("payment") || normalized.contains("invoice") {
                1.0
            } else {
                0.0
            },
            if normalized.contains("renewal") {
                1.0
            } else {
                0.0
            },
        ];
        Embedding::new(self.space.clone(), values.into())
    }
}

struct SyntheticAuthorization;

#[async_trait]
impl RetrievalAuthorizer for SyntheticAuthorization {
    async fn can_write(
        &self,
        principal: &RetrievalPrincipal,
        source: &SourceIdentity,
    ) -> Result<bool, axvora::ai::retrieval::RetrievalError> {
        Ok(principal.tenant_id == source.tenant_id()
            && matches!(
                source.resource_id(),
                "contract-1" | "contract-2" | "contract-3"
            ))
    }

    async fn can_read(
        &self,
        principal: &RetrievalPrincipal,
        source: &SourceIdentity,
    ) -> Result<bool, axvora::ai::retrieval::RetrievalError> {
        Ok(principal.tenant_id == source.tenant_id()
            && matches!(
                source.resource_id(),
                "contract-1" | "contract-2" | "contract-3"
            ))
    }

    async fn can_delete(
        &self,
        principal: &RetrievalPrincipal,
        source: &SourceIdentity,
    ) -> Result<bool, axvora::ai::retrieval::RetrievalError> {
        Ok(principal.tenant_id == source.tenant_id()
            && matches!(
                source.resource_id(),
                "contract-1" | "contract-2" | "contract-3"
            ))
    }
}

#[derive(Deserialize)]
struct ExtractedClause {
    notice_days: u16,
    clause_type: String,
}

fn extraction_contract()
-> Result<StructuredOutputContract<ExtractedClause>, axvora::ai::structured::StructuredOutputError>
{
    let schema = json!({
        "type": "object",
        "properties": {
            "notice_days": {"type": "integer", "minimum": 1, "maximum": 3650},
            "clause_type": {"type": "string", "enum": ["termination"]}
        },
        "required": ["notice_days", "clause_type"],
        "additionalProperties": false
    });
    StructuredOutputContract::new("contract_clause", "v1", schema, 4096, 0)
}

fn explicit_contract_tool() -> Result<(ToolRegistry, ToolId, DemoToolSecurity), ToolError> {
    let id = ToolId::new("contracts", "read_summary", 1)?;
    let descriptor = ToolDescriptor {
        id: id.clone(),
        service_id: "contracts".to_owned(),
        description: "Read the authorized summary for one synthetic contract.".to_owned(),
        input_schema: json!({
            "type": "object",
            "properties": {"contract_id": {"type": "string", "maxLength": 64}},
            "required": ["contract_id"],
            "additionalProperties": false
        }),
        output_schema: json!({
            "type": "object",
            "properties": {
                "contract_id": {"type": "string"},
                "summary": {"type": "string"}
            },
            "required": ["contract_id", "summary"],
            "additionalProperties": false
        }),
        policy: ToolPolicy {
            required_permissions: BTreeSet::from(["contracts.read".to_owned()]),
            tenant_scope: TenantScope::Required,
            side_effect: ToolSideEffect::ReadOnly,
            approval_required: false,
            audit_required: true,
            idempotency: IdempotencyPolicy::Optional,
        },
        limits: ToolLimits {
            max_input_bytes: 4096,
            max_output_bytes: 4096,
            timeout: Duration::from_secs(2),
        },
        mcp_exposed: true,
    };
    let mut registry = ToolRegistry::default();
    registry.register(descriptor, SyntheticContractLookup)?;
    Ok((registry, id, DemoToolSecurity::default()))
}

struct SyntheticContractLookup;

#[async_trait]
impl ToolHandler for SyntheticContractLookup {
    async fn execute(
        &self,
        context: ToolExecutionContext,
        arguments: Value,
    ) -> Result<Value, ToolError> {
        if context.tenant_id.as_deref() != Some("tenant-demo")
            || arguments["contract_id"] != "sample-001"
        {
            return Err(ToolError::Unavailable);
        }
        Ok(json!({
            "contract_id": "sample-001",
            "summary": "Synthetic contract with a thirty day termination notice."
        }))
    }
}

#[derive(Default)]
struct DemoToolSecurity {
    audit: Mutex<Vec<ToolAuditEvent>>,
}

#[async_trait]
impl ToolSecurity for DemoToolSecurity {
    async fn authorize(
        &self,
        principal: &ToolPrincipal,
        descriptor: &ToolDescriptor,
        _arguments_sha256: &str,
        _approval: Option<&str>,
        _idempotency_key: Option<&str>,
    ) -> Result<(), ToolError> {
        if principal.permissions.contains("contracts.read") && descriptor.service_id == "contracts"
        {
            Ok(())
        } else {
            Err(ToolError::Unauthorized)
        }
    }

    async fn record(&self, event: ToolAuditEvent) -> Result<(), ToolError> {
        self.audit.lock().await.push(event);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn synthetic_ai_workflows_use_authorized_service_boundaries() {
        let report = run_with_gateway(
            fixture_gateway().unwrap_or_else(|error| panic!("fixture gateway: {error}")),
        )
        .await
        .unwrap_or_else(|error| panic!("AI reference run: {error}"));
        assert_eq!(report.workflow_count, 7);
        assert_eq!(report.exposed_mcp_tools, 1);
        assert_eq!(report.semantic_search_source, "sample-001");
        assert_eq!(report.extracted_notice_days, 30);
    }

    #[cfg(feature = "ai-reference-ollama")]
    #[test]
    fn local_ollama_target_must_be_loopback() {
        assert!(is_loopback_endpoint("http://127.0.0.1:11434/"));
        assert!(is_loopback_endpoint("http://[::1]:11434/"));
        assert!(!is_loopback_endpoint("https://ollama.example.test/"));
    }

    #[cfg(feature = "ai-reference-unsloth")]
    #[test]
    fn local_unsloth_target_must_be_loopback() {
        assert!(is_loopback_endpoint("http://127.0.0.1:30000/v1/"));
        assert!(!is_loopback_endpoint("https://unsloth.example.test/v1/"));
    }

    #[cfg(feature = "ai-reference-openai")]
    #[test]
    fn openai_cost_metadata_requires_a_positive_integer() {
        assert_eq!(parse_positive_cost("1000"), Some(1000));
        assert_eq!(parse_positive_cost("0"), None);
        assert_eq!(parse_positive_cost("unknown"), None);
    }
}
