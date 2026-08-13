//! Integration tests for the relay server.
//!
//! Each test starts its own `RelayServer` on port 0 (OS-assigned) so tests
//! can run in parallel without port conflicts.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use claude_core::events::AgentEvent;
use claude_core::relay::{PermissionResponse, RelayServer};
use claude_core::relay_config::RelayConfig;
use futures::StreamExt;
use reqwest::Client;
use tokio::sync::mpsc;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

async fn start_test_server(config: RelayConfig) -> (Arc<RelayServer>, SocketAddr) {
    let server = Arc::new(RelayServer::new(config));
    let addr = server.start().await.expect("test server failed to start");
    (server, addr)
}

fn test_config() -> RelayConfig {
    RelayConfig {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        ..RelayConfig::default()
    }
}

fn authed_config(token: &str) -> RelayConfig {
    RelayConfig {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        auth_token: Some(token.to_string()),
        ..RelayConfig::default()
    }
}

// ---------------------------------------------------------------------------
// Test 1: health endpoint
// ---------------------------------------------------------------------------

#[tokio::test]
async fn test_health_endpoint() {
    let (_server, addr) = start_test_server(test_config()).await;
    let client = Client::new();

    let resp = client
        .get(format!("http://{addr}/health"))
        .send()
        .await
        .expect("GET /health failed");

    assert_eq!(resp.status(), 200);
    let body = resp.text().await.expect("body");
    assert!(body.contains("ok"), "expected 'ok' in body, got: {body}");
}

// ---------------------------------------------------------------------------
// Test 2: ready endpoint
// ---------------------------------------------------------------------------

#[tokio::test]
async fn test_ready_endpoint() {
    let (_server, addr) = start_test_server(test_config()).await;
    let client = Client::new();

    let resp = client
        .get(format!("http://{addr}/ready"))
        .send()
        .await
        .expect("GET /ready failed");

    assert_eq!(resp.status(), 200);
    let body = resp.text().await.expect("body");
    assert!(body.contains("ready"), "expected 'ready' in body, got: {body}");
}

// ---------------------------------------------------------------------------
// Test 3: list sessions — empty
// ---------------------------------------------------------------------------

#[tokio::test]
async fn test_list_sessions_empty() {
    let (_server, addr) = start_test_server(test_config()).await;
    let client = Client::new();

    let resp = client
        .get(format!("http://{addr}/v1/sessions"))
        .send()
        .await
        .expect("GET /v1/sessions failed");

    assert_eq!(resp.status(), 200);
    let body: serde_json::Value = resp.json().await.expect("JSON body");
    // Should be an empty array
    assert!(body.is_array(), "expected JSON array, got: {body}");
    assert_eq!(body.as_array().unwrap().len(), 0);
}

// ---------------------------------------------------------------------------
// Test 4: register session + list sessions
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn test_register_session_appears_in_list() {
    let (server, addr) = start_test_server(test_config()).await;
    let client = Client::new();

    let (input_tx, _input_rx) = mpsc::unbounded_channel::<String>();
    let (perm_tx, _perm_rx) = mpsc::unbounded_channel::<(String, PermissionResponse)>();

    server
        .register_session(
            "test-session-4".to_string(),
            Some("Test Session 4".to_string()),
            "/tmp".to_string(),
            input_tx,
            perm_tx,
        )
        .await;

    let resp = client
        .get(format!("http://{addr}/v1/sessions"))
        .send()
        .await
        .expect("GET /v1/sessions failed");

    assert_eq!(resp.status(), 200);
    let body: serde_json::Value = resp.json().await.expect("JSON body");
    let sessions = body.as_array().expect("array");
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0]["session_id"], "test-session-4");
    assert_eq!(sessions[0]["name"], "Test Session 4");
}

