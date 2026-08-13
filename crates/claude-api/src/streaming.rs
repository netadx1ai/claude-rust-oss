//! SSE (Server-Sent Events) stream processing for the Anthropic Messages API.
//!
//! This module handles:
//! - Parsing raw SSE events from the HTTP response body into typed [`StreamEvent`]s.
//! - Accumulating content block deltas into complete content blocks.
//! - Stream watchdog logic (warning after 30s of silence, timeout after 60s).
//!
//! The SSE protocol used by the Anthropic API sends events with an `event:` field
//! indicating the event type and a `data:` field containing JSON payloads.

use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use futures::stream::Stream;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tracing::{debug, trace, warn};

use crate::error::Error;
use crate::types::{
    CacheControl, ContentBlock, ImageBlock, Message, Role, StopReason, TextBlock, ThinkingBlock,
    ToolUseBlock, Usage,
};

// ---------------------------------------------------------------------------
// StreamEvent
// ---------------------------------------------------------------------------

/// A typed event from the SSE stream.
///
/// These map 1:1 to the event types documented in the Anthropic streaming API.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StreamEvent {
    /// The start of a new message, containing partial message metadata.
    MessageStart {
        /// The partial message (contains id, model, role, usage, etc.).
        message: PartialMessage,
    },
    /// The start of a new content block.
    ContentBlockStart {
        /// The zero-based index of the content block.
        index: u32,
        /// The initial content block (may have empty/partial data).
        content_block: ContentBlock,
    },
    /// A delta (incremental update) to a content block.
    ContentBlockDelta {
        /// The zero-based index of the content block being updated.
        index: u32,
        /// The delta payload.
        delta: Delta,
    },
    /// Signals that a content block is complete.
    ContentBlockStop {
        /// The zero-based index of the completed content block.
        index: u32,
    },
    /// A delta to the message itself (typically contains stop_reason and usage).
    MessageDelta {
        /// The message-level delta data.
        delta: MessageDeltaData,
        /// Updated usage information.
        usage: Usage,
    },
    /// Signals that the message is complete.
    MessageStop,
    /// A keepalive ping from the server.
    Ping,
    /// An error event from the server.
    Error {
        /// The error details.
        error: crate::error::ApiError,
    },
}

// ---------------------------------------------------------------------------
// PartialMessage
// ---------------------------------------------------------------------------

/// A partial message received at the start of streaming.
///
/// Contains metadata about the message being generated but not the full content.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PartialMessage {
    /// The message ID.
    pub id: String,
    /// The role (always "assistant" for responses).
    pub role: Role,
    /// The model that is generating the response.
    pub model: String,
    /// Initial content blocks (usually empty at message_start).
    #[serde(default)]
    pub content: Vec<ContentBlock>,
    /// Stop reason (usually null at message_start).
    pub stop_reason: Option<StopReason>,
    /// Initial usage information.
    pub usage: Usage,
}

// ---------------------------------------------------------------------------
// Delta
// ---------------------------------------------------------------------------

/// An incremental update to a content block.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Delta {
    /// A text delta — append this text to the current text block.
    #[serde(rename = "text_delta")]
    TextDelta {
        /// The text fragment to append.
        text: String,
    },
    /// A JSON input delta — append this string to the tool use input.
    #[serde(rename = "input_json_delta")]
    InputJsonDelta {
        /// The JSON fragment to append.
        partial_json: String,
    },
    /// A thinking delta — append this text to the thinking block.
    #[serde(rename = "thinking_delta")]
    ThinkingDelta {
        /// The thinking text fragment to append.
        thinking: String,
    },
    /// A signature delta — the signature for a thinking block.
    #[serde(rename = "signature_delta")]
    SignatureDelta {
        /// The signature value.
        signature: String,
    },
    /// A citations delta — citation data for a content block.
    #[serde(rename = "citations_delta")]
    CitationsDelta {
        /// The raw citation data (stored but not actively processed).
        #[serde(flatten)]
        data: std::collections::HashMap<String, serde_json::Value>,
    },
}

// ---------------------------------------------------------------------------
// MessageDeltaData
// ---------------------------------------------------------------------------

/// Data from a message_delta event.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageDeltaData {
    /// The reason the model stopped generating.
    pub stop_reason: Option<StopReason>,
    /// The stop sequence that was matched, if any.
    pub stop_sequence: Option<String>,
}

// ---------------------------------------------------------------------------
// SseStream
// ---------------------------------------------------------------------------

