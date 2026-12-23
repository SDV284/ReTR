//! Единый профиль `API Endpoint` с поддержкой OpenAI-compatible, Google Gemini Native
//! и Anthropic Messages (SSE-стриминг, tool calling, usage, локальные модели без ключа).

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::http::api_client;
use crate::openai_compat::normalize_base_url;
use crate::provider::{
    classify_body_error, classify_response_error, classify_transport_error, AiError, Reasoning,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApiProtocol {
    OpenAiCompat,
    GeminiNative,
    Anthropic,
}

fn default_concurrency() -> u8 {
    2
}

fn default_delay_ms() -> u64 {
    200
}

/// Профиль подключения LLM (`Settings.api_endpoints`, ключ хранится строго в OS Keyring как `endpoint:<id>`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiEndpoint {
    pub id: String,
    pub name: String,
    pub protocol: ApiProtocol,
    pub base_url: String,
    pub default_model: String,
    #[serde(default)]
    pub reasoning: Reasoning,
    #[serde(default = "default_concurrency")]
    pub max_concurrency: u8,
    #[serde(default = "default_delay_ms")]
    pub request_delay_ms: u64,
    /// Ручное переопределение контекстного окна модели (полезно для локальных Ollama/LM Studio).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_limit: Option<i64>,
}

/// Метаданные модели, полученные из API провайдера (включая реальный `context_limit`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_limit: Option<i64>,
}

/// Описание инструмента (MCP tool -> LLM tool calling).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

/// Вызов инструмента от LLM.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
    /// Подпись reasoning-шага Gemini 2.5/3 (нужно возвращать в следующем ходе `functionCall`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thought_signature: Option<String>,
}

/// Сообщение в унифицированном диалоге `EndpointClient`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum LlmMessage {
    System {
        content: String,
    },
    User {
        content: String,
    },
    Assistant {
        content: String,
        #[serde(default)]
        tool_calls: Vec<ToolCall>,
    },
    ToolResult {
        tool_call_id: String,
        name: String,
        content: String,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    pub input_tokens: i64,
    pub output_tokens: i64,
    #[serde(default)]
    pub cache_read_tokens: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LlmResponse {
    pub text: String,
    #[serde(default)]
    pub reasoning: String,
    pub tool_calls: Vec<ToolCall>,
    pub usage: TokenUsage,
}

pub struct EndpointClient {
    client: reqwest::Client,
    endpoint: ApiEndpoint,
    api_key: Option<String>,
}

fn normalize_gemini_base_url(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return crate::gemini::DEFAULT_BASE_URL.to_string();
    }
    let without_models = trimmed.strip_suffix("/models").unwrap_or(trimmed);
    if without_models.contains("generativelanguage.googleapis.com")
        && !without_models.ends_with("/v1beta")
        && !without_models.ends_with("/v1")
    {
        format!("{without_models}/v1beta")
    } else {
        without_models.to_string()
    }
}

impl EndpointClient {
    pub fn new(endpoint: ApiEndpoint, api_key: Option<String>) -> Self {
        let key = api_key.and_then(|k| {
            let t = k.trim().to_string();
            if t.is_empty() {
                None
            } else {
                Some(t)
            }
        });
        Self {
            client: api_client().clone(),
            endpoint,
            api_key: key,
        }
    }

    pub fn endpoint(&self) -> &ApiEndpoint {
        &self.endpoint
    }

    /// Список доступных моделей эндпоинта (только ID).
    pub async fn list_models(&self) -> Result<Vec<String>, AiError> {
        Ok(self
            .list_models_info()
            .await?
            .into_iter()
            .map(|m| m.id)
            .collect())
    }

    /// Список доступных моделей эндпоинта вместе с реальным `context_limit` из API провайдера.
    pub async fn list_models_info(&self) -> Result<Vec<ModelInfo>, AiError> {
        match self.endpoint.protocol {
            ApiProtocol::OpenAiCompat => self.list_openai_models_info().await,
            ApiProtocol::GeminiNative => self.list_gemini_models_info().await,
            ApiProtocol::Anthropic => self.list_anthropic_models_info().await,
        }
    }

