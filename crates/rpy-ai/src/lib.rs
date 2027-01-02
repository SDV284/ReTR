//! ИИ-провайдеры ReTR: Gemini, OpenAI-совместимые API и таблица языков.

pub mod endpoint;
pub mod gemini;
pub mod http;
pub mod languages;
pub mod openai_compat;
pub mod prompt;
pub mod provider;
pub mod sanitize;

pub use endpoint::{
    ApiEndpoint, ApiProtocol, EndpointClient, LlmMessage, LlmResponse, ModelInfo, TokenUsage,
    ToolCall, ToolDefinition,
};
pub use provider::{AiError, AiProvider, Reasoning, RefineRequest};
