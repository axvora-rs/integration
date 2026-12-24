use std::error::Error;

use axvora_authz::{
    AuthorizationRequest, Authorizer, Permission, RbacPolicy, Resource, Role, Subject,
};

use crate::{ORDER_ID, TENANT};

pub(crate) fn order_approval_policy() -> Result<RbacPolicy, Box<dyn Error>> {
    let mut policy = RbacPolicy::new();
    policy.add_role(
        Role::new("order-approver")
            .scoped_to(TENANT)
            .grant(Permission::new("orders:approve")?),
    );
    Ok(policy)
}

pub(crate) fn authorize_approval(policy: &RbacPolicy, subject: Subject, tenant: &str) -> bool {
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
