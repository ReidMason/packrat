use packrat_application::{
    AssetCommandError, AssetSearchQuery, AssetWithTags, Inventory, list_assets, search_assets,
};
use packrat_domain::asset::{AssetId, AssetName};
use packrat_domain::tag::TagName;
use packrat_domain::tenant::Tenant;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::internal_error;
use super::workspaces::{TO_VIEW, Workspace};
use crate::mcp::caller::Caller;
use crate::mcp::server::McpServer;

#[derive(Serialize, JsonSchema)]
pub(super) struct Asset {
    id: i64,
    name: String,
    /// The containers around the asset, outermost first, then the asset itself.
    path: String,
    /// The ID of the container that directly holds the asset, or null at the top level.
    location_id: Option<i64>,
    description: Option<String>,
    tags: Vec<String>,
    /// Whether the asset can hold other assets.
    is_container: bool,
}

impl Asset {
    pub(super) fn new(found: &AssetWithTags, inventory: &Inventory) -> Self {
        let AssetWithTags { asset, tags } = found;
        Self {
            id: asset.id.into(),
            name: asset.name.as_str().into(),
            path: path_text(&inventory.path_in(asset.parent, &asset.name)),
            location_id: asset.parent.map(i64::from),
            description: asset.description.as_ref().map(|d| d.as_str().into()),
            tags: tags.iter().map(|tag| tag.name.as_str().into()).collect(),
            is_container: asset.is_container,
        }
    }
}

pub(super) fn path_text(names: &[&AssetName]) -> String {
    let names: Vec<_> = names.iter().map(|name| name.as_str()).collect();
    names.join(" > ")
}

#[derive(Deserialize, JsonSchema)]
struct SearchAssets {
    /// The workspace to search.
    workspace_id: i64,
    /// Part of an asset's name or description, such as "drill".
    text: String,
}

#[derive(Serialize, JsonSchema)]
struct FoundAssets {
    workspace: Workspace,
    /// Every match.
    assets: Vec<Asset>,
}

#[derive(Deserialize, JsonSchema)]
struct GetAsset {
    /// The workspace the asset is in.
    workspace_id: i64,
    asset_id: i64,
}

#[derive(Serialize, JsonSchema)]
struct AssetAndContents {
    workspace: Workspace,
    asset: Asset,
    /// Everything the asset directly holds. Get a container in this list to see what it holds.
    contents: Vec<Asset>,
}

pub(super) fn asset_not_found(id: i64, workspace: &Tenant) -> String {
    format!(
        "There is no asset with ID {id} in the workspace {}. Search for it to find its ID.",
        workspace.name.as_str()
    )
}

fn container_not_found(id: i64, workspace: &Tenant) -> String {
    format!(
        "There is no container with ID {id} in the workspace {}. Search for it to find its ID.",
        workspace.name.as_str()
    )
}

fn not_a_container(id: i64) -> String {
    format!("The asset with ID {id} is not a container, so it can't hold anything.")
}

pub(super) fn location_refused(
    err: AssetCommandError,
    location_id: Option<i64>,
    workspace: &Tenant,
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

pub(super) fn parse_name(text: &str) -> Result<AssetName, String> {
    AssetName::parse(text).ok_or_else(|| "An asset's name can't be blank.".into())
}

pub(super) fn parse_tags(names: &[String]) -> Result<Vec<TagName>, String> {
    let parse = |name: &String| TagName::parse(name).map_err(|_| "A tag can't be blank.".into());
    names.iter().map(parse).collect()
}

impl McpServer {
    pub(super) async fn inventory(&self, workspace: &Tenant) -> Result<Inventory, String> {
        list_assets(self.state.query.as_ref(), workspace.id)
            .await
            .map(Inventory::new)
            .map_err(internal_error)
    }
}

#[tool_router(router = find_asset_tools, vis = "pub(super)")]
impl McpServer {
    #[tool(
        description = "Find assets in a workspace, and where they are. Returns every match, never a shortened list. It looks for the exact text, ignoring case, anywhere in an asset's name or description, and does not look at tags. One distinctive singular word works best: \"toolbox\" also finds \"Toolbox (red)\", but \"red toolbox\" does not.",
        annotations(read_only_hint = true)
    )]
    async fn search_assets(
        &self,
        Caller(token): Caller,
        Parameters(SearchAssets { workspace_id, text }): Parameters<SearchAssets>,
    ) -> Result<Json<FoundAssets>, String> {
        let workspace = self.workspace(&token, workspace_id, TO_VIEW).await?;
        let text = text.trim();
        if text.is_empty() {
            return Err("Say what to look for: part of an asset's name or description.".into());
        }
        let query = AssetSearchQuery {
            text: Some(text.into()),
            ..Default::default()
        };
        let matches = search_assets(self.state.query.as_ref(), workspace.id, &query)
            .await
            .map_err(internal_error)?;
        // Read after the search, so a match that is missing here has just been deleted.
        let inventory = self.inventory(&workspace).await?;
        let assets = matches
            .iter()
            .filter_map(|found| inventory.get(found.asset.id))
            .map(|found| Asset::new(found, &inventory))
            .collect();
        Ok(Json(FoundAssets {
            workspace: workspace.into(),
            assets,
        }))
    }

    #[tool(
        description = "Get one asset by its ID, with where it is and everything it directly holds. Use it to see what is in a container.",
        annotations(read_only_hint = true)
    )]
    async fn get_asset(
        &self,
        Caller(token): Caller,
        Parameters(GetAsset {
            workspace_id,
            asset_id,
        }): Parameters<GetAsset>,
    ) -> Result<Json<AssetAndContents>, String> {
        let workspace = self.workspace(&token, workspace_id, TO_VIEW).await?;
        let inventory = self.inventory(&workspace).await?;
        let id = AssetId::from(asset_id);
        let found = inventory
            .get(id)
            .ok_or_else(|| asset_not_found(asset_id, &workspace))?;
        Ok(Json(AssetAndContents {
            asset: Asset::new(found, &inventory),
            contents: inventory
                .contents(id)
                .map(|held| Asset::new(held, &inventory))
                .collect(),
            workspace: workspace.into(),
        }))
    }
}
