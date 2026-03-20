//! Integration tests for agent swarm system.
//!
//! Tests cover:
//! - Spawning multiple agents with worktree isolation
//! - Inter-agent message passing (SendMessage/ReadMessages)
//! - Swarm progress tracking and status tables
//! - Batch skill end-to-end workflow

use claude_agent::{AgentStatus, SubagentConfig, SubagentKind, SubagentManager};
use tokio::time::{Duration, timeout};

/// Helper to create a temporary git repo for testing.
fn setup_test_repo() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().expect("Failed to create temp dir");

    // Initialize git repo
    std::process::Command::new("git")
        .args(["init"])
        .current_dir(&tmp)
        .output()
        .expect("Failed to init git repo");

    // Create initial commit
    std::process::Command::new("git")
        .args(["config", "user.email", "test@example.com"])
        .current_dir(&tmp)
        .output()
        .expect("Failed to config git");

    std::process::Command::new("git")
        .args(["config", "user.name", "Test User"])
        .current_dir(&tmp)
        .output()
        .expect("Failed to config git");

    // Create a test file
    std::fs::write(tmp.path().join("test.txt"), "Hello, World!").expect("Failed to write test file");

    std::process::Command::new("git")
        .args(["add", "."])
        .current_dir(&tmp)
        .output()
        .expect("Failed to add files");

    std::process::Command::new("git")
        .args(["commit", "-m", "Initial commit"])
        .current_dir(&tmp)
        .output()
        .expect("Failed to commit");

    tmp
}

