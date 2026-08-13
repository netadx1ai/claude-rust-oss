//! OpenAI Chat Completions API client.
//!
//! Translates Anthropic `MessagesRequest` → OpenAI Chat Completions format,
//! calls the endpoint (OpenAI, Azure OpenAI, or any compatible server),
//! then translates the OpenAI SSE stream back into Anthropic `SseStream`.
//!
//! Azure AI Foundry endpoint:
//!   POST https://{resource}.services.ai.azure.com/openai/v1/chat/completions
//!   api-key: {key}
//!
//! Standard OpenAI endpoint:
//!   POST https://api.openai.com/v1/chat/completions
//!   Authorization: Bearer {key}

use std::collections::HashMap;
use std::pin::Pin;

use futures::stream::{self, Stream};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tracing::{debug, warn};
use uuid::Uuid;

use crate::error::{ApiError, Error};
use crate::request::MessagesRequest;
use crate::streaming::{
    ContentBlockAccumulator, Delta, MessageDeltaData, PartialMessage, SseStream, StreamEvent,
};
use crate::types::{ContentBlock, Message, Role, StopReason, TextBlock, ToolUseBlock, Usage};

// ---------------------------------------------------------------------------
// OpenAI request types
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
struct OpenAIRequest {
    model: String,
    messages: Vec<OpenAIMessage>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tools: Vec<OpenAITool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f64>,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    top_p: Option<f64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    stop: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stream_options: Option<StreamOptions>,
}

#[derive(Debug, Serialize, Clone)]
#[serde(untagged)]
enum OpenAIMessage {
    System {
        role: &'static str,
        content: String,
    },
    User {
        role: &'static str,
        content: OpenAIUserContent,
    },
    AssistantText {
        role: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")]
        content: Option<String>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        tool_calls: Vec<OpenAIToolCall>,
    },
    Tool {
        role: &'static str,
        tool_call_id: String,
        content: String,
    },
}

#[derive(Debug, Serialize, Clone)]
#[serde(untagged)]
enum OpenAIUserContent {
    Text(String),
    Parts(Vec<OpenAIContentPart>),
}

#[derive(Debug, Serialize, Clone)]
#[serde(tag = "type", rename_all = "snake_case")]
enum OpenAIContentPart {
    Text { text: String },
    ImageUrl { image_url: OpenAIImageUrl },
}

#[derive(Debug, Serialize, Clone)]
struct OpenAIImageUrl {
    url: String,
}

#[derive(Debug, Serialize, Clone)]
struct OpenAIToolCall {
    id: String,
    #[serde(rename = "type")]
    type_: &'static str,
    function: OpenAIFunctionCall,
}

#[derive(Debug, Serialize, Clone)]
struct OpenAIFunctionCall {
    name: String,
    arguments: String,
}

#[derive(Debug, Serialize)]
struct OpenAITool {
    #[serde(rename = "type")]
    type_: &'static str,
    function: OpenAIFunctionDef,
}

#[derive(Debug, Serialize)]
struct OpenAIFunctionDef {
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    parameters: Value,
}

#[derive(Debug, Serialize)]
struct StreamOptions {
    include_usage: bool,
}

// ---------------------------------------------------------------------------
// OpenAI response / SSE types
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct OpenAIChunk {
    id: Option<String>,
    model: Option<String>,
    choices: Vec<OpenAIChoice>,
    #[serde(default)]
    usage: Option<OpenAIUsage>,
}

