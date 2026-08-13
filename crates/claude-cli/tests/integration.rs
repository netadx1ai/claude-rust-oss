//! Integration tests for the claude-cli binary.

use std::process::Command;

/// Helper: find the `claude` binary path.
/// In a cargo test environment, the binary is built to the target directory.
fn claude_binary() -> std::path::PathBuf {
    // cargo test sets this env var pointing to the deps directory.
    let mut path = std::env::current_exe()
        .expect("cannot get current exe")
        .parent()
        .expect("no parent dir")
        .parent()
        .expect("no grandparent dir")
        .to_path_buf();
    path.push("clauderust");
    // On Windows, add .exe extension.
    if cfg!(target_os = "windows") {
        path.set_extension("exe");
    }
    path
}

#[test]
fn test_version_flag() {
    let bin = claude_binary();
    if !bin.exists() {
        eprintln!(
            "Skipping test_version_flag: binary not found at {}",
            bin.display()
        );
        return;
    }

    let output = Command::new(&bin)
        .arg("--version")
        .output()
        .expect("failed to run claude --version");

    assert!(
        output.status.success(),
        "claude --version should exit with 0, got: {:?}\nstderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("claude"),
        "version output should contain 'claude', got: {stdout}"
    );
}

#[test]
fn test_help_flag() {
    let bin = claude_binary();
    if !bin.exists() {
        eprintln!(
            "Skipping test_help_flag: binary not found at {}",
            bin.display()
        );
        return;
    }

    let output = Command::new(&bin)
        .arg("--help")
        .output()
        .expect("failed to run claude --help");

    assert!(
        output.status.success(),
        "claude --help should exit with 0, got: {:?}\nstderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8_lossy(&output.stdout);
    // Help should mention key flags.
    assert!(
        stdout.contains("--print") || stdout.contains("-p"),
        "help should mention --print flag, got: {stdout}"
    );
    assert!(
        stdout.contains("--model") || stdout.contains("-m"),
        "help should mention --model flag, got: {stdout}"
    );
}

#[tokio::test]
#[ignore]
async fn test_print_mode() {
    let bin = claude_binary();
    if !bin.exists() {
        panic!(
            "Binary not found at {}. Build with `cargo build` first.",
            bin.display()
        );
    }

    let api_key =
        std::env::var("CC_API_KEY").unwrap_or_else(|_| "your-api-key-1".to_string());
    let base_url = std::env::var("CC_BASE_URL")
        .unwrap_or_else(|_| "http://localhost:8317".to_string());

    let model =
        std::env::var("CC_MODEL").unwrap_or_else(|_| "claude-sonnet-4-6".to_string());

    let output = Command::new(&bin)
        .arg("-p")
        .arg("Say exactly: 'test-ok'")
        .arg("-m")
        .arg(&model)
        .arg("--output-format")
        .arg("text")
        .arg("--permission-mode")
        .arg("dont-ask")
        .env("CC_API_KEY", &api_key)
        .env("CC_BASE_URL", &base_url)
        .output()
        .expect("failed to run claude in print mode");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(
        output.status.success(),
        "print mode should succeed, exit: {:?}\nstdout: {stdout}\nstderr: {stderr}",
        output.status
    );

    // The model should produce some output.
    assert!(
        !stdout.trim().is_empty(),
        "print mode should produce output on stdout"
    );
}