/// A stream of [`StreamEvent`]s parsed from an SSE HTTP response.
///
/// Wraps the raw response body, parses SSE frames, and yields typed events.
/// Includes a watchdog that warns after 30 seconds of silence and errors
/// after 60 seconds.
pub struct SseStream {
    /// The underlying byte stream reader.
    inner: Pin<Box<dyn Stream<Item = Result<StreamEvent, Error>> + Send>>,
}

impl std::fmt::Debug for SseStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SseStream").finish_non_exhaustive()
    }
}

impl SseStream {
    /// Create an `SseStream` from a `reqwest::Response`.
    ///
    /// The response must have been initiated with `stream: true` in the request
    /// body. This function consumes the response and returns a stream that
    /// yields parsed [`StreamEvent`]s.
    pub fn from_response(response: reqwest::Response) -> Self {
        let stream = Self::parse_sse_response(response);
        Self {
            inner: Box::pin(stream),
        }
    }

    /// Create an `SseStream` from an already-translated event stream.
    ///
    /// Used by `OpenAIClient` which parses the OpenAI SSE format and emits
    /// Anthropic-format `StreamEvent`s directly.
    pub fn from_event_stream(
        inner: Pin<Box<dyn Stream<Item = Result<StreamEvent, Error>> + Send>>,
    ) -> Self {
        Self { inner }
    }

    /// Internal: parse the SSE byte stream into typed events.
    fn parse_sse_response(
        response: reqwest::Response,
    ) -> impl Stream<Item = Result<StreamEvent, Error>> + Send {
        let byte_stream = response.bytes_stream();

        // State machine for SSE parsing
        futures::stream::unfold(
            SseParserState::new(byte_stream),
            |mut state| async move {
                loop {
                    // Try to extract a complete SSE event from the buffer
                    if let Some(event) = state.try_parse_event() {
                        state.last_event_time = Instant::now();
                        return Some((event, state));
                    }

                    // Read more data from the byte stream with a timeout.
                    // This replaces the old watchdog: if the connection stays
                    // open but no data arrives for 60s, we surface a stream
                    // error instead of blocking forever.
                    use futures::StreamExt;
                    match tokio::time::timeout(
                        Duration::from_secs(60),
                        state.byte_stream.next(),
                    ).await {
                        Ok(Some(Ok(chunk))) => {
                            state.buffer.extend_from_slice(&chunk);
                        }
                        Ok(Some(Err(e))) => {
                            return Some((
                                Err(Error::Http(e)),
                                state,
                            ));
                        }
                        Ok(None) => {
                            // Stream ended. If there is remaining buffered data, try one more parse.
                            if !state.buffer.is_empty() {
                                if let Some(event) = state.try_parse_event() {
                                    return Some((event, state));
                                }
                            }
                            // Stream is complete.
                            return None;
                        }
                        Err(_) => {
                            warn!("SSE stream timeout: no data received for 60s");
                            return Some((
                                Err(Error::Stream(
                                    "Stream timeout: no data received for 60s".into(),
                                )),
                                state,
                            ));
                        }
                    }
                }
            },
        )
    }
}

impl Stream for SseStream {
    type Item = Result<StreamEvent, Error>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.inner.as_mut().poll_next(cx)
    }
}

// ---------------------------------------------------------------------------
// SseParserState
// ---------------------------------------------------------------------------

/// Internal state for the SSE line-based parser.
struct SseParserState {
    /// Raw byte buffer for incomplete SSE frames.
    buffer: Vec<u8>,
    /// The underlying byte stream.
    byte_stream: Pin<Box<dyn Stream<Item = Result<bytes::Bytes, reqwest::Error>> + Send>>,
    /// Timestamp of the last successfully parsed event.
    last_event_time: Instant,
}

impl SseParserState {
    fn new(
        byte_stream: impl Stream<Item = Result<bytes::Bytes, reqwest::Error>> + Send + 'static,
    ) -> Self {
        Self {
            buffer: Vec::with_capacity(8192),
            byte_stream: Box::pin(byte_stream),
            last_event_time: Instant::now(),
        }
    }

