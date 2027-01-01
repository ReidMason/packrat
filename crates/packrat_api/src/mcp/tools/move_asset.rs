use packrat_application::{AssetCommandError, update_asset};
use packrat_domain::PermissionSlug;
use packrat_domain::aggregates::partial_asset::{ExpectedAsset, PartialAsset};
use packrat_domain::asset::AssetId;
use packrat_domain::tenant::TenantId;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::assets::{asset_not_found, container_not_found, not_a_container, path_text};
use super::workspaces::Workspace;
use super::{internal_error, present};
use crate::mcp::caller::Caller;
use crate::mcp::server::McpServer;

#[derive(Deserialize, JsonSchema)]
struct MoveAsset {
    /// The workspace the asset is in.
    workspace_id: i64,
    asset_id: i64,
    /// The asset's `location_id` when you last looked it up: null if it was at the top level.
    #[serde(deserialize_with = "present")]
    #[schemars(required, extend("type" = ["integer", "null"]))]
    last_seen_location_id: Option<i64>,
    /// The ID of the container to move the asset into, or null to move it to the top level.
    #[serde(deserialize_with = "present")]
    #[schemars(required, extend("type" = ["integer", "null"]))]
    new_location_id: Option<i64>,
}

#[derive(Serialize, JsonSchema)]
struct MovedAsset {
    workspace: Workspace,
    asset_id: i64,
    /// Where the asset was before the move.
    old_path: String,
    /// Where the asset is now.
    new_path: String,
}

fn move_refused(
    err: AssetCommandError,
    asset_id: i64,
    new_location_id: Option<i64>,
    workspace: &Workspace,
) -> String {
    match (err, new_location_id) {
        (AssetCommandError::NotFound, _) => asset_not_found(asset_id, workspace),
        (
            AssetCommandError::ParentNotFound | AssetCommandError::ParentInAnotherTenant,
            Some(id),
        ) => container_not_found(id, workspace),
        (AssetCommandError::ParentNotAContainer, Some(id)) => not_a_container(id),
        (AssetCommandError::ParentInsideAsset, _) => {
            "An asset can't be moved into itself or anything it holds.".into()
        }
        (AssetCommandError::ChangedMeanwhile, _) => "Nothing was moved, because the asset is not in the location you last saw. Get it again, and tell the person where it is now before moving it.".into(),
        (err, _) => internal_error(err),
    }
}

#[tool_router(router = move_asset_tools, vis = "pub(super)")]
impl McpServer {
    #[tool(
        description = "Move an asset into a container, or to the top level. Everything the asset holds moves with it. Look up the asset and the container first to get their IDs. The move is refused if the asset is no longer in the location you last saw.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn move_asset(
        &self,
        Caller(token): Caller,
        Parameters(MoveAsset {
            workspace_id,
            asset_id,
            last_seen_location_id,
            new_location_id,
        }): Parameters<MoveAsset>,
    ) -> Result<Json<MovedAsset>, String> {
        let workspace = self
            .workspace(&token, workspace_id, PermissionSlug::AssetsWrite)
            .await?;
        let before = self.inventory(&workspace).await?;
        let id = AssetId::from(asset_id);
        let found = before
            .get(id)
            .ok_or_else(|| asset_not_found(asset_id, &workspace))?;
        let last_seen = last_seen_location_id.map(AssetId::from);
        let destination = new_location_id.map(AssetId::from);
        let changes = PartialAsset {
            parent: Some(destination),
            expected: ExpectedAsset {
                parent: Some(last_seen),
                ..Default::default()
            },
            ..Default::default()
        };
        let tenant_id = TenantId::from(workspace.id);
        update_asset(self.state.command.as_ref(), tenant_id, id, changes)
            .await
            .map_err(|err| move_refused(err, asset_id, new_location_id, &workspace))?;
        // A move that succeeds started from the last-seen location, even if `before` was stale.
        let name = &found.asset.name;
        Ok(Json(MovedAsset {
            asset_id,
            old_path: path_text(&before.path_in(last_seen, name)),
            new_path: path_text(&before.path_in(destination, name)),
            workspace,
        }))
    }
}
