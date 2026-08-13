//! Unit tests for the claude-api crate.
//!
//! These tests cover types, request building, error handling, retry configuration,
//! usage tracking, and SSE event parsing — all without making real HTTP calls.

// ---------------------------------------------------------------------------
// types.rs tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod types_tests {
    use crate::types::{
        CacheControl, ContentBlock, Message, Role, StopReason, TextBlock, ThinkingBlock,
        ToolResultBlock, ToolResultContent, ToolUseBlock, Usage,
    };

    // --- Message constructors ---

    #[test]
    fn message_user_has_user_role() {
        let msg = Message::user("hello");
        assert_eq!(msg.role, Role::User);
    }

    #[test]
    fn message_user_has_correct_text() {
        let msg = Message::user("hello world");
        assert_eq!(msg.text(), "hello world");
    }

    #[test]
    fn message_user_has_one_text_block() {
        let msg = Message::user("hi");
        assert_eq!(msg.content.len(), 1);
        match &msg.content[0] {
            ContentBlock::Text(tb) => assert_eq!(tb.text, "hi"),
            other => panic!("Expected Text block, got {:?}", other),
        }
    }

    #[test]
    fn message_user_optional_fields_are_none() {
        let msg = Message::user("hi");
        assert!(msg.model.is_none());
        assert!(msg.stop_reason.is_none());
        assert!(msg.id.is_none());
        assert!(msg.usage.is_none());
    }

    #[test]
    fn message_assistant_has_assistant_role() {
        let msg = Message::assistant("response");
        assert_eq!(msg.role, Role::Assistant);
    }

    #[test]
    fn message_assistant_has_correct_text() {
        let msg = Message::assistant("the answer");
        assert_eq!(msg.text(), "the answer");
    }

    #[test]
    fn message_text_concatenates_multiple_blocks() {
        let mut msg = Message::user("first");
        msg.content.push(ContentBlock::Text(TextBlock {
            text: " second".to_string(),
            cache_control: None,
            citations: Vec::new(),
        }));
        assert_eq!(msg.text(), "first second");
    }

    #[test]
    fn message_text_skips_non_text_blocks() {
        let mut msg = Message::user("text");
        msg.content.push(ContentBlock::ToolUse(ToolUseBlock {
            id: "tu_1".to_string(),
            name: "bash".to_string(),
            input: serde_json::json!({"cmd": "ls"}),
            cache_control: None,
        }));
        // Only the text block should be included
        assert_eq!(msg.text(), "text");
    }

    // --- ContentBlock JSON round-trip ---

    #[test]
    fn content_block_text_serialization_roundtrip() {
        let block = ContentBlock::Text(TextBlock {
            text: "hello".to_string(),
            cache_control: None,
            citations: Vec::new(),
        });
        let json = serde_json::to_string(&block).unwrap();
        assert!(json.contains(r#""type":"text""#));
        let decoded: ContentBlock = serde_json::from_str(&json).unwrap();
        match decoded {
            ContentBlock::Text(tb) => assert_eq!(tb.text, "hello"),
            other => panic!("Expected Text, got {:?}", other),
        }
    }

    #[test]
    fn content_block_tool_use_serialization_roundtrip() {
        let block = ContentBlock::ToolUse(ToolUseBlock {
            id: "tu_abc123".to_string(),
            name: "bash".to_string(),
            input: serde_json::json!({"command": "ls -la"}),
            cache_control: None,
        });
        let json = serde_json::to_string(&block).unwrap();
        assert!(json.contains(r#""type":"tool_use""#));
        let decoded: ContentBlock = serde_json::from_str(&json).unwrap();
        match decoded {
            ContentBlock::ToolUse(tu) => {
                assert_eq!(tu.id, "tu_abc123");
                assert_eq!(tu.name, "bash");
            }
            other => panic!("Expected ToolUse, got {:?}", other),
        }
    }

    #[test]
    fn content_block_tool_result_serialization_roundtrip() {
        let block = ContentBlock::ToolResult(ToolResultBlock {
            tool_use_id: "tu_abc123".to_string(),
            content: ToolResultContent::Text("result text".to_string()),
            is_error: false,
            cache_control: None,
            result_was_truncated: false,
        });
        let json = serde_json::to_string(&block).unwrap();
        assert!(json.contains(r#""type":"tool_result""#));
        let decoded: ContentBlock = serde_json::from_str(&json).unwrap();
        match decoded {
            ContentBlock::ToolResult(tr) => {
                assert_eq!(tr.tool_use_id, "tu_abc123");
                assert!(!tr.is_error);
            }
            other => panic!("Expected ToolResult, got {:?}", other),
        }
    }

    #[test]
    fn content_block_thinking_serialization_roundtrip() {
        let block = ContentBlock::Thinking(ThinkingBlock {
            thinking: "let me think".to_string(),
            signature: "sig123".to_string(),
        });
        let json = serde_json::to_string(&block).unwrap();
        assert!(json.contains(r#""type":"thinking""#));
        let decoded: ContentBlock = serde_json::from_str(&json).unwrap();
        match decoded {
            ContentBlock::Thinking(th) => {
                assert_eq!(th.thinking, "let me think");
                assert_eq!(th.signature, "sig123");
            }
            other => panic!("Expected Thinking, got {:?}", other),
        }
    }

    // --- ToolResultContent variants ---

    #[test]
    fn tool_result_content_text_serializes_as_string() {
        let content = ToolResultContent::Text("plain text output".to_string());
        let json = serde_json::to_string(&content).unwrap();
        // Untagged enum with a String variant serializes as a JSON string
        assert_eq!(json, r#""plain text output""#);
    }

    #[test]
    fn tool_result_content_text_deserializes_from_string() {
        let json = r#""plain output""#;
        let content: ToolResultContent = serde_json::from_str(json).unwrap();
        match content {
            ToolResultContent::Text(s) => assert_eq!(s, "plain output"),
            other => panic!("Expected Text, got {:?}", other),
        }
    }

    #[test]
    fn tool_result_content_blocks_deserializes_from_array() {
        let json = r#"[{"type":"text","text":"block output"}]"#;
        let content: ToolResultContent = serde_json::from_str(json).unwrap();
        match content {
            ToolResultContent::Blocks(blocks) => {
                assert_eq!(blocks.len(), 1);
                match &blocks[0] {
                    ContentBlock::Text(tb) => assert_eq!(tb.text, "block output"),
                    other => panic!("Expected Text block, got {:?}", other),
                }
            }
            other => panic!("Expected Blocks, got {:?}", other),
        }
    }

    // --- StopReason serde ---

    #[test]
    fn stop_reason_end_turn_roundtrip() {
        let json = r#""end_turn""#;
        let r: StopReason = serde_json::from_str(json).unwrap();
        assert_eq!(r, StopReason::EndTurn);
        assert_eq!(serde_json::to_string(&r).unwrap(), json);
    }

    #[test]
    fn stop_reason_max_tokens_roundtrip() {
        let json = r#""max_tokens""#;
        let r: StopReason = serde_json::from_str(json).unwrap();
        assert_eq!(r, StopReason::MaxTokens);
    }

    #[test]
    fn stop_reason_tool_use_roundtrip() {
        let json = r#""tool_use""#;
        let r: StopReason = serde_json::from_str(json).unwrap();
        assert_eq!(r, StopReason::ToolUse);
    }

    #[test]
    fn stop_reason_stop_sequence_roundtrip() {
        let json = r#""stop_sequence""#;
        let r: StopReason = serde_json::from_str(json).unwrap();
        assert_eq!(r, StopReason::StopSequence);
    }

    // --- Usage fields ---

    #[test]
    fn usage_deserializes_all_fields() {
        let json = r#"{
            "input_tokens": 100,
            "output_tokens": 50,
            "cache_read_input_tokens": 20,
            "cache_creation_input_tokens": 30
        }"#;
        let u: Usage = serde_json::from_str(json).unwrap();
        assert_eq!(u.input_tokens, 100);
        assert_eq!(u.output_tokens, 50);
        assert_eq!(u.cache_read_input_tokens, Some(20));
        assert_eq!(u.cache_creation_input_tokens, Some(30));
    }

    #[test]
    fn usage_optional_cache_fields_absent_gives_none() {
        let json = r#"{"input_tokens": 10, "output_tokens": 5}"#;
        let u: Usage = serde_json::from_str(json).unwrap();
        assert_eq!(u.input_tokens, 10);
        assert_eq!(u.output_tokens, 5);
        assert!(u.cache_read_input_tokens.is_none());
        assert!(u.cache_creation_input_tokens.is_none());
    }

    // --- ToolResultBlock is_error default ---

    #[test]
    fn tool_result_block_is_error_defaults_to_false() {
        // JSON without is_error field
        let json = r#"{
            "type": "tool_result",
            "tool_use_id": "tu_1",
            "content": "output"
        }"#;
        let block: ContentBlock = serde_json::from_str(json).unwrap();
        match block {
            ContentBlock::ToolResult(tr) => {
                assert!(!tr.is_error, "is_error should default to false");
            }
            other => panic!("Expected ToolResult, got {:?}", other),
        }
    }

    #[test]
    fn tool_result_block_is_error_true_when_set() {
        let json = r#"{
            "type": "tool_result",
            "tool_use_id": "tu_1",
            "content": "error output",
            "is_error": true
        }"#;
        let block: ContentBlock = serde_json::from_str(json).unwrap();
        match block {
            ContentBlock::ToolResult(tr) => {
                assert!(tr.is_error);
            }
            other => panic!("Expected ToolResult, got {:?}", other),
        }
    }

    // --- CacheControl ---

    #[test]
    fn cache_control_ephemeral_constructor() {
        let cc = CacheControl::ephemeral();
        assert_eq!(cc.type_, "ephemeral");
        assert!(cc.ttl.is_none());
        assert!(cc.scope.is_none());
    }

    #[test]
    fn cache_control_serializes_type_field() {
        let cc = CacheControl::ephemeral();
        let json = serde_json::to_string(&cc).unwrap();
        assert!(json.contains(r#""type":"ephemeral""#));
    }

    // --- Role serde ---

    #[test]
    fn role_user_serializes_as_lowercase() {
        let r = Role::User;
        assert_eq!(serde_json::to_string(&r).unwrap(), r#""user""#);
    }

    #[test]
    fn role_assistant_serializes_as_lowercase() {
        let r = Role::Assistant;
        assert_eq!(serde_json::to_string(&r).unwrap(), r#""assistant""#);
    }
}

// ---------------------------------------------------------------------------
// request.rs tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod request_tests {
    use crate::request::{
        MessagesRequest, MessagesRequestBuilder, MessageParam, SystemBlock, SystemPrompt,
        ThinkingConfig, ToolDefinition,
    };
    use crate::types::{CacheControl, ContentBlock, TextBlock};

    fn make_user_param(text: &str) -> MessageParam {
        MessageParam {
            role: "user".to_string(),
            content: vec![ContentBlock::Text(TextBlock {
                text: text.to_string(),
                cache_control: None,
                citations: Vec::new(),
            })],
        }
    }

    #[test]
    fn system_prompt_text_serializes_as_string() {
        let prompt = SystemPrompt::Text("You are helpful.".to_string());
        let json = serde_json::to_string(&prompt).unwrap();
        // untagged — Text(String) serializes as a plain JSON string
        assert_eq!(json, r#""You are helpful.""#);
    }

    #[test]
    fn system_prompt_blocks_serializes_as_array() {
        let prompt = SystemPrompt::Blocks(vec![SystemBlock {
            type_: "text".to_string(),
            text: "System content".to_string(),
            cache_control: Some(CacheControl::ephemeral()),
        }]);
        let json = serde_json::to_string(&prompt).unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(v.is_array());
        assert_eq!(v[0]["type"], "text");
        assert_eq!(v[0]["text"], "System content");
        assert_eq!(v[0]["cache_control"]["type"], "ephemeral");
    }

    #[test]
    fn messages_request_without_tools_omits_tools_field() {
        let req = MessagesRequestBuilder::new("claude-opus-4-20250514", 1024)
            .message(make_user_param("hello"))
            .build();
        let json = serde_json::to_string(&req).unwrap();
        // tools is empty, should be omitted due to skip_serializing_if = "Vec::is_empty"
        assert!(!json.contains(r#""tools""#));
    }

    #[test]
    fn messages_request_with_tools_includes_tools_field() {
        let tool = ToolDefinition {
            name: "bash".to_string(),
            description: Some("Run a bash command".to_string()),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "command": {"type": "string"}
                }
            }),
            cache_control: None,
        };
        let req = MessagesRequestBuilder::new("claude-opus-4-20250514", 1024)
            .message(make_user_param("hello"))
            .tool(tool)
            .build();
        let json = serde_json::to_string(&req).unwrap();
        assert!(json.contains(r#""tools""#));
        assert!(json.contains(r#""bash""#));
    }

    #[test]
    fn messages_request_tool_definition_serializes_correctly() {
        let tool = ToolDefinition {
            name: "read_file".to_string(),
            description: Some("Read a file".to_string()),
            input_schema: serde_json::json!({"type": "object"}),
            cache_control: None,
        };
        let json = serde_json::to_string(&tool).unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["name"], "read_file");
        assert_eq!(v["description"], "Read a file");
    }

    #[test]
    fn messages_request_system_prompt_none_omits_system_field() {
        let req = MessagesRequestBuilder::new("claude-opus-4-20250514", 1024)
            .message(make_user_param("hello"))
            .build();
        let json = serde_json::to_string(&req).unwrap();
        assert!(!json.contains(r#""system""#));
    }

    #[test]
    fn messages_request_system_prompt_included_when_set() {
        let req = MessagesRequestBuilder::new("claude-opus-4-20250514", 1024)
            .message(make_user_param("hello"))
            .system(SystemPrompt::Text("Be helpful".to_string()))
            .build();
        let json = serde_json::to_string(&req).unwrap();
        assert!(json.contains(r#""system""#));
        assert!(json.contains("Be helpful"));
    }

    #[test]
    fn messages_request_temperature_omitted_when_not_set() {
        let req = MessagesRequestBuilder::new("claude-opus-4-20250514", 1024)
            .message(make_user_param("hello"))
            .build();
        let json = serde_json::to_string(&req).unwrap();
        assert!(!json.contains(r#""temperature""#));
    }

    #[test]
    fn messages_request_temperature_included_when_set() {
        let req = MessagesRequestBuilder::new("claude-opus-4-20250514", 1024)
            .message(make_user_param("hello"))
            .temperature(0.7)
            .build();
        let json = serde_json::to_string(&req).unwrap();
        assert!(json.contains(r#""temperature""#));
        assert!(json.contains("0.7"));
    }

    #[test]
    fn cache_control_on_tool_definition_serializes() {
        let tool = ToolDefinition {
            name: "bash".to_string(),
            description: None,
            input_schema: serde_json::json!({"type": "object"}),
            cache_control: Some(CacheControl::ephemeral()),
        };
        let json = serde_json::to_string(&tool).unwrap();
        assert!(json.contains(r#""cache_control""#));
        assert!(json.contains(r#""ephemeral""#));
    }

    #[test]
    fn thinking_config_enabled_sets_correct_type() {
        let config = ThinkingConfig::enabled(10_000);
        assert_eq!(config.type_, "enabled");
        assert_eq!(config.budget_tokens, 10_000);
        let json = serde_json::to_string(&config).unwrap();
        assert!(json.contains(r#""type":"enabled""#));
        assert!(json.contains("10000"));
    }

    #[test]
    fn builder_builds_correct_model_and_max_tokens() {
        let req = MessagesRequestBuilder::new("claude-sonnet-4-20250514", 2048)
            .message(make_user_param("hi"))
            .build();
        assert_eq!(req.model, "claude-sonnet-4-20250514");
        assert_eq!(req.max_tokens, 2048);
    }
}

// ---------------------------------------------------------------------------
// error.rs tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod error_tests {
    use crate::error::{ApiError, ApiErrorKind, ConnectionError, Error};
    use std::time::Duration;

    fn make_api_error(status: u16, type_: &str, message: &str) -> ApiError {
        ApiError {
            status,
            error_type: type_.to_string(),
            message: message.to_string(),
        }
    }

    // --- is_retryable ---

    #[test]
    fn api_error_529_is_retryable() {
        let e = make_api_error(529, "overloaded_error", "Overloaded");
        assert!(e.is_retryable());
    }

    #[test]
    fn api_error_429_is_retryable() {
        let e = make_api_error(429, "rate_limit_error", "Rate limited");
        assert!(e.is_retryable());
    }

    #[test]
    fn api_error_500_is_retryable() {
        let e = make_api_error(500, "api_error", "Internal error");
        assert!(e.is_retryable());
    }

    #[test]
    fn api_error_503_is_retryable() {
        let e = make_api_error(503, "api_error", "Service unavailable");
        assert!(e.is_retryable());
    }

    #[test]
    fn api_error_401_not_retryable() {
        let e = make_api_error(401, "authentication_error", "Unauthorized");
        assert!(!e.is_retryable());
    }

    #[test]
    fn api_error_400_not_retryable() {
        let e = make_api_error(400, "invalid_request_error", "Bad request");
        assert!(!e.is_retryable());
    }

    // --- is_auth_error ---

    #[test]
    fn api_error_401_is_auth_error() {
        let e = make_api_error(401, "authentication_error", "Invalid API key");
        assert!(e.is_auth_error());
    }

    #[test]
    fn api_error_429_not_auth_error() {
        let e = make_api_error(429, "rate_limit_error", "Rate limited");
        assert!(!e.is_auth_error());
    }

    #[test]
    fn api_error_500_not_auth_error() {
        let e = make_api_error(500, "api_error", "Server error");
        assert!(!e.is_auth_error());
    }

    // --- is_overloaded ---

    #[test]
    fn api_error_529_is_overloaded() {
        let e = make_api_error(529, "overloaded_error", "Overloaded");
        assert!(e.is_overloaded());
    }

    #[test]
    fn api_error_500_not_overloaded() {
        let e = make_api_error(500, "api_error", "Internal error");
        assert!(!e.is_overloaded());
    }

    // --- is_rate_limited ---

    #[test]
    fn api_error_429_is_rate_limited() {
        let e = make_api_error(429, "rate_limit_error", "Rate limited");
        assert!(e.is_rate_limited());
    }

    // --- is_context_overflow ---

    #[test]
    fn api_error_400_context_window_is_context_overflow() {
        let e = make_api_error(
            400,
            "invalid_request_error",
            "prompt is too long: context window exceeded",
        );
        assert!(e.is_context_overflow());
    }

    #[test]
    fn api_error_400_other_type_not_context_overflow() {
        let e = make_api_error(400, "other_error", "prompt is too long: context window exceeded");
        assert!(!e.is_context_overflow());
    }

    // --- Display ---

    #[test]
    fn api_error_display_is_human_readable() {
        let e = make_api_error(401, "authentication_error", "Invalid API key");
        let s = e.to_string();
        assert!(s.contains("401"), "Should contain status code");
        assert!(s.contains("authentication_error"), "Should contain error type");
        assert!(s.contains("Invalid API key"), "Should contain message");
    }

    // --- ApiErrorKind conversion ---

    #[test]
    fn api_error_kind_overloaded_from_529() {
        let e = make_api_error(529, "overloaded_error", "Overloaded");
        let kind = ApiErrorKind::from(&e);
        assert_eq!(kind, ApiErrorKind::Overloaded);
    }

    #[test]
    fn api_error_kind_rate_limited_from_429() {
        let e = make_api_error(429, "rate_limit_error", "Rate limited");
        let kind = ApiErrorKind::from(&e);
        assert_eq!(kind, ApiErrorKind::RateLimited);
    }

    #[test]
    fn api_error_kind_auth_from_401() {
        let e = make_api_error(401, "authentication_error", "Unauthorized");
        let kind = ApiErrorKind::from(&e);
        assert_eq!(kind, ApiErrorKind::AuthenticationFailed);
    }

    #[test]
    fn api_error_kind_server_error_from_503() {
        let e = make_api_error(503, "api_error", "Service unavailable");
        let kind = ApiErrorKind::from(&e);
        assert_eq!(kind, ApiErrorKind::ServerError);
    }

    #[test]
    fn api_error_kind_invalid_request_from_400() {
        let e = make_api_error(400, "invalid_request_error", "Bad param");
        let kind = ApiErrorKind::from(&e);
        // 400 with non-context-window message → InvalidRequest
        assert_eq!(kind, ApiErrorKind::InvalidRequest);
    }

    // --- ConnectionError ---

    #[test]
    fn connection_error_timeout_is_retryable() {
        let e = ConnectionError::Timeout(Duration::from_secs(60));
        assert!(e.is_retryable());
    }

    #[test]
    fn connection_error_stream_closed_is_retryable() {
        let e = ConnectionError::StreamClosed;
        assert!(e.is_retryable());
    }

    #[test]
    fn connection_error_network_is_retryable() {
        let e = ConnectionError::Network("ECONNRESET".to_string());
        assert!(e.is_retryable());
    }

    #[test]
    fn connection_error_ssl_not_retryable() {
        let e = ConnectionError::Ssl("certificate invalid".to_string());
        assert!(!e.is_retryable());
    }

    #[test]
    fn connection_error_dns_not_retryable() {
        let e = ConnectionError::DnsFailure("NXDOMAIN".to_string());
        assert!(!e.is_retryable());
    }

    // --- Top-level Error retryable ---

    #[test]
    fn error_api_429_is_retryable() {
        let api_err = make_api_error(429, "rate_limit_error", "Rate limited");
        let e = Error::Api(api_err);
        assert!(e.is_retryable());
    }

    #[test]
    fn error_api_401_not_retryable() {
        let api_err = make_api_error(401, "authentication_error", "Unauthorized");
        let e = Error::Api(api_err);
        assert!(!e.is_retryable());
    }

    #[test]
    fn error_stream_is_retryable() {
        let e = Error::Stream("stream broke".to_string());
        assert!(e.is_retryable());
    }

    #[test]
    fn error_aborted_not_retryable() {
        let e = Error::Aborted;
        assert!(!e.is_retryable());
    }

    #[test]
    fn error_connection_timeout_is_retryable() {
        let e = Error::Connection(ConnectionError::Timeout(Duration::from_secs(30)));
        assert!(e.is_retryable());
    }
}

// ---------------------------------------------------------------------------
// retry.rs tests (pure logic — no HTTP)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod retry_tests {
    use std::time::Duration;
    use crate::retry::{
        RetryConfig, backoff_multiplier_for_529_count, get_529_count, increment_529_count,
        reset_529_count,
    };

    #[test]
    fn retry_config_default_has_sensible_values() {
        let cfg = RetryConfig::default();
        assert_eq!(cfg.max_retries, 3);
        assert_eq!(cfg.initial_backoff, Duration::from_secs(1));
        assert_eq!(cfg.max_backoff, Duration::from_secs(30));
        assert_eq!(cfg.backoff_multiplier, 2.0);
        assert!(cfg.model_fallback.is_none());
        assert_eq!(cfg.fallback_after_failures, 2);
        assert!(cfg.non_streaming_fallback);
    }

    #[test]
    fn retry_config_backoff_grows_exponentially() {
        let cfg = RetryConfig {
            initial_backoff: Duration::from_millis(100),
            max_backoff: Duration::from_secs(60),
            backoff_multiplier: 2.0,
            max_retries: 5,
            model_fallback: None,
            fallback_after_failures: 3,
            non_streaming_fallback: false,
        };
        // Reset 529 count so multiplier is 1×
        reset_529_count();

        let backoff_0 = cfg.backoff_for(0);
        let backoff_1 = cfg.backoff_for(1);

        // attempt 0: base = 0.1 * 2^0 = 0.1s; attempt 1: base = 0.1 * 2^1 = 0.2s
        // With jitter the actual value will be slightly larger, but backoff_1 > backoff_0.
        assert!(
            backoff_1 > backoff_0,
            "backoff should grow: {:?} vs {:?}",
            backoff_0,
            backoff_1
        );
    }

    #[test]
    fn retry_config_backoff_respects_max() {
        let cfg = RetryConfig {
            initial_backoff: Duration::from_secs(10),
            max_backoff: Duration::from_secs(30),
            backoff_multiplier: 10.0,
            max_retries: 5,
            model_fallback: None,
            fallback_after_failures: 3,
            non_streaming_fallback: false,
        };
        reset_529_count();

        // At high attempt number, backoff should not exceed max_backoff * 4
        let backoff = cfg.backoff_for(10);
        assert!(
            backoff <= cfg.max_backoff * 4,
            "backoff {:?} should be <= {:?}",
            backoff,
            cfg.max_backoff * 4
        );
    }

    #[test]
    fn backoff_multiplier_for_529_count_low() {
        // 0 or 1 consecutive 529s → 1× multiplier
        assert_eq!(backoff_multiplier_for_529_count(0), 1.0);
        assert_eq!(backoff_multiplier_for_529_count(1), 1.0);
    }

    #[test]
    fn backoff_multiplier_for_529_count_medium() {
        // 2 or 3 → 2×
        assert_eq!(backoff_multiplier_for_529_count(2), 2.0);
        assert_eq!(backoff_multiplier_for_529_count(3), 2.0);
    }

    #[test]
    fn backoff_multiplier_for_529_count_high() {
        // 4+ → 4×
        assert_eq!(backoff_multiplier_for_529_count(4), 4.0);
        assert_eq!(backoff_multiplier_for_529_count(10), 4.0);
    }

    #[test]
    fn increment_and_reset_529_count() {
        // This test manipulates a global — run it carefully.
        // Save initial state and reset first.
        reset_529_count();
        let initial = get_529_count();
        assert_eq!(initial, 0, "count should be 0 after reset");

        increment_529_count();
        assert_eq!(get_529_count(), 1);

        increment_529_count();
        assert_eq!(get_529_count(), 2);

        reset_529_count();
        assert_eq!(get_529_count(), 0);
    }

    #[test]
    fn retry_config_zero_max_retries() {
        // max_retries: 0 means only the initial attempt (no retries)
        let cfg = RetryConfig {
            max_retries: 0,
            ..RetryConfig::default()
        };
        assert_eq!(cfg.max_retries, 0);
    }

    #[test]
    fn retry_config_with_model_fallback() {
        let cfg = RetryConfig {
            model_fallback: Some("claude-sonnet-4-20250514".to_string()),
            ..RetryConfig::default()
        };
        assert_eq!(
            cfg.model_fallback.as_deref(),
            Some("claude-sonnet-4-20250514")
        );
    }
}

// ---------------------------------------------------------------------------
// usage.rs tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod usage_tests {
    use crate::types::Usage;
    use crate::usage::{
        calculate_cost, merge_usage, model_pricing, ModelUsageStats, SessionUsageTracker,
        UsageAccumulator,
    };

    fn make_usage(input: u64, output: u64) -> Usage {
        Usage {
            input_tokens: input,
            output_tokens: output,
            ..Default::default()
        }
    }

    // --- model_pricing ---

    #[test]
    fn model_pricing_known_sonnet4() {
        let p = model_pricing("claude-sonnet-4-20250514").unwrap();
        assert_eq!(p.input_per_mtok, 3.0);
        assert_eq!(p.output_per_mtok, 15.0);
    }

    #[test]
    fn model_pricing_known_opus4() {
        let p = model_pricing("claude-opus-4-20250514").unwrap();
        assert_eq!(p.input_per_mtok, 15.0);
        assert_eq!(p.output_per_mtok, 75.0);
    }

    #[test]
    fn model_pricing_unknown_returns_none() {
        assert!(model_pricing("gpt-4").is_none());
        assert!(model_pricing("").is_none());
    }

    // --- calculate_cost ---

    #[test]
    fn calculate_cost_sonnet_basic() {
        let usage = make_usage(1_000_000, 1_000_000);
        let cost = calculate_cost(&usage, "claude-sonnet-4-20250514").unwrap();
        // 1M input * $3 + 1M output * $15 = $18
        assert!((cost - 18.0).abs() < 0.001, "cost={cost}");
    }

    #[test]
    fn calculate_cost_includes_cache_read() {
        let usage = Usage {
            input_tokens: 0,
            output_tokens: 0,
            cache_read_input_tokens: Some(1_000_000),
            ..Default::default()
        };
        let cost = calculate_cost(&usage, "claude-sonnet-4-20250514").unwrap();
        // 1M cache_read * $0.3 = $0.30
        assert!((cost - 0.3).abs() < 0.001, "cost={cost}");
    }

    #[test]
    fn calculate_cost_unknown_model_returns_none() {
        let usage = make_usage(100, 50);
        assert!(calculate_cost(&usage, "unknown-model").is_none());
    }

    // --- merge_usage ---

    #[test]
    fn merge_usage_takes_max_of_each_token_count() {
        let base = Usage {
            input_tokens: 100,
            output_tokens: 50,
            ..Default::default()
        };
        let delta = Usage {
            input_tokens: 80,
            output_tokens: 200,
            ..Default::default()
        };
        let merged = merge_usage(&base, &delta);
        assert_eq!(merged.input_tokens, 100); // max(100, 80)
        assert_eq!(merged.output_tokens, 200); // max(50, 200)
    }

    #[test]
    fn merge_usage_cache_fields_use_or_logic() {
        let base = Usage {
            input_tokens: 10,
            output_tokens: 5,
            cache_read_input_tokens: Some(50),
            cache_creation_input_tokens: None,
            ..Default::default()
        };
        let delta = Usage {
            input_tokens: 10,
            output_tokens: 5,
            cache_read_input_tokens: None,
            cache_creation_input_tokens: Some(30),
            ..Default::default()
        };
        let merged = merge_usage(&base, &delta);
        // base has Some(50), delta has None → result is Some(50)
        assert_eq!(merged.cache_read_input_tokens, Some(50));
        // base has None, delta has Some(30) → result is Some(30)
        assert_eq!(merged.cache_creation_input_tokens, Some(30));
    }

    // --- UsageAccumulator ---

    #[test]
    fn usage_accumulator_initial_sets_input_tokens() {
        let mut acc = UsageAccumulator::new();
        acc.set_initial(&Usage {
            input_tokens: 500,
            output_tokens: 0,
            ..Default::default()
        });
        assert_eq!(acc.usage().input_tokens, 500);
        assert_eq!(acc.usage().output_tokens, 0);
    }

    #[test]
    fn usage_accumulator_delta_updates_output_tokens() {
        let mut acc = UsageAccumulator::new();
        acc.set_initial(&make_usage(1000, 0));
        acc.update_from_delta(&make_usage(0, 250));
        assert_eq!(acc.usage().input_tokens, 1000);
        assert_eq!(acc.usage().output_tokens, 250);
    }

    #[test]
    fn usage_accumulator_into_usage_consumes() {
        let mut acc = UsageAccumulator::new();
        acc.set_initial(&make_usage(100, 0));
        acc.update_from_delta(&make_usage(0, 50));
        let usage = acc.into_usage();
        assert_eq!(usage.input_tokens, 100);
        assert_eq!(usage.output_tokens, 50);
    }

    #[test]
    fn usage_accumulator_cost_returns_none_for_unknown_model() {
        let acc = UsageAccumulator::new();
        assert!(acc.cost("unknown-model").is_none());
    }

    // --- ModelUsageStats ---

    #[test]
    fn model_usage_stats_total_tokens() {
        let mut stats = ModelUsageStats::default();
        stats.total_input_tokens = 100;
        stats.total_output_tokens = 50;
        assert_eq!(stats.total_tokens(), 150);
    }

    #[test]
    fn model_usage_stats_add_usage_accumulates() {
        let mut stats = ModelUsageStats::default();
        stats.add_usage(&make_usage(100, 50), "claude-sonnet-4-20250514");
        stats.add_usage(&make_usage(200, 100), "claude-sonnet-4-20250514");
        assert_eq!(stats.total_input_tokens, 300);
        assert_eq!(stats.total_output_tokens, 150);
        assert_eq!(stats.request_count, 2);
        assert!(stats.total_cost_usd > 0.0);
    }

    // --- SessionUsageTracker ---

    #[test]
    fn session_tracker_records_across_models() {
        let mut tracker = SessionUsageTracker::new();
        tracker.record("claude-opus-4-20250514", &make_usage(100, 50));
        tracker.record("claude-sonnet-4-20250514", &make_usage(200, 80));
        assert_eq!(tracker.total_input_tokens(), 300);
        assert_eq!(tracker.total_output_tokens(), 130);
        assert_eq!(tracker.total_requests(), 2);
    }

    #[test]
    fn session_tracker_total_cost_sums_all_models() {
        let mut tracker = SessionUsageTracker::new();
        tracker.record("claude-sonnet-4-20250514", &make_usage(1_000_000, 0));
        let cost = tracker.total_cost();
        assert!(cost > 0.0, "Cost should be positive: {}", cost);
    }
}

// ---------------------------------------------------------------------------
// streaming.rs tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod streaming_tests {
    use crate::streaming::{
        ContentBlockAccumulator, Delta, MessageDeltaData, PartialMessage, StreamEvent,
    };
    use crate::types::{ContentBlock, Role, StopReason, TextBlock, ThinkingBlock, ToolUseBlock, Usage};

    // Helper: create a MessageStart event
    fn msg_start(id: &str, model: &str) -> StreamEvent {
        StreamEvent::MessageStart {
            message: PartialMessage {
                id: id.to_string(),
                role: Role::Assistant,
                model: model.to_string(),
                content: Vec::new(),
                stop_reason: None,
                usage: Usage {
                    input_tokens: 100,
                    ..Default::default()
                },
            },
        }
    }

    // Helper: create a ContentBlockStart(Text) event
    fn block_start_text(index: u32, text: &str) -> StreamEvent {
        StreamEvent::ContentBlockStart {
            index,
            content_block: ContentBlock::Text(TextBlock {
                text: text.to_string(),
                cache_control: None,
                citations: Vec::new(),
            }),
        }
    }

    // Helper: create a TextDelta event
    fn text_delta(index: u32, text: &str) -> StreamEvent {
        StreamEvent::ContentBlockDelta {
            index,
            delta: Delta::TextDelta {
                text: text.to_string(),
            },
        }
    }

    // Helper: create a MessageDelta event
    fn msg_delta(stop_reason: StopReason, output_tokens: u64) -> StreamEvent {
        StreamEvent::MessageDelta {
            delta: MessageDeltaData {
                stop_reason: Some(stop_reason),
                stop_sequence: None,
            },
            usage: Usage {
                output_tokens,
                ..Default::default()
            },
        }
    }

    // --- ContentBlockAccumulator ---

    #[test]
    fn accumulator_sets_model_from_message_start() {
        let mut acc = ContentBlockAccumulator::new();
        acc.apply(&msg_start("msg_001", "claude-opus-4-20250514"));
        let msg = acc.into_message();
        assert_eq!(msg.model.as_deref(), Some("claude-opus-4-20250514"));
        assert_eq!(msg.id.as_deref(), Some("msg_001"));
    }

    #[test]
    fn accumulator_assembles_text_from_deltas() {
        let mut acc = ContentBlockAccumulator::new();
        acc.apply(&msg_start("msg_001", "model"));
        acc.apply(&block_start_text(0, ""));
        acc.apply(&text_delta(0, "Hello"));
        acc.apply(&text_delta(0, ", world!"));
        acc.apply(&StreamEvent::ContentBlockStop { index: 0 });
        acc.apply(&msg_delta(StopReason::EndTurn, 10));
        acc.apply(&StreamEvent::MessageStop);

        let msg = acc.into_message();
        assert_eq!(msg.text(), "Hello, world!");
    }

    #[test]
    fn accumulator_sets_stop_reason_from_message_delta() {
        let mut acc = ContentBlockAccumulator::new();
        acc.apply(&msg_start("m", "model"));
        acc.apply(&block_start_text(0, ""));
        acc.apply(&msg_delta(StopReason::MaxTokens, 50));

        let msg = acc.into_message();
        assert_eq!(msg.stop_reason, Some(StopReason::MaxTokens));
    }

    #[test]
    fn accumulator_sets_output_tokens_from_message_delta() {
        let mut acc = ContentBlockAccumulator::new();
        acc.apply(&msg_start("m", "model"));
        acc.apply(&msg_delta(StopReason::EndTurn, 42));

        let msg = acc.into_message();
        let usage = msg.usage.unwrap();
        assert_eq!(usage.output_tokens, 42);
    }

    #[test]
    fn accumulator_handles_multiple_blocks() {
        let mut acc = ContentBlockAccumulator::new();
        acc.apply(&msg_start("m", "model"));
        acc.apply(&block_start_text(0, ""));
        acc.apply(&text_delta(0, "block one"));
        acc.apply(&StreamEvent::ContentBlockStop { index: 0 });

        acc.apply(&StreamEvent::ContentBlockStart {
            index: 1,
            content_block: ContentBlock::ToolUse(ToolUseBlock {
                id: "tu_1".to_string(),
                name: "bash".to_string(),
                input: serde_json::json!({}),
                cache_control: None,
            }),
        });
        acc.apply(&StreamEvent::ContentBlockDelta {
            index: 1,
            delta: Delta::InputJsonDelta {
                partial_json: r#"{"cmd":"ls"}"#.to_string(),
            },
        });
        acc.apply(&StreamEvent::ContentBlockStop { index: 1 });
        acc.apply(&msg_delta(StopReason::ToolUse, 20));

        let msg = acc.into_message();
        assert_eq!(msg.content.len(), 2);
        // First block is text
        match &msg.content[0] {
            ContentBlock::Text(tb) => assert_eq!(tb.text, "block one"),
            other => panic!("Expected Text, got {:?}", other),
        }
        // Second block is tool_use
        match &msg.content[1] {
            ContentBlock::ToolUse(tu) => {
                assert_eq!(tu.name, "bash");
                assert_eq!(tu.input["cmd"], "ls");
            }
            other => panic!("Expected ToolUse, got {:?}", other),
        }
    }

    #[test]
    fn accumulator_thinking_block_assembles_correctly() {
        let mut acc = ContentBlockAccumulator::new();
        acc.apply(&msg_start("m", "model"));
        acc.apply(&StreamEvent::ContentBlockStart {
            index: 0,
            content_block: ContentBlock::Thinking(ThinkingBlock {
                thinking: "".to_string(),
                signature: "".to_string(),
            }),
        });
        acc.apply(&StreamEvent::ContentBlockDelta {
            index: 0,
            delta: Delta::ThinkingDelta {
                thinking: "Let me reason...".to_string(),
            },
        });
        acc.apply(&StreamEvent::ContentBlockDelta {
            index: 0,
            delta: Delta::SignatureDelta {
                signature: "sig_abc".to_string(),
            },
        });
        acc.apply(&StreamEvent::ContentBlockStop { index: 0 });
        acc.apply(&msg_delta(StopReason::EndTurn, 5));

        let msg = acc.into_message();
        match &msg.content[0] {
            ContentBlock::Thinking(th) => {
                assert_eq!(th.thinking, "Let me reason...");
                assert_eq!(th.signature, "sig_abc");
            }
            other => panic!("Expected Thinking, got {:?}", other),
        }
    }

    #[test]
    fn accumulator_ping_and_stop_no_panic() {
        let mut acc = ContentBlockAccumulator::new();
        acc.apply(&StreamEvent::Ping);
        acc.apply(&StreamEvent::MessageStop);
        // Should not panic; message will be empty
        let msg = acc.into_message();
        assert!(msg.content.is_empty());
    }

    #[test]
    fn accumulator_text_so_far_reflects_partial_state() {
        let mut acc = ContentBlockAccumulator::new();
        acc.apply(&msg_start("m", "model"));
        acc.apply(&block_start_text(0, ""));
        acc.apply(&text_delta(0, "partial"));
        assert_eq!(acc.text_so_far(), "partial");
        acc.apply(&text_delta(0, " more"));
        assert_eq!(acc.text_so_far(), "partial more");
    }

    #[test]
    fn accumulator_block_count_tracks_blocks() {
        let mut acc = ContentBlockAccumulator::new();
        acc.apply(&msg_start("m", "model"));
        assert_eq!(acc.block_count(), 0);
        acc.apply(&block_start_text(0, ""));
        assert_eq!(acc.block_count(), 1);
    }

    #[test]
    fn accumulator_get_tool_use_block_returns_parsed_input() {
        let mut acc = ContentBlockAccumulator::new();
        acc.apply(&msg_start("m", "model"));
        acc.apply(&StreamEvent::ContentBlockStart {
            index: 0,
            content_block: ContentBlock::ToolUse(ToolUseBlock {
                id: "tu_xyz".to_string(),
                name: "read_file".to_string(),
                input: serde_json::json!({}),
                cache_control: None,
            }),
        });
        acc.apply(&StreamEvent::ContentBlockDelta {
            index: 0,
            delta: Delta::InputJsonDelta {
                partial_json: r#"{"path":"/etc/hosts"}"#.to_string(),
            },
        });
        let tu = acc.get_tool_use_block(0).unwrap();
        assert_eq!(tu.id, "tu_xyz");
        assert_eq!(tu.name, "read_file");
        assert_eq!(tu.input["path"], "/etc/hosts");
    }

    // --- parse_typed_event via JSON deserialization (StreamEvent serde) ---

    #[test]
    fn stream_event_ping_deserializes() {
        let json = r#"{"type":"ping"}"#;
        let event: StreamEvent = serde_json::from_str(json).unwrap();
        matches!(event, StreamEvent::Ping);
    }

    #[test]
    fn stream_event_message_stop_deserializes() {
        let json = r#"{"type":"message_stop"}"#;
        let event: StreamEvent = serde_json::from_str(json).unwrap();
        matches!(event, StreamEvent::MessageStop);
    }

    #[test]
    fn stream_event_content_block_stop_deserializes() {
        let json = r#"{"type":"content_block_stop","index":2}"#;
        let event: StreamEvent = serde_json::from_str(json).unwrap();
        match event {
            StreamEvent::ContentBlockStop { index } => assert_eq!(index, 2),
            other => panic!("Unexpected: {:?}", other),
        }
    }

    #[test]
    fn delta_text_delta_deserializes() {
        let json = r#"{"type":"text_delta","text":"hello"}"#;
        let delta: Delta = serde_json::from_str(json).unwrap();
        match delta {
            Delta::TextDelta { text } => assert_eq!(text, "hello"),
            other => panic!("Unexpected: {:?}", other),
        }
    }

    #[test]
    fn delta_input_json_delta_deserializes() {
        let json = r#"{"type":"input_json_delta","partial_json":"{\"key\":"}"#;
        let delta: Delta = serde_json::from_str(json).unwrap();
        match delta {
            Delta::InputJsonDelta { partial_json } => assert!(partial_json.contains("key")),
            other => panic!("Unexpected: {:?}", other),
        }
    }

    #[test]
    fn stream_event_message_delta_deserializes() {
        let json = r#"{
            "type": "message_delta",
            "delta": {"stop_reason": "end_turn", "stop_sequence": null},
            "usage": {"output_tokens": 75}
        }"#;
        let event: StreamEvent = serde_json::from_str(json).unwrap();
        match event {
            StreamEvent::MessageDelta { delta, usage } => {
                assert_eq!(delta.stop_reason, Some(StopReason::EndTurn));
                assert_eq!(usage.output_tokens, 75);
            }
            other => panic!("Unexpected: {:?}", other),
        }
    }

    #[test]
    fn stream_event_content_block_delta_deserializes() {
        let json = r#"{
            "type": "content_block_delta",
            "index": 0,
            "delta": {"type": "text_delta", "text": "Hi!"}
        }"#;
        let event: StreamEvent = serde_json::from_str(json).unwrap();
        match event {
            StreamEvent::ContentBlockDelta { index, delta } => {
                assert_eq!(index, 0);
                match delta {
                    Delta::TextDelta { text } => assert_eq!(text, "Hi!"),
                    other => panic!("Unexpected delta: {:?}", other),
                }
            }
            other => panic!("Unexpected: {:?}", other),
        }
    }
}