    /// Try to extract and parse a complete SSE event from the buffer.
    ///
    /// SSE events are delimited by double newlines (\n\n). Each event consists
    /// of lines prefixed with `event:`, `data:`, or comments starting with `:`.
    fn try_parse_event(&mut self) -> Option<Result<StreamEvent, Error>> {
        // Look for a complete event (terminated by \n\n)
        let buf_str = match std::str::from_utf8(&self.buffer) {
            Ok(s) => s.to_string(),
            Err(_) => return None, // Not valid UTF-8 yet; need more data.
        };

        // Find the next double-newline boundary
        let boundary = buf_str.find("\n\n")?;
        let event_text = &buf_str[..boundary];
        let consumed = boundary + 2; // +2 for the \n\n

        // Parse the SSE lines
        let mut event_type: Option<String> = None;
        let mut data_lines: Vec<String> = Vec::new();

        for line in event_text.lines() {
            if let Some(rest) = line.strip_prefix("event:") {
                event_type = Some(rest.trim().to_string());
            } else if let Some(rest) = line.strip_prefix("data:") {
                data_lines.push(rest.trim().to_string());
            } else if line.starts_with(':') {
                // Comment line — ignore (often used for keepalives).
                trace!("SSE comment: {}", line);
            }
            // Lines without a recognized prefix are ignored per the SSE spec.
        }

        // Remove consumed bytes from the buffer.
        self.buffer = self.buffer[consumed..].to_vec();

        // If we have no event type, this was a comment-only block or empty.
        let event_type = match event_type {
            Some(t) => t,
            None => {
                if !data_lines.is_empty() {
                    debug!("SSE data without event type, ignoring");
                }
                // We consumed bytes, so caller will re-enter.
                return None;
            }
        };

        let data = data_lines.join("\n");

        // Parse the event type + data into a StreamEvent.
        let result = Self::parse_typed_event(&event_type, &data);
        Some(result)
    }

    /// Parse a raw SSE event type and JSON data payload into a [`StreamEvent`].
    fn parse_typed_event(event_type: &str, data: &str) -> Result<StreamEvent, Error> {
        match event_type {
            "message_start" => {
                let payload: MessageStartPayload = serde_json::from_str(data)?;
                Ok(StreamEvent::MessageStart {
                    message: payload.message,
                })
            }
            "content_block_start" => {
                let payload: ContentBlockStartPayload = serde_json::from_str(data)?;
                Ok(StreamEvent::ContentBlockStart {
                    index: payload.index,
                    content_block: payload.content_block,
                })
            }
            "content_block_delta" => {
                let payload: ContentBlockDeltaPayload = serde_json::from_str(data)?;
                Ok(StreamEvent::ContentBlockDelta {
                    index: payload.index,
                    delta: payload.delta,
                })
            }
            "content_block_stop" => {
                let payload: ContentBlockStopPayload = serde_json::from_str(data)?;
                Ok(StreamEvent::ContentBlockStop {
                    index: payload.index,
                })
            }
            "message_delta" => {
                let payload: MessageDeltaPayload = serde_json::from_str(data)?;
                Ok(StreamEvent::MessageDelta {
                    delta: payload.delta,
                    usage: payload.usage,
                })
            }
            "message_stop" => Ok(StreamEvent::MessageStop),
            "ping" => Ok(StreamEvent::Ping),
            "error" => {
                let payload: ErrorPayload = serde_json::from_str(data)?;
                Ok(StreamEvent::Error {
                    error: payload.error,
                })
            }
            unknown => {
                debug!("Unknown SSE event type: {}", unknown);
                // Treat unknown events as pings to avoid breaking on new event types.
                Ok(StreamEvent::Ping)
            }
        }
    }
}

// ---------------------------------------------------------------------------
// SSE JSON payloads (internal deserialization helpers)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct MessageStartPayload {
    message: PartialMessage,
}

#[derive(Deserialize)]
struct ContentBlockStartPayload {
    index: u32,
    content_block: ContentBlock,
}

#[derive(Deserialize)]
struct ContentBlockDeltaPayload {
    index: u32,
    delta: Delta,
}

#[derive(Deserialize)]
struct ContentBlockStopPayload {
    index: u32,
}

#[derive(Deserialize)]
struct MessageDeltaPayload {
    delta: MessageDeltaData,
    usage: Usage,
}

#[derive(Deserialize)]
struct ErrorPayload {
    error: crate::error::ApiError,
}

// ---------------------------------------------------------------------------
// ContentBlockAccumulator
// ---------------------------------------------------------------------------