// ---------------------------------------------------------------------------
// Test 5: push event → event_count > 0
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn test_push_event_increments_count() {
    let (server, addr) = start_test_server(test_config()).await;
    let client = Client::new();

    let (input_tx, _) = mpsc::unbounded_channel::<String>();
    let (perm_tx, _) = mpsc::unbounded_channel::<(String, PermissionResponse)>();

    server
        .register_session(
            "test-session-5".to_string(),
            None,
            "/tmp".to_string(),
            input_tx,
            perm_tx,
        )
        .await;

    server.push_event(
        "test-session-5",
        AgentEvent::StreamingText {
            text: "hello".to_string(),
        },
    );

    // Give the relay a moment to process the spawned push task.
    tokio::time::sleep(Duration::from_millis(50)).await;

    let resp = client
        .get(format!("http://{addr}/v1/sessions"))
        .send()
        .await
        .expect("GET /v1/sessions failed");

    let body: serde_json::Value = resp.json().await.expect("JSON body");
    let sessions = body.as_array().expect("array");
    assert_eq!(sessions.len(), 1);
    let event_count = sessions[0]["event_count"].as_u64().expect("event_count");
    assert!(event_count > 0, "expected event_count > 0, got {event_count}");
}

// ---------------------------------------------------------------------------
// Test 6: POST /v1/session/:id/input — forwards to input_tx
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn test_input_forwarded_to_channel() {
    let (server, addr) = start_test_server(test_config()).await;
    let client = Client::new();

    let (input_tx, mut input_rx) = mpsc::unbounded_channel::<String>();
    let (perm_tx, _) = mpsc::unbounded_channel::<(String, PermissionResponse)>();

    server
        .register_session(
            "test-session-6".to_string(),
            None,
            "/tmp".to_string(),
            input_tx,
            perm_tx,
        )
        .await;

    let resp = client
        .post(format!("http://{addr}/v1/session/test-session-6/input"))
        .json(&serde_json::json!({ "text": "hello world" }))
        .send()
        .await
        .expect("POST /input failed");

    assert_eq!(resp.status(), 200);

    let received = tokio::time::timeout(Duration::from_secs(2), input_rx.recv())
        .await
        .expect("timeout waiting for input")
        .expect("channel closed");

    assert_eq!(received, "hello world");
}

// ---------------------------------------------------------------------------
// Test 7: POST /v1/session/:id/perm — forwards to perm_tx
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn test_perm_forwarded_to_channel() {
    let (server, addr) = start_test_server(test_config()).await;
    let client = Client::new();

    let (input_tx, _) = mpsc::unbounded_channel::<String>();
    let (perm_tx, mut perm_rx) = mpsc::unbounded_channel::<(String, PermissionResponse)>();

    server
        .register_session(
            "test-session-7".to_string(),
            None,
            "/tmp".to_string(),
            input_tx,
            perm_tx,
        )
        .await;

    let resp = client
        .post(format!("http://{addr}/v1/session/test-session-7/perm"))
        .json(&serde_json::json!({ "tool_id": "t1", "response": "allow_once" }))
        .send()
        .await
        .expect("POST /perm failed");

    assert_eq!(resp.status(), 200);

    let (tool_id, perm_resp) = tokio::time::timeout(Duration::from_secs(2), perm_rx.recv())
        .await
        .expect("timeout waiting for perm")
        .expect("channel closed");

    assert_eq!(tool_id, "t1");
    assert_eq!(perm_resp, PermissionResponse::AllowOnce);
}

// ---------------------------------------------------------------------------
// Test 8: auth token — 401 when missing, 200 for /health
// ---------------------------------------------------------------------------

#[tokio::test]
async fn test_auth_401_when_missing() {
    let (_server, addr) = start_test_server(authed_config("secret")).await;
    let client = Client::new();

    // Protected route without auth → 401
    let resp = client
        .get(format!("http://{addr}/v1/sessions"))
        .send()
        .await
        .expect("GET /v1/sessions failed");
    assert_eq!(resp.status(), 401);

    // Health is exempt from auth → 200
    let resp = client
        .get(format!("http://{addr}/health"))
        .send()
        .await
        .expect("GET /health failed");
    assert_eq!(resp.status(), 200);
}

// ---------------------------------------------------------------------------
// Test 9: auth token — 200 with correct Bearer
// ---------------------------------------------------------------------------

#[tokio::test]
async fn test_auth_200_with_correct_bearer() {
    let (_server, addr) = start_test_server(authed_config("secret")).await;
    let client = Client::new();

    let resp = client
        .get(format!("http://{addr}/v1/sessions"))
        .header("Authorization", "Bearer secret")
        .send()
        .await
        .expect("GET /v1/sessions failed");

    assert_eq!(resp.status(), 200);
}

