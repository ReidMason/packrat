use packrat_application::{AssetCommandError, create_asset};
use packrat_domain::PermissionSlug;
use packrat_domain::asset::{AssetDescription, AssetId, NewAsset};
use packrat_domain::tenant::TenantId;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::assets::{Asset, container_not_found, not_a_container, parse_name, parse_tags};
use super::internal_error;
use super::workspaces::Workspace;
use crate::mcp::caller::Caller;
use crate::mcp::server::McpServer;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CreateAsset {
    /// The workspace to add the asset to.
    workspace_id: i64,
    name: String,
    description: Option<String>,
    /// Names of tags. Any the workspace does not have yet are created.
    #[serde(default)]
    tags: Vec<String>,
    /// The ID of the container to put the asset in. Without one, the asset is at the top level.
    location_id: Option<i64>,
    /// Whether the asset can hold other assets.
    #[serde(default)]
    is_container: bool,
}

#[derive(Serialize, JsonSchema)]
struct CreatedAsset {
    workspace: Workspace,
    asset: Asset,
    /// Whether the asset is in no container.
    at_top_level: bool,
}

fn create_refused(
    err: AssetCommandError,
    location_id: Option<i64>,
    workspace: &Workspace,
) -> String {
    match (err, location_id) {
        (
            AssetCommandError::ParentNotFound | AssetCommandError::ParentInAnotherTenant,
            Some(id),
        ) => container_not_found(id, workspace),
        (AssetCommandError::ParentNotAContainer, Some(id)) => not_a_container(id),
        (err, _) => internal_error(err),
    }
}

#[tool_router(router = create_asset_tools, vis = "pub(super)")]
impl McpServer {
    #[tool(
        description = "Add a new asset to a workspace. Look up the container it goes in first to get its ID. If the person did not say where the asset is, leave the location out and tell them it is at the top level.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn create_asset(
        &self,
        Caller(token): Caller,
        Parameters(CreateAsset {
            workspace_id,
            name,
            description,
            tags,
            location_id,
            is_container,
        }): Parameters<CreateAsset>,
    ) -> Result<Json<CreatedAsset>, String> {
        let workspace = self
            .workspace(&token, workspace_id, PermissionSlug::AssetsWrite)
            .await?;
        let new_asset = NewAsset {
            name: parse_name(&name)?,
            description: description.as_deref().and_then(AssetDescription::parse),
            parent: location_id.map(AssetId::from),
            is_container,
            tags: parse_tags(&tags)?,
        };
        // Read before creating: a failure afterwards would invite a retry, and a duplicate.
        let inventory = self.inventory(&workspace).await?;
        let tenant_id = TenantId::from(workspace.id);
        let created = create_asset(self.state.command.as_ref(), tenant_id, new_asset)
            .await
            .map_err(|err| create_refused(err, location_id, &workspace))?;
        Ok(Json(CreatedAsset {
            asset: Asset::new(&created, &inventory),
            at_top_level: created.asset.parent.is_none(),
            workspace,
        }))
    }
}