    async fn list_openai_models_info(&self) -> Result<Vec<ModelInfo>, AiError> {
        let base = normalize_base_url(&self.endpoint.base_url);
        let url = format!("{base}/v1/models");
        let mut req = self.client.get(&url);
        if let Some(key) = &self.api_key {
            req = req.bearer_auth(key);
        }
        let resp = req.send().await.map_err(classify_transport_error)?;
        let status = resp.status();
        let headers = resp.headers().clone();
        let body = resp.text().await.map_err(classify_body_error)?;
        if !status.is_success() {
            return Err(classify_response_error(
                Some(status.as_u16()),
                &headers,
                &body,
            ));
        }
        let parsed: Value = serde_json::from_str(&body)
            .map_err(|e| AiError::Other(format!("invalid models response: {e}")))?;
        let mut models: Vec<ModelInfo> = parsed
            .get("data")
            .and_then(|d| d.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|m| {
                        let id = m.get("id").and_then(|v| v.as_str())?.to_string();
                        let context_limit = m
                            .get("context_length")
                            .or_else(|| m.get("max_context_length"))
                            .or_else(|| {
                                m.get("top_provider")
                                    .and_then(|tp| tp.get("context_length"))
                            })
                            .and_then(|v| v.as_i64())
                            .filter(|&n| n > 0);
                        Some(ModelInfo { id, context_limit })
                    })
                    .collect()
            })
            .unwrap_or_default();
        models.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(models)
    }

    async fn list_gemini_models_info(&self) -> Result<Vec<ModelInfo>, AiError> {
        let base = normalize_gemini_base_url(&self.endpoint.base_url);
        let key = self
            .api_key
            .as_deref()
            .ok_or_else(|| AiError::Auth("Gemini API key is not configured".into()))?;
        let url = format!("{base}/models?pageSize=1000");
        let resp = self
            .client
            .get(&url)
            .header("x-goog-api-key", key)
            .send()
            .await
            .map_err(classify_transport_error)?;
        let status = resp.status();
        let headers = resp.headers().clone();
        let body = resp.text().await.map_err(classify_body_error)?;
        if !status.is_success() {
            return Err(classify_response_error(
                Some(status.as_u16()),
                &headers,
                &body,
            ));
        }
        let parsed: Value = serde_json::from_str(&body)
            .map_err(|e| AiError::Other(format!("invalid gemini models response: {e}")))?;
        let mut models: Vec<ModelInfo> = parsed
            .get("models")
            .and_then(|m| m.as_array())
            .map(|arr| {
                arr.iter()
                    .filter(|m| {
                        m.get("supportedGenerationMethods")
                            .and_then(|g| g.as_array())
                            .is_some_and(|methods| {
                                methods
                                    .iter()
                                    .any(|x| x.as_str() == Some("generateContent"))
                            })
                    })
                    .filter_map(|m| {
                        let id = m
                            .get("name")
                            .and_then(|n| n.as_str())
                            .map(|s| s.strip_prefix("models/").unwrap_or(s).to_string())?;
                        let context_limit = m
                            .get("inputTokenLimit")
                            .and_then(|v| v.as_i64())
                            .filter(|&n| n > 0);
                        Some(ModelInfo { id, context_limit })
                    })
                    .collect()
            })
            .unwrap_or_default();
        // Новые Gemini-модели (gemini-3*, gemini-2.5-*, gemini-2.0-*) поднимаем вверх списка.
        models.sort_by(|a, b| {
            let rank = |s: &str| -> u8 {
                if s.starts_with("gemini-3") {
                    0
                } else if s.starts_with("gemini-2.5") {
                    1
                } else if s.starts_with("gemini-2.0") {
                    2
                } else if s.starts_with("gemini-") {
                    3
                } else {
                    4
                }
            };
            rank(&a.id).cmp(&rank(&b.id)).then_with(|| a.id.cmp(&b.id))
        });
        models.dedup_by(|a, b| a.id == b.id);
        Ok(models)
    }

    async fn list_anthropic_models_info(&self) -> Result<Vec<ModelInfo>, AiError> {
        let base = self.endpoint.base_url.trim_end_matches('/');
        let base = if base.is_empty() {
            "https://api.anthropic.com"
        } else {
            base
        };
        let key = self
            .api_key
            .as_deref()
            .ok_or_else(|| AiError::Auth("Anthropic API key is not configured".into()))?;
        let url = format!("{base}/v1/models");
        let resp = self
            .client
            .get(&url)
            .header("x-api-key", key)
            .header("anthropic-version", "2023-06-01")
            .send()
            .await
            .map_err(classify_transport_error)?;
        let status = resp.status();
        let headers = resp.headers().clone();
        let body = resp.text().await.map_err(classify_body_error)?;
        if !status.is_success() {
            return Err(classify_response_error(
                Some(status.as_u16()),
                &headers,
                &body,
            ));
        }
        let parsed: Value = serde_json::from_str(&body)
            .map_err(|e| AiError::Other(format!("invalid anthropic models response: {e}")))?;
        let mut models: Vec<ModelInfo> = parsed
            .get("data")
            .and_then(|d| d.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|m| {
                        let id = m.get("id").and_then(|v| v.as_str())?.to_string();
                        let context_limit = m
                            .get("context_window")
                            .or_else(|| m.get("max_input_tokens"))
                            .and_then(|v| v.as_i64())
                            .filter(|&n| n > 0)
                            .or(Some(200_000));
                        Some(ModelInfo { id, context_limit })
                    })
                    .collect()
            })
            .unwrap_or_default();
        models.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(models)
    }

    /// Унифицированный чат с tool calling и SSE-стримингом по выбранному протоколу.
    pub async fn chat_stream<F>(
        &self,
        model_override: Option<&str>,
        messages: &[LlmMessage],
        tools: &[ToolDefinition],
        on_delta: F,
    ) -> Result<LlmResponse, AiError>
    where
        F: FnMut(&str) + Send,
    {
        self.chat_stream_with_reasoning(model_override, messages, tools, on_delta, |_| {})
            .await
    }

    /// Унифицированный чат с tool calling и SSE-стримингом текста и блоков рассуждения (`thinking`/`reasoning`).
    pub async fn chat_stream_with_reasoning<F, R>(
        &self,
        model_override: Option<&str>,
        messages: &[LlmMessage],
        tools: &[ToolDefinition],
        on_delta: F,
        on_reasoning: R,
    ) -> Result<LlmResponse, AiError>
    where
        F: FnMut(&str) + Send,
        R: FnMut(&str) + Send,
    {
        let model = model_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(self.endpoint.default_model.trim());
        if model.is_empty() {
            return Err(AiError::ModelNotFound(
                "model is not specified for API endpoint".into(),
            ));
        }

        if self.endpoint.request_delay_ms > 0 {
            tokio::time::sleep(Duration::from_millis(
                self.endpoint.request_delay_ms.min(500),
            ))
            .await;
        }

        match self.endpoint.protocol {
            ApiProtocol::OpenAiCompat => {
                self.chat_openai(model, messages, tools, on_delta, on_reasoning)
                    .await
            }
            ApiProtocol::GeminiNative => {
                self.chat_gemini(model, messages, tools, on_delta, on_reasoning)
                    .await
            }
            ApiProtocol::Anthropic => {
                self.chat_anthropic(model, messages, tools, on_delta, on_reasoning)
                    .await
            }
        }
    }

    async fn chat_openai<F, R>(
        &self,
        model: &str,
        messages: &[LlmMessage],
        tools: &[ToolDefinition],
        mut on_delta: F,
        mut on_reasoning: R,
    ) -> Result<LlmResponse, AiError>
    where
        F: FnMut(&str) + Send,
        R: FnMut(&str) + Send,
    {
        let base = normalize_base_url(&self.endpoint.base_url);
        let url = format!("{base}/v1/chat/completions");

        let api_msgs: Vec<Value> = messages
            .iter()
            .map(|m| match m {
                LlmMessage::System { content } => json!({ "role": "system", "content": content }),
                LlmMessage::User { content } => json!({ "role": "user", "content": content }),
                LlmMessage::Assistant {
                    content,
                    tool_calls,
                } => {
                    let mut obj = json!({ "role": "assistant", "content": content });
                    if !tool_calls.is_empty() {
                        let tcs: Vec<Value> = tool_calls
                            .iter()
                            .map(|tc| {
                                json!({
                                    "id": tc.id,
                                    "type": "function",
                                    "function": {
                                        "name": tc.name,
                                        "arguments": tc.arguments.to_string(),
                                    }
                                })
                            })
                            .collect();
                        obj["tool_calls"] = Value::Array(tcs);
                    }
                    obj
                }
                LlmMessage::ToolResult {
                    tool_call_id,
                    content,
                    ..
                } => json!({
                    "role": "tool",
                    "tool_call_id": tool_call_id,
                    "content": content,
                }),
            })
            .collect();

        let mut body = json!({
            "model": model,
            "messages": api_msgs,
            "stream": true,
            "stream_options": { "include_usage": true },
        });
        if !tools.is_empty() {
            let api_tools: Vec<Value> = tools
                .iter()
                .map(|t| {
                    json!({
                        "type": "function",
                        "function": {
                            "name": t.name,
                            "description": t.description,
                            "parameters": t.parameters,
                        }
                    })
                })
                .collect();
            body["tools"] = Value::Array(api_tools);
        }
        match self.endpoint.reasoning {
            Reasoning::Auto => {}
            Reasoning::Off => {
                body["reasoning_effort"] = json!("none");
            }
            Reasoning::Minimal => {
                body["reasoning_effort"] = json!("minimal");
            }
            Reasoning::Low => {
                body["reasoning_effort"] = json!("low");
            }
            Reasoning::Medium => {
                body["reasoning_effort"] = json!("medium");
            }
            Reasoning::High => {
                body["reasoning_effort"] = json!("high");
            }
            Reasoning::Xhigh | Reasoning::Max | Reasoning::Ultra => {
                body["reasoning_effort"] = json!("xhigh");
            }
        }

        let mut req = self.client.post(&url).json(&body);
        if let Some(key) = &self.api_key {
            req = req.bearer_auth(key);
        }
        let mut resp = req.send().await.map_err(classify_transport_error)?;
        let status = resp.status();
        let headers = resp.headers().clone();
        if !status.is_success() {
            let err_body = resp.text().await.map_err(classify_body_error)?;
            return Err(classify_response_error(
                Some(status.as_u16()),
                &headers,
                &err_body,
            ));
        }

        let content_type = headers
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();

        // Если локальный сервер проигнорировал `stream: true` и вернул обычный JSON — разбираем его штатно.
        if content_type.contains("application/json") && !content_type.contains("event-stream") {
            let raw = resp.text().await.map_err(classify_body_error)?;
            let parsed: Value = serde_json::from_str(&raw)
                .map_err(|e| AiError::Other(format!("invalid openai response: {e}")))?;
            return parse_openai_non_stream(&parsed, &mut on_delta, &mut on_reasoning);
        }

        let mut full_text = String::new();
        let mut full_reasoning = String::new();
        let mut usage = TokenUsage::default();
        let mut tc_acc: BTreeMap<usize, (String, String, String)> = BTreeMap::new();
        let mut buf = String::new();

        while let Some(chunk) = resp.chunk().await.map_err(classify_body_error)? {
            buf.push_str(&String::from_utf8_lossy(&chunk));
            while let Some(nl) = buf.find('\n') {
                let line = buf[..nl].trim().to_string();
                buf.drain(..=nl);
                if line.is_empty() || !line.starts_with("data:") {
                    continue;
                }
                let data = line.trim_start_matches("data:").trim();
                if data == "[DONE]" {
                    continue;
                }
                let Ok(v) = serde_json::from_str::<Value>(data) else {
                    continue;
                };
                if let Some(u) = v.get("usage") {
                    if let Some(pi) = u.get("prompt_tokens").and_then(|x| x.as_i64()) {
                        usage.input_tokens = pi;
                    }
                    if let Some(po) = u.get("completion_tokens").and_then(|x| x.as_i64()) {
                        usage.output_tokens = po;
                    }
                    if let Some(cr) = u
                        .get("prompt_tokens_details")
                        .and_then(|d| d.get("cached_tokens"))
                        .and_then(|x| x.as_i64())
                    {
                        usage.cache_read_tokens = cr;
                    }
                }
                if let Some(delta) = v
                    .get("choices")
                    .and_then(|c| c.as_array())
                    .and_then(|a| a.first())
                    .and_then(|c| c.get("delta"))
                {
                    if let Some(rt) = extract_openai_reasoning_text(delta) {
                        if !rt.is_empty() {
                            full_reasoning.push_str(&rt);
                            on_reasoning(&rt);
                        }
                    }
                    if let Some(txt) = delta.get("content").and_then(|x| x.as_str()) {
                        if !txt.is_empty() {
                            full_text.push_str(txt);
                            on_delta(txt);
                        }
                    }
                    if let Some(tcs) = delta.get("tool_calls").and_then(|x| x.as_array()) {
                        for tc in tcs {
                            let idx =
                                tc.get("index").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
                            let entry = tc_acc.entry(idx).or_default();
                            if let Some(id) = tc.get("id").and_then(|x| x.as_str()) {
                                entry.0.push_str(id);
                            }
                            if let Some(f) = tc.get("function") {
                                if let Some(name) = f.get("name").and_then(|x| x.as_str()) {
                                    entry.1.push_str(name);
                                }
                                if let Some(args) = f.get("arguments").and_then(|x| x.as_str()) {
                                    entry.2.push_str(args);
                                }
                            }
                        }
                    }
                }
            }
        }

        let tool_calls = tc_acc
            .into_iter()
            .filter(|(_, (_, name, _))| !name.is_empty())
            .map(|(idx, (id, name, args_str))| {
                let arguments = serde_json::from_str(&args_str).unwrap_or_else(|_| json!({}));
                ToolCall {
                    id: if id.is_empty() {
                        format!("call_{idx}")
                    } else {
                        id
                    },
                    name,
                    arguments,
                    thought_signature: None,
                }
            })
            .collect();

        Ok(LlmResponse {
            text: full_text,
            reasoning: full_reasoning,
            tool_calls,
            usage,
        })
    }

    async fn chat_gemini<F, R>(
        &self,
        model: &str,
        messages: &[LlmMessage],
        tools: &[ToolDefinition],
        mut on_delta: F,
        mut on_reasoning: R,
    ) -> Result<LlmResponse, AiError>
    where
        F: FnMut(&str) + Send,
        R: FnMut(&str) + Send,
    {
        let base = normalize_gemini_base_url(&self.endpoint.base_url);
        let key = self
            .api_key
            .as_deref()
            .ok_or_else(|| AiError::Auth("Gemini API key is not configured".into()))?;
        let url = format!("{base}/models/{model}:streamGenerateContent?alt=sse");

        let body =
            build_gemini_chat_body_with_reasoning(model, messages, tools, self.endpoint.reasoning);

        let mut resp = self
            .client
            .post(&url)
            .header("x-goog-api-key", key)
            .json(&body)
            .send()
            .await
            .map_err(classify_transport_error)?;
        let status = resp.status();
        let headers = resp.headers().clone();
        if !status.is_success() {
            let err_body = resp.text().await.map_err(classify_body_error)?;
            return Err(classify_response_error(
                Some(status.as_u16()),
                &headers,
                &err_body,
            ));
        }

        let mut full_text = String::new();
        let mut full_reasoning = String::new();
        let mut tool_calls = Vec::new();
        let mut usage = TokenUsage::default();
        let mut buf = String::new();
        let mut call_seq = 1usize;

        while let Some(chunk) = resp.chunk().await.map_err(classify_body_error)? {
            buf.push_str(&String::from_utf8_lossy(&chunk));
            while let Some(nl) = buf.find('\n') {
                let line = buf[..nl].trim().to_string();
                buf.drain(..=nl);
                if line.is_empty() || !line.starts_with("data:") {
                    continue;
                }
                let data = line.trim_start_matches("data:").trim();
                let Ok(v) = serde_json::from_str::<Value>(data) else {
                    continue;
                };
                if let Some(u) = v.get("usageMetadata") {
                    if let Some(pi) = u.get("promptTokenCount").and_then(|x| x.as_i64()) {
                        usage.input_tokens = pi;
                    }
                    if let Some(po) = u.get("candidatesTokenCount").and_then(|x| x.as_i64()) {
                        usage.output_tokens = po;
                    }
                    if let Some(cr) = u.get("cachedContentTokenCount").and_then(|x| x.as_i64()) {
                        usage.cache_read_tokens = cr;
                    }
                }
                if let Some(parts) = v
                    .get("candidates")
                    .and_then(|c| c.as_array())
                    .and_then(|a| a.first())
                    .and_then(|c| c.get("content"))
                    .and_then(|c| c.get("parts"))
                    .and_then(|p| p.as_array())
                {
                    for p in parts {
                        if p.get("thought").and_then(|t| t.as_bool()).unwrap_or(false) {
                            if let Some(txt) = p.get("text").and_then(|t| t.as_str()) {
                                if !txt.is_empty() {
                                    full_reasoning.push_str(txt);
                                    on_reasoning(txt);
                                }
                            }
                            continue;
                        }
                        if let Some(txt) = p.get("text").and_then(|t| t.as_str()) {
                            if !txt.is_empty() {
                                full_text.push_str(txt);
                                on_delta(txt);
                            }
                        }
                        if let Some(fc) = p.get("functionCall") {
                            if let Some(name) = fc.get("name").and_then(|n| n.as_str()) {
                                let args = fc.get("args").cloned().unwrap_or_else(|| json!({}));
                                let thought_signature = p
                                    .get("thoughtSignature")
                                    .or_else(|| p.get("thought_signature"))
                                    .and_then(|s| s.as_str())
                                    .map(ToString::to_string);
                                tool_calls.push(ToolCall {
                                    id: format!("gemini_call_{call_seq}"),
                                    name: name.to_string(),
                                    arguments: args,
                                    thought_signature,
                                });
                                call_seq += 1;
                            }
                        }
                    }
                }
            }
        }

        Ok(LlmResponse {
            text: full_text,
            reasoning: full_reasoning,
            tool_calls,
            usage,
        })
    }

    async fn chat_anthropic<F, R>(
        &self,
        model: &str,
        messages: &[LlmMessage],
        tools: &[ToolDefinition],
        mut on_delta: F,
        mut on_reasoning: R,
    ) -> Result<LlmResponse, AiError>
    where
        F: FnMut(&str) + Send,
        R: FnMut(&str) + Send,
    {
        let base = self.endpoint.base_url.trim_end_matches('/');
        let base = if base.is_empty() {
            "https://api.anthropic.com"
        } else {
            base
        };
        let key = self
            .api_key
            .as_deref()
            .ok_or_else(|| AiError::Auth("Anthropic API key is not configured".into()))?;
        let url = format!("{base}/v1/messages");

        let body = build_anthropic_chat_body_with_reasoning(
            model,
            messages,
            tools,
            self.endpoint.reasoning,
        );

        let mut resp = self
            .client
            .post(&url)
            .header("x-api-key", key)
            .header("anthropic-version", "2023-06-01")
            .json(&body)
            .send()
            .await
            .map_err(classify_transport_error)?;
        let status = resp.status();
        let headers = resp.headers().clone();
        if !status.is_success() {
            let err_body = resp.text().await.map_err(classify_body_error)?;
            return Err(classify_response_error(
                Some(status.as_u16()),
                &headers,
                &err_body,
            ));
        }

        let mut full_text = String::new();
        let mut full_reasoning = String::new();
        let mut usage = TokenUsage::default();
        let mut tc_acc: BTreeMap<usize, (String, String, String)> = BTreeMap::new();
        let mut buf = String::new();

        while let Some(chunk) = resp.chunk().await.map_err(classify_body_error)? {
            buf.push_str(&String::from_utf8_lossy(&chunk));
            while let Some(nl) = buf.find('\n') {
                let line = buf[..nl].trim().to_string();
                buf.drain(..=nl);
                if line.is_empty() || !line.starts_with("data:") {
                    continue;
                }
                let data = line.trim_start_matches("data:").trim();
                let Ok(v) = serde_json::from_str::<Value>(data) else {
                    continue;
                };
                match v.get("type").and_then(|t| t.as_str()).unwrap_or("") {
                    "message_start" => {
                        if let Some(u) = v.get("message").and_then(|m| m.get("usage")) {
                            if let Some(i) = u.get("input_tokens").and_then(|x| x.as_i64()) {
                                usage.input_tokens = i;
                            }
                            if let Some(cr) =
                                u.get("cache_read_input_tokens").and_then(|x| x.as_i64())
                            {
                                usage.cache_read_tokens = cr;
                            }
                        }
                    }
                    "message_delta" => {
                        if let Some(u) = v.get("usage") {
                            if let Some(o) = u.get("output_tokens").and_then(|x| x.as_i64()) {
                                usage.output_tokens = o;
                            }
                        }
                    }
                    "content_block_start" => {
                        let idx = v.get("index").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
                        if let Some(cb) = v.get("content_block") {
                            if cb.get("type").and_then(|t| t.as_str()) == Some("tool_use") {
                                let id = cb
                                    .get("id")
                                    .and_then(|s| s.as_str())
                                    .unwrap_or("")
                                    .to_string();
                                let name = cb
                                    .get("name")
                                    .and_then(|s| s.as_str())
                                    .unwrap_or("")
                                    .to_string();
                                tc_acc.insert(idx, (id, name, String::new()));
                            }
                        }
                    }
                    "content_block_delta" => {
                        let idx = v.get("index").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
                        if let Some(delta) = v.get("delta") {
                            match delta.get("type").and_then(|t| t.as_str()).unwrap_or("") {
                                "thinking_delta" => {
                                    if let Some(txt) =
                                        delta.get("thinking").and_then(|t| t.as_str())
                                    {
                                        if !txt.is_empty() {
                                            full_reasoning.push_str(txt);
                                            on_reasoning(txt);
                                        }
                                    }
                                }
                                "text_delta" => {
                                    if let Some(txt) = delta.get("text").and_then(|t| t.as_str()) {
                                        if !txt.is_empty() {
                                            full_text.push_str(txt);
                                            on_delta(txt);
                                        }
                                    }
                                }
                                "input_json_delta" => {
                                    if let Some(part) =
                                        delta.get("partial_json").and_then(|t| t.as_str())
                                    {
                                        if let Some(entry) = tc_acc.get_mut(&idx) {
                                            entry.2.push_str(part);
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        let tool_calls = tc_acc
            .into_iter()
            .filter(|(_, (_, name, _))| !name.is_empty())
            .map(|(idx, (id, name, args_str))| {
                let arguments = serde_json::from_str(&args_str).unwrap_or_else(|_| json!({}));
                ToolCall {
                    id: if id.is_empty() {
                        format!("toolu_{idx}")
                    } else {
                        id
                    },
                    name,
                    arguments,
                    thought_signature: None,
                }
            })
            .collect();

        Ok(LlmResponse {
            text: full_text,
            reasoning: full_reasoning,
            tool_calls,
            usage,
        })
    }
}

fn extract_openai_reasoning_text(obj: &Value) -> Option<String> {
    if let Some(s) = obj
        .get("reasoning_content")
        .or_else(|| obj.get("reasoning"))
        .and_then(|v| v.as_str())
    {
        if !s.is_empty() {
            return Some(s.to_string());
        }
    }
    if let Some(arr) = obj.get("reasoning_details").and_then(|v| v.as_array()) {
        let mut combined = String::new();
        for item in arr {
            if let Some(t) = item
                .get("text")
                .or_else(|| item.get("summary"))
                .and_then(|v| v.as_str())
            {
                combined.push_str(t);
            }
        }
        if !combined.is_empty() {
            return Some(combined);
        }
    }
    None
}

fn parse_openai_non_stream<F, R>(
    parsed: &Value,
    on_delta: &mut F,
    on_reasoning: &mut R,
) -> Result<LlmResponse, AiError>
where
    F: FnMut(&str),
    R: FnMut(&str),
{
    let mut usage = TokenUsage::default();
    if let Some(u) = parsed.get("usage") {
        usage.input_tokens = u.get("prompt_tokens").and_then(|x| x.as_i64()).unwrap_or(0);
        usage.output_tokens = u
            .get("completion_tokens")
            .and_then(|x| x.as_i64())
            .unwrap_or(0);
    }
    let msg = parsed
        .get("choices")
        .and_then(|c| c.as_array())
        .and_then(|a| a.first())
        .and_then(|c| c.get("message"));
    let reasoning = msg
        .and_then(extract_openai_reasoning_text)
        .unwrap_or_default();
    if !reasoning.is_empty() {
        on_reasoning(&reasoning);
    }
    let text = msg
        .and_then(|m| m.get("content"))
        .and_then(|c| c.as_str())
        .unwrap_or("")
        .to_string();
    if !text.is_empty() {
        on_delta(&text);
    }
    let tool_calls: Vec<ToolCall> = msg
        .and_then(|m| m.get("tool_calls"))
        .and_then(|t| t.as_array())
        .map(|arr| {
            arr.iter()
                .enumerate()
                .filter_map(|(i, tc)| {
                    let f = tc.get("function")?;
                    let name = f.get("name")?.as_str()?.to_string();
                    let args_str = f.get("arguments").and_then(|a| a.as_str()).unwrap_or("{}");
                    let arguments = serde_json::from_str(args_str).unwrap_or_else(|_| json!({}));
                    let id = tc
                        .get("id")
                        .and_then(|s| s.as_str())
                        .map(ToString::to_string)
                        .unwrap_or_else(|| format!("call_{i}"));
                    Some(ToolCall {
                        id,
                        name,
                        arguments,
                        thought_signature: None,
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    Ok(LlmResponse {
        text,
        reasoning,
        tool_calls,
        usage,
    })
}

/// Преобразует стандартную JSON Schema в строгий поднабор OpenAPI 3.0 Schema,
/// принимаемый protobuf-валидатором Google Gemini (`functionDeclarations[].parameters`).
///
/// Gemini отвергает `additionalProperties`, `default`, `$schema`, `title` и др.,
/// а также пустые `type: "object"` без непустого `properties`.
pub fn sanitize_gemini_schema(schema: &Value, is_root: bool) -> Option<Value> {
    let obj = schema.as_object()?;
    let mut out = serde_json::Map::new();

    // Копируем только поля, разрешённые в google.ai.generativelanguage.v1beta.Schema.
    for key in [
        "type",
        "format",
        "description",
        "nullable",
        "enum",
        "maxItems",
        "minItems",
    ] {
        if let Some(v) = obj.get(key) {
            out.insert(key.to_string(), v.clone());
        }
    }

    let is_object = obj
        .get("type")
        .and_then(|t| t.as_str())
        .is_some_and(|t| t.eq_ignore_ascii_case("object"));

    if is_object {
        let mut clean_props = serde_json::Map::new();
        if let Some(props) = obj.get("properties").and_then(|p| p.as_object()) {
            for (k, v) in props {
                if let Some(sanitized) = sanitize_gemini_schema(v, false) {
                    clean_props.insert(k.clone(), sanitized);
                }
            }
        }
        if clean_props.is_empty() {
            if is_root {
                // У 0-аргументной функции (например `project_overview`) Gemini требует опустить `parameters`.
                return None;
            }
            // Вложенный произвольный словарь (напр. `addressing` с `additionalProperties`)
            // заменяем на JSON-строку, которую `retr-mcp` парсит наравне с объектом.
            let mut str_map = serde_json::Map::new();
            str_map.insert("type".into(), json!("string"));
            let desc = obj
                .get("description")
                .and_then(|d| d.as_str())
                .map(|d| format!("{d} (JSON object string)"))
                .unwrap_or_else(|| "JSON object string, e.g. {\"key\": \"value\"}".to_string());
            str_map.insert("description".into(), json!(desc));
            return Some(Value::Object(str_map));
        }

        if let Some(req) = obj.get("required").and_then(|r| r.as_array()) {
            let filtered: Vec<Value> = req
                .iter()
                .filter(|item| item.as_str().is_some_and(|k| clean_props.contains_key(k)))
                .cloned()
                .collect();
            if !filtered.is_empty() {
                out.insert("required".into(), Value::Array(filtered));
            }
        }
        out.insert("properties".into(), Value::Object(clean_props));
    } else if let Some(items) = obj.get("items") {
        if let Some(sanitized_items) = sanitize_gemini_schema(items, false) {
            out.insert("items".into(), sanitized_items);
        }
    }

    Some(Value::Object(out))
}

/// Строит JSON-тело запроса `streamGenerateContent` для Google Gemini Native API.
pub fn build_gemini_chat_body(messages: &[LlmMessage], tools: &[ToolDefinition]) -> Value {
    build_gemini_chat_body_with_reasoning("", messages, tools, Reasoning::Auto)
}

/// Строит JSON-тело запроса `streamGenerateContent` для Google Gemini Native API
/// с учётом уровня размышлений (`thinkingConfig`).
pub fn build_gemini_chat_body_with_reasoning(
    model: &str,
    messages: &[LlmMessage],
    tools: &[ToolDefinition],
    reasoning: Reasoning,
) -> Value {
    let mut system_parts: Vec<Value> = Vec::new();
    let mut contents: Vec<Value> = Vec::new();
    let mut pending_tool_responses: Vec<Value> = Vec::new();

    let flush_tool_responses = |pending: &mut Vec<Value>, contents: &mut Vec<Value>| {
        if !pending.is_empty() {
            let parts = std::mem::take(pending);
            contents.push(json!({
                "role": "user",
                "parts": parts,
            }));
        }
    };

    for m in messages {
        match m {
            LlmMessage::ToolResult { name, content, .. } => {
                let resp_val: Value =
                    serde_json::from_str(content).unwrap_or_else(|_| json!({ "output": content }));
                pending_tool_responses.push(json!({
                    "functionResponse": {
                        "name": name,
                        "response": { "result": resp_val }
                    }
                }));
            }
            LlmMessage::System { content } => {
                system_parts.push(json!({ "text": content }));
            }
            LlmMessage::User { content } => {
                flush_tool_responses(&mut pending_tool_responses, &mut contents);
                contents.push(json!({
                    "role": "user",
                    "parts": [{ "text": content }],
                }));
            }
            LlmMessage::Assistant {
                content,
                tool_calls,
            } => {
                flush_tool_responses(&mut pending_tool_responses, &mut contents);
                let mut parts = Vec::new();
                if !content.is_empty() {
                    parts.push(json!({ "text": content }));
                }
                for tc in tool_calls {
                    let mut part = serde_json::Map::new();
                    part.insert(
                        "functionCall".into(),
                        json!({ "name": tc.name, "args": tc.arguments }),
                    );
                    if let Some(sig) = &tc.thought_signature {
                        part.insert("thoughtSignature".into(), json!(sig));
                    }
                    parts.push(Value::Object(part));
                }
                if !parts.is_empty() {
                    contents.push(json!({ "role": "model", "parts": parts }));
                }
            }
        }
    }
    flush_tool_responses(&mut pending_tool_responses, &mut contents);

    let mut body = json!({ "contents": contents });
    if !system_parts.is_empty() {
        body["systemInstruction"] = json!({ "parts": system_parts });
    }
    if !tools.is_empty() {
        let decls: Vec<Value> = tools
            .iter()
            .map(|t| {
                let mut decl = serde_json::Map::new();
                decl.insert("name".into(), json!(t.name));
                decl.insert("description".into(), json!(t.description));
                if let Some(params) = sanitize_gemini_schema(&t.parameters, true) {
                    decl.insert("parameters".into(), params);
                }
                Value::Object(decl)
            })
            .collect();
        body["tools"] = json!([{ "functionDeclarations": decls }]);
    }
    if reasoning != Reasoning::Auto {
        let lower_model = model.trim().to_ascii_lowercase();
        let include_thoughts = reasoning != Reasoning::Off;
        let thinking_cfg = if lower_model.starts_with("gemini-3") {
            let level = match reasoning {
                Reasoning::Off => {
                    if lower_model.contains("pro") {
                        "LOW"
                    } else {
                        "MINIMAL"
                    }
                }
                Reasoning::Minimal => "MINIMAL",
                Reasoning::Low => "LOW",
                Reasoning::Medium => "MEDIUM",
                Reasoning::High | Reasoning::Xhigh | Reasoning::Max | Reasoning::Ultra => "HIGH",
                Reasoning::Auto => "MEDIUM",
            };
            if include_thoughts {
                json!({ "thinkingLevel": level, "includeThoughts": true })
            } else {
                json!({ "thinkingLevel": level })
            }
        } else {
            let budget = match reasoning {
                Reasoning::Off => 0,
                Reasoning::Minimal => 1024,
                Reasoning::Low => 2048,
                Reasoning::Medium => 8192,
                Reasoning::High | Reasoning::Xhigh | Reasoning::Max | Reasoning::Ultra => -1,
                Reasoning::Auto => -1,
            };
            if include_thoughts {
                json!({ "thinkingBudget": budget, "includeThoughts": true })
            } else {
                json!({ "thinkingBudget": budget })
            }
        };
        body["generationConfig"] = json!({ "thinkingConfig": thinking_cfg });
    }
    body
}

/// Строит JSON-тело запроса `/v1/messages` для Anthropic Messages API,
/// корректно объединяя подряд идущие `ToolResult` в один `role: "user"`.
pub fn build_anthropic_chat_body(
    model: &str,
    messages: &[LlmMessage],
    tools: &[ToolDefinition],
) -> Value {
    build_anthropic_chat_body_with_reasoning(model, messages, tools, Reasoning::Auto)
}

/// Строит JSON-тело запроса `/v1/messages` для Anthropic Messages API
/// с учётом уровня размышлений (`thinking.budget_tokens`).
pub fn build_anthropic_chat_body_with_reasoning(
    model: &str,
    messages: &[LlmMessage],
    tools: &[ToolDefinition],
    reasoning: Reasoning,
) -> Value {
    let mut system_chunks: Vec<String> = Vec::new();
    let mut api_msgs: Vec<Value> = Vec::new();
    let mut pending_tool_results: Vec<Value> = Vec::new();

    let flush_tool_results = |pending: &mut Vec<Value>, api_msgs: &mut Vec<Value>| {
        if !pending.is_empty() {
            let blocks = std::mem::take(pending);
            api_msgs.push(json!({
                "role": "user",
                "content": blocks,
            }));
        }
    };

    for m in messages {
        match m {
            LlmMessage::ToolResult {
                tool_call_id,
                content,
                ..
            } => {
                pending_tool_results.push(json!({
                    "type": "tool_result",
                    "tool_use_id": tool_call_id,
                    "content": content,
                }));
            }
            LlmMessage::System { content } => system_chunks.push(content.clone()),
            LlmMessage::User { content } => {
                flush_tool_results(&mut pending_tool_results, &mut api_msgs);
                api_msgs.push(json!({
                    "role": "user",
                    "content": content,
                }));
            }
            LlmMessage::Assistant {
                content,
                tool_calls,
            } => {
                flush_tool_results(&mut pending_tool_results, &mut api_msgs);
                let mut blocks = Vec::new();
                if !content.is_empty() {
                    blocks.push(json!({ "type": "text", "text": content }));
                }
                for tc in tool_calls {
                    blocks.push(json!({
                        "type": "tool_use",
                        "id": tc.id,
                        "name": tc.name,
                        "input": tc.arguments,
                    }));
                }
                api_msgs.push(json!({ "role": "assistant", "content": blocks }));
            }
        }
    }
    flush_tool_results(&mut pending_tool_results, &mut api_msgs);

    let thinking_budget: Option<i64> = match reasoning {
        Reasoning::Auto | Reasoning::Off => None,
        Reasoning::Minimal => Some(1024),
        Reasoning::Low => Some(2048),
        Reasoning::Medium => Some(8192),
        Reasoning::High => Some(16384),
        Reasoning::Xhigh => Some(24576),
        Reasoning::Max | Reasoning::Ultra => Some(32768),
    };
    let max_tokens = thinking_budget.map(|b| b + 4096).unwrap_or(4096);

    let mut body = json!({
        "model": model,
        "max_tokens": max_tokens,
        "messages": api_msgs,
        "stream": true,
    });
    if let Some(budget) = thinking_budget {
        body["thinking"] = json!({
            "type": "enabled",
            "budget_tokens": budget,
        });
    }
    if !system_chunks.is_empty() {
        // Статический system-блок с cache_control для сохранения KV-кэша Anthropic между шагами.
        body["system"] = json!([{
            "type": "text",
            "text": system_chunks.join("\n\n"),
            "cache_control": { "type": "ephemeral" }
        }]);
    }
    if !tools.is_empty() {
        let last_idx = tools.len() - 1;
        let api_tools: Vec<Value> = tools
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let mut tool = json!({
                    "name": t.name,
                    "description": t.description,
                    "input_schema": t.parameters,
                });
                if i == last_idx {
                    tool["cache_control"] = json!({ "type": "ephemeral" });
                }
                tool
            })
            .collect();
        body["tools"] = Value::Array(api_tools);
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn spawn_mock_sse(sse_body: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut req_buf = vec![0u8; 4096];
            let _ = sock.read(&mut req_buf).await;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                sse_body.len(),
                sse_body
            );
            let _ = sock.write_all(resp.as_bytes()).await;
        });
        format!("http://127.0.0.1:{}", addr.port())
    }

    #[tokio::test]
    async fn openai_compat_streams_text_tool_calls_and_usage() {
        let sse = concat!(
            "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"Думаю... \"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"Привет, \"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"мир!\",\"tool_calls\":[{\"index\":0,\"id\":\"call_1\",\"function\":{\"name\":\"read_scene\",\"arguments\":\"{\\\"file_id\\\":1}\"}}]}}]}\n\n",
            "data: {\"usage\":{\"prompt_tokens\":120,\"completion_tokens\":35},\"choices\":[]}\n\n",
            "data: [DONE]\n\n"
        );
        let url = spawn_mock_sse(sse).await;
        let ep = ApiEndpoint {
            id: "local".into(),
            name: "Mock OpenAI".into(),
            protocol: ApiProtocol::OpenAiCompat,
            base_url: url,
            default_model: "test-model".into(),
            reasoning: Reasoning::Auto,
            max_concurrency: 2,
            request_delay_ms: 0,
            context_limit: None,
        };
        let client = EndpointClient::new(ep, None);
        let mut streamed = String::new();
        let mut reasoned = String::new();
        let res = client
            .chat_stream_with_reasoning(
                None,
                &[LlmMessage::User {
                    content: "Hi".into(),
                }],
                &[],
                |d| streamed.push_str(d),
                |r| reasoned.push_str(r),
            )
            .await
            .unwrap();
        assert_eq!(res.text, "Привет, мир!");
        assert_eq!(streamed, "Привет, мир!");
        assert_eq!(res.reasoning, "Думаю... ");
        assert_eq!(reasoned, "Думаю... ");
        assert_eq!(res.tool_calls.len(), 1);
        assert_eq!(res.tool_calls[0].name, "read_scene");
        assert_eq!(res.tool_calls[0].arguments["file_id"], 1);
        assert_eq!(res.usage.input_tokens, 120);
        assert_eq!(res.usage.output_tokens, 35);
    }

    #[tokio::test]
    async fn gemini_native_filters_thought_and_parses_function_call() {
        let sse = concat!(
            "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"thinking...\",\"thought\":true},{\"text\":\"Готово!\"}]}}]}\n\n",
            "data: {\"candidates\":[{\"content\":{\"parts\":[{\"functionCall\":{\"name\":\"project_overview\",\"args\":{}}}]}}],\"usageMetadata\":{\"promptTokenCount\":50,\"candidatesTokenCount\":12}}\n\n"
        );
        let url = spawn_mock_sse(sse).await;
        let ep = ApiEndpoint {
            id: "gem".into(),
            name: "Gemini".into(),
            protocol: ApiProtocol::GeminiNative,
            base_url: url,
            default_model: "gemini-2.5-flash".into(),
            reasoning: Reasoning::Auto,
            max_concurrency: 2,
            request_delay_ms: 0,
            context_limit: None,
        };
        let client = EndpointClient::new(ep, Some("test-key".into()));
        let mut thoughts = String::new();
        let res = client
            .chat_stream_with_reasoning(
                None,
                &[LlmMessage::User {
                    content: "status".into(),
                }],
                &[],
                |_| {},
                |r| thoughts.push_str(r),
            )
            .await
            .unwrap();
        assert_eq!(res.text, "Готово!");
        assert_eq!(res.reasoning, "thinking...");
        assert_eq!(thoughts, "thinking...");
        assert_eq!(res.tool_calls.len(), 1);
        assert_eq!(res.tool_calls[0].name, "project_overview");
        assert_eq!(res.usage.input_tokens, 50);
    }

    #[tokio::test]
    async fn anthropic_streams_text_and_tool_use() {
        let sse = concat!(
            "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":88}}}\n\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"План: открыть Библию.\"}}\n\n",
            "data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"Анализирую сцену.\"}}\n\n",
            "data: {\"type\":\"content_block_start\",\"index\":2,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_1\",\"name\":\"get_bible\"}}\n\n",
            "data: {\"type\":\"content_block_delta\",\"index\":2,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"section\\\":\\\"all\\\"}\"}}\n\n",
            "data: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":21}}\n\n"
        );
        let url = spawn_mock_sse(sse).await;
        let ep = ApiEndpoint {
            id: "anth".into(),
            name: "Anthropic".into(),
            protocol: ApiProtocol::Anthropic,
            base_url: url,
            default_model: "claude-sonnet-4-5".into(),
            reasoning: Reasoning::Auto,
            max_concurrency: 2,
            request_delay_ms: 0,
            context_limit: None,
        };
        let client = EndpointClient::new(ep, Some("sk-ant-test".into()));
        let mut anth_think = String::new();
        let res = client
            .chat_stream_with_reasoning(
                None,
                &[LlmMessage::User {
                    content: "bible".into(),
                }],
                &[],
                |_| {},
                |r| anth_think.push_str(r),
            )
            .await
            .unwrap();
        assert_eq!(res.text, "Анализирую сцену.");
        assert_eq!(res.reasoning, "План: открыть Библию.");
        assert_eq!(anth_think, "План: открыть Библию.");
        assert_eq!(res.tool_calls.len(), 1);
        assert_eq!(res.tool_calls[0].name, "get_bible");
        assert_eq!(res.tool_calls[0].arguments["section"], "all");
        assert_eq!(res.usage.input_tokens, 88);
        assert_eq!(res.usage.output_tokens, 21);
    }

    #[test]
    fn normalizes_gemini_base_urls_safely() {
        assert_eq!(
            normalize_gemini_base_url(""),
            "https://generativelanguage.googleapis.com/v1beta"
        );
        assert_eq!(
            normalize_gemini_base_url("https://generativelanguage.googleapis.com/"),
            "https://generativelanguage.googleapis.com/v1beta"
        );
        assert_eq!(
            normalize_gemini_base_url("https://generativelanguage.googleapis.com/v1beta/models"),
            "https://generativelanguage.googleapis.com/v1beta"
        );
        assert_eq!(
            normalize_gemini_base_url("http://127.0.0.1:8080/v1beta/"),
            "http://127.0.0.1:8080/v1beta"
        );
    }

    #[test]
    fn gemini_schema_sanitizer_strips_forbidden_keys_and_handles_empty_objects() {
        let tools = vec![
            ToolDefinition {
                name: "zero_arg".into(),
                description: "No params".into(),
                parameters: json!({
                    "type": "object",
                    "properties": {},
                    "additionalProperties": false
                }),
            },
            ToolDefinition {
                name: "with_map_and_defaults".into(),
                description: "Has map and defaults".into(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "tag": { "type": "string", "default": "mc" },
                        "addressing": {
                            "type": "object",
                            "additionalProperties": { "type": "string" }
                        }
                    },
                    "required": ["tag"]
                }),
            },
        ];

        let body = build_gemini_chat_body(
            &[LlmMessage::User {
                content: "hi".into(),
            }],
            &tools,
        );
        let decls = body["tools"][0]["functionDeclarations"].as_array().unwrap();
        assert_eq!(decls.len(), 2);
        // 0-arg tool must NOT have `parameters`
        assert!(decls[0].get("parameters").is_none());

        // Second tool must have no `additionalProperties` and no `default`, and `addressing` converted to string
        let p1 = &decls[1]["parameters"];
        assert!(p1.get("additionalProperties").is_none());
        assert!(p1["properties"]["tag"].get("default").is_none());
        assert_eq!(p1["properties"]["addressing"]["type"], "string");
        assert!(p1["properties"]["addressing"]
            .get("additionalProperties")
            .is_none());
    }

    #[test]
    fn gemini_and_anthropic_group_multi_tool_results_and_preserve_thought_signature() {
        let msgs = vec![
            LlmMessage::User {
                content: "inspect".into(),
            },
            LlmMessage::Assistant {
                content: String::new(),
                tool_calls: vec![
                    ToolCall {
                        id: "c1".into(),
                        name: "project_overview".into(),
                        arguments: json!({}),
                        thought_signature: Some("sig-abc-123".into()),
                    },
                    ToolCall {
                        id: "c2".into(),
                        name: "list_scenes".into(),
                        arguments: json!({}),
                        thought_signature: None,
                    },
                ],
            },
            LlmMessage::ToolResult {
                tool_call_id: "c1".into(),
                name: "project_overview".into(),
                content: "{\"files\":1}".into(),
            },
            LlmMessage::ToolResult {
                tool_call_id: "c2".into(),
                name: "list_scenes".into(),
                content: "{\"scenes\":[]}".into(),
            },
        ];

        let gem = build_gemini_chat_body(&msgs, &[]);
        let contents = gem["contents"].as_array().unwrap();
        // user -> model -> SINGLE grouped user turn with 2 functionResponse parts
        assert_eq!(contents.len(), 3);
        assert_eq!(
            contents[1]["parts"][0]["thoughtSignature"].as_str(),
            Some("sig-abc-123")
        );
        assert_eq!(contents[2]["role"], "user");
        assert_eq!(contents[2]["parts"].as_array().unwrap().len(), 2);

        let anth = build_anthropic_chat_body("claude-sonnet-4-5", &msgs, &[]);
        let amsgs = anth["messages"].as_array().unwrap();
        assert_eq!(amsgs.len(), 3);
        assert_eq!(amsgs[2]["role"], "user");
        assert_eq!(amsgs[2]["content"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn reasoning_maps_to_gemini_and_anthropic_bodies() {
        let msgs = vec![LlmMessage::User {
            content: "translate".into(),
        }];

        // Gemini 2.5 uses thinkingBudget
        let gem25_auto =
            build_gemini_chat_body_with_reasoning("gemini-2.5-flash", &msgs, &[], Reasoning::Auto);
        assert!(gem25_auto.get("generationConfig").is_none());

        let gem25_med = build_gemini_chat_body_with_reasoning(
            "gemini-2.5-flash",
            &msgs,
            &[],
            Reasoning::Medium,
        );
        assert_eq!(
            gem25_med["generationConfig"]["thinkingConfig"]["thinkingBudget"],
            8192
        );

        let gem25_off =
            build_gemini_chat_body_with_reasoning("gemini-2.5-flash", &msgs, &[], Reasoning::Off);
        assert_eq!(
            gem25_off["generationConfig"]["thinkingConfig"]["thinkingBudget"],
            0
        );

        // Gemini 3 uses thinkingLevel
        let gem3_high =
            build_gemini_chat_body_with_reasoning("gemini-3-pro", &msgs, &[], Reasoning::High);
        assert_eq!(
            gem3_high["generationConfig"]["thinkingConfig"]["thinkingLevel"],
            "HIGH"
        );
        let gem3_pro_off =
            build_gemini_chat_body_with_reasoning("gemini-3-pro", &msgs, &[], Reasoning::Off);
        assert_eq!(
            gem3_pro_off["generationConfig"]["thinkingConfig"]["thinkingLevel"],
            "LOW"
        );

        // Anthropic uses thinking.budget_tokens and scales max_tokens accordingly
        let anth_auto = build_anthropic_chat_body_with_reasoning(
            "claude-sonnet-4-5",
            &msgs,
            &[],
            Reasoning::Auto,
        );
        assert!(anth_auto.get("thinking").is_none());
        assert_eq!(anth_auto["max_tokens"], 4096);

        let anth_high = build_anthropic_chat_body_with_reasoning(
            "claude-sonnet-4-5",
            &msgs,
            &[],
            Reasoning::High,
        );
        assert_eq!(anth_high["thinking"]["type"], "enabled");
        assert_eq!(anth_high["thinking"]["budget_tokens"], 16384);
        assert_eq!(anth_high["max_tokens"], 20480);
    }
}
