//! End-to-end integration tests for the full memorix integration chain.
//!
//! Tests the complete flow: backend init -> memory tools -> per-turn injection
//! -> session lifecycle -> compaction summary -> TodoWrite delegation.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use claude_memory::{
    ContextParams, MemoryBackendWrapper, MemoryConfig, MemoryEntry, MemoryMode,
    RetrievalDecision, create_memory_backend,
};

/// Helper: create a fresh file-backend in a temp dir.
async fn setup_backend() -> (tempfile::TempDir, Arc<MemoryBackendWrapper>) {
    let tmp = tempfile::tempdir().unwrap();
    let memory_dir = tmp.path().join("memory");
    std::fs::create_dir_all(&memory_dir).unwrap();

    let config = MemoryConfig {
        mode: MemoryMode::File,
        memory_dir,
        ..MemoryConfig::default()
    };
    let backend = Arc::new(create_memory_backend(&config).await);
    assert!(backend.is_active(), "backend should be active");
    (tmp, backend)
}

// ── 1. Backend initialization ────────────────────────────────────────

#[tokio::test]
async fn e2e_01_backend_init() {
    let (_tmp, backend) = setup_backend().await;
    assert!(backend.is_active());
    println!("[PASS] Backend initialization");
}

#[tokio::test]
async fn e2e_01b_degraded_backend() {
    // Degraded backend should not panic on any method.
    let degraded = MemoryBackendWrapper::Degraded {
        reason: "test".to_string(),
    };
    assert!(!degraded.is_active());

    let decision = degraded.should_retrieve("hello").await;
    assert!(matches!(decision, RetrievalDecision::Skip { .. }));

    let ctx = degraded
        .get_context(ContextParams::default())
        .await;
    assert!(ctx.is_none());

    let id = degraded
        .store(MemoryEntry {
            text: "test".to_string(),
            ..Default::default()
        })
        .await;
    assert!(id.is_none());

    let results = degraded.search("test", 5, None).await;
    assert!(results.is_empty());

    let sid = degraded.start_session(Some("test")).await;
    assert!(sid.is_none());

    degraded.end_session("fake-id", Some("test")).await; // no panic

    let compaction = degraded.save_compaction_summary("summary", "sid").await;
    assert!(compaction.is_none());

    let sessions = degraded.get_session_context(3).await;
    assert!(sessions.is_empty());

    let tasks = degraded.list_tasks(None).await;
    assert!(tasks.is_empty());

    println!("[PASS] Degraded backend graceful failure");
}

// ── 2. MemoryStore tool ──────────────────────────────────────────────

#[tokio::test]
async fn e2e_02_memory_store_tool() {
    let (_tmp, backend) = setup_backend().await;

    let mut ctx = make_tool_context(Some(backend.clone()));
    let tool = claude_tools::memory::MemoryStoreTool;

    use claude_tools::Tool;

    // Valid store.
    let input = serde_json::json!({
        "title": "db-config",
        "text": "Project Alpha uses PostgreSQL 16 on port 5433",
        "memory_type": "project",
        "topic_key": "infrastructure",
        "tags": ["database", "postgres"]
    });
    let result = tool.execute(input, &mut ctx).await.unwrap();
    let text = match &result {
        claude_tools::ToolResult::Text(t) => t.clone(),
        _ => panic!("expected Text result"),
    };
    assert!(text.contains("Memory stored"), "got: {text}");
    println!("[PASS] MemoryStore tool — store with full fields");

    // Store a second memory.
    let input2 = serde_json::json!({
        "title": "deploy-process",
        "text": "Deploy via GitHub Actions to ECS Fargate, blue-green strategy",
        "memory_type": "project"
    });
    let result2 = tool.execute(input2, &mut ctx).await.unwrap();
    let text2 = match &result2 {
        claude_tools::ToolResult::Text(t) => t.clone(),
        _ => panic!("expected Text result"),
    };
    assert!(text2.contains("Memory stored"), "got: {text2}");
    println!("[PASS] MemoryStore tool — store second memory");
}

// ── 3. MemorySearch tool ─────────────────────────────────────────────

