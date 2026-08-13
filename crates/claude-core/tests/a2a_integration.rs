//! Integration tests for the A2A server.
//!
//! Uses port 0 to let the OS assign a free port for each test,
//! so tests can run in parallel without port conflicts.

use claude_core::a2a::{A2aConfig, A2aServer};
use claude_core::a2a_types::*;
use std::sync::Arc;

// ── Test helpers ──────────────────────────────────────────────────────────────

async fn start_test_server() -> (Arc<A2aServer>, std::net::SocketAddr) {
    let config = A2aConfig {
        host: "127.0.0.1".to_string(),
        port: 0, // OS assigns a free port
        auth_token: None,
        max_tasks: 10,
        agent_name: "test-agent".to_string(),
        agent_description: "Test agent".to_string(),
        model: None,
    };
    let server = Arc::new(A2aServer::new_stub(config));
    let addr = server.start().await.expect("server should start");
    (server, addr)
}

async fn start_test_server_with_auth(token: &str) -> (Arc<A2aServer>, std::net::SocketAddr) {
    let config = A2aConfig {
        host: "127.0.0.1".to_string(),
        port: 0,
        auth_token: Some(token.to_string()),
        max_tasks: 10,
        agent_name: "test-agent".to_string(),
        agent_description: "Test agent".to_string(),
        model: None,
    };
    let server = Arc::new(A2aServer::new_stub(config));
    let addr = server.start().await.expect("server should start");
    (server, addr)
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn test_agent_card() {
    let (_server, addr) = start_test_server().await;
    let client = reqwest::Client::new();
    let resp = client
        .get(format!("http://{}/.well-known/agent.json", addr))
        .send()
        .await
        .expect("request should succeed");
    assert_eq!(resp.status(), 200);

    let card: AgentCard = resp.json().await.expect("response should parse as AgentCard");
    assert_eq!(card.name, "test-agent");
    assert!(card.capabilities.streaming);
    assert!(!card.capabilities.push_notifications);
    assert!(!card.skills.is_empty());
    assert_eq!(card.authentication.schemes, Vec::<String>::new()); // no auth configured
}

#[tokio::test]
async fn test_health() {
    let (_server, addr) = start_test_server().await;
    let client = reqwest::Client::new();
    let resp = client
        .get(format!("http://{}/health", addr))
        .send()
        .await
        .expect("request should succeed");
    assert_eq!(resp.status(), 200);

    let body: serde_json::Value = resp.json().await.expect("response should parse as JSON");
    assert_eq!(body["status"], "ok");
    assert!(body["tasks"].is_number());
}

#[tokio::test]
async fn test_task_get_not_found() {
    let (_server, addr) = start_test_server().await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("http://{}/", addr))
        .json(&serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tasks/get",
            "params": {"id": "nonexistent-task-id"}
        }))
        .send()
        .await
        .expect("request should succeed");
    assert_eq!(resp.status(), 200);

    let body: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(body["error"]["code"], ERR_TASK_NOT_FOUND);
}

#[tokio::test]
async fn test_auth_missing_token() {
    let (_server, addr) = start_test_server_with_auth("secret-token").await;
    let client = reqwest::Client::new();
    // No Authorization header.
    let resp = client
        .post(format!("http://{}/", addr))
        .json(&serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tasks/get",
            "params": {"id": "x"}
        }))
        .send()
        .await
        .expect("request should succeed");
    assert_eq!(resp.status(), 401);
}

#[tokio::test]
async fn test_auth_wrong_token() {
    let (_server, addr) = start_test_server_with_auth("secret-token").await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("http://{}/", addr))
        .header("Authorization", "Bearer wrong-token")
        .json(&serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tasks/get",
            "params": {"id": "x"}
        }))
        .send()
        .await
        .expect("request should succeed");
    assert_eq!(resp.status(), 401);
}

#[tokio::test]
async fn test_auth_correct_token() {
    let (_server, addr) = start_test_server_with_auth("secret-token").await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("http://{}/", addr))
        .header("Authorization", "Bearer secret-token")
        .json(&serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tasks/get",
            "params": {"id": "nonexistent"}
        }))
        .send()
        .await
        .expect("request should succeed");
    assert_eq!(resp.status(), 200);

    let body: serde_json::Value = resp.json().await.unwrap();
    // Auth passed — should get task-not-found, not 401.
    assert_eq!(body["error"]["code"], ERR_TASK_NOT_FOUND);
}

#[tokio::test]
async fn test_agent_card_no_auth_required() {
    let (_server, addr) = start_test_server_with_auth("secret-token").await;
    let client = reqwest::Client::new();
    // Agent card should work even without Authorization header.
    let resp = client
        .get(format!("http://{}/.well-known/agent.json", addr))
        .send()
        .await
        .expect("request should succeed");
    assert_eq!(resp.status(), 200);

    let card: AgentCard = resp.json().await.unwrap();
    // When auth is configured, the agent card should advertise "bearer".
    assert_eq!(card.authentication.schemes, vec!["bearer"]);
}

#[tokio::test]
async fn test_parse_error() {
    let (_server, addr) = start_test_server().await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("http://{}/", addr))
        .header("Content-Type", "application/json")
        .body("not valid json {{{")
        .send()
        .await
        .expect("request should succeed");
    assert_eq!(resp.status(), 200);

    let body: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(body["error"]["code"], ERR_PARSE);
}

#[tokio::test]
async fn test_method_not_found() {
    let (_server, addr) = start_test_server().await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("http://{}/", addr))
        .json(&serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tasks/unknown",
            "params": {}
        }))
        .send()
        .await
        .expect("request should succeed");
    assert_eq!(resp.status(), 200);

    let body: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(body["error"]["code"], ERR_METHOD);
}

