//! Explicit, deny-by-default authorization.
//!
//! Every article route names the action it performs and asks the
//! [`RbacPolicy`] for a decision. Unknown roles grant nothing, anonymous
//! principals are denied by the policy, and the tenant boundary is checked
//! before the role check.

use axvora::auth::Principal;
use axvora::authz::{
    AuthorizationRequest, Authorizer, RbacPolicy, Resource, Role, Subject, ensure_same_tenant,
};

/// Resource kind used by every newsfeed permission.
pub const ARTICLE_RESOURCE: &str = "article";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Read,
    Write,
    Publish,
    Moderate,
}

impl Action {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Publish => "publish",
            Self::Moderate => "moderate",
        }
    }
}

/// Roles for the reference app. A caller with no recognized role is denied.
pub fn policy() -> RbacPolicy {
    let mut policy = RbacPolicy::new();
    policy.add_role(
        Role::new("reader")
            .grant(permission("article:read"))
            .deny(permission("article:publish"))
            .deny(permission("article:moderate"))
            .deny(permission("article:write")),
    );
    policy.add_role(
        Role::new("author")
            .grant(permission("article:read"))
            .grant(permission("article:write"))
            .grant(permission("article:publish")),
    );
    policy.add_role(
        Role::new("moderator")
            .grant(permission("article:read"))
            .grant(permission("article:moderate")),
    );
    policy
}

fn permission(value: &str) -> axvora::authz::Permission {
    axvora::authz::Permission::new(value)
        .unwrap_or_else(|error| panic!("static permission is valid: {error}"))
}

#[derive(Debug, Eq, PartialEq)]
pub enum AuthzError {
    MissingTenant,
    CrossTenant,
    Denied,
}

/// The tenant a request must operate in. There is no default tenant: a token
/// without one is rejected rather than falling back to an empty scope.
pub fn principal_tenant(principal: &Principal) -> Result<&str, AuthzError> {
    principal
        .tenant
        .as_deref()
        .filter(|tenant| !tenant.is_empty())
        .ok_or(AuthzError::MissingTenant)
}

/// Authorizes `action` on an article in `resource_tenant`.
pub fn authorize(
    policy: &RbacPolicy,
    principal: &Principal,
    action: Action,
    resource_tenant: &str,
    resource_id: Option<i64>,
) -> Result<(), AuthzError> {
    let tenant = principal_tenant(principal)?;
    ensure_same_tenant(Some(tenant), Some(resource_tenant)).map_err(|_| AuthzError::CrossTenant)?;

    let mut subject = Subject::new(principal.subject.clone()).with_tenant(tenant);
    for role in &principal.roles {
        subject = subject.with_role(role.clone());
    }
    let mut resource = Resource::new(ARTICLE_RESOURCE).with_tenant(resource_tenant);
    if let Some(id) = resource_id {
        resource = resource.with_id(id.to_string());
    }
    let request = AuthorizationRequest::new(subject, action.as_str(), resource);
    if policy.authorize(&request).decision.is_allowed() {
        Ok(())
    } else {
        Err(AuthzError::Denied)
    }
}