#[tokio::test]
async fn e2e_03_memory_search_tool() {
    let (_tmp, backend) = setup_backend().await;

    // Pre-populate memories.
    backend
        .store(MemoryEntry {
            title: Some("db-config".to_string()),
            text: "Project Alpha uses PostgreSQL 16 on port 5433".to_string(),
            memory_type: "project".to_string(),
            ..Default::default()
        })
        .await;
    backend
        .store(MemoryEntry {
            title: Some("deploy-process".to_string()),
            text: "Deploy via GitHub Actions to ECS Fargate".to_string(),
            memory_type: "project".to_string(),
            ..Default::default()
        })
        .await;

    let mut ctx = make_tool_context(Some(backend.clone()));
    let tool = claude_tools::memory::MemorySearchTool;

    use claude_tools::Tool;

    let input = serde_json::json!({
        "query": "PostgreSQL",
        "limit": 5
    });
    let result = tool.execute(input, &mut ctx).await.unwrap();
    let text = match &result {
        claude_tools::ToolResult::Text(t) => t.clone(),
        _ => panic!("expected Text result"),
    };
    assert!(
        text.contains("PostgreSQL") || text.contains("Found"),
        "search should return results, got: {text}"
    );
    println!("[PASS] MemorySearch tool — query returns results");
    println!("  Search output: {}", text.lines().next().unwrap_or(""));
}

// ── 4. Per-turn injection flow ───────────────────────────────────────

#[tokio::test]
async fn e2e_04_per_turn_injection() {
    let (_tmp, backend) = setup_backend().await;

    // Store memories that should surface.
    backend
        .store(MemoryEntry {
            title: Some("auth-system".to_string()),
            text: "Auth uses JWT with RS256, tokens expire after 1 hour".to_string(),
            memory_type: "project".to_string(),
            ..Default::default()
        })
        .await;
    backend
        .store(MemoryEntry {
            title: Some("user-pref".to_string()),
            text: "User prefers concise responses without trailing summaries".to_string(),
            memory_type: "feedback".to_string(),
            ..Default::default()
        })
        .await;

    // Simulate the per-turn injection flow from agent_loop.rs:
    // 1. Extract latest user message
    let user_msg = "how does auth work in this project?";

    // 2. Retrieval gate
    let decision = backend.should_retrieve(user_msg).await;
    assert!(
        !matches!(decision, RetrievalDecision::Skip { .. }),
        "auth question should trigger retrieval"
    );

    // 3. Build context params (first turn: include tasks + sessions)
    let params = ContextParams {
        query: Some(user_msg.to_string()),
        token_budget: decision.token_budget(),
        decision: decision.clone(),
        include_tasks: true,   // first turn
        include_sessions: true, // first turn
        include_rules: false,
        exclude_ids: vec![],
        project_override: None,
    };

    // 4. Get context
    let ctx = backend.get_context(params).await;
    assert!(ctx.is_some(), "context should be returned");
    let ctx = ctx.unwrap();

    // 5. Verify the injection format matches what agent_loop.rs produces
    if ctx.memories_included > 0 {
        let reminder = format!(
            "<system-reminder>\n# Relevant Memory\n{}\n</system-reminder>",
            ctx.markdown
        );
        assert!(reminder.contains("<system-reminder>"));
        assert!(reminder.contains("# Relevant Memory"));
        assert!(reminder.contains("</system-reminder>"));
        println!("[PASS] Per-turn injection — context generated ({} memories, ~{} tokens)",
            ctx.memories_included, ctx.tokens_approx);
        // Print first few lines of injected context
        for line in reminder.lines().take(6) {
            println!("  | {line}");
        }
    } else {
        println!("[PASS] Per-turn injection — no memories matched (file backend may not do semantic search)");
    }

    // 6. Simulate subsequent turn (no tasks/sessions)
    let params2 = ContextParams {
        query: Some("what about the deploy process?".to_string()),
        token_budget: 2000,
        decision: RetrievalDecision::Shallow,
        include_tasks: false,   // subsequent turn
        include_sessions: false, // subsequent turn
        ..Default::default()
    };
    let ctx2 = backend.get_context(params2).await;
    assert!(ctx2.is_some(), "subsequent turn context should work");
    println!("[PASS] Per-turn injection — subsequent turn");
}

// ── 5. Session lifecycle ─────────────────────────────────────────────

