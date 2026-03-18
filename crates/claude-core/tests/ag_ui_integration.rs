//! Integration tests for the AG-UI server.
//!
//! Uses port 0 to let the OS assign a free port for each test,
//! so tests can run in parallel without port conflicts.
//! These tests use `new_stub` which doesn't require real auth credentials.

use claude_core::ag_ui::{AgUiConfig, AgUiServer};
use std::sync::Arc;

// ── Test helpers ──────────────────────────────────────────────────────────────

async fn start_test_server() -> (Arc<AgUiServer>, std::net::SocketAddr) {
    let config = AgUiConfig {
        host: "127.0.0.1".to_string(),
        port: 0,
        auth_token: None,
        max_sessions: 20,
        agent_name: "test-agent".to_string(),
        model: None,
        permission_mode: "auto".to_string(),
    };
    let server = Arc::new(AgUiServer::new_stub(config));
    let addr = server.start().await.expect("server should start");
    (server, addr)
}

async fn start_test_server_with_auth(token: &str) -> (Arc<AgUiServer>, std::net::SocketAddr) {
    let config = AgUiConfig {
        host: "127.0.0.1".to_string(),
        port: 0,
        auth_token: Some(token.to_string()),
        max_sessions: 20,
        agent_name: "test-agent".to_string(),
        model: None,
        permission_mode: "auto".to_string(),
    };
    let server = Arc::new(AgUiServer::new_stub(config));
    let addr = server.start().await.expect("server should start");
    (server, addr)
}

// ── Tests ──────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn test_info_returns_200() {
    let (_server, addr) = start_test_server().await;
    let client = reqwest::Client::new();
    let resp = client.get(format!("http://{}/ag-ui/info", addr)).send().await.unwrap();
    assert_eq!(resp.status(), 200);
    let body: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(body["name"], "test-agent");
    assert!(body["version"].is_string());
    assert!(body["sessionsCount"].is_number());
    assert_eq!(body["capabilities"]["streaming"], true);
    let multi = &body["capabilities"]["multiSession"];
    let multi_snake = &body["capabilities"]["multi_session"];
    assert!(multi == &serde_json::Value::Bool(true) || multi_snake == &serde_json::Value::Bool(true));
}

#[tokio::test]
async fn test_sessions_returns_empty_array() {
    let (_server, addr) = start_test_server().await;
    let client = reqwest::Client::new();
    let resp = client.get(format!("http://{}/ag-ui/sessions", addr)).send().await.unwrap();
    assert_eq!(resp.status(), 200);
    let body: serde_json::Value = resp.json().await.unwrap();
    assert!(body.is_array());
    assert_eq!(body.as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn test_auth_missing_token_returns_401() {
    let (_server, addr) = start_test_server_with_auth("secret-token").await;
    let client = reqwest::Client::new();
    let resp = client.get(format!("http://{}/ag-ui/sessions", addr)).send().await.unwrap();
    assert_eq!(resp.status(), 401);
}

#[tokio::test]
async fn test_auth_correct_token_returns_200() {
    let (_server, addr) = start_test_server_with_auth("my-token").await;
    let client = reqwest::Client::new();
    let resp = client.get(format!("http://{}/ag-ui/sessions", addr))
        .header("Authorization", "Bearer my-token").send().await.unwrap();
    assert_eq!(resp.status(), 200);
}

#[tokio::test]
async fn test_auth_wrong_token_returns_401() {
    let (_server, addr) = start_test_server_with_auth("correct-token").await;
    let client = reqwest::Client::new();
    let resp = client.get(format!("http://{}/ag-ui/sessions", addr))
        .header("Authorization", "Bearer wrong-token").send().await.unwrap();
    assert_eq!(resp.status(), 401);
}

#[tokio::test]
async fn test_info_is_public_no_auth_required() {
    let (_server, addr) = start_test_server_with_auth("secret-token").await;
    let client = reqwest::Client::new();
    let resp = client.get(format!("http://{}/ag-ui/info", addr)).send().await.unwrap();
    assert_eq!(resp.status(), 200);
    let body: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(body["name"], "test-agent");
}

#[tokio::test]
async fn test_run_invalid_json_returns_error() {
    let (_server, addr) = start_test_server().await;
    let client = reqwest::Client::new();
    let resp = client.post(format!("http://{}/ag-ui/run", addr))
        .header("Content-Type", "application/json")
        .body("not valid json {{{").send().await.unwrap();
    assert!(resp.status().is_client_error());
}

#[tokio::test]
async fn test_run_returns_event_stream_content_type() {
    let (_server, addr) = start_test_server().await;
    let client = reqwest::Client::new();
    let thread_id = uuid::Uuid::new_v4().to_string();
    let resp = client.post(format!("http://{}/ag-ui/run", addr))
        .json(&serde_json::json!({
            "threadId": thread_id,
            "messages": [{"id": "m1", "role": "user", "content": "Hello"}]
        })).send().await.unwrap();
    assert_eq!(resp.status(), 200);
    let ct = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("");
    assert!(ct.contains("text/event-stream"));
}

#[tokio::test]
async fn test_input_nonexistent_session_returns_404() {
    let (_server, addr) = start_test_server().await;
    let client = reqwest::Client::new();
    let resp = client.post(format!("http://{}/ag-ui/session/nonexistent/input", addr))
        .json(&serde_json::json!({"text": "hello"})).send().await.unwrap();
    assert_eq!(resp.status(), 404);
}

#[tokio::test]
async fn test_perm_nonexistent_session_returns_404() {
    let (_server, addr) = start_test_server().await;
    let client = reqwest::Client::new();
    let resp = client.post(format!("http://{}/ag-ui/session/nonexistent/perm", addr))
        .json(&serde_json::json!({"approved": true, "toolCallId": "t1"})).send().await.unwrap();
    assert_eq!(resp.status(), 404);
}

#[tokio::test]
async fn test_run_missing_auth_returns_401() {
    let (_server, addr) = start_test_server_with_auth("run-token").await;
    let client = reqwest::Client::new();
    let resp = client.post(format!("http://{}/ag-ui/run", addr))
        .json(&serde_json::json!({"threadId": "t1", "messages": []})).send().await.unwrap();
    assert_eq!(resp.status(), 401);
}

#[tokio::test]
async fn test_run_emits_run_started_event() {
    let (_server, addr) = start_test_server().await;
    let client = reqwest::Client::new();
    let thread_id = uuid::Uuid::new_v4().to_string();
    let resp = client.post(format!("http://{}/ag-ui/run", addr))
        .json(&serde_json::json!({
            "threadId": thread_id,
            "messages": [{"id": "m1", "role": "user", "content": "Test"}]
        })).send().await.unwrap();
    assert_eq!(resp.status(), 200);
    let body = resp.text().await.unwrap();
    assert!(body.contains("RUN_STARTED"), "expected RUN_STARTED in: {}", &body[..body.len().min(500)]);
}
