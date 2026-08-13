//! Integration tests for agent swarm system - simplified.

use claude_agent::{AgentStatus, SubagentConfig, SubagentKind, SubagentManager};
use tokio::time::{Duration, timeout};

fn setup_test_repo() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().expect("Failed to create temp dir");

    std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(&tmp)
        .output()
        .expect("Failed to init git repo");

    std::process::Command::new("git")
        .args(["config", "user.email", "test@example.com"])
        .current_dir(&tmp)
        .output()
        .expect("Failed to config git");

    std::process::Command::new("git")
        .args(["config", "user.name", "Test"])
        .current_dir(&tmp)
        .output()
        .expect("Failed to config git");

    std::fs::write(tmp.path().join("test.txt"), "Hello").expect("Failed to write test file");
    std::process::Command::new("git").args(["add", "."]).current_dir(&tmp).output().expect("add");
    std::process::Command::new("git").args(["commit", "-m", "init", "-q"]).current_dir(&tmp).output().expect("commit");

    tmp
}

#[tokio::test]
async fn test_spawn_single_agent() {
    let mgr = SubagentManager::new();
    let tmp = setup_test_repo();

    let config = SubagentConfig {
        kind: SubagentKind::Background,
        prompt: "Test task".to_string(),
        cwd: tmp.path().to_path_buf(),
        model: None,
        use_worktree: false,
        max_turns: 0,
        agent_id: "test-1".to_string(),
        name: Some("test".to_string()),
        team_name: None,
        mode: None,
        run_in_background: true,
        resume: None,
        is_ultraplan: false,
    };

    let handle = mgr.spawn(config).await.expect("Failed to spawn");
    assert_eq!(handle.id, "test-1");
    assert_eq!(handle.status, AgentStatus::Running);
    assert!(handle.task_handle.is_some());

    timeout(Duration::from_secs(5), async {
        loop {
            if let Some(a) = mgr.get("test-1").await {
                if a.status != AgentStatus::Running {
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("Agent did not complete");

    let completed = mgr.get("test-1").await.expect("Agent not found");
    assert_eq!(completed.status, AgentStatus::Completed);
}

#[tokio::test]
async fn test_spawn_3_agent_swarm() {
    let mgr = SubagentManager::new();
    let tmp = setup_test_repo();
    let team = "test-swarm";

    for i in 0..3 {
        let config = SubagentConfig {
            kind: SubagentKind::Background,
            prompt: format!("Task {}", i),
            cwd: tmp.path().to_path_buf(),
            model: None,
            use_worktree: false,
            max_turns: 0,
            agent_id: format!("agent-{}", i),
            name: Some(format!("worker-{}", i)),
            team_name: Some(team.to_string()),
            mode: None,
            run_in_background: true,
            resume: None,
            is_ultraplan: false,
        };
        mgr.spawn(config).await.expect("Failed to spawn");
    }

    timeout(Duration::from_secs(5), async {
        loop {
            if let Some(p) = mgr.get_team_progress(team).await {
                if p.completed >= 3 {
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("Swarm did not complete");

    let progress = mgr.get_team_progress(team).await.expect("Team not found");
    assert_eq!(progress.total, 3);
    assert_eq!(progress.completed, 3);
    assert_eq!(progress.running, 0);
}

#[tokio::test]
async fn test_inter_agent_messaging() {
    // Use a unique team name per test run to isolate from leftover disk mailbox data.
    let team_name = format!("test-msg-{}", uuid::Uuid::new_v4());
    let mgr = SubagentManager::new_with_team(&team_name);

    mgr.send_message("agent-1", "agent-2", "Hello from 1", Some("greeting")).await.expect("Send failed");
    mgr.send_message("agent-3", "agent-2", "Hello from 3", None).await.expect("Send failed");

    let msgs = mgr.read_messages("agent-2", false).await;
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[0].from, "agent-1");
    assert_eq!(msgs[0].summary, Some("greeting".to_string()));
    assert_eq!(msgs[1].from, "agent-3");
    assert_eq!(msgs[1].summary, None);

    // Test clear - read again with clear=true
    let msgs2 = mgr.read_messages("agent-2", true).await;
    assert_eq!(msgs2.len(), 2);

    // Now queue should be empty
    let msgs3 = mgr.read_messages("agent-2", false).await;
    assert_eq!(msgs3.len(), 0);
}

#[tokio::test]
async fn test_swarm_progress_tracking() {
    let mgr = SubagentManager::new();
    let team = "progress-test";

    for i in 0..5 {
        let config = SubagentConfig {
            kind: SubagentKind::Background,
            prompt: format!("Work unit {}", i),
            cwd: std::env::current_dir().unwrap(),
            model: None,
            use_worktree: false,
            max_turns: 0,
            agent_id: format!("w{}", i),
            name: Some(format!("worker-{}", i)),
            team_name: Some(team.to_string()),
            mode: None,
            run_in_background: true,
            resume: None,
            is_ultraplan: false,
        };
        mgr.spawn(config).await.expect("Spawn failed");
    }

    tokio::time::sleep(Duration::from_millis(200)).await;

    let progress = mgr.get_team_progress(team).await.expect("Team not found");
    assert_eq!(progress.total, 5);
    assert_eq!(progress.completed, 5);

    let table = progress.format_table();
    assert!(table.contains("🐝 Swarm"));
    assert!(table.contains("Running: 0"));
    assert!(table.contains("Done: 5"));
}

#[tokio::test]
async fn test_update_agent_pr() {
    let mgr = SubagentManager::new();
    let team = "pr-test";

    let config = SubagentConfig {
        kind: SubagentKind::Background,
        prompt: "PR task".to_string(),
        cwd: std::env::current_dir().unwrap(),
        model: None,
        use_worktree: false,
        max_turns: 0,
        agent_id: "pr-agent".to_string(),
        name: Some("pr-worker".to_string()),
        team_name: Some(team.to_string()),
        mode: None,
        run_in_background: true,
        resume: None,
        is_ultraplan: false,
    };
    mgr.spawn(config).await.expect("Spawn failed");

    mgr.update_agent_pr("pr-agent", "https://github.com/pr/123".to_string())
        .await
        .expect("Update PR failed");

    let agent = mgr.get("pr-agent").await.expect("Agent not found");
    assert_eq!(agent.pr_url, Some("https://github.com/pr/123".to_string()));

    let progress = mgr.get_team_progress(team).await.expect("Team not found");
    let agent_status = progress.agents.iter().find(|a| a.agent_id == "pr-agent").expect("Agent not in progress");
    assert_eq!(agent_status.pr_url, Some("https://github.com/pr/123".to_string()));
}

#[tokio::test]
async fn test_swarm_summary_table() {
    let mgr = SubagentManager::new();
    let team = "summary-test";

    for i in 0..3 {
        let config = SubagentConfig {
            kind: SubagentKind::Background,
            prompt: format!("Task {}", i),
            cwd: std::env::current_dir().unwrap(),
            model: None,
            use_worktree: false,
            max_turns: 0,
            agent_id: format!("s{}", i),
            name: Some(format!("w{}", i)),
            team_name: Some(team.to_string()),
            mode: None,
            run_in_background: true,
            resume: None,
            is_ultraplan: false,
        };
        mgr.spawn(config).await.expect("Spawn failed");
    }

    tokio::time::sleep(Duration::from_millis(200)).await;

    let summary = mgr.get_swarm_summary(team).await.expect("Summary failed");
    assert!(summary.contains("🐝 Swarm"));
    assert!(summary.contains("| # | Agent | Status |"));
    assert!(summary.contains("✅"));
}

#[tokio::test]
async fn test_worktree_isolation() {
    let mgr = SubagentManager::new();
    let tmp = setup_test_repo();

    let config = SubagentConfig {
        kind: SubagentKind::Background,
        prompt: "Worktree test".to_string(),
        cwd: tmp.path().to_path_buf(),
        model: None,
        use_worktree: true,
        max_turns: 0,
        agent_id: "wt-agent".to_string(),
        name: None,
        team_name: None,
        mode: None,
        run_in_background: true,
        resume: None,
        is_ultraplan: false,
    };

    let handle = mgr.spawn(config).await.expect("Spawn failed");
    assert!(handle.worktree_path.is_some());

    timeout(Duration::from_secs(5), async {
        loop {
            if let Some(a) = mgr.get("wt-agent").await {
                if a.status != AgentStatus::Running {
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("Agent did not complete");

    // Worktree should be cleaned up
    let agent = mgr.get("wt-agent").await.expect("Agent not found");
    assert_eq!(agent.status, AgentStatus::Completed);
}

#[tokio::test]
async fn test_batch_skill_argument_parsing() {
    // Test quote handling
    let args = r#""Add docstrings" src/**/*.rs"#;
    let (prompt, targets) = claude_skills::builtin::batch::parse_batch_args(args).expect("Parse failed");
    assert_eq!(prompt, "Add docstrings");
    // Note: glob expansion happens in parse_batch_args, so src/**/*.rs may expand to actual files
    assert!(!targets.is_empty());

    // Test multiple targets
    let args2 = r#""Fix lint" file1.rs file2.rs file3.rs"#;
    let (prompt2, targets2) = claude_skills::builtin::batch::parse_batch_args(args2).expect("Parse failed");
    assert_eq!(prompt2, "Fix lint");
    assert_eq!(targets2.len(), 3);
}