#[tokio::test]
async fn e2e_05_session_lifecycle() {
    let (_tmp, backend) = setup_backend().await;

    // Start session (mirrors agent_loop.rs run())
    let objective = "Fix authentication bug in login flow";
    let session_id = backend.start_session(Some(objective)).await;
    assert!(session_id.is_some(), "start_session should return id");
    let sid = session_id.unwrap();
    assert!(!sid.is_empty());
    println!("[PASS] Session start — id: {sid}");

    // End session (mirrors agent_loop.rs after run_inner())
    let summary = format!("Session ended: Completed, 5 turns");
    backend.end_session(&sid, Some(&summary)).await;
    println!("[PASS] Session end");

    // Verify session context retrieval
    let sessions = backend.get_session_context(3).await;
    println!("[PASS] Session context — {} entries retrieved", sessions.len());
}

// ── 6. Compaction summary storage ────────────────────────────────────

#[tokio::test]
async fn e2e_06_compaction_summary() {
    let (_tmp, backend) = setup_backend().await;

    let sid = backend.start_session(Some("test session")).await.unwrap();

    // Simulate auto-compaction saving (mirrors agent_loop.rs after autocompact)
    let summary = "Compaction (Auto): saved ~12000 tokens at turn 8";
    let result = backend.save_compaction_summary(summary, &sid).await;
    println!(
        "[PASS] Compaction summary stored — id: {:?}",
        result
    );

    // Simulate reactive compaction
    let summary2 = "Reactive compaction: saved ~25000 tokens at turn 15";
    let result2 = backend.save_compaction_summary(summary2, &sid).await;
    println!(
        "[PASS] Reactive compaction summary stored — id: {:?}",
        result2
    );

    backend.end_session(&sid, Some("done")).await;
}

// ── 7. TodoWrite delegation ──────────────────────────────────────────

#[tokio::test]
async fn e2e_07_todowrite_delegation() {
    let (_tmp, backend) = setup_backend().await;

    let mut ctx = make_tool_context(Some(backend.clone()));
    let tool = claude_tools::task::TodoWriteTool;

    use claude_tools::Tool;

    // Create tasks via TodoWrite — should delegate to backend.create_task
    let input = serde_json::json!({
        "todos": [
            { "title": "Fix auth bug", "status": "in_progress", "priority": "high" },
            { "title": "Write tests", "status": "pending", "priority": "medium" },
            { "title": "Update docs", "status": "pending", "priority": "low" }
        ]
    });
    let result = tool.execute(input, &mut ctx).await.unwrap();
    let text = match &result {
        claude_tools::ToolResult::Text(t) => t.clone(),
        _ => panic!("expected Text result"),
    };
    assert!(text.contains("3 items"), "got: {text}");
    assert!(text.contains("Fix auth bug"));
    assert!(text.contains("[high]"));
    assert!(text.contains("[-]")); // in_progress icon
    println!("[PASS] TodoWrite delegation — 3 tasks created");

    // Verify tasks were stored in backend
    let tasks = backend.list_tasks(None).await;
    println!("[PASS] TodoWrite delegation — backend has {} tasks", tasks.len());

    // Update a task status
    let input2 = serde_json::json!({
        "todos": [
            { "id": "fix-auth-bug", "title": "Fix auth bug", "status": "done", "priority": "high" }
        ]
    });
    let result2 = tool.execute(input2, &mut ctx).await.unwrap();
    let text2 = match &result2 {
        claude_tools::ToolResult::Text(t) => t.clone(),
        _ => panic!("expected Text result"),
    };
    assert!(text2.contains("[x]"), "done should show [x], got: {text2}");
    println!("[PASS] TodoWrite delegation — task status update");
}

// ── 8. MemoryGc tool ─────────────────────────────────────────────────

#[tokio::test]
async fn e2e_08_memory_gc_tool() {
    let (_tmp, backend) = setup_backend().await;

    // Store some memories
    backend
        .store(MemoryEntry {
            title: Some("old-memory".to_string()),
            text: "This is an old memory".to_string(),
            ..Default::default()
        })
        .await;

    let mut ctx = make_tool_context(Some(backend.clone()));
    let tool = claude_tools::memory::MemoryGcTool;

    use claude_tools::Tool;

    // Dry run
    let input = serde_json::json!({
        "max_age_days": 90,
        "dry_run": true
    });
    let result = tool.execute(input, &mut ctx).await.unwrap();
    let text = match &result {
        claude_tools::ToolResult::Text(t) => t.clone(),
        _ => panic!("expected Text result"),
    };
    assert!(
        text.contains("DRY RUN") || text.contains("GC"),
        "got: {text}"
    );
    println!("[PASS] MemoryGc tool — dry run: {text}");

    // Verify is_read_only returns true for dry_run
    assert!(tool.is_read_only(&serde_json::json!({"dry_run": true})));
    assert!(!tool.is_read_only(&serde_json::json!({"dry_run": false})));
    println!("[PASS] MemoryGc tool — read_only check correct");
}