#[derive(Debug, Deserialize)]
struct OpenAIChoice {
    delta: OpenAIDelta,
    finish_reason: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct OpenAIDelta {
    role: Option<String>,
    content: Option<String>,
    tool_calls: Option<Vec<OpenAIToolCallDelta>>,
}

#[derive(Debug, Deserialize)]
struct OpenAIToolCallDelta {
    index: u32,
    id: Option<String>,
    #[serde(rename = "type")]
    type_: Option<String>,
    function: Option<OpenAIFunctionDelta>,
}

#[derive(Debug, Deserialize)]
struct OpenAIFunctionDelta {
    name: Option<String>,
    arguments: Option<String>,
}

#[derive(Debug, Deserialize)]
struct OpenAIUsage {
    prompt_tokens: Option<u64>,
    completion_tokens: Option<u64>,
}

// For non-streaming responses
#[derive(Debug, Deserialize)]
struct OpenAIResponse {
    id: Option<String>,
    model: Option<String>,
    choices: Vec<OpenAIResponseChoice>,
    usage: Option<OpenAIUsage>,
}

#[derive(Debug, Deserialize)]
struct OpenAIResponseChoice {
    message: OpenAIResponseMessage,
    finish_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
struct OpenAIResponseMessage {
    role: Option<String>,
    content: Option<String>,
    tool_calls: Option<Vec<OpenAIResponseToolCall>>,
}

#[derive(Debug, Deserialize)]
struct OpenAIResponseToolCall {
    id: String,
    function: OpenAIResponseFunctionCall,
}

#[derive(Debug, Deserialize)]
struct OpenAIResponseFunctionCall {
    name: String,
    arguments: String,
}

// ---------------------------------------------------------------------------
// OpenAIClient
// ---------------------------------------------------------------------------

/// Configuration for the OpenAI-compatible client.
#[derive(Debug, Clone)]
pub struct OpenAIClientConfig {
    /// Full endpoint URL (e.g. `https://...openai/v1/chat/completions`).
    pub endpoint: String,
    /// API key — sent as `api-key` header for Azure, or `Authorization: Bearer` for OpenAI.
    pub api_key: String,
    /// If true, use Azure-style `api-key` header; otherwise use `Authorization: Bearer`.
    pub azure_auth: bool,
}

/// Client for OpenAI-compatible Chat Completions endpoints.
#[derive(Debug, Clone)]
pub struct OpenAIClient {
    config: OpenAIClientConfig,
    http: reqwest::Client,
    /// Runtime token override (no-op for key-based auth, kept for interface parity).
    token_override: std::sync::Arc<std::sync::RwLock<Option<String>>>,
}

impl OpenAIClient {
    pub fn new(config: OpenAIClientConfig) -> Self {
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(300))
            .build()
            .expect("failed to build HTTP client");
        Self {
            config,
            http,
            token_override: std::sync::Arc::new(std::sync::RwLock::new(None)),
        }
    }

    /// Update the API key at runtime (kept for `AnyClient` interface parity).
    pub fn update_token(&self, new_token: String) {
        if let Ok(mut g) = self.token_override.write() {
            *g = Some(new_token);
        }
    }

    fn effective_key(&self) -> String {
        if let Ok(g) = self.token_override.read() {
            if let Some(ref tok) = *g {
                return tok.clone();
            }
        }
        self.config.api_key.clone()
    }

    fn apply_auth(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        let key = self.effective_key();
        if self.config.azure_auth {
            req.header("api-key", key)
        } else {
            req.header("authorization", format!("Bearer {}", key))
        }
    }

    // -----------------------------------------------------------------------
    // Request translation: Anthropic → OpenAI
    // -----------------------------------------------------------------------