/// Accumulates stream events into complete content blocks and a final message.
///
/// Feed each [`StreamEvent`] into [`apply`](Self::apply) as it arrives. When the
/// stream ends, call [`into_message`](Self::into_message) to get the fully
/// assembled [`Message`].
///
/// # Example
///
/// ```rust,no_run
/// use claude_api::streaming::{ContentBlockAccumulator, StreamEvent};
///
/// let mut acc = ContentBlockAccumulator::new();
/// // ... for each event from the stream:
/// // acc.apply(&event);
/// // ... after stream ends:
/// // let message = acc.into_message();
/// ```
#[derive(Debug, Clone)]
pub struct ContentBlockAccumulator {
    /// The message ID from message_start.
    message_id: Option<String>,
    /// The model from message_start.
    model: Option<String>,
    /// The role (always Assistant for responses).
    role: Role,
    /// Content blocks being accumulated, indexed by their stream index.
    blocks: Vec<AccumulatingBlock>,
    /// The stop reason from message_delta.
    stop_reason: Option<StopReason>,
    /// Accumulated usage (merged from message_start + message_delta).
    usage: Usage,
}

/// An in-progress content block being assembled from deltas.
#[derive(Debug, Clone)]
enum AccumulatingBlock {
    Text {
        text: String,
        cache_control: Option<CacheControl>,
        citations: Vec<Value>,
    },
    ToolUse {
        id: String,
        name: String,
        input_json: String,
        cache_control: Option<CacheControl>,
    },
    Thinking {
        thinking: String,
        signature: String,
    },
    Image(ImageBlock),
    ServerToolUse {
        id: String,
        name: String,
        input: Value,
    },
    /// A block type we do not know how to accumulate.
    Unknown(ContentBlock),
}

impl ContentBlockAccumulator {
    /// Create a new, empty accumulator.
    pub fn new() -> Self {
        Self {
            message_id: None,
            model: None,
            role: Role::Assistant,
            blocks: Vec::new(),
            stop_reason: None,
            usage: Usage::default(),
        }
    }

    /// Apply a stream event to the accumulator.
    pub fn apply(&mut self, event: &StreamEvent) {
        match event {
            StreamEvent::MessageStart { message } => {
                self.message_id = Some(message.id.clone());
                self.model = Some(message.model.clone());
                self.role = message.role;
                self.usage = message.usage.clone();
            }
            StreamEvent::ContentBlockStart {
                index,
                content_block,
            } => {
                let idx = *index as usize;
                // Ensure we have enough slots.
                while self.blocks.len() <= idx {
                    self.blocks.push(AccumulatingBlock::Text {
                        text: String::new(),
                        cache_control: None,
                        citations: Vec::new(),
                    });
                }
                self.blocks[idx] = match content_block {
                    ContentBlock::Text(tb) => AccumulatingBlock::Text {
                        text: tb.text.clone(),
                        cache_control: tb.cache_control.clone(),
                        citations: tb.citations.clone(),
                    },
                    ContentBlock::ToolUse(tu) => AccumulatingBlock::ToolUse {
                        id: tu.id.clone(),
                        name: tu.name.clone(),
                        input_json: String::new(),
                        cache_control: tu.cache_control.clone(),
                    },
                    ContentBlock::Thinking(th) => AccumulatingBlock::Thinking {
                        thinking: th.thinking.clone(),
                        signature: th.signature.clone(),
                    },
                    ContentBlock::Image(img) => AccumulatingBlock::Image(img.clone()),
                    ContentBlock::ServerToolUse(stu) => AccumulatingBlock::ServerToolUse {
                        id: stu.id.clone(),
                        name: stu.name.clone(),
                        input: stu.input.clone(),
                    },
                    other => AccumulatingBlock::Unknown(other.clone()),
                };
            }
            StreamEvent::ContentBlockDelta { index, delta } => {
                let idx = *index as usize;
                if idx >= self.blocks.len() {
                    warn!(
                        "ContentBlockDelta for index {} but only {} blocks exist",
                        idx,
                        self.blocks.len()
                    );
                    return;
                }
                match (&mut self.blocks[idx], delta) {
                    (AccumulatingBlock::Text { text, .. }, Delta::TextDelta { text: t }) => {
                        text.push_str(t);
                    }
                    (
                        AccumulatingBlock::ToolUse { input_json, .. },
                        Delta::InputJsonDelta { partial_json },
                    ) => {
                        input_json.push_str(partial_json);
                    }
                    (
                        AccumulatingBlock::Thinking { thinking, .. },
                        Delta::ThinkingDelta { thinking: t },
                    ) => {
                        thinking.push_str(t);
                    }
                    (
                        AccumulatingBlock::Thinking { signature, .. },
                        Delta::SignatureDelta { signature: s },
                    ) => {
                        *signature = s.clone();
                    }
                    (AccumulatingBlock::Text { citations, .. }, Delta::CitationsDelta { data }) => {
                        // Accumulate citations from the delta into the text block.
                        if let Some(Value::Array(arr)) = data.get("citations") {
                            debug!("citations_delta: {} citations for block {}", arr.len(), idx);
                            citations.extend(arr.iter().cloned());
                        } else {
                            trace!("CitationsDelta received for block {} (no citations array)", idx);
                        }
                    }
                    (_, Delta::CitationsDelta { .. }) => {
                        // Citations on non-text blocks: log and ignore.
                        trace!("CitationsDelta received for non-text block at index {}", idx);
                    }
                    _ => {
                        trace!("Mismatched delta type for block at index {}", idx);
                    }
                }
            }
            StreamEvent::ContentBlockStop { .. } => {
                // Nothing to do — the block is finalized when we convert.
            }
            StreamEvent::MessageDelta { delta, usage } => {
                self.stop_reason = delta.stop_reason;
                // Merge the delta usage (output_tokens is cumulative in message_delta).
                self.usage.output_tokens = usage.output_tokens;
            }
            StreamEvent::MessageStop | StreamEvent::Ping | StreamEvent::Error { .. } => {
                // No accumulation needed.
            }
        }
    }

