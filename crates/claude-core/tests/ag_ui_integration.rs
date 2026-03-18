//! Integration tests for the AG-UI server.
//!
//! Uses port 0 to let the OS assign a free port for each test,
//! so tests can run in parallel without port conflicts.

use claude_core::ag_ui::{AgUiConfig, AgUiServer};
use std::sync::Arc;

// ── Test helpers ──────────────────────────────────────────────────────────────

async fn start_test_server() -> (Arc<AgUiServer>, std::net::SocketAddr) {
    let config = AgUiConfig {
        host: "127.0.0.1".to_string(),
        port: 0, // OS assigns a free port
        auth_token: None,
        max_sessions: 20,
        agent_name: "test-agent".to_string(),
        model: None,
    };
    let server = Arc::new(AgUiServer::new(config));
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
    };
    let server = Arc::new(AgUiServer::new(config));
    let addr = server.start().await.expect("server should start");
    (server, addr)
}

// ── Tests ──────────────────────────────────────────────────────────────────────

/// Test 1: GET /ag-ui/info returns 200 with correct fields.
#[tokio::test]
async fn test_info_returns_200() {
    let (_server, addr) = start_test_server().await;
    let client = reqwest::Client::new();
    let resp = client
        .get(format!("http://{}/ag-ui/info", addr))
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(resp.status(), 200);
    let body: serde_json::Value = resp.json().await.expect("response should parse as JSON");
    assert_eq!(body["name"], "test-agent");
    assert!(body["version"].is_string());
    assert!(body["sessionsCount"].is_number());
    assert_eq!(body["capabilities"]["streaming"], true);
    // The Capabilities struct uses snake_case keys (no camelCase rename on the nested struct).
    let multi = &body["capabilities"]["multiSession"];
    let multi_snake = &body["capabilities"]["multi_session"];
    assert!(
        multi == &serde_json::Value::Bool(true) || multi_snake == &serde_json::Value::Bool(true),
        "expected multi_session or multiSession to be true, got capabilities: {}",
        body["capabilities"]
    );
}

/// Test 2: GET /ag-ui/sessions returns empty array initially.
#[tokio::test]
async fn test_sessions_returns_empty_array() {
    let (_server, addr) = start_test_server().await;
    let client = reqwest::Client::new();
    let resp = client
        .get(format!("http://{}/ag-ui/sessions", addr))
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(resp.status(), 200);
    let body: serde_json::Value = resp.json().await.expect("response should parse as JSON");
    assert!(body.is_array(), "expected array, got: {}", body);
    assert_eq!(body.as_array().unwrap().len(), 0);
}

/// Test 3: Auth: missing token → 401.
#[tokio::test]
async fn test_auth_missing_token_returns_401() {
    let (_server, addr) = start_test_server_with_auth("secret-token").await;
    let client = reqwest::Client::new();
    // No Authorization header.
    let resp = client
        .get(format!("http://{}/ag-ui/sessions", addr))
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(resp.status(), 401);
}

/// Test 4: Auth: correct token → 200.
#[tokio::test]
async fn test_auth_correct_token_returns_200() {
    let (_server, addr) = start_test_server_with_auth("my-token").await;
    let client = reqwest::Client::new();
    let resp = client
        .get(format!("http://{}/ag-ui/sessions", addr))
        .header("Authorization", "Bearer my-token")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(resp.status(), 200);
}

/// Test 5: Auth: wrong token → 401.
#[tokio::test]
async fn test_auth_wrong_token_returns_401() {
    let (_server, addr) = start_test_server_with_auth("correct-token").await;
    let client = reqwest::Client::new();
    let resp = client
        .get(format!("http://{}/ag-ui/sessions", addr))
        .header("Authorization", "Bearer wrong-token")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(resp.status(), 401);
}

/// Test 6: GET /ag-ui/info is public (no auth needed even when token configured).
#[tokio::test]
async fn test_info_is_public_no_auth_required() {
    let (_server, addr) = start_test_server_with_auth("secret-token").await;
    let client = reqwest::Client::new();
    // No Authorization header — info should still succeed.
    let resp = client
        .get(format!("http://{}/ag-ui/info", addr))
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(resp.status(), 200);
    let body: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(body["name"], "test-agent");
}

/// Test 7: POST /ag-ui/run with invalid JSON → 422 or error status.
#[tokio::test]
async fn test_run_invalid_json_returns_error() {
    let (_server, addr) = start_test_server().await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("http://{}/ag-ui/run", addr))
        .header("Content-Type", "application/json")
        .body("not valid json {{{")
        .send()
        .await
        .expect("request should succeed");

    // Should return an error status (422 Unprocessable Entity).
    assert!(
        resp.status().is_client_error(),
        "expected client error status, got: {}",
        resp.status()
    );
}

