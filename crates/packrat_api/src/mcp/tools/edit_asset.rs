use packrat_application::{AssetCommandError, update_asset};
use packrat_domain::aggregates::partial_asset::PartialAsset;
use packrat_domain::asset::{AssetDescription, AssetId};
use packrat_domain::tag::TagName;
use packrat_domain::tenant::TenantId;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::assets::{Asset, asset_not_found, parse_name, parse_tags};
use super::internal_error;
use super::workspaces::{TO_CHANGE, Workspace};
use crate::mcp::caller::Caller;
use crate::mcp::server::McpServer;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EditAsset {
    /// The workspace the asset is in.
    workspace_id: i64,
    asset_id: i64,
    /// The new name.
    name: Option<String>,
    /// The new description. An empty string clears it; null leaves it unchanged.
    description: Option<String>,
    /// Whether the asset can hold other assets.
    is_container: Option<bool>,
    /// Names of tags to add. Any the workspace does not have yet are created.
    #[serde(default)]
    add_tags: Vec<String>,
    /// Names of tags to take off the asset. Any it does not have are ignored.
    #[serde(default)]
    remove_tags: Vec<String>,
}

#[derive(Serialize, JsonSchema)]
struct EditedAsset {
    workspace: Workspace,
    /// The asset as it now is.
    asset: Asset,
}

fn edit_refused(err: AssetCommandError, asset_id: i64, workspace: &Workspace) -> String {
    match err {
        AssetCommandError::NotFound => asset_not_found(asset_id, workspace),
        AssetCommandError::ContainerNotEmpty => format!(
            "The asset with ID {asset_id} still holds other assets, so it has to stay a container. Nothing was changed."
        ),
        err => internal_error(err),
    }
}

fn saved_but_unread(asset_id: i64) -> String {
    format!(
        "The edit to the asset with ID {asset_id} was saved, but the asset couldn't be read back. Don't make the edit again. Get the asset later to see how it is now."
    )
}

fn check_no_tag_in_both(added: &[TagName], removed: &[TagName]) -> Result<(), String> {
    let is_removed = |tag: &&TagName| removed.iter().any(|r| r.normalized() == tag.normalized());
    match added.iter().find(is_removed) {
        Some(tag) => Err(format!(
            "The tag {} can't be both added and removed.",
            tag.as_str()
        )),
        None => Ok(()),
    }
}

#[tool_router(router = edit_asset_tools, vis = "pub(super)")]
impl McpServer {
    #[tool(
        description = "Change an asset's name, description, tags or whether it is a container. Look up the asset first to get its ID. Anything left out is unchanged, and if any change is refused, none are made. It can't change where an asset is: use move_asset for that.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn edit_asset(
        &self,
        Caller(token): Caller,
        Parameters(EditAsset {
            workspace_id,
            asset_id,
            name,
            description,
            is_container,
            add_tags,
            remove_tags,
        }): Parameters<EditAsset>,
    ) -> Result<Json<EditedAsset>, String> {
        let workspace = self.workspace(&token, workspace_id, TO_CHANGE).await?;
        let changes = PartialAsset {
            name: name.as_deref().map(parse_name).transpose()?,
            description: description.as_deref().map(AssetDescription::parse),
            is_container,
            add_tags: parse_tags(&add_tags)?,
            remove_tags: parse_tags(&remove_tags)?,
            ..Default::default()
        };
        if changes == PartialAsset::default() {
            return Err(
                "Say what to change: the name, description, tags or whether it is a container."
                    .into(),
            );
        }
        check_no_tag_in_both(&changes.add_tags, &changes.remove_tags)?;
        let id = AssetId::from(asset_id);
        let tenant_id = TenantId::from(workspace.id);
        update_asset(self.state.command.as_ref(), tenant_id, id, changes)
            .await
            .map_err(|err| edit_refused(err, asset_id, &workspace))?;
        let unread = || saved_but_unread(asset_id);
        let inventory = self.inventory(&workspace).await.map_err(|_| unread())?;
        let edited = inventory.get(id).ok_or_else(unread)?;
        Ok(Json(EditedAsset {
            asset: Asset::new(edited, &inventory),
            workspace,
        }))
    }
}
