//! Integration tests for the claude-api crate.
//!
//! These tests require a running API server and are gated with `#[ignore]`.
//! Run with:
//! ```sh
//! CC_API_KEY=your-api-key-1 CC_BASE_URL=http://localhost:8317 cargo test -p claude-api --test integration -- --ignored
//! ```

use claude_api::client::{AnthropicClient, ClientConfig};
use claude_api::error::Error;
use claude_api::request::{MessagesRequestBuilder, MessageParam};
use claude_api::types::{ContentBlock, TextBlock};
use futures::StreamExt;

/// Helper: build a client from env vars.
fn make_client() -> AnthropicClient {
    let api_key =
        std::env::var("CC_API_KEY").unwrap_or_else(|_| "your-api-key-1".to_string());
    let base_url = std::env::var("CC_BASE_URL")
        .unwrap_or_else(|_| "http://localhost:8317".to_string());
    AnthropicClient::new(ClientConfig {
        api_key,
        base_url,
        api_version: "2023-06-01".to_string(),
        betas: Vec::new(),
        ..ClientConfig::default()
    })
}

/// Helper: build a simple "say hello" request.
fn hello_request() -> claude_api::request::MessagesRequest {
    MessagesRequestBuilder::new("claude-sonnet-4-20250514", 256)
        .message(MessageParam {
            role: "user".to_string(),
            content: vec![ContentBlock::Text(TextBlock {
                text: "Say hello in one sentence.".to_string(),
                cache_control: None,
                citations: Vec::new(),
            })],
        })
        .build()
}

#[tokio::test]
#[ignore]
async fn test_non_streaming_message() {
    let client = make_client();
    let request = hello_request();

    let message = client.messages(&request).await.expect("API call failed");

    // Should be an assistant message with text content.
    assert_eq!(message.role, claude_api::types::Role::Assistant);
    let text = message.text();
    assert!(!text.is_empty(), "response text should not be empty");
}

#[tokio::test]
#[ignore]
async fn test_streaming_message() {
    let client = make_client();
    let request = hello_request();

    let mut stream = client
        .messages_stream(&request)
        .await
        .expect("stream init failed");

    let mut events = Vec::new();
    while let Some(event_result) = stream.next().await {
        let event = event_result.expect("stream event error");
        events.push(event);
    }

    // We should have received at least a message_start and message_stop.
    assert!(
        events.len() >= 2,
        "expected at least 2 stream events, got {}",
        events.len()
    );

    // Collect text from content_block_delta events.
    let mut acc = claude_api::streaming::ContentBlockAccumulator::new();
    for event in &events {
        acc.apply(event);
    }
    let message = acc.into_message();
    let text = message.text();
    assert!(!text.is_empty(), "accumulated text should not be empty");
}

#[tokio::test]
#[ignore]
async fn test_usage_tracking() {
    let client = make_client();
    let request = hello_request();

    let message = client.messages(&request).await.expect("API call failed");

    let usage = message.usage.expect("usage should be present");
    assert!(
        usage.input_tokens > 0,
        "input_tokens should be non-zero, got {}",
        usage.input_tokens
    );
    assert!(
        usage.output_tokens > 0,
        "output_tokens should be non-zero, got {}",
        usage.output_tokens
    );
}

#[tokio::test]
#[ignore]
async fn test_invalid_api_key() {
    let client = AnthropicClient::new(ClientConfig {
        api_key: "invalid-key-that-should-not-work".to_string(),
        base_url: std::env::var("CC_BASE_URL")
            .unwrap_or_else(|_| "http://localhost:8317".to_string()),
        api_version: "2023-06-01".to_string(),
        betas: Vec::new(),
        ..ClientConfig::default()
    });
    let request = hello_request();

    let result = client.messages(&request).await;
    assert!(result.is_err(), "should fail with invalid API key");

    match result.unwrap_err() {
        Error::Api(api_err) => {
            assert!(
                api_err.is_auth_error(),
                "expected auth error (401), got status {}",
                api_err.status
            );
        }
        other => panic!("expected Error::Api, got: {other:?}"),
    }
}