/// Test 8: POST /ag-ui/run returns text/event-stream content type.
#[tokio::test]
async fn test_run_returns_event_stream_content_type() {
    let (_server, addr) = start_test_server().await;
    let client = reqwest::Client::new();
    let thread_id = uuid::Uuid::new_v4().to_string();

    let resp = client
        .post(format!("http://{}/ag-ui/run", addr))
        .json(&serde_json::json!({
            "threadId": thread_id,
            "messages": [
                {
                    "id": uuid::Uuid::new_v4().to_string(),
                    "role": "user",
                    "content": "Hello, agent!"
                }
            ]
        }))
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(resp.status(), 200);
    let content_type = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(
        content_type.contains("text/event-stream"),
        "expected text/event-stream, got: {}",
        content_type
    );
}

/// Test 9: POST /ag-ui/session/nonexistent/input → 404.
#[tokio::test]
async fn test_input_nonexistent_session_returns_404() {
    let (_server, addr) = start_test_server().await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("http://{}/ag-ui/session/nonexistent-id/input", addr))
        .json(&serde_json::json!({"text": "hello"}))
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(resp.status(), 404);
}

/// Test 10: POST /ag-ui/session/nonexistent/perm → 404.
#[tokio::test]
async fn test_perm_nonexistent_session_returns_404() {
    let (_server, addr) = start_test_server().await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("http://{}/ag-ui/session/nonexistent-id/perm", addr))
        .json(&serde_json::json!({"approved": true, "toolCallId": "tool-123"}))
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(resp.status(), 404);
}

/// Bonus test 11: POST /ag-ui/run with auth missing → 401.
#[tokio::test]
async fn test_run_missing_auth_returns_401() {
    let (_server, addr) = start_test_server_with_auth("run-token").await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("http://{}/ag-ui/run", addr))
        .json(&serde_json::json!({
            "threadId": "thread-1",
            "messages": []
        }))
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(resp.status(), 401);
}

/// Bonus test 12: POST /ag-ui/run with auth → returns SSE stream with RunStarted event.
#[tokio::test]
async fn test_run_emits_run_started_event() {
    let (_server, addr) = start_test_server().await;
    let client = reqwest::Client::new();
    let thread_id = uuid::Uuid::new_v4().to_string();

    let resp = client
        .post(format!("http://{}/ag-ui/run", addr))
        .json(&serde_json::json!({
            "threadId": thread_id,
            "messages": [
                {
                    "id": "msg-1",
                    "role": "user",
                    "content": "Test message"
                }
            ]
        }))
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(resp.status(), 200);
    // Read the SSE body — it should contain RunStarted event data.
    let body = resp.text().await.expect("body should be readable");
    assert!(
        body.contains("RUN_STARTED"),
        "expected RUN_STARTED in SSE body, got: {}",
        &body[..body.len().min(500)]
    );
}

/// Bonus test 13: SSE stream contains RunFinished event.
#[tokio::test]
async fn test_run_emits_run_finished_event() {
    let (_server, addr) = start_test_server().await;
    let client = reqwest::Client::new();
    let thread_id = uuid::Uuid::new_v4().to_string();

    let resp = client
        .post(format!("http://{}/ag-ui/run", addr))
        .json(&serde_json::json!({
            "threadId": thread_id,
            "messages": [
                {
                    "id": "msg-1",
                    "role": "user",
                    "content": "Hello"
                }
            ]
        }))
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(resp.status(), 200);
    let body = resp.text().await.expect("body should be readable");
    assert!(
        body.contains("RUN_FINISHED"),
        "expected RUN_FINISHED in SSE body, got: {}",
        &body[..body.len().min(1000)]
    );
}

/// Bonus test 14: Sessions list shows active session after a run.
#[tokio::test]
async fn test_sessions_list_shows_session_after_run() {
    let (_server, addr) = start_test_server().await;
    let client = reqwest::Client::new();
    let thread_id = uuid::Uuid::new_v4().to_string();

    // Start a run (it completes synchronously by the time we read it fully).
    let _run_resp = client
        .post(format!("http://{}/ag-ui/run", addr))
        .json(&serde_json::json!({
            "threadId": thread_id,
            "messages": [
                {
                    "id": "msg-1",
                    "role": "user",
                    "content": "Hello"
                }
            ]
        }))
        .send()
        .await
        .expect("run request should succeed");

    // Consume the full response to ensure the background task has time to register the session.
    let _ = _run_resp.text().await;

    // Allow a moment for the session to be registered.
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    // Sessions list should now contain our thread_id.
    let resp = client
        .get(format!("http://{}/ag-ui/sessions", addr))
        .send()
        .await
        .expect("sessions request should succeed");

    assert_eq!(resp.status(), 200);
    let body: serde_json::Value = resp.json().await.unwrap();
    let sessions = body.as_array().unwrap();
    let found = sessions
        .iter()
        .any(|s| s["threadId"].as_str() == Some(&thread_id));
    assert!(found, "session not found in list: {:?}", sessions);
}