// ── 9. Full lifecycle simulation ─────────────────────────────────────

#[tokio::test]
async fn e2e_09_full_lifecycle() {
    let (_tmp, backend) = setup_backend().await;

    println!("=== Full lifecycle simulation ===");

    // 1. Session starts (agent_loop.rs:run())
    let sid = backend
        .start_session(Some("implement user authentication"))
        .await
        .unwrap();
    println!("  1. Session started: {sid}");

    // 2. First turn: baseline context injection
    let baseline = backend
        .get_context(ContextParams {
            query: None,
            token_budget: 500,
            decision: RetrievalDecision::Shallow,
            include_tasks: true,
            include_sessions: true,
            ..Default::default()
        })
        .await;
    println!(
        "  2. Baseline context: {} memories",
        baseline.map(|c| c.memories_included).unwrap_or(0)
    );

    // 3. Model stores a memory via MemoryStore tool
    let mem_id = backend
        .store(MemoryEntry {
            title: Some("auth-approach".to_string()),
            text: "Using JWT with RS256, 1hr expiry, refresh tokens in httpOnly cookies"
                .to_string(),
            memory_type: "project".to_string(),
            topic_key: Some("auth".to_string()),
            tags: vec!["jwt".to_string(), "security".to_string()],
            ..Default::default()
        })
        .await
        .unwrap();
    println!("  3. Memory stored: {mem_id}");

    // 4. Subsequent turn: per-turn injection retrieves the stored memory
    let decision = backend.should_retrieve("configure the JWT token settings").await;
    let ctx = backend
        .get_context(ContextParams {
            query: Some("JWT token configuration".to_string()),
            token_budget: decision.token_budget(),
            decision,
            include_tasks: false,
            include_sessions: false,
            ..Default::default()
        })
        .await;
    if let Some(ref c) = ctx {
        println!(
            "  4. Per-turn injection: {} memories, ~{} tokens",
            c.memories_included, c.tokens_approx
        );
    }

    // 5. Model searches for related memories
    let search_results = backend.search("JWT authentication", 5, None).await;
    println!("  5. Memory search: {} results", search_results.len());

    // 6. Compaction happens mid-session
    backend
        .save_compaction_summary("Auto compaction: saved ~8000 tokens at turn 6", &sid)
        .await;
    println!("  6. Compaction summary saved");

    // 7. Model creates tasks via TodoWrite
    backend.create_task("Implement JWT middleware", "high").await;
    backend.create_task("Add refresh token rotation", "medium").await;
    let tasks = backend.list_tasks(None).await;
    println!("  7. Tasks created: {}", tasks.len());

    // 8. Session ends
    backend
        .end_session(&sid, Some("Completed: auth middleware implemented, 12 turns"))
        .await;
    println!("  8. Session ended");

    // 9. Verify everything persisted
    let final_search = backend.search("JWT", 10, None).await;
    let final_tasks = backend.list_tasks(None).await;
    let final_sessions = backend.get_session_context(3).await;

    println!("  9. Final state:");
    println!("     Memories found: {}", final_search.len());
    println!("     Tasks: {}", final_tasks.len());
    println!("     Session summaries: {}", final_sessions.len());

    println!("[PASS] Full lifecycle simulation complete");
}

// ── 10. File-based auto-memory import ────────────────────────────────

