pub mod http_loopback;
pub mod notify;
pub mod tools;

use std::path::PathBuf;

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::{ErrorData as McpError, ServerHandler};

pub use http_loopback::{start_http_loopback_mcp_server, LoopbackMcpHandle};
pub use notify::send_desktop_notification;
pub use tools::{all_folio_mcp_tools, dispatch_mcp_tool_call};

pub const DEFAULT_MCP_LOOPBACK_ADDR: &str = "127.0.0.1:3080";

/// 基于官方 `rmcp` SDK 的 Folio 原生本地 MCP Server（直连本地 SQLite WAL + 高危操作二次审批闭环）
#[derive(Clone)]
pub struct FolioMcpServer {
    data_dir: Option<PathBuf>,
    actor_label: String,
    tools: Vec<Tool>,
}

impl FolioMcpServer {
    pub fn new(data_dir: Option<PathBuf>, actor_label: impl Into<String>) -> Self {
        Self {
            data_dir,
            actor_label: actor_label.into(),
            tools: all_folio_mcp_tools(),
        }
    }
}

impl ServerHandler for FolioMcpServer {
    fn get_info(&self) -> ServerConfig {
        let caps = ServerCapabilities::builder().enable_tools().build();
        let mut cfg = ServerConfig::new(caps);
        cfg.server_info = Implementation::new("folio-mcp", env!("CARGO_PKG_VERSION"));
        cfg.instructions = Some(
            "Folio 学者与课题组科研工作台本地优先 MCP Server（直连本地 SQLite + 879 本期刊目录 + 高危操作桌面审批闭环）"
                .to_string(),
        );
        cfg
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        Ok(ListToolsResult::with_all_items(self.tools.clone()))
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        self.tools.iter().find(|t| t.name == name).cloned()
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let tool_name = request.name.as_ref().to_string();
        let args = request.arguments.unwrap_or_default();
        match dispatch_mcp_tool_call(self.data_dir.clone(), &self.actor_label, &tool_name, args)
            .await
        {
            Ok(val) => {
                let pretty = serde_json::to_string_pretty(&val).unwrap_or_else(|_| val.to_string());
                let mut res = CallToolResult::success(vec![ContentBlock::text(pretty)]);
                if val.is_object() {
                    res.structured_content = Some(val);
                }
                Ok(CallToolResponse::Complete(res))
            }
            Err(err_msg) => Ok(CallToolResponse::Complete(CallToolResult::error(vec![
                ContentBlock::text(err_msg),
            ]))),
        }
    }
}

/// 以独立 `stdio` 模式运行原生 MCP Server（对应 `folio-desktop --mcp-stdio`，供 Claude Code / Cursor 直接唤起）
pub async fn run_stdio_mcp_server(data_dir: Option<PathBuf>) -> Result<(), String> {
    let handler = FolioMcpServer::new(data_dir, "Claude Code (stdio)");
    let running = rmcp::serve_server(handler, rmcp::transport::stdio())
        .await
        .map_err(|e| format!("MCP stdio 初始化失败: {e}"))?;
    running
        .waiting()
        .await
        .map_err(|e| format!("MCP stdio 会话终止: {e}"))?;
    Ok(())
}