#[tokio::test]
async fn test_task_cancel_not_found() {
    let (_server, addr) = start_test_server().await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("http://{}/", addr))
        .json(&serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tasks/cancel",
            "params": {"id": "nonexistent"}
        }))
        .send()
        .await
        .expect("request should succeed");
    assert_eq!(resp.status(), 200);

    let body: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(body["error"]["code"], ERR_TASK_NOT_FOUND);
}

#[tokio::test]
#[ignore = "requires real API key (run with --ignored or ANTHROPIC_API_KEY set)"]
async fn test_tasks_send() {
    let (_server, addr) = start_test_server().await;
    let client = reqwest::Client::new();
    let task_id = uuid::Uuid::new_v4().to_string();

    let resp = client
        .post(format!("http://{}/", addr))
        .json(&serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tasks/send",
            "params": {
                "id": task_id,
                "message": {
                    "role": "user",
                    "parts": [{"type": "text", "text": "Hello, agent!"}]
                }
            }
        }))
        .send()
        .await
        .expect("request should succeed");
    assert_eq!(resp.status(), 200);

    let body: serde_json::Value = resp.json().await.unwrap();
    // Should have a result (no error).
    assert!(body["result"].is_object(), "expected result, got: {}", body);
    assert_eq!(body["result"]["id"], task_id);
    assert_eq!(body["result"]["status"]["state"], "completed");
    assert!(body["result"]["artifacts"].is_array());
    assert!(!body["result"]["artifacts"].as_array().unwrap().is_empty());
}

#[tokio::test]
#[ignore = "requires real API key (run with --ignored or ANTHROPIC_API_KEY set)"]
async fn test_tasks_get_after_send() {
    let (_server, addr) = start_test_server().await;
    let client = reqwest::Client::new();
    let task_id = uuid::Uuid::new_v4().to_string();

    // Send a task.
    client
        .post(format!("http://{}/", addr))
        .json(&serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tasks/send",
            "params": {
                "id": task_id,
                "message": {
                    "role": "user",
                    "parts": [{"type": "text", "text": "Test message"}]
                }
            }
        }))
        .send()
        .await
        .expect("send request should succeed");

    // Now GET the task — should be completed.
    let resp = client
        .post(format!("http://{}/", addr))
        .json(&serde_json::json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tasks/get",
            "params": {"id": task_id}
        }))
        .send()
        .await
        .expect("get request should succeed");
    assert_eq!(resp.status(), 200);

    let body: serde_json::Value = resp.json().await.unwrap();
    assert!(body["result"].is_object());
    assert_eq!(body["result"]["status"]["state"], "completed");
}

#[tokio::test]
#[ignore = "requires real API key (run with --ignored or ANTHROPIC_API_KEY set)"]
async fn test_tasks_cancel_idempotent() {
    let (_server, addr) = start_test_server().await;
    let client = reqwest::Client::new();
    let task_id = uuid::Uuid::new_v4().to_string();

    // Send a task so it exists and completes.
    client
        .post(format!("http://{}/", addr))
        .json(&serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tasks/send",
            "params": {
                "id": task_id,
                "message": {
                    "role": "user",
                    "parts": [{"type": "text", "text": "Hello"}]
                }
            }
        }))
        .send()
        .await
        .expect("send should succeed");

    // Cancel a completed task — should be idempotent (no error, state unchanged).
    let resp = client
        .post(format!("http://{}/", addr))
        .json(&serde_json::json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tasks/cancel",
            "params": {"id": task_id}
        }))
        .send()
        .await
        .expect("cancel should succeed");
    assert_eq!(resp.status(), 200);

    let body: serde_json::Value = resp.json().await.unwrap();
    assert!(body["result"].is_object(), "cancel should return the task");
    // Task is already completed, state should not change to canceled.
    assert_eq!(body["result"]["status"]["state"], "completed");
}

#[tokio::test]
async fn test_jsonrpc_response_format() {
    let (_server, addr) = start_test_server().await;
    let client = reqwest::Client::new();

    // Verify the JSON-RPC response has the correct envelope format.
    let resp = client
        .post(format!("http://{}/", addr))
        .json(&serde_json::json!({
            "jsonrpc": "2.0",
            "id": 42,
            "method": "tasks/get",
            "params": {"id": "nonexistent"}
        }))
        .send()
        .await
        .unwrap();

    let body: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(body["jsonrpc"], "2.0");
    assert_eq!(body["id"], 42);
    assert!(body["error"].is_object());
    assert!(body["result"].is_null());
}

#[tokio::test]
#[ignore = "requires real API key (run with --ignored or ANTHROPIC_API_KEY set)"]
async fn test_session_persistence() {
    let (_server, addr) = start_test_server().await;
    let client = reqwest::Client::new();
    let session_id = uuid::Uuid::new_v4().to_string();

    // Send two tasks in the same session.
    for i in 0..2 {
        let task_id = uuid::Uuid::new_v4().to_string();
        let resp = client
            .post(format!("http://{}/", addr))
            .json(&serde_json::json!({
                "jsonrpc": "2.0",
                "id": i,
                "method": "tasks/send",
                "params": {
                    "id": task_id,
                    "sessionId": session_id,
                    "message": {
                        "role": "user",
                        "parts": [{"type": "text", "text": format!("Message {}", i)}]
                    }
                }
            }))
            .send()
            .await
            .expect("send should succeed");
        assert_eq!(resp.status(), 200);

        let body: serde_json::Value = resp.json().await.unwrap();
        assert!(body["result"].is_object(), "task {} should succeed", i);
    }
}