    fn translate_request(&self, request: &MessagesRequest, stream: bool) -> OpenAIRequest {
        let mut messages: Vec<OpenAIMessage> = Vec::new();

        // System prompt
        if let Some(ref sys) = request.system {
            let text = match sys {
                crate::request::SystemPrompt::Text(t) => t.clone(),
                crate::request::SystemPrompt::Blocks(blocks) => blocks
                    .iter()
                    .map(|b| b.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
            };
            if !text.is_empty() {
                messages.push(OpenAIMessage::System {
                    role: "system",
                    content: text,
                });
            }
        }

        // Convert message params
        for param in &request.messages {
            match param.role.as_str() {
                "user" => {
                    let tool_results: Vec<_> = param
                        .content
                        .iter()
                        .filter_map(|b| {
                            if let ContentBlock::ToolResult(tr) = b {
                                Some(tr.clone())
                            } else {
                                None
                            }
                        })
                        .collect();

                    let text_parts: Vec<_> = param
                        .content
                        .iter()
                        .filter_map(|b| match b {
                            ContentBlock::Text(t) => Some(t.text.clone()),
                            ContentBlock::Image(img) => {
                                // Include image as content part
                                None // handled below
                            }
                            _ => None,
                        })
                        .collect();

                    let image_parts: Vec<_> = param
                        .content
                        .iter()
                        .filter_map(|b| {
                            if let ContentBlock::Image(img) = b {
                                Some(img.clone())
                            } else {
                                None
                            }
                        })
                        .collect();

                    // Tool results become separate "tool" role messages
                    for tr in tool_results {
                        let content = match &tr.content {
                            crate::types::ToolResultContent::Text(t) => t.clone(),
                            crate::types::ToolResultContent::Blocks(blocks) => blocks
                                .iter()
                                .filter_map(|b| {
                                    if let ContentBlock::Text(t) = b {
                                        Some(t.text.as_str())
                                    } else {
                                        None
                                    }
                                })
                                .collect::<Vec<_>>()
                                .join("\n"),
                        };
                        messages.push(OpenAIMessage::Tool {
                            role: "tool",
                            tool_call_id: tr.tool_use_id.clone(),
                            content,
                        });
                    }

                    // Text + image parts become a user message
                    if !text_parts.is_empty() || !image_parts.is_empty() {
                        if image_parts.is_empty() {
                            messages.push(OpenAIMessage::User {
                                role: "user",
                                content: OpenAIUserContent::Text(text_parts.join("\n")),
                            });
                        } else {
                            let mut parts: Vec<OpenAIContentPart> = text_parts
                                .iter()
                                .map(|t| OpenAIContentPart::Text { text: t.clone() })
                                .collect();
                            for img in &image_parts {
                                let url = match &img.source {
                                    crate::types::ImageSource::Url { url } => url.clone(),
                                    crate::types::ImageSource::Base64 {
                                        media_type,
                                        data,
                                    } => format!("data:{};base64,{}", media_type, data),
                                };
                                parts.push(OpenAIContentPart::ImageUrl {
                                    image_url: OpenAIImageUrl { url },
                                });
                            }
                            messages.push(OpenAIMessage::User {
                                role: "user",
                                content: OpenAIUserContent::Parts(parts),
                            });
                        }
                    }
                }

                "assistant" => {
                    let mut text_parts: Vec<String> = Vec::new();
                    let mut tool_calls: Vec<OpenAIToolCall> = Vec::new();

                    for block in &param.content {
                        match block {
                            ContentBlock::Text(t) => text_parts.push(t.text.clone()),
                            ContentBlock::Thinking(_) => {} // skip
                            ContentBlock::ToolUse(tu) => {
                                let args = serde_json::to_string(&tu.input)
                                    .unwrap_or_else(|_| "{}".to_string());
                                tool_calls.push(OpenAIToolCall {
                                    id: tu.id.clone(),
                                    type_: "function",
                                    function: OpenAIFunctionCall {
                                        name: tu.name.clone(),
                                        arguments: args,
                                    },
                                });
                            }
                            _ => {}
                        }
                    }

                    let content_text = if text_parts.is_empty() {
                        None
                    } else {
                        Some(text_parts.join(""))
                    };

                    messages.push(OpenAIMessage::AssistantText {
                        role: "assistant",
                        content: content_text,
                        tool_calls,
                    });
                }

                _ => {}
            }
        }

        // Translate tool definitions
        let tools: Vec<OpenAITool> = request
            .tools
            .iter()
            .map(|t| OpenAITool {
                type_: "function",
                function: OpenAIFunctionDef {
                    name: t.name.clone(),
                    description: t.description.clone(),
                    parameters: t.input_schema.clone(),
                },
            })
            .collect();

        OpenAIRequest {
            model: request.model.clone(),
            messages,
            tools,
            max_tokens: Some(request.max_tokens),
            temperature: request.temperature,
            stream,
            top_p: request.top_p,
            stop: request.stop_sequences.clone(),
            stream_options: if stream {
                Some(StreamOptions { include_usage: true })
            } else {
                None
            },
        }
    }

    // -----------------------------------------------------------------------
    // Non-streaming
    // -----------------------------------------------------------------------

    pub async fn messages(&self, request: &MessagesRequest) -> Result<Message, Error> {
        let body = self.translate_request(request, false);
        let req = self
            .http
            .post(&self.config.endpoint)
            .header("content-type", "application/json")
            .header("x-request-id", Uuid::new_v4().to_string());
        let req = self.apply_auth(req);
        let resp = req.json(&body).send().await?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let text = resp.text().await.unwrap_or_default();
            return Err(Error::Api(parse_openai_error(status, &text)));
        }

        let oai: OpenAIResponse = resp.json().await.map_err(|e| {
            Error::Stream(format!("failed to parse OpenAI response: {e}"))
        })?;

        Ok(openai_response_to_message(oai))
    }

    // -----------------------------------------------------------------------
    // Streaming
    // -----------------------------------------------------------------------