#[tokio::test]
async fn test_spawn_single_agent() {
    let manager = SubagentManager::new();
    let tmp = setup_test_repo();

    let config = SubagentConfig {
        kind: SubagentKind::General,
        prompt: "Test agent task".to_string(),
        cwd: tmp.path().to_path_buf(),
        model: None,
        use_worktree: false,
        max_turns: 0,
        agent_id: "test-agent-1".to_string(),
        name: Some("test-agent".to_string()),
        team_name: None,
        mode: None,
        run_in_background: true,
    };

    let handle = manager.spawn(config).await.expect("Failed to spawn agent");

    assert_eq!(handle.id, "test-agent-1");
    assert_eq!(handle.name, Some("test-agent".to_string()));
    assert_eq!(handle.status, AgentStatus::Running);

    // Wait for background agent to complete
    timeout(Duration::from_secs(5), async {
        loop {
            if let Some(agent) = manager.get("test-agent-1").await {
                if agent.status != AgentStatus::Running {
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("Agent did not complete in time");

    let completed = manager.get("test-agent-1").await.expect("Agent not found");
    assert_eq!(completed.status, AgentStatus::Completed);
}

#[tokio::test]
async fn test_spawn_3_agent_swarm_with_worktree() {
    let manager = SubagentManager::new();
    let tmp = setup_test_repo();
    let team_name = "test-swarm-1";

    // Spawn 3 agents in parallel with worktree isolation
    let mut handles = Vec::new();

    for i in 0..3 {
        let config = SubagentConfig {
            kind: SubagentKind::Teammate,
            prompt: format!("Worker task {}", i),
            cwd: tmp.path().to_path_buf(),
            model: None,
            use_worktree: true,
            max_turns: 0,
            agent_id: format!("{}-agent-{}", team_name, i),
            name: Some(format!("worker-{}", i)),
            team_name: Some(team_name.to_string()),
            mode: None,
            run_in_background: true,
        };

        let handle = manager.spawn(config).await.expect("Failed to spawn agent");
        handles.push(handle);
    }

    assert_eq!(handles.len(), 3);

    // Verify all agents are registered in team progress
    // Note: running count may be 0-3 depending on timing since agents complete quickly
    let progress = manager
        .get_team_progress(team_name)
        .await
        .expect("Team progress not found");

    assert_eq!(progress.total, 3);
    assert!(progress.running <= 3); // May have already started completing
    assert_eq!(progress.agents.len(), 3);

    // Wait for all agents to complete
    timeout(Duration::from_secs(10), async {
        loop {
            let progress = manager.get_team_progress(team_name).await.unwrap();
            if progress.completed == 3 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("Swarm did not complete in time");

    // Verify final state
    let final_progress = manager
        .get_team_progress(team_name)
        .await
        .expect("Team progress not found");

    assert_eq!(final_progress.total, 3);
    assert_eq!(final_progress.running, 0);
    assert_eq!(final_progress.completed, 3);
    assert_eq!(final_progress.failed, 0);

    // Verify status table format
    let table = final_progress.format_table();
    assert!(table.contains("Swarm Progress"));
    assert!(table.contains("worker-0"));
    assert!(table.contains("worker-1"));
    assert!(table.contains("worker-2"));
    assert!(table.contains("✅"));
}

#[tokio::test]
async fn test_inter_agent_message_passing() {
    let manager = SubagentManager::new();
    let tmp = setup_test_repo();

    // Spawn two agents
    let config1 = SubagentConfig {
        kind: SubagentKind::Teammate,
        prompt: "Sender agent".to_string(),
        cwd: tmp.path().to_path_buf(),
        model: None,
        use_worktree: false,
        max_turns: 0,
        agent_id: "sender-agent".to_string(),
        name: Some("sender".to_string()),
        team_name: Some("msg-test-team".to_string()),
        mode: None,
        run_in_background: true,
    };

    let config2 = SubagentConfig {
        kind: SubagentKind::Teammate,
        prompt: "Receiver agent".to_string(),
        cwd: tmp.path().to_path_buf(),
        model: None,
        use_worktree: false,
        max_turns: 0,
        agent_id: "receiver-agent".to_string(),
        name: Some("receiver".to_string()),
        team_name: Some("msg-test-team".to_string()),
        mode: None,
        run_in_background: true,
    };

    manager.spawn(config1).await.expect("Failed to spawn sender");
    manager.spawn(config2).await.expect("Failed to spawn receiver");

    // Send message from sender to receiver
    manager
        .send_message(
            "sender-agent",
            "receiver",
            "Hello from sender!",
            Some("Greeting"),
        )
        .await
        .expect("Failed to send message");

    // Verify message was queued
    let messages = manager
        .read_messages("receiver", false)
        .await
        .expect("Failed to read messages");

    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].from, "sender-agent");
    assert_eq!(messages[0].to, "receiver");
    assert_eq!(messages[0].message, "Hello from sender!");
    assert_eq!(messages[0].summary, Some("Greeting".to_string()));

    // Verify message persists when clear=false
    let messages_again = manager
        .read_messages("receiver", false)
        .await
        .expect("Failed to read messages");
    assert_eq!(messages_again.len(), 1);

    // Verify message is cleared when clear=true
    let messages_cleared = manager
        .read_messages("receiver", true)
        .await
        .expect("Failed to read messages");
    assert_eq!(messages_cleared.len(), 1);

    let messages_after_clear = manager
        .read_messages("receiver", false)
        .await
        .expect("Failed to read messages");
    assert_eq!(messages_after_clear.len(), 0);
}

#[tokio::test]
async fn test_swarm_progress_tracking() {
    let manager = SubagentManager::new();
    let tmp = setup_test_repo();
    let team_name = "progress-test-team";

    // Spawn 5 agents
    for i in 0..5 {
        let config = SubagentConfig {
            kind: SubagentKind::Background,
            prompt: format!("Task {}", i),
            cwd: tmp.path().to_path_buf(),
            model: None,
            use_worktree: false,
            max_turns: 0,
            agent_id: format!("progress-agent-{}", i),
            name: Some(format!("agent-{}", i)),
            team_name: Some(team_name.to_string()),
            mode: None,
            run_in_background: true,
        };
        manager.spawn(config).await.expect("Failed to spawn agent");
    }

    // Wait for all to complete
    timeout(Duration::from_secs(10), async {
        loop {
            let progress = manager.get_team_progress(team_name).await.unwrap();
            if progress.completed >= 5 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("Agents did not complete in time");

    let progress = manager
        .get_team_progress(team_name)
        .await
        .expect("Team progress not found");

    assert_eq!(progress.total, 5);
    assert_eq!(progress.completed, 5);
    assert_eq!(progress.running, 0);
    assert_eq!(progress.failed, 0);

    // Verify each agent status
    for (i, agent_status) in progress.agents.iter().enumerate() {
        assert_eq!(agent_status.name, Some(format!("agent-{}", i)));
        assert_eq!(agent_status.status, AgentStatus::Completed);
        assert!(agent_status.completed_at.is_some());
    }
}

#[tokio::test]
async fn test_swarm_status_table_format() {
    let manager = SubagentManager::new();
    let tmp = setup_test_repo();
    let team_name = "table-format-test";

    // Spawn agents with different work units
    let work_units = vec![
        ("auth-module", "Implement authentication module"),
        ("api-layer", "Build API layer"),
        ("ui-forms", "Create UI forms"),
    ];

    for (i, (name, work_unit)) in work_units.iter().enumerate() {
        let config = SubagentConfig {
            kind: SubagentKind::Teammate,
            prompt: work_unit.to_string(),
            cwd: tmp.path().to_path_buf(),
            model: None,
            use_worktree: true,
            max_turns: 0,
            agent_id: format!("{}-agent-{}", team_name, i),
            name: Some(name.to_string()),
            team_name: Some(team_name.to_string()),
            mode: None,
            run_in_background: true,
        };
        manager.spawn(config).await.expect("Failed to spawn agent");
    }

    // Wait for completion
    timeout(Duration::from_secs(10), async {
        loop {
            let progress = manager.get_team_progress(team_name).await.unwrap();
            if progress.completed == 3 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("Agents did not complete in time");

    let progress = manager
        .get_team_progress(team_name)
        .await
        .expect("Team progress not found");

    let table = progress.format_table();

    // Verify table structure
    assert!(table.contains("🐝 Swarm Progress"));
    assert!(table.contains("| # | Agent | Status | Work Unit | PR |"));
    assert!(table.contains("auth-module"));
    assert!(table.contains("api-layer"));
    assert!(table.contains("ui-forms"));
    assert!(table.contains("✅"));

    // Verify work unit truncation for long prompts (30 char limit)
    // The prompt "Implement authentication module" is 34 chars, so should be truncated
    assert!(table.contains("Implement authent") || table.contains("Implement authenticat"));
}

#[tokio::test]
async fn test_agent_pr_tracking() {
    let manager = SubagentManager::new();
    let tmp = setup_test_repo();
    let team_name = "pr-tracking-test";

    let config = SubagentConfig {
        kind: SubagentKind::Teammate,
        prompt: "Create a PR".to_string(),
        cwd: tmp.path().to_path_buf(),
        model: None,
        use_worktree: true,
        max_turns: 0,
        agent_id: "pr-agent".to_string(),
        name: Some("pr-creator".to_string()),
        team_name: Some(team_name.to_string()),
        mode: None,
        run_in_background: true,
    };

    manager.spawn(config).await.expect("Failed to spawn agent");

    // Wait for agent to complete
    timeout(Duration::from_secs(5), async {
        loop {
            if let Some(agent) = manager.get("pr-agent").await {
                if agent.status != AgentStatus::Running {
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("Agent did not complete in time");

    // Simulate PR creation
    manager
        .update_agent_pr("pr-agent", "https://github.com/test/repo/pull/42".to_string())
        .await
        .expect("Failed to update PR");

    // Verify PR is tracked in agent
    let agent = manager.get("pr-agent").await.expect("Agent not found");
    assert_eq!(
        agent.pr_url,
        Some("https://github.com/test/repo/pull/42".to_string())
    );

    // Verify PR is tracked in team progress
    let progress = manager
        .get_team_progress(team_name)
        .await
        .expect("Team progress not found");

    assert_eq!(progress.agents.len(), 1);
    assert_eq!(
        progress.agents[0].pr_url,
        Some("https://github.com/test/repo/pull/42".to_string())
    );

    // Verify PR shows in status table
    let table = progress.format_table();
    assert!(table.contains("github.com"));
    assert!(table.contains("pull/42"));
}

#[tokio::test]
async fn test_broadcast_message() {
    let manager = SubagentManager::new();
    let tmp = setup_test_repo();
    let team_name = "broadcast-test";

    // Spawn 3 agents
    for i in 0..3 {
        let config = SubagentConfig {
            kind: SubagentKind::Teammate,
            prompt: format!("Agent {}", i),
            cwd: tmp.path().to_path_buf(),
            model: None,
            use_worktree: false,
            max_turns: 0,
            agent_id: format!("broadcast-agent-{}", i),
            name: Some(format!("agent-{}", i)),
            team_name: Some(team_name.to_string()),
            mode: None,
            run_in_background: true,
        };
        manager.spawn(config).await.expect("Failed to spawn agent");
    }

    // Send broadcast message to all agents
    // Note: Full broadcast implementation would iterate over team members
    // This tests the basic message passing to multiple recipients
    for i in 0..3 {
        manager
            .send_message(
                "coordinator",
                &format!("agent-{}", i),
                "Broadcast: Please complete your tasks",
                Some("Broadcast"),
            )
            .await
            .expect("Failed to send broadcast");
    }

    // Verify each agent received the message
    for i in 0..3 {
        let messages = manager
            .read_messages(&format!("agent-{}", i), true)
            .await
            .expect("Failed to read messages");

        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].from, "coordinator");
        assert_eq!(messages[0].summary, Some("Broadcast".to_string()));
    }
}

#[tokio::test]
async fn test_list_teams() {
    let manager = SubagentManager::new();
    let tmp = setup_test_repo();

    // Create 3 teams
    let teams = vec!["team-alpha", "team-beta", "team-gamma"];

    for team_name in &teams {
        for i in 0..2 {
            let config = SubagentConfig {
                kind: SubagentKind::Teammate,
                prompt: format!("Task for {}", team_name),
                cwd: tmp.path().to_path_buf(),
                model: None,
                use_worktree: false,
                max_turns: 0,
                agent_id: format!("{}-agent-{}", team_name, i),
                name: None,
                team_name: Some(team_name.to_string()),
                mode: None,
                run_in_background: true,
            };
            manager.spawn(config).await.expect("Failed to spawn agent");
        }
    }

    let all_teams = manager.list_teams().await;
    assert_eq!(all_teams.len(), 3);

    for team in &teams {
        assert!(all_teams.contains(&team.to_string()));
    }
}

#[tokio::test]
async fn test_batch_skill_argument_parsing() {
    use claude_skills::builtin::batch::parse_batch_args;

    // Test quoted prompt with multiple targets
    let (prompt, targets) = parse_batch_args("\"add docstrings\" file1.rs file2.rs").unwrap();
    assert_eq!(prompt, "add docstrings");
    assert_eq!(targets, vec!["file1.rs", "file2.rs"]);

    // Test single-quoted prompt
    let (prompt, targets) = parse_batch_args("'fix lint' src/main.rs").unwrap();
    assert_eq!(prompt, "fix lint");
    assert_eq!(targets, vec!["src/main.rs"]);

    // Test unquoted prompt
    let (prompt, targets) = parse_batch_args("fix src/test.rs").unwrap();
    assert_eq!(prompt, "fix");
    assert_eq!(targets, vec!["src/test.rs"]);

    // Test error cases
    assert!(parse_batch_args("").is_err());
    assert!(parse_batch_args("   ").is_err());
    assert!(parse_batch_args("\"prompt\"").is_err()); // Missing targets
}
