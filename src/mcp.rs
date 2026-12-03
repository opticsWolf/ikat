//! Optional Rust MCP server (stage R5 follow-up, `mcp` feature).
//!
//! The same fourteen tools the Python FastMCP transport serves, from the
//! same registry: specs, `schemars` input schemas, validation and
//! dispatch are [`crate::registry`]'s, so this module is the protocol
//! binding only. Stage R6 wires the `ikat mcp` subcommand
//! (`src/cli.rs`, also `mcp`-gated) to [`serve_stdio`]; the wheel builds
//! without the feature, so the pip CLI has no such verb.
//!
//! ```console
//! ikat mcp                       # a --features cli,mcp binary
//! cargo test --features mcp      # tool list, no transport
//! ```

use std::borrow::Cow;

use rmcp::handler::server::ServerHandler;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ErrorData,
    Implementation, ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::ServiceExt;

use crate::registry;

/// Error type of [`serve_stdio`]: whatever the transport or a handler
/// call returned, boxed so the entry point stays one signature.
pub type ServeError = Box<dyn std::error::Error + Send + Sync>;

/// The ikat MCP server: the registry's tools, nothing else.
#[derive(Debug, Clone, Copy, Default)]
pub struct IkatServer;

impl IkatServer {
    /// The advertised tool list, straight from the registry.
    pub fn tools() -> Vec<rmcp::model::Tool> {
        registry::mcp_tools()
    }
}

impl ServerHandler for IkatServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("ikat", env!("CARGO_PKG_VERSION")))
            .with_instructions(registry::INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult { tools: Self::tools(), ..Default::default() })
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let arguments = request.arguments.unwrap_or_default();
        let args = serde_json::Value::Object(arguments).to_string();
        // Tool failures are results with `isError`, not protocol errors:
        // a bad argument or a strict-subset error is something the model
        // reads and retries, the way FastMCP reports them.
        let result = match registry::call_tool(request.name.as_ref(), &args) {
            Ok(text) => CallToolResult::success(vec![ContentBlock::text(text)]),
            Err(error) => CallToolResult::error(vec![ContentBlock::text(error.to_string())]),
        };
        Ok(result.into())
    }
}

impl IkatServer {
    /// Probe the surface without a transport: the tool list and one
    /// argument error, as the protocol would see them.
    pub fn describe() -> Vec<(Cow<'static, str>, Option<Cow<'static, str>>)> {
        Self::tools()
            .into_iter()
            .map(|tool| (tool.name, tool.description))
            .collect()
    }
}

/// Serve the registry over stdio until the peer disconnects.
///
/// Builds its own tokio runtime so a caller (the native `ikat` binary,
/// a test) needs no async setup.
pub fn serve_stdio() -> Result<(), ServeError> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let service = IkatServer.serve(rmcp::transport::stdio()).await?;
        service.waiting().await?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_lists_the_registry() {
        let tools = IkatServer::tools();
        assert_eq!(tools.len(), 14);
        let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_ref()).collect();
        assert_eq!(names[0], "weave_document");
        assert_eq!(names[13], "version");
        let barchart = &tools[2];
        assert!(barchart.description.is_some());
        assert!(barchart.input_schema.contains_key("properties"));
        assert_eq!(
            barchart.annotations.as_ref().and_then(|a| a.read_only_hint),
            Some(true)
        );
        let install = &tools[7];
        assert_eq!(install.annotations.as_ref().and_then(|a| a.open_world_hint), Some(true));
        assert_eq!(install.annotations.as_ref().and_then(|a| a.read_only_hint), Some(false));
    }

    #[test]
    fn describe_names_every_tool() {
        let described = IkatServer::describe();
        assert_eq!(described.len(), 14);
        assert!(described.iter().all(|(_, description)| description.is_some()));
    }
}
