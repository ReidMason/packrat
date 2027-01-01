use packrat_application::list_tenants_for_user;
use packrat_domain::PermissionSlug;
use packrat_domain::access_token::AccessToken;
use packrat_domain::tenant::{Tenant, TenantId};
use rmcp::handler::server::wrapper::Json;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::Serialize;

use super::internal_error;
use crate::mcp::caller::Caller;
use crate::mcp::server::McpServer;

pub(super) const TO_VIEW: &[PermissionSlug] = &[PermissionSlug::AssetsRead];
// Viewing too, as the result of a change shows the asset.
pub(super) const TO_CHANGE: &[PermissionSlug] =
    &[PermissionSlug::AssetsWrite, PermissionSlug::AssetsRead];

fn action(permission: PermissionSlug) -> &'static str {
    match permission {
        PermissionSlug::AssetsRead => "view",
        PermissionSlug::AssetsWrite => "change",
        PermissionSlug::AssetsDelete => "delete",
    }
}

#[derive(Serialize, JsonSchema)]
pub(super) struct Workspace {
    pub(super) id: i64,
    pub(super) name: String,
}

impl From<Tenant> for Workspace {
    fn from(tenant: Tenant) -> Self {
        Self {
            id: tenant.id.into(),
            name: tenant.name.into(),
        }
    }
}

#[derive(Serialize, JsonSchema)]
struct Workspaces {
    workspaces: Vec<Workspace>,
}

impl McpServer {
    /// The workspace, if both the access token and its user may do this there.
    pub(super) async fn workspace(
        &self,
        token: &AccessToken,
        id: i64,
        needed: &[PermissionSlug],
    ) -> Result<Workspace, String> {
        if let Some(missing) = needed.iter().find(|p| !token.access.allows(**p)) {
            return Err(format!(
                "This access token can't be used to {} assets.",
                action(*missing)
            ));
        }
        let tenant_id = TenantId::from(id);
        let tenants = list_tenants_for_user(self.state.tenant_query.as_ref(), token.user_id)
            .await
            .map_err(internal_error)?;
        let Some(tenant) = tenants.into_iter().find(|tenant| tenant.id == tenant_id) else {
            return Err(format!(
                "There is no workspace with ID {id}. List the workspaces to find the right one."
            ));
        };
        for permission in needed {
            let allowed = self
                .state
                .authorization
                .user_has_permission(token.user_id, tenant_id, *permission)
                .await
                .map_err(internal_error)?;
            if !allowed {
                return Err(format!(
                    "This person is not allowed to {} assets in the workspace {}.",
                    action(*permission),
                    tenant.name.as_str()
                ));
            }
        }
        Ok(tenant.into())
    }
}

#[tool_router(router = workspace_tools, vis = "pub(super)")]
impl McpServer {
    #[tool(
        description = "List the workspaces the person belongs to, with their IDs. A workspace is a separate inventory of assets.",
        annotations(read_only_hint = true)
    )]
    async fn list_workspaces(&self, Caller(token): Caller) -> Result<Json<Workspaces>, String> {
        let tenants = list_tenants_for_user(self.state.tenant_query.as_ref(), token.user_id)
            .await
            .map_err(internal_error)?;
        Ok(Json(Workspaces {
            workspaces: tenants.into_iter().map(Workspace::from).collect(),
        }))
    }
}