// ---------------------------------------------------------------------------
// Test 10: standalone register + push events
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn test_standalone_register_and_push_events() {
    let (_server, addr) = start_test_server(test_config()).await;
    let client = Client::new();

    // Register via HTTP
    let resp = client
        .post(format!("http://{addr}/v1/register"))
        .json(&serde_json::json!({
            "session_id": "test-standalone-10",
            "name": "test",
            "cwd": "/tmp"
        }))
        .send()
        .await
        .expect("POST /v1/register failed");

    assert_eq!(resp.status(), 200);
    let body: serde_json::Value = resp.json().await.expect("JSON");
    let host_token = body["host_token"].as_str().expect("host_token field").to_string();
    assert!(!host_token.is_empty());

    // Push events via JSONL
    let event_line = serde_json::to_string(&AgentEvent::StreamingText {
        text: "standalone-hello".to_string(),
    })
    .unwrap();

    let resp = client
        .post(format!("http://{addr}/v1/session/test-standalone-10/events"))
        .header("Authorization", format!("Bearer {host_token}"))
        .header("Content-Type", "text/plain")
        .body(event_line)
        .send()
        .await
        .expect("POST /events failed");

    assert_eq!(resp.status(), 200);
    let body: serde_json::Value = resp.json().await.expect("JSON");
    assert_eq!(body["ok"], true);
    assert_eq!(body["count"], 1);

    // Verify event_count in session list
    let resp = client
        .get(format!("http://{addr}/v1/sessions"))
        .send()
        .await
        .expect("GET /v1/sessions failed");
    let sessions: serde_json::Value = resp.json().await.expect("JSON");
    let sessions = sessions.as_array().expect("array");
    let session = sessions
        .iter()
        .find(|s| s["session_id"] == "test-standalone-10")
        .expect("session not found");
    assert_eq!(session["event_count"], 1);
}

// ---------------------------------------------------------------------------
// Test 11: join token create + list + revoke
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn test_join_token_lifecycle() {
    let (server, addr) = start_test_server(test_config()).await;
    let client = Client::new();

    let (input_tx, _) = mpsc::unbounded_channel::<String>();
    let (perm_tx, _) = mpsc::unbounded_channel::<(String, PermissionResponse)>();

    server
        .register_session(
            "test-session-11".to_string(),
            None,
            "/tmp".to_string(),
            input_tx,
            perm_tx,
        )
        .await;

    // Create token
    let resp = client
        .post(format!("http://{addr}/v1/session/test-session-11/tokens"))
        .json(&serde_json::json!({ "ttl_secs": 300, "max_uses": 5 }))
        .send()
        .await
        .expect("POST /tokens failed");

    assert_eq!(resp.status(), 200);
    let body: serde_json::Value = resp.json().await.expect("JSON");
    let token_id = body["token_id"].as_str().expect("token_id").to_string();
    assert!(!token_id.is_empty());
    assert!(body["value"].as_str().is_some());
    assert!(body["expires_at"].as_str().is_some());

    // List tokens — token should appear
    let resp = client
        .get(format!("http://{addr}/v1/session/test-session-11/tokens"))
        .send()
        .await
        .expect("GET /tokens failed");

    assert_eq!(resp.status(), 200);
    let list: serde_json::Value = resp.json().await.expect("JSON");
    let list = list.as_array().expect("array");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["token_id"], token_id);

    // Revoke token
    let resp = client
        .delete(format!(
            "http://{addr}/v1/session/test-session-11/tokens/{token_id}"
        ))
        .send()
        .await
        .expect("DELETE /tokens/:tid failed");

    assert_eq!(resp.status(), 200);

    // List tokens — should be empty now
    let resp = client
        .get(format!("http://{addr}/v1/session/test-session-11/tokens"))
        .send()
        .await
        .expect("GET /tokens failed");

    let list: serde_json::Value = resp.json().await.expect("JSON");
    let list = list.as_array().expect("array");
    assert_eq!(list.len(), 0, "expected empty list after revoke");
}

// ---------------------------------------------------------------------------
// Test 12: metrics endpoint returns Prometheus text
// ---------------------------------------------------------------------------