    pub async fn messages_stream(&self, request: &MessagesRequest) -> Result<SseStream, Error> {
        let body = self.translate_request(request, true);
        let req = self
            .http
            .post(&self.config.endpoint)
            .header("content-type", "application/json")
            .header("accept", "text/event-stream")
            .header("x-request-id", Uuid::new_v4().to_string());
        let req = self.apply_auth(req);
        let resp = req.json(&body).send().await?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let text = resp.text().await.unwrap_or_default();
            return Err(Error::Api(parse_openai_error(status, &text)));
        }

        Ok(SseStream::from_event_stream(Box::pin(
            translate_openai_sse(resp),
        )))
    }
}

// ---------------------------------------------------------------------------
// SSE translation: OpenAI stream → Anthropic StreamEvent
// ---------------------------------------------------------------------------

/// Translate an OpenAI Chat Completions SSE response into an Anthropic-format
/// stream of `StreamEvent`s.
fn translate_openai_sse(
    response: reqwest::Response,
) -> impl Stream<Item = Result<StreamEvent, Error>> + Send {
    use futures::StreamExt;

    let byte_stream = response.bytes_stream();

    // State shared across chunks
    struct State {
        byte_stream: Pin<Box<dyn Stream<Item = Result<bytes::Bytes, reqwest::Error>> + Send>>,
        buffer: String,
        started: bool,
        msg_id: String,
        model: String,
        // index → (content_block_idx, id, name, args)
        tool_calls: HashMap<u32, (u32, String, String, String)>,
        next_block_idx: u32,
        text_block_idx: Option<u32>,
        text_started: bool,
        prompt_tokens: u64,
        completion_tokens: u64,
        // Pending events to emit before reading more bytes
        pending: Vec<Result<StreamEvent, Error>>,
        done: bool,
    }

    let state = State {
        byte_stream: Box::pin(byte_stream),
        buffer: String::new(),
        started: false,
        msg_id: Uuid::new_v4().to_string(),
        model: String::new(),
        tool_calls: HashMap::new(),
        next_block_idx: 0,
        text_block_idx: None,
        text_started: false,
        prompt_tokens: 0,
        completion_tokens: 0,
        pending: Vec::new(),
        done: false,
    };

    stream::unfold(state, |mut s| async move {
        loop {
            // Drain pending events first
            if !s.pending.is_empty() {
                let ev = s.pending.remove(0);
                return Some((ev, s));
            }

            if s.done {
                return None;
            }

            // Read more bytes
            use futures::StreamExt;
            let chunk = match tokio::time::timeout(
                std::time::Duration::from_secs(60),
                s.byte_stream.next(),
            )
            .await
            {
                Ok(Some(Ok(bytes))) => bytes,
                Ok(Some(Err(e))) => {
                    s.done = true;
                    return Some((Err(Error::Http(e)), s));
                }
                Ok(None) => {
                    // Stream ended — emit MessageStop if we started
                    if s.started {
                        s.done = true;
                        return Some((Ok(StreamEvent::MessageStop), s));
                    }
                    return None;
                }
                Err(_) => {
                    s.done = true;
                    return Some((
                        Err(Error::Stream("OpenAI stream timeout".into())),
                        s,
                    ));
                }
            };

            s.buffer.push_str(&String::from_utf8_lossy(&chunk));

            // Parse complete SSE lines
            while let Some(pos) = s.buffer.find("\n\n") {
                let block = s.buffer[..pos].to_string();
                s.buffer.drain(..pos + 2);

                for line in block.lines() {
                    if let Some(data) = line.strip_prefix("data: ") {
                        if data.trim() == "[DONE]" {
                            // Emit close events
                            if s.text_started {
                                if let Some(idx) = s.text_block_idx {
                                    s.pending
                                        .push(Ok(StreamEvent::ContentBlockStop { index: idx }));
                                }
                            }
                            for (_, (block_idx, _, _, _)) in &s.tool_calls {
                                s.pending.push(Ok(StreamEvent::ContentBlockStop {
                                    index: *block_idx,
                                }));
                            }
                            s.pending.push(Ok(StreamEvent::MessageDelta {
                                delta: MessageDeltaData {
                                    stop_reason: Some(StopReason::EndTurn),
                                    stop_sequence: None,
                                },
                                usage: Usage {
                                    input_tokens: s.prompt_tokens,
                                    output_tokens: s.completion_tokens,
                                    cache_creation_input_tokens: None,
                                    cache_read_input_tokens: None,
                                    server_tool_use: None,
                                    service_tier: None,
                                },
                            }));
                            s.pending.push(Ok(StreamEvent::MessageStop));
                            s.done = true;
                            break;
                        }

                        let chunk: OpenAIChunk = match serde_json::from_str(data) {
                            Ok(c) => c,
                            Err(e) => {
                                debug!("failed to parse OpenAI chunk: {e} — {data}");
                                continue;
                            }
                        };

                        // Track usage
                        if let Some(ref u) = chunk.usage {
                            if let Some(v) = u.prompt_tokens {
                                s.prompt_tokens = v;
                            }
                            if let Some(v) = u.completion_tokens {
                                s.completion_tokens = v;
                            }
                        }

                        if let Some(ref id) = chunk.id {
                            if s.msg_id.len() < 8 {
                                s.msg_id = id.clone();
                            }
                        }
                        if let Some(ref m) = chunk.model {
                            if s.model.is_empty() {
                                s.model = m.clone();
                            }
                        }

                        for choice in &chunk.choices {
                            let delta = &choice.delta;

                            // Emit MessageStart on first content
                            if !s.started
                                && (delta.content.is_some()
                                    || delta.tool_calls.is_some()
                                    || delta.role.is_some())
                            {
                                s.started = true;
                                s.pending.push(Ok(StreamEvent::MessageStart {
                                    message: PartialMessage {
                                        id: s.msg_id.clone(),
                                        role: Role::Assistant,
                                        model: s.model.clone(),
                                        content: Vec::new(),
                                        stop_reason: None,
                                        usage: Usage {
                                            input_tokens: 0,
                                            output_tokens: 0,
                                            cache_creation_input_tokens: None,
                                            cache_read_input_tokens: None,
                                            server_tool_use: None,
                                            service_tier: None,
                                        },
                                    },
                                }));
                            }

                            // Text content
                            if let Some(ref text) = delta.content {
                                if !s.text_started {
                                    // Close any open tool call blocks first
                                    // (text after tool call is unusual but handle it)
                                    let idx = s.next_block_idx;
                                    s.next_block_idx += 1;
                                    s.text_block_idx = Some(idx);
                                    s.text_started = true;
                                    s.pending.push(Ok(StreamEvent::ContentBlockStart {
                                        index: idx,
                                        content_block: ContentBlock::Text(TextBlock {
                                            text: String::new(),
                                            cache_control: None,
                                            citations: Vec::new(),
                                        }),
                                    }));
                                }
                                if let Some(idx) = s.text_block_idx {
                                    s.pending.push(Ok(StreamEvent::ContentBlockDelta {
                                        index: idx,
                                        delta: Delta::TextDelta { text: text.clone() },
                                    }));
                                }
                            }

                            // Tool calls
                            if let Some(ref tool_call_deltas) = delta.tool_calls {
                                for tc in tool_call_deltas {
                                    let tci = tc.index;

                                    if !s.tool_calls.contains_key(&tci) {
                                        // Close text block if open
                                        if s.text_started {
                                            if let Some(idx) = s.text_block_idx {
                                                s.pending.push(Ok(
                                                    StreamEvent::ContentBlockStop { index: idx },
                                                ));
                                                s.text_started = false;
                                                s.text_block_idx = None;
                                            }
                                        }

                                        let tc_id = tc
                                            .id
                                            .clone()
                                            .unwrap_or_else(|| format!("call_{}", Uuid::new_v4()));
                                        let tc_name = tc
                                            .function
                                            .as_ref()
                                            .and_then(|f| f.name.clone())
                                            .unwrap_or_default();

                                        let block_idx = s.next_block_idx;
                                        s.next_block_idx += 1;
                                        s.tool_calls
                                            .insert(tci, (block_idx, tc_id.clone(), tc_name.clone(), String::new()));

                                        s.pending.push(Ok(StreamEvent::ContentBlockStart {
                                            index: block_idx,
                                            content_block: ContentBlock::ToolUse(ToolUseBlock {
                                                id: tc_id,
                                                name: tc_name,
                                                input: serde_json::Value::Object(Default::default()),
                                                cache_control: None,
                                            }),
                                        }));
                                    }

                                    if let Some(ref func) = tc.function {
                                        if let Some(ref args_chunk) = func.arguments {
                                            if let Some(tc_state) =
                                                s.tool_calls.get_mut(&tci)
                                            {
                                                tc_state.3.push_str(args_chunk);
                                                let idx = tc_state.0;
                                                s.pending.push(Ok(StreamEvent::ContentBlockDelta {
                                                    index: idx,
                                                    delta: Delta::InputJsonDelta {
                                                        partial_json: args_chunk.clone(),
                                                    },
                                                }));
                                            }
                                        }
                                    }
                                }
                            }

                            // finish_reason handling
                            if let Some(ref reason) = choice.finish_reason {
                                let stop_reason = match reason.as_str() {
                                    "tool_calls" | "function_call" => StopReason::ToolUse,
                                    "length" => StopReason::MaxTokens,
                                    _ => StopReason::EndTurn,
                                };

                                // Close open text block
                                if s.text_started {
                                    if let Some(idx) = s.text_block_idx {
                                        s.pending.push(Ok(StreamEvent::ContentBlockStop {
                                            index: idx,
                                        }));
                                        s.text_started = false;
                                    }
                                }

                                // Close open tool call blocks
                                let mut tool_indices: Vec<(u32, u32)> = s
                                    .tool_calls
                                    .iter()
                                    .map(|(_, (bi, _, _, _))| (0u32, *bi))
                                    .collect();
                                tool_indices.sort_by_key(|(_, bi)| *bi);
                                for (_, bi) in tool_indices {
                                    s.pending.push(Ok(StreamEvent::ContentBlockStop {
                                        index: bi,
                                    }));
                                }

                                s.pending.push(Ok(StreamEvent::MessageDelta {
                                    delta: MessageDeltaData {
                                        stop_reason: Some(stop_reason),
                                        stop_sequence: None,
                                    },
                                    usage: Usage {
                                        input_tokens: s.prompt_tokens,
                                        output_tokens: s.completion_tokens,
                                        cache_creation_input_tokens: None,
                                        cache_read_input_tokens: None,
                                        server_tool_use: None,
                                        service_tier: None,
                                    },
                                }));
                                s.pending.push(Ok(StreamEvent::MessageStop));
                                s.done = true;
                            }
                        }
                    }
                }
            }
        }
    })
}

