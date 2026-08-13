//! Integration tests for the claude-tools crate.

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use claude_permissions::checker::PermissionChecker;
use claude_permissions::PermissionMode;
use claude_tools::{Tool, ToolContext, ToolResult};
use tokio::sync::RwLock;

/// Helper: create a ToolContext rooted at the given directory.
fn make_context(cwd: &std::path::Path) -> ToolContext {
    ToolContext {
        cwd: cwd.to_path_buf(),
        permission_checker: Arc::new(PermissionChecker::new(
            PermissionMode::BypassPermissions,
            vec![],
        )),
        abort_signal: Arc::new(AtomicBool::new(false)),
        read_file_state: Arc::new(RwLock::new(claude_tools::ReadFileState::default())),
        background_tasks: Arc::new(RwLock::new(HashMap::new())),
        session_id: "test-session".to_string(),
        os: "test".to_string(),
        shell: "bash".to_string(),
        preferred_shell: None,
        agent_spawner: None,
        subagent_manager: None,
        team_name: None,
        denied_path_patterns: vec![],
        mcp_manager: None,
        mcp_subscriptions: Arc::new(RwLock::new(HashMap::new())),
        token_saver: false,
        skill_registry: None,
            hook_runner: Arc::new(claude_skills::hooks::HookRunner::empty()),
        user_question_tx: None,
            live_permission_mode: None,
            plugins: None,
            background_completion_tx: None,
            background_status_tx: None,
            parent_conversation_snapshot: None,
            memory_backend: None,
            oauth_access_token: None,
            org_uuid: None,
            api_base_url: None,
    }
}

// ── BashTool ──────────────────────────────────────────────────────────

#[tokio::test]
async fn test_bash_echo() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ctx = make_context(tmp.path());

    let tool = claude_tools::bash::BashTool;
    let input = serde_json::json!({
        "command": "echo hello",
        "dangerouslyDisableSandbox": true
    });

    let result = tool.execute(input, &mut ctx).await.unwrap();
    match &result {
        ToolResult::Text(text) => {
            assert!(
                text.contains("hello"),
                "expected output to contain 'hello', got: {text}"
            );
        }
        other => panic!("expected Text result, got: {other:?}"),
    }
}

#[tokio::test]
async fn test_bash_timeout() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ctx = make_context(tmp.path());

    let tool = claude_tools::bash::BashTool;
    let input = serde_json::json!({
        "command": "sleep 10",
        "timeout": 500,
        "dangerouslyDisableSandbox": true
    });

    let result = tool.execute(input, &mut ctx).await.unwrap();
    match &result {
        ToolResult::Error(msg) => {
            assert!(
                msg.contains("timed out") || msg.contains("timeout"),
                "expected timeout error, got: {msg}"
            );
        }
        other => panic!("expected Error result for timeout, got: {other:?}"),
    }
}

// ── ReadTool ──────────────────────────────────────────────────────────

#[tokio::test]
async fn test_read_file() {
    let tmp = tempfile::tempdir().unwrap();
    let file_path = tmp.path().join("test_read.txt");
    std::fs::write(&file_path, "line one\nline two\nline three\n").unwrap();

    let mut ctx = make_context(tmp.path());
    let tool = claude_tools::read::ReadTool;

    let input = serde_json::json!({
        "file_path": file_path.to_str().unwrap()
    });

    let result = tool.execute(input, &mut ctx).await.unwrap();
    match &result {
        ToolResult::Text(text) => {
            assert!(text.contains("line one"), "should contain 'line one'");
            assert!(text.contains("line two"), "should contain 'line two'");
            assert!(text.contains("line three"), "should contain 'line three'");
            // Should have line numbers (cat -n format).
            assert!(text.contains("1\t"), "should have line number 1");
        }
        other => panic!("expected Text result, got: {other:?}"),
    }
}

// ── EditTool ──────────────────────────────────────────────────────────