    /// Convert the accumulated state into a complete [`Message`].
    pub fn into_message(self) -> Message {
        let content = self
            .blocks
            .into_iter()
            .map(|block| match block {
                AccumulatingBlock::Text {
                    text,
                    cache_control,
                    citations,
                } => ContentBlock::Text(TextBlock {
                    text,
                    cache_control,
                    citations,
                }),
                AccumulatingBlock::ToolUse {
                    id,
                    name,
                    input_json,
                    cache_control,
                } => {
                    let input = serde_json::from_str(&input_json).unwrap_or(Value::Object(
                        serde_json::Map::new(),
                    ));
                    ContentBlock::ToolUse(ToolUseBlock {
                        id,
                        name,
                        input,
                        cache_control,
                    })
                }
                AccumulatingBlock::Thinking {
                    thinking,
                    signature,
                } => ContentBlock::Thinking(ThinkingBlock {
                    thinking,
                    signature,
                }),
                AccumulatingBlock::Image(img) => ContentBlock::Image(img),
                AccumulatingBlock::ServerToolUse { id, name, input } => {
                    ContentBlock::ServerToolUse(crate::types::ServerToolUseBlock { id, name, input })
                }
                AccumulatingBlock::Unknown(block) => block,
            })
            .collect();

        Message {
            role: self.role,
            content,
            model: self.model,
            stop_reason: self.stop_reason,
            id: self.message_id,
            usage: Some(self.usage),
        }
    }

    /// Returns the current stop reason, if one has been received.
    pub fn stop_reason(&self) -> Option<StopReason> {
        self.stop_reason
    }

    /// Returns a reference to the current accumulated usage.
    pub fn usage(&self) -> &Usage {
        &self.usage
    }

    /// Returns the number of content blocks accumulated so far.
    pub fn block_count(&self) -> usize {
        self.blocks.len()
    }

    /// If the block at `index` is a completed tool_use, return it as a [`ToolUseBlock`].
    ///
    /// This is intended for use during streaming: when a `ContentBlockStop` event
    /// arrives for a tool_use block, the caller can extract the finalized block
    /// without waiting for the entire message to finish.
    pub fn get_tool_use_block(&self, index: usize) -> Option<ToolUseBlock> {
        self.blocks.get(index).and_then(|block| match block {
            AccumulatingBlock::ToolUse {
                id,
                name,
                input_json,
                cache_control,
            } => {
                let input = serde_json::from_str(input_json)
                    .unwrap_or(Value::Object(serde_json::Map::new()));
                Some(ToolUseBlock {
                    id: id.clone(),
                    name: name.clone(),
                    input,
                    cache_control: cache_control.clone(),
                })
            }
            _ => None,
        })
    }

    /// Returns the accumulated text so far across all text blocks.
    pub fn text_so_far(&self) -> String {
        self.blocks
            .iter()
            .filter_map(|b| match b {
                AccumulatingBlock::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("")
    }
}

impl Default for ContentBlockAccumulator {
    fn default() -> Self {
        Self::new()
    }
}