// ---------------------------------------------------------------------------
// Non-streaming response translation
// ---------------------------------------------------------------------------

fn openai_response_to_message(oai: OpenAIResponse) -> Message {
    let mut content: Vec<ContentBlock> = Vec::new();

    for choice in oai.choices {
        let msg = choice.message;

        // Text content
        if let Some(text) = msg.content {
            if !text.is_empty() {
                content.push(ContentBlock::Text(TextBlock {
                    text,
                    cache_control: None,
                    citations: Vec::new(),
                }));
            }
        }

        // Tool calls
        if let Some(tool_calls) = msg.tool_calls {
            for tc in tool_calls {
                let input: Value =
                    serde_json::from_str(&tc.function.arguments).unwrap_or(Value::Object(Default::default()));
                content.push(ContentBlock::ToolUse(ToolUseBlock {
                    id: tc.id,
                    name: tc.function.name,
                    input,
                    cache_control: None,
                }));
            }
        }

        break; // Only use first choice
    }

    let usage = oai.usage.map(|u| Usage {
        input_tokens: u.prompt_tokens.unwrap_or(0),
        output_tokens: u.completion_tokens.unwrap_or(0),
        cache_creation_input_tokens: None,
        cache_read_input_tokens: None,
        server_tool_use: None,
        service_tier: None,
    });

    Message {
        role: Role::Assistant,
        content,
        model: oai.model,
        stop_reason: None,
        id: oai.id,
        usage,
    }
}

// ---------------------------------------------------------------------------
// Error parsing
// ---------------------------------------------------------------------------

fn parse_openai_error(status: u16, body: &str) -> ApiError {
    #[derive(Deserialize)]
    struct OpenAIError {
        error: OpenAIErrorBody,
    }
    #[derive(Deserialize)]
    struct OpenAIErrorBody {
        message: String,
        #[serde(rename = "type")]
        type_: Option<String>,
    }

    if let Ok(e) = serde_json::from_str::<OpenAIError>(body) {
        return ApiError {
            status,
            error_type: e.error.type_.unwrap_or_else(|| "openai_error".to_string()),
            message: e.error.message,
        };
    }

    ApiError {
        status,
        error_type: "openai_error".to_string(),
        message: body.to_string(),
    }
}
