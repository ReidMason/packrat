use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::tool::ToolCallContext;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, Implementation, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler};

use super::caller::Caller;
use super::tools;
use crate::state::AppState;

const INSTRUCTIONS: &str = "\
Packrat tracks what people own and where it lives. An asset is a thing worth tracking. \
A container is an asset that can hold other assets. An asset's location is the container \
that directly holds it; an asset in no container is at the top level. Each workspace is a \
separate inventory.

When the person asks for a change:
- Search for the asset and the location they mention. Never guess an ID.
- If one match is clear, make the change straight away, without asking for confirmation.
- If several fit, ask which one they mean, giving the path of each.
- Ask before creating a container that does not exist, or turning an asset into a container \
to hold something, unless they already told you to.
- Afterwards, report what changed and in which workspace. For a move, give the old and new paths.";

#[derive(Clone)]
pub struct McpServer {
    pub(super) state: AppState,
    tools: ToolRouter<Self>,
}

impl McpServer {
    pub fn new(state: AppState) -> Self {
        Self {
            state,
            tools: tools::all(),
        }
    }
}

impl ServerHandler for McpServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("packrat", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        self.tools.get(name).cloned()
    }

    // Not `#[tool_handler]`: it lets clients share one user's tool list with others.
    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let Caller(token) = Caller::of(&context)?;
        let mut offered = self.tools.list_all();
        offered.retain(|tool| {
            let mut needed = tools::permissions_for(tool).iter();
            needed.all(|permission| token.access.allows(*permission))
        });
        Ok(ListToolsResult::with_all_items(offered))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let call = ToolCallContext::new(self, request, context);
        self.tools.call(call).await
    }
}