#[tokio::test]
async fn test_edit_file() {
    let tmp = tempfile::tempdir().unwrap();
    let file_path = tmp.path().join("test_edit.txt");
    std::fs::write(&file_path, "Hello World\nGoodbye World\n").unwrap();

    let mut ctx = make_context(tmp.path());

    // First, we must read the file (EditTool requires it).
    let read_tool = claude_tools::read::ReadTool;
    let read_input = serde_json::json!({
        "file_path": file_path.to_str().unwrap()
    });
    read_tool
        .execute(read_input, &mut ctx)
        .await
        .unwrap();

    // Now edit.
    let edit_tool = claude_tools::edit::EditTool;
    let edit_input = serde_json::json!({
        "file_path": file_path.to_str().unwrap(),
        "old_string": "Hello World",
        "new_string": "Hello Rust"
    });

    let result = edit_tool.execute(edit_input, &mut ctx).await.unwrap();
    match &result {
        ToolResult::Text(text) => {
            assert!(
                text.contains("Replaced 1 occurrence"),
                "expected replacement confirmation, got: {text}"
            );
        }
        other => panic!("expected Text result, got: {other:?}"),
    }

    // Verify on disk.
    let content = std::fs::read_to_string(&file_path).unwrap();
    assert!(content.contains("Hello Rust"));
    assert!(content.contains("Goodbye World"));
    assert!(!content.contains("Hello World"));
}

// ── WriteTool ─────────────────────────────────────────────────────────

#[tokio::test]
async fn test_write_file() {
    let tmp = tempfile::tempdir().unwrap();
    let file_path = tmp.path().join("test_write.txt");

    let mut ctx = make_context(tmp.path());
    let tool = claude_tools::write::WriteTool;

    let input = serde_json::json!({
        "file_path": file_path.to_str().unwrap(),
        "content": "written by test\nsecond line\n"
    });

    let result = tool.execute(input, &mut ctx).await.unwrap();
    match &result {
        ToolResult::Text(text) => {
            assert!(
                text.contains("Created file"),
                "expected 'Created file', got: {text}"
            );
        }
        other => panic!("expected Text result, got: {other:?}"),
    }

    // Verify file contents.
    let content = std::fs::read_to_string(&file_path).unwrap();
    assert!(content.contains("written by test"));
    assert!(content.contains("second line"));
}

// ── GlobTool ──────────────────────────────────────────────────────────

#[tokio::test]
async fn test_glob_pattern() {
    let tmp = tempfile::tempdir().unwrap();

    // Create some files.
    std::fs::write(tmp.path().join("alpha.rs"), "fn main() {}").unwrap();
    std::fs::write(tmp.path().join("beta.rs"), "fn test() {}").unwrap();
    std::fs::write(tmp.path().join("gamma.txt"), "not rust").unwrap();

    let mut ctx = make_context(tmp.path());
    let tool = claude_tools::glob_tool::GlobTool;

    let input = serde_json::json!({
        "pattern": "*.rs",
        "path": tmp.path().to_str().unwrap()
    });

    let result = tool.execute(input, &mut ctx).await.unwrap();
    match &result {
        ToolResult::Text(text) => {
            assert!(text.contains("alpha.rs"), "should find alpha.rs");
            assert!(text.contains("beta.rs"), "should find beta.rs");
            assert!(
                !text.contains("gamma.txt"),
                "should not find gamma.txt with *.rs pattern"
            );
        }
        other => panic!("expected Text result, got: {other:?}"),
    }
}

// ── GrepTool ──────────────────────────────────────────────────────────

#[tokio::test]
async fn test_grep_pattern() {
    let tmp = tempfile::tempdir().unwrap();

    // Create a file with searchable content.
    let file_path = tmp.path().join("searchable.txt");
    std::fs::write(
        &file_path,
        "apple banana cherry\ndate elderberry fig\ngrape honeydew\n",
    )
    .unwrap();

    let mut ctx = make_context(tmp.path());
    let tool = claude_tools::grep_tool::GrepTool;

    let input = serde_json::json!({
        "pattern": "elderberry",
        "path": tmp.path().to_str().unwrap(),
        "output_mode": "content"
    });

    let result = tool.execute(input, &mut ctx).await;
    match result {
        Ok(ToolResult::Text(text)) => {
            assert!(
                text.contains("elderberry"),
                "should find 'elderberry' in output, got: {text}"
            );
        }
        Ok(ToolResult::Error(msg)) => {
            // ripgrep might not be installed; skip gracefully.
            if msg.contains("not found") {
                eprintln!("Skipping grep test: ripgrep (rg) not installed");
                return;
            }
            panic!("unexpected error: {msg}");
        }
        Err(e) => {
            // ripgrep binary not found at all — skip gracefully.
            let msg = e.to_string();
            if msg.contains("not found") || msg.contains("rg") {
                eprintln!("Skipping grep test: ripgrep (rg) not available: {msg}");
                return;
            }
            panic!("unexpected error: {e}");
        }
        other => panic!("expected Text result, got: {other:?}"),
    }
}
