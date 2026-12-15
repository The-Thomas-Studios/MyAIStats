//! `myaistats-mcp`: MCP server (stdio) that answers questions about AI coding spend, limits,
//! forecasts, sessions and savings from MyAIStats' own database.
//!
//! The database is opened read-only (SQLite `mode=ro` plus `query_only`), nothing is written
//! and the network is never used. The answers are built by `myaistats_core::mcp`.
//!
//! Usage: `myaistats-mcp [--db <path>]`. Without `--db` the path comes from `MYAISTATS_DB`,
//! else the app's default data folder.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result};
use myaistats_core::api::Core;
use myaistats_core::env::Env;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
    ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData as McpError, RoleServer, ServerHandler, ServiceExt};
use serde_json::Value;

const IDENTIFIER: &str = "app.myaistats.desktop";

const INSTRUCTIONS: &str = "MyAIStats tracks the user's AI coding usage locally. Use these \
tools to answer questions about spend, usage limits, forecasts and the cost of the current \
session. Every result has a `warnings` list: mention its entries to the user.";

struct Server {
    core: Core,
    cwd: Option<PathBuf>,
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_instructions(INSTRUCTIONS)
            .with_server_info(Implementation::new("myaistats", env!("CARGO_PKG_VERSION")))
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _ctx: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        let tools = myaistats_core::mcp::tools()
            .into_iter()
            .map(|t| {
                let schema = match t.schema {
                    Value::Object(m) => m,
                    _ => Default::default(),
                };
                Tool::new(t.name, t.description, Arc::new(schema))
                    .with_title(t.title)
                    .with_annotations(
                        ToolAnnotations::with_title(t.title)
                            .read_only(true)
                            .destructive(false)
                            .idempotent(true)
                            .open_world(false),
                    )
            })
            .collect();
        Ok(ListToolsResult::with_all_items(tools))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let args = request.arguments.map(Value::Object).unwrap_or(Value::Null);
        let result = match myaistats_core::mcp::call(
            &self.core,
            &request.name,
            &args,
            self.cwd.as_deref(),
        ) {
            Ok(v) => CallToolResult::structured(v),
            Err(e) => CallToolResult::error(vec![ContentBlock::text(format!("{e:#}"))]),
        };
        Ok(result.into())
    }
}

fn default_db() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(IDENTIFIER)
        .join("myaistats.db")
}

fn db_path() -> Result<PathBuf> {
    let mut it = std::env::args().skip(1);
    if let Some(a) = it.next() {
        match a.as_str() {
            "--db" => {
                let p = it.next().map(PathBuf::from).context("--db needs a path")?;
                if let Some(extra) = it.next() {
                    anyhow::bail!("unknown argument {extra:?}");
                }
                return Ok(p);
            }
            "--version" | "-V" => {
                println!("myaistats-mcp {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "--help" | "-h" => {
                println!("myaistats-mcp [--db <path>]: MCP server (stdio) for MyAIStats");
                std::process::exit(0);
            }
            other => anyhow::bail!("unknown argument {other:?}"),
        }
    }
    Ok(match std::env::var_os("MYAISTATS_DB") {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => default_db(),
    })
}

fn open(path: &Path) -> Result<Core> {
    Core::open_read_only(path, Env::from_system()).with_context(|| {
        format!(
            "cannot open the MyAIStats database at {} (start the app once, or pass --db)",
            path.display()
        )
    })
}

fn main() -> Result<()> {
    let path = db_path()?;
    // Fail before the handshake so the client shows the reason.
    let core = open(&path)?;
    let server = Server {
        core,
        cwd: std::env::current_dir().ok(),
    };
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async move {
        let service = server.serve(rmcp::transport::stdio()).await?;
        service.waiting().await?;
        anyhow::Ok(())
    })
}
