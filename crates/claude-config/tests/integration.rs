//! Integration tests for the claude-config crate.

use claude_config::dirs;
use claude_config::session::{MessageRole, SessionMessage, SessionStore};
use claude_config::settings::Settings;

#[test]
fn test_claude_dir_creation() {
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    // Override CC_CONFIG_DIR so we don't touch the real home directory.
    // SAFETY: This test is single-threaded and restores the var before returning.
    unsafe { std::env::set_var("CC_CONFIG_DIR", tmp.path()) };

    dirs::ensure_dirs().expect("ensure_dirs failed");

    // Verify core directories exist.
    assert!(tmp.path().exists(), "root dir should exist");
    assert!(tmp.path().join("projects").exists(), "projects dir should exist");
    assert!(tmp.path().join("sessions").exists(), "sessions dir should exist");
    assert!(tmp.path().join("skills").exists(), "skills dir should exist");
    assert!(tmp.path().join("plugins").exists(), "plugins dir should exist");
    assert!(tmp.path().join("memory").exists(), "memory dir should exist");

    // Calling again should be idempotent (no error).
    dirs::ensure_dirs().expect("second ensure_dirs should succeed");

    // Clean up env var.
    unsafe { std::env::remove_var("CC_CONFIG_DIR") };
}

#[test]
fn test_settings_load_save() {
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let settings_path = tmp.path().join("settings.json");

    // Create settings with some values.
    let mut settings = Settings::default();
    settings.verbose = Some(true);
    settings.theme = Some(claude_config::settings::Theme::Light);
    settings.allowed_tools = Some(vec!["Bash(*)".into(), "Read".into()]);
    settings.model = Some("claude-sonnet-4-20250514".into());

    // Save to file.
    settings
        .save_to_file(&settings_path)
        .expect("save failed");
    assert!(settings_path.exists(), "settings file should exist");

    // Load back.
    let loaded = Settings::load_from_file(&settings_path)
        .expect("load failed")
        .expect("should find the file");

    assert_eq!(loaded.verbose, Some(true));
    assert_eq!(loaded.theme, Some(claude_config::settings::Theme::Light));
    assert_eq!(
        loaded.allowed_tools,
        Some(vec!["Bash(*)".into(), "Read".into()])
    );
    assert_eq!(loaded.model, Some("claude-sonnet-4-20250514".into()));
}

#[test]
fn test_session_jsonl() {
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let session_dir = tmp.path().join("test-session");

    // Open a new session store.
    let mut store =
        SessionStore::open(&session_dir, "/tmp/project").expect("open session failed");

    // Write two messages.
    let msg1 = SessionMessage::new(
        MessageRole::User,
        serde_json::json!("Hello, Claude!"),
        None,
    );
    let parent_uuid = msg1.uuid.clone();
    store.append(&msg1).expect("append msg1 failed");

    let msg2 = SessionMessage::new(
        MessageRole::Assistant,
        serde_json::json!("Hello! How can I help you?"),
        Some(parent_uuid.clone()),
    );
    store.append(&msg2).expect("append msg2 failed");

    // Read all messages back.
    let messages = store.read_all().expect("read_all failed");
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0].role, MessageRole::User);
    assert_eq!(messages[1].role, MessageRole::Assistant);
    assert_eq!(messages[1].parent_uuid.as_deref(), Some(parent_uuid.as_str()));

    // Resolve thread.
    let thread = store.resolve_thread().expect("resolve_thread failed");
    assert_eq!(thread.len(), 2);
    assert_eq!(thread[0].role, MessageRole::User);
    assert_eq!(thread[1].role, MessageRole::Assistant);

    // Check metadata.
    let meta = store.metadata();
    assert_eq!(meta.message_count, 2);
    assert_eq!(meta.cwd, "/tmp/project");
}

#[test]
fn test_claude_md_discovery() {
    let tmp = tempfile::tempdir().expect("failed to create temp dir");

    // Create a CLAUDE.md file in the temp directory.
    let claude_md_path = tmp.path().join("CLAUDE.md");
    std::fs::write(
        &claude_md_path,
        "# Project Instructions\n\nAlways use Rust.\n",
    )
    .expect("failed to write CLAUDE.md");

    // Discover from the temp directory.
    let files =
        claude_config::claude_md::discover_claude_md(tmp.path()).expect("discovery failed");

    // Should find at least our project CLAUDE.md.
    let found = files.iter().any(|f| {
        f.file_type == claude_config::ClaudeMdType::Project
            && f.content.contains("Always use Rust")
    });
    assert!(
        found,
        "should discover the project CLAUDE.md we created; found files: {files:?}"
    );
}
