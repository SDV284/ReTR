//! ReTR MCP Server (`crates/retr-mcp`).
//!
//! Единый предметный API из 16 инструментов для встроенного `BuiltinApiDriver` (in-process)
//! и внешних harness'ов (локальный Streamable HTTP `127.0.0.1:<port>` + stdio-мост).

pub mod http_server;
pub mod service;
pub mod stdio_bridge;
pub mod tools;

pub use http_server::{McpHttpHandle, McpHttpServer};
pub use service::{
    BatchTriggerFn, BatchTriggerRequest, McpService, SubagentCancelFn, SubagentTriggerFn,
    SubagentTriggerRequest,
};
pub use tools::tool_definitions;