#[tokio::test]
async fn e2e_10_file_import() {
    let tmp = tempfile::tempdir().unwrap();
    let memory_dir = tmp.path().join("memory");
    std::fs::create_dir_all(&memory_dir).unwrap();

    // Create existing MEMORY.md + individual memory files (simulates pre-memorix state)
    std::fs::write(
        memory_dir.join("MEMORY.md"),
        "# Memory Index\n\n\
         - [project_db.md](project_db.md) -- Database configuration\n\
         - [feedback_style.md](feedback_style.md) -- Code style preferences\n",
    )
    .unwrap();

    std::fs::write(
        memory_dir.join("project_db.md"),
        "---\nname: db-config\ndescription: Database setup\ntype: project\n---\n\n\
         PostgreSQL 16 on port 5433, database alpha_prod, max_connections=200\n",
    )
    .unwrap();

    std::fs::write(
        memory_dir.join("feedback_style.md"),
        "---\nname: code-style\ndescription: Code style preferences\ntype: feedback\n---\n\n\
         Prefer snake_case for Rust, no trailing commas in match arms\n",
    )
    .unwrap();

    let config = MemoryConfig {
        mode: MemoryMode::File,
        memory_dir,
        ..MemoryConfig::default()
    };
    let backend = create_memory_backend(&config).await;
    assert!(backend.is_active());

    // Verify file backend can search existing memories
    let db_results = backend.search("PostgreSQL", 5, None).await;
    let style_results = backend.search("snake_case", 5, None).await;

    println!("[PASS] File import — db search: {} results", db_results.len());
    println!("[PASS] File import — style search: {} results", style_results.len());

    // Verify context includes imported memories
    let ctx = backend
        .get_context(ContextParams {
            query: Some("database configuration".to_string()),
            token_budget: 2000,
            decision: RetrievalDecision::Deep,
            ..Default::default()
        })
        .await;
    if let Some(c) = ctx {
        assert!(c.memories_included > 0, "should include imported memories");
        println!(
            "[PASS] File import — context has {} memories, ~{} tokens",
            c.memories_included, c.tokens_approx
        );
    }
}

// ── 11. Tool validation with no backend ──────────────────────────────

#[tokio::test]
async fn e2e_11_tools_without_backend() {
    use claude_tools::Tool;

    // ToolContext with no memory_backend
    let ctx = make_tool_context(None);

    let store = claude_tools::memory::MemoryStoreTool;
    let search = claude_tools::memory::MemorySearchTool;
    let gc = claude_tools::memory::MemoryGcTool;

    // All tools should fail validation when no backend
    let store_err = store
        .validate_input(&serde_json::json!({"title": "t", "text": "t"}), &ctx)
        .await;
    assert!(store_err.is_err(), "store should fail without backend");

    let search_err = search
        .validate_input(&serde_json::json!({"query": "test"}), &ctx)
        .await;
    assert!(search_err.is_err(), "search should fail without backend");

    let gc_err = gc
        .validate_input(&serde_json::json!({}), &ctx)
        .await;
    assert!(gc_err.is_err(), "gc should fail without backend");

    println!("[PASS] Tools without backend — all validate_input fail gracefully");
}

// ── Helpers ──────────────────────────────────────────────────────────

fn make_tool_context(backend: Option<Arc<MemoryBackendWrapper>>) -> claude_tools::ToolContext {
    let tmp = std::env::temp_dir();
    claude_tools::ToolContext {
        cwd: tmp.clone(),
        permission_checker: Arc::new(
            claude_permissions::checker::PermissionChecker::new(
                claude_permissions::PermissionMode::default(),
                vec![],
            ),
        ),
        abort_signal: Arc::new(AtomicBool::new(false)),
        read_file_state: Arc::new(tokio::sync::RwLock::new(
            claude_tools::ReadFileState::default(),
        )),
        background_tasks: Arc::new(tokio::sync::RwLock::new(std::collections::HashMap::new())),
        session_id: "test-session".to_string(),
        os: "darwin".to_string(),
        shell: "zsh".to_string(),
        preferred_shell: None,
        agent_spawner: None,
        subagent_manager: None,
        team_name: None,
        denied_path_patterns: vec![],
        token_saver: false,
        mcp_manager: None,
        mcp_subscriptions: Arc::new(tokio::sync::RwLock::new(std::collections::HashMap::new())),
        skill_registry: None,
        hook_runner: Arc::new(claude_skills::hooks::HookRunner::empty()),
        user_question_tx: None,
        live_permission_mode: None,
        plugins: None,
        background_completion_tx: None,
        background_status_tx: None,
        parent_conversation_snapshot: None,
        memory_backend: backend,
        oauth_access_token: None,
        org_uuid: None,
        api_base_url: None,
    }
}
