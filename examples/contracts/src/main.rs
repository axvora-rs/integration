//! Demonstrates composing AXVORA service contracts without a running host.
//!
//! The example builds a small set of [`Service`] implementations, validates the
//! declared route contracts for conflicts, and produces a dependency-respecting
//! start order. It uses only the core contracts, so it compiles with the facade
//! default feature set.

use std::collections::{BTreeMap, BTreeSet};

use axvora::{
    RouteContract, Service, ServiceDatabaseDependency, ServiceDependency, ServiceDescriptor,
    ServiceId,
};

#[cfg(feature = "ai-reference")]
mod ai_reference;

/// Orders and health checks.
struct OperationsService;

impl Service for OperationsService {
    fn descriptor(&self) -> ServiceDescriptor {
        let mut descriptor = ServiceDescriptor::new(service_id("operations"), "1.2.0");
        descriptor.routes.push(route("GET", "/health"));
        descriptor.routes.push(route("GET", "/ready"));
        descriptor
            .databases
            .push(ServiceDatabaseDependency::required("primary"));
        descriptor
    }
}

/// Billing depends on operations for readiness and owns its own tables.
struct BillingService;

impl Service for BillingService {
    fn descriptor(&self) -> ServiceDescriptor {
        let mut descriptor = ServiceDescriptor::new(service_id("billing"), "2.0.0");
        descriptor
            .dependencies
            .push(ServiceDependency::required(service_id("operations")));
        descriptor.required_capabilities.push("database".to_owned());
        descriptor.optional_capabilities.push("audit".to_owned());
        descriptor.routes.push(route("POST", "/invoices"));
        descriptor.routes.push(route("GET", "/invoices/{id}"));
        descriptor
            .databases
            .push(ServiceDatabaseDependency::required("billing"));
        descriptor
    }
}

/// Reporting optionally consumes billing data.
struct ReportingService;

impl Service for ReportingService {
    fn descriptor(&self) -> ServiceDescriptor {
        let mut descriptor = ServiceDescriptor::new(service_id("reporting"), "0.9.0");
        descriptor
            .dependencies
            .push(ServiceDependency::optional(service_id("billing")));
        descriptor.routes.push(route("GET", "/reports/monthly"));
        descriptor
    }
}

fn service_id(value: &str) -> ServiceId {
    ServiceId::new(value).unwrap_or_else(|error| panic!("invalid service id: {error}"))
}

fn route(method: &str, path: &str) -> RouteContract {
    RouteContract {
        method: method.to_owned(),
        path: path.to_owned(),
    }
}

fn run_core() {
    let services: Vec<Box<dyn Service>> = vec![
        Box::new(OperationsService),
        Box::new(BillingService),
        Box::new(ReportingService),
    ];
    let descriptors: BTreeMap<String, ServiceDescriptor> = services
        .iter()
        .map(|service| {
            let descriptor = service.descriptor();
            (descriptor.id.to_string(), descriptor)
        })
        .collect();

    let conflicts = route_conflicts(&descriptors);
    let order = start_order(&descriptors);

    println!("services: {}", descriptors.len());
    for (id, descriptor) in &descriptors {
        println!(
            "  {id} v{v} — {} route(s), {} required dependency(ies)",
            descriptor.routes.len(),
            descriptor
                .dependencies
                .iter()
                .filter(|dependency| !dependency.optional)
                .count(),
            v = descriptor.version,
        );
    }

    if conflicts.is_empty() {
        println!("route contracts: no conflicts");
    } else {
        for ((method, path), owners) in &conflicts {
            println!("route conflict: {method} {path} declared by {owners:?}");
        }
    }

    match order {
        Some(order) => println!("start order: {}", order.join(" -> ")),
        None => println!("start order: unresolved (dependency cycle)"),
    }
}

#[cfg(not(feature = "ai-reference"))]
fn main() {
    run_core();
    println!("AI is disabled; core contract services remain available");
}

#[cfg(feature = "ai-reference")]
#[tokio::main]
async fn main() {
    run_core();
    match ai_reference::run().await {
        Ok(report) => println!(
            "AI reference workflows: {} complete, {} MCP use case(s) exposed, search selected {}, extracted {} notice day(s)",
            report.workflow_count,
            report.exposed_mcp_tools,
            report.semantic_search_source,
            report.extracted_notice_days,
        ),
        Err(_) => {
            println!("optional AI workflows unavailable; core contract services remain available")
        }
    }
}

/// Finds routes declared by more than one service.
fn route_conflicts(
    descriptors: &BTreeMap<String, ServiceDescriptor>,
) -> BTreeMap<(String, String), Vec<String>> {
    let mut owners: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    for (id, descriptor) in descriptors {
        for route in &descriptor.routes {
            owners
                .entry((route.method.clone(), route.path.clone()))
                .or_default()
                .push(id.clone());
        }
    }
    owners
        .into_iter()
        .filter(|(_, services)| services.len() > 1)
        .collect()
}

/// Produces a start order where required dependencies precede their dependents.
///
/// Returns `None` when the required dependency graph contains a cycle. Optional
/// dependencies do not constrain the order.
fn start_order(descriptors: &BTreeMap<String, ServiceDescriptor>) -> Option<Vec<String>> {
    let mut remaining: BTreeMap<String, BTreeSet<String>> = descriptors
        .iter()
        .map(|(id, descriptor)| {
            let prerequisites = descriptor
                .dependencies
                .iter()
                .filter(|dependency| !dependency.optional)
                .filter(|dependency| descriptors.contains_key(dependency.service.as_str()))
                .map(|dependency| dependency.service.to_string())
                .collect();
            (id.clone(), prerequisites)
        })
        .collect();

    let mut order = Vec::with_capacity(descriptors.len());
    while !remaining.is_empty() {
        let ready: Vec<String> = remaining
            .iter()
            .filter(|(_, prerequisites)| prerequisites.is_empty())
            .map(|(id, _)| id.clone())
            .collect();
        if ready.is_empty() {
            return None;
        }
        for id in &ready {
            remaining.remove(id);
        }
        for prerequisites in remaining.values_mut() {
            for id in &ready {
                prerequisites.remove(id);
            }
        }
        order.extend(ready);
    }
    Some(order)
}