#[tokio::test]
async fn test_metrics_endpoint() {
    let (_server, addr) = start_test_server(test_config()).await;
    let client = Client::new();

    let resp = client
        .get(format!("http://{addr}/metrics"))
        .send()
        .await
        .expect("GET /metrics failed");

    assert_eq!(resp.status(), 200);
    let body = resp.text().await.expect("body");
    assert!(
        body.contains("relay_active_sessions"),
        "expected 'relay_active_sessions' in metrics body"
    );
}

// ---------------------------------------------------------------------------
// Test 13: WebSocket stream + event broadcast
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn test_ws_stream_receives_event() {
    let (server, addr) = start_test_server(test_config()).await;

    let (input_tx, _) = mpsc::unbounded_channel::<String>();
    let (perm_tx, _) = mpsc::unbounded_channel::<(String, PermissionResponse)>();

    server
        .register_session(
            "test-session-13".to_string(),
            None,
            "/tmp".to_string(),
            input_tx,
            perm_tx,
        )
        .await;

    // Connect WebSocket
    let url = format!("ws://{addr}/v1/session/test-session-13/stream");
    let (mut ws, _) = tokio_tungstenite::connect_async(&url)
        .await
        .expect("WS connect failed");

    // Push event
    server.push_event(
        "test-session-13",
        AgentEvent::StreamingText {
            text: "ws-test".to_string(),
        },
    );

    // Small delay to let relay process and broadcast
    tokio::time::sleep(Duration::from_millis(100)).await;

    // Read messages until we get a Text frame (skip Ping/Pong/etc.)
    let text = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let msg = ws.next().await
                .expect("WS stream ended")
                .expect("WS error");
            match msg {
                tokio_tungstenite::tungstenite::Message::Text(t) => break t.to_string(),
                // Skip control frames
                _ => continue,
            }
        }
    })
    .await
    .expect("timeout reading WS text message");

    // Parse as a generic JSON value (the wire format has duplicate "type" fields due to
    // the serde flatten of RelayEvent::Agent + AgentEvent tags, so we skip typed deserialization).
    let json_val: serde_json::Value = serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("failed to parse JSON: {e}\nraw: {text}"));

    assert!(
        text.contains("ws-test"),
        "expected 'ws-test' in envelope JSON: {json_val}"
    );
}

// ---------------------------------------------------------------------------
// Test 14: ring buffer replay via ?since=0
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn test_ws_ring_buffer_replay() {
    let (server, addr) = start_test_server(test_config()).await;

    let (input_tx, _) = mpsc::unbounded_channel::<String>();
    let (perm_tx, _) = mpsc::unbounded_channel::<(String, PermissionResponse)>();

    server
        .register_session(
            "test-session-14".to_string(),
            None,
            "/tmp".to_string(),
            input_tx,
            perm_tx,
        )
        .await;

    // Push 5 events before connecting
    for i in 0..5 {
        server.push_event(
            "test-session-14",
            AgentEvent::StreamingText {
                text: format!("event-{i}"),
            },
        );
    }

    // Allow events to be buffered
    tokio::time::sleep(Duration::from_millis(100)).await;

    // Connect WebSocket with ?since=0 for full replay
    let url = format!("ws://{addr}/v1/session/test-session-14/stream?since=0");
    let (mut ws, _) = tokio_tungstenite::connect_async(&url)
        .await
        .expect("WS connect failed");

    // Collect replayed messages (expect 5)
    let mut received = Vec::new();
    for _ in 0..5 {
        let msg = tokio::time::timeout(Duration::from_secs(3), ws.next())
            .await
            .expect("timeout reading WS replay message")
            .expect("WS stream ended")
            .expect("WS error");

        if let tokio_tungstenite::tungstenite::Message::Text(t) = msg {
            received.push(t.to_string());
        }
    }

    assert_eq!(received.len(), 5, "expected 5 replayed events");

    // Verify each expected event text appears somewhere in the received messages.
    // (Order may vary slightly because push_event spawns async tasks.)
    let all_text = received.join(" ");
    for i in 0..5 {
        assert!(
            all_text.contains(&format!("event-{i}")),
            "expected 'event-{i}' in replayed messages: {all_text}"
        );
    }
}
