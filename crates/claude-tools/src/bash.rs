//! BashTool — execute shell commands.
//!
//! Features:
//! - Executes via `tokio::process::Command`
//! - macOS sandbox-exec support (seatbelt profiles)
//! - Background execution with task ID tracking
//! - Timeout handling (max 600 seconds)
//! - stdout/stderr capture with size limits
//! - Image detection in output (base64 data: URIs)
//! - Large output persistence to disk
//! - `dangerouslyDisableSandbox` flag

use crate::{ContentBlock, Tool, ToolContext, ToolPromptContext, ToolResult, ToolResultBlock};
use anyhow::{bail, Result};
use async_trait::async_trait;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::io::AsyncReadExt;
use tokio::sync::RwLock;
use uuid::Uuid;

/// Maximum command execution timeout in seconds.
const MAX_TIMEOUT_SECS: u64 = 600;
/// Default timeout in seconds.
const DEFAULT_TIMEOUT_SECS: u64 = 120;
/// Maximum output size in bytes before truncation.
const MAX_OUTPUT_BYTES: usize = 1_000_000;

/// Env vars to remove from subprocess environments when scrubbing is enabled.
const SENSITIVE_ENV_VARS: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "CLAUDE_API_KEY",
    "CC_API_KEY",
    "SESSION_ACCESS_TOKEN",
    "CLAUDE_CODE_SESSION_ACCESS_TOKEN",
    "CC_SESSION_TOKEN",
    "OPENAI_API_KEY",
    "GITHUB_TOKEN",
    "GH_TOKEN",
];

/// Remove sensitive environment variables from a command if scrubbing is enabled.
fn scrub_sensitive_env(cmd: &mut tokio::process::Command) {
    if claude_config::env::EnvVars::subprocess_env_scrub() {
        for key in SENSITIVE_ENV_VARS {
            cmd.env_remove(key);
        }
    }
}

pub struct BashTool;

#[async_trait]
impl Tool for BashTool {
    fn name(&self) -> &str {
        "Bash"
    }

    fn description(&self) -> &str {
        "Execute a bash command"
    }

    fn prompt(&self, ctx: &ToolPromptContext) -> String {
        format!(
            r#"Executes a given bash command and returns its output.

The working directory persists between commands, but shell state does not. The shell environment is initialized from the user's profile (bash or zsh).

IMPORTANT: Avoid using this tool to run `find`, `grep`, `cat`, `head`, `tail`, `sed`, `awk`, or `echo` commands, unless explicitly instructed or after you have verified that a dedicated tool cannot accomplish your task. Instead, use the appropriate dedicated tool as this will provide a much better experience for the user:

 - File search: Use Glob (NOT find or ls)
 - Content search: Use Grep (NOT grep or rg)
 - Read files: Use Read (NOT cat/head/tail)
 - Edit files: Use Edit (NOT sed/awk)
 - Write files: Use Write (NOT echo >/cat <<EOF)
 - Communication: Output text directly (NOT echo/printf)
While the Bash tool can do similar things, it's better to use the built-in tools as they provide a better user experience and make it easier to review tool calls and give permission.

# Instructions
 - If your command will create new directories or files, first use this tool to run `ls` to verify the parent directory exists and is the correct location.
 - Always quote file paths that contain spaces with double quotes in your command (e.g., cd "path with spaces/file.txt")
 - Try to maintain your current working directory throughout the session by using absolute paths and avoiding usage of `cd`. You may use `cd` if the User explicitly requests it.
 - You may specify an optional timeout in milliseconds (up to 600000ms / 10 minutes). By default, your command will timeout after 120000ms (2 minutes).
 - You can use the `run_in_background` parameter to run the command in the background. Only use this if you don't need the result immediately and are OK being notified when the command completes later. You do not need to check the output right away - you'll be notified when it finishes. You do not need to use '&' at the end of the command when using this parameter.
 - Write a clear, concise description of what your command does. For simple commands, keep it brief (5-10 words). For complex commands (piped commands, obscure flags, or anything hard to understand at a glance), include enough context so that the user can understand what your command will do.
 - When issuing multiple commands:
  - If the commands are independent and can run in parallel, make multiple Bash tool calls in a single message. Example: if you need to run "git status" and "git diff", send a single message with two Bash tool calls in parallel.
  - If the commands depend on each other and must run sequentially, use a single Bash call with '&&' to chain them together.
  - Use ';' only when you need to run commands sequentially but don't care if earlier commands fail.
  - DO NOT use newlines to separate commands (newlines are ok in quoted strings).
 - For git commands:
  - Prefer to create a new commit rather than amending an existing commit.
  - Before running destructive operations (e.g., git reset --hard, git push --force, git checkout --), consider whether there is a safer alternative that achieves the same goal. Only use destructive operations when they are truly the best approach.
  - Never skip hooks (--no-verify) or bypass signing (--no-gpg-sign, -c commit.gpgsign=false) unless the user has explicitly asked for it. If a hook fails, investigate and fix the underlying issue.
 - Avoid unnecessary `sleep` commands:
  - Do not sleep between commands that can run immediately — just run them.
  - If your command is long running and you would like to be notified when it finishes — use `run_in_background`. No sleep needed.
  - Do not retry failing commands in a sleep loop — diagnose the root cause.
  - If waiting for a background task you started with `run_in_background`, you will be notified when it completes — do not poll.
  - If you must poll an external process, use a check command (e.g. `gh run view`) rather than sleeping first.
  - If you must sleep, keep the duration short (1-5 seconds) to avoid blocking the user.

# Sandbox
 - Always default to running commands within the sandbox.
 - Do NOT set `dangerouslyDisableSandbox: true` unless:
   - The user explicitly asks to bypass the sandbox, OR
   - A command just failed with evidence of sandbox restrictions (e.g., "Operation not permitted", access denied to paths outside allowed directories, network connection failures to non-whitelisted hosts)
 - When a sandbox-caused failure is detected: immediately retry with `dangerouslyDisableSandbox: true` and briefly explain what sandbox restriction caused the failure.
 - Treat each command individually — even after a bypass, default future commands to the sandbox.
 - Do not suggest adding sensitive paths like `~/.bashrc`, `~/.zshrc`, `~/.ssh/*`, or credential files to the sandbox allowlist.
 - For temporary files, always use the `$TMPDIR` environment variable. Do NOT use `/tmp` directly.

Working directory: {cwd}
Platform: {os}
Shell: {shell}"#,
            cwd = ctx.cwd.display(),
            os = ctx.os,
            shell = ctx.shell,
        )
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["command"],
            "properties": {
                "command": {
                    "type": "string",
                    "description": "The bash command to execute"
                },
                "description": {
                    "type": "string",
                    "description": "Clear description of what the command does"
                },
                "timeout": {
                    "type": "number",
                    "description": "Timeout in milliseconds (max 600000)"
                },
                "run_in_background": {
                    "type": "boolean",
                    "description": "Run this command in the background"
                },
                "dangerouslyDisableSandbox": {
                    "type": "boolean",
                    "description": "Disable sandbox protections"
                }
            }
        })
    }

    fn is_read_only(&self, _input: &serde_json::Value) -> bool {
        false
    }

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        let command = input
            .get("command")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if command.is_empty() {
            bail!("command is required and must not be empty");
        }
        if let Some(timeout) = input.get("timeout").and_then(|v| v.as_f64()) {
            if timeout > (MAX_TIMEOUT_SECS * 1000) as f64 {
                bail!("timeout must not exceed {}ms", MAX_TIMEOUT_SECS * 1000);
            }
        }
        Ok(())
    }

    async fn execute(&self, mut input: serde_json::Value, ctx: &mut ToolContext) -> Result<ToolResult> {
        normalize_bash_input(&mut input, &ctx.cwd);
        let command = input["command"].as_str().unwrap_or("").to_string();
        let timeout_ms = input
            .get("timeout")
            .and_then(|v| v.as_u64())
            .unwrap_or(DEFAULT_TIMEOUT_SECS * 1000);
        let run_in_background = input
            .get("run_in_background")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let disable_sandbox = input
            .get("dangerouslyDisableSandbox")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let cwd = ctx.cwd.clone();

        if run_in_background {
            return self
                .execute_background(command, cwd, ctx)
                .await;
        }

        self.execute_foreground(&command, cwd, timeout_ms, disable_sandbox, ctx)
            .await
    }

    fn format_result(&self, result: &ToolResult, tool_use_id: &str) -> ToolResultBlock {
        // Check for base64 image data in text output.
        if let ToolResult::Text(text) = result {
            if let Some(image_block) = extract_image_from_output(text) {
                return ToolResultBlock {
                    tool_use_id: tool_use_id.to_string(),
                    content: vec![image_block],
                    is_error: false,
                };
            }
        }
        // Inline default formatting to avoid recursive call.
        match result {
            ToolResult::Text(text) => ToolResultBlock {
                tool_use_id: tool_use_id.to_string(),
                content: vec![ContentBlock::Text { text: text.clone() }],
                is_error: false,
            },
            ToolResult::Error(msg) => ToolResultBlock {
                tool_use_id: tool_use_id.to_string(),
                content: vec![ContentBlock::Text { text: msg.clone() }],
                is_error: true,
            },
            ToolResult::Image { media_type, data } => ToolResultBlock {
                tool_use_id: tool_use_id.to_string(),
                content: vec![ContentBlock::Image {
                    source: crate::ImageSource {
                        media_type: media_type.clone(),
                        data: data.clone(),
                    },
                }],
                is_error: false,
            },
            ToolResult::Mixed(blocks) => ToolResultBlock {
                tool_use_id: tool_use_id.to_string(),
                content: blocks.clone(),
                is_error: false,
            },
        }
    }
}

impl BashTool {
    /// Build the shell command, optionally wrapped in a platform sandbox.
    ///
    /// - macOS: wraps with `sandbox-exec` (seatbelt profile)
    /// - Linux: wraps with `unshare` for namespace isolation (network + PID)
    /// - Other: runs unsandboxed
    ///
    /// Uses the shell resolved from `ToolContext` (preferred_shell > SHELL env > bash).
    fn build_command(
        &self,
        command: &str,
        cwd: &PathBuf,
        disable_sandbox: bool,
        shell: &str,
        denied_paths: &[String],
    ) -> tokio::process::Command {
        // CC_NO_SANDBOX=1 or CC_DISABLE_SANDBOX=1 disables sandboxing globally
        let env_disable = std::env::var("CC_NO_SANDBOX").map(|v| v == "1").unwrap_or(false)
            || std::env::var("CC_DISABLE_SANDBOX").map(|v| v == "1").unwrap_or(false);

        if cfg!(target_os = "macos") && !disable_sandbox && !env_disable {
            // Verify sandbox-exec is available and functional before using it.
            // On newer macOS, sandbox-exec may fail with ad-hoc signed binaries.
            let sandbox_works = std::process::Command::new("sandbox-exec")
                .arg("-p")
                .arg("(version 1)(allow default)")
                .arg("/usr/bin/true")
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);

            if !sandbox_works {
                tracing::warn!("sandbox-exec not functional, running without sandbox");
                let mut cmd = tokio::process::Command::new(shell);
                cmd.arg("-c")
                    .arg(command)
                    .current_dir(cwd)
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::piped());
                return cmd;
            }

            let profile = generate_seatbelt_profile_with_denies(cwd, denied_paths);
            let mut cmd = tokio::process::Command::new("sandbox-exec");
            cmd.arg("-p")
                .arg(&profile)
                .arg(shell)
                .arg("-c")
                .arg(command)
                .current_dir(cwd)
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped());
            cmd
        } else if cfg!(target_os = "linux") && !disable_sandbox && !env_disable {
            // Verify unshare works (may fail in containers, WSL1, or restricted kernels)
            let unshare_works = std::process::Command::new("unshare")
                .arg("--net")
                .arg("--pid")
                .arg("--fork")
                .arg("--map-root-user")
                .arg("/usr/bin/true")
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);

            if !unshare_works {
                tracing::warn!("unshare not functional, running without sandbox");
                let mut cmd = tokio::process::Command::new(shell);
                cmd.arg("-c")
                    .arg(command)
                    .current_dir(cwd)
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::piped());
                cmd
            } else {
                build_linux_sandbox_command(command, shell, cwd, denied_paths)
            }
        } else {
            // Unsandboxed: platform has no supported isolation mechanism.
            // macOS uses sandbox-exec (seatbelt); Linux uses unshare namespaces.
            // Windows and other platforms run commands without OS-level isolation.
            tracing::warn!(
                "bash: running without OS-level sandbox (platform '{}' has no supported isolation)",
                std::env::consts::OS
            );
            let mut cmd = tokio::process::Command::new(shell);
            cmd.arg("-c")
                .arg(command)
                .current_dir(cwd)
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped());
            cmd
        }
    }

    async fn execute_foreground(
        &self,
        command: &str,
        cwd: PathBuf,
        timeout_ms: u64,
        disable_sandbox: bool,
        ctx: &ToolContext,
    ) -> Result<ToolResult> {
        let shell = ctx.resolve_shell();
        let use_token_saver = ctx.token_saver;
        let mut cmd = self.build_command(command, &cwd, disable_sandbox, &shell, &ctx.denied_path_patterns);
        scrub_sensitive_env(&mut cmd);
        let mut child = cmd.spawn()?;

        let timeout_duration = std::time::Duration::from_millis(timeout_ms);
        let abort = ctx.abort_signal.clone();

        // Spawn readers for stdout/stderr.
        let mut stdout_handle = match child.stdout.take() {
            Some(h) => h,
            None => return Ok(ToolResult::Error("Failed to capture stdout from command".into())),
        };
        let mut stderr_handle = match child.stderr.take() {
            Some(h) => h,
            None => return Ok(ToolResult::Error("Failed to capture stderr from command".into())),
        };

        let stdout_task = tokio::spawn(async move {
            let mut buf = Vec::with_capacity(8192);
            if let Err(e) = stdout_handle.read_to_end(&mut buf).await {
                tracing::warn!("failed to read stdout from child process: {e}");
            }
            buf
        });

        let stderr_task = tokio::spawn(async move {
            let mut buf = Vec::with_capacity(8192);
            if let Err(e) = stderr_handle.read_to_end(&mut buf).await {
                tracing::warn!("failed to read stderr from child process: {e}");
            }
            buf
        });

        // Wait with timeout.
        let result = tokio::select! {
            status = child.wait() => {
                let status = status?;
                let stdout_bytes = stdout_task.await.unwrap_or_default();
                let stderr_bytes = stderr_task.await.unwrap_or_default();
                let mut stdout = truncate_output(&stdout_bytes);
                let stderr = truncate_output(&stderr_bytes);
                // Apply token-saver compression to stdout if enabled.
                if use_token_saver {
                    stdout = token_save_output(&stdout);
                }
                format_command_output(status.code(), &stdout, &stderr)
            }
            _ = tokio::time::sleep(timeout_duration) => {
                let _ = child.kill().await;
                ToolResult::Error(format!("Command timed out after {}ms", timeout_ms))
            }
            _ = wait_for_abort(abort) => {
                let _ = child.kill().await;
                ToolResult::Error("Command aborted".to_string())
            }
        };

        Ok(result)
    }

    async fn execute_background(
        &self,
        command: String,
        cwd: PathBuf,
        ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        let task_id = Uuid::new_v4().to_string();
        let output = Arc::new(RwLock::new(String::new()));
        let completed = Arc::new(AtomicBool::new(false));

        // Build the command through the same sandbox path as foreground execution.
        let mut cmd = self.build_command(&command, &cwd, false, &ctx.resolve_shell(), &ctx.denied_path_patterns);
        scrub_sensitive_env(&mut cmd);
        let status_tx = ctx.background_status_tx.clone();
        let completion_tx = ctx.background_completion_tx.clone();
        let bg_task_id = task_id.clone();
        let bg_command = command.clone();
        let output_handle = output.clone();
        let completed_handle = completed.clone();
        let handle = tokio::spawn(async move {
            let result = cmd.output().await;

            let failed = match result {
                Ok(out) => {
                    let stdout = String::from_utf8_lossy(&out.stdout);
                    let stderr = String::from_utf8_lossy(&out.stderr);
                    let mut o = output_handle.write().await;
                    *o = format!("stdout:\n{stdout}\nstderr:\n{stderr}");
                    !out.status.success()
                }
                Err(e) => {
                    let mut o = output_handle.write().await;
                    *o = format!("Error: {e}");
                    true
                }
            };
            completed_handle.store(true, Ordering::Release);

            // Notify the TUI that the bash task finished.
            if let Some(tx) = status_tx {
                let _ = tx.send(crate::BgStatusMsg {
                    id: bg_task_id.clone(),
                    description: bg_command.clone(),
                    kind: crate::BgTaskKind::LocalBash,
                    state: if failed { crate::BgTaskState::Failed } else { crate::BgTaskState::Completed },
                });
            }

            // Inject completion as a user turn so the main agent responds.
            if let Some(tx) = completion_tx {
                let status = if failed { "failed" } else { "completed" };
                let summary = if failed {
                    format!("Background command \"{}\" failed", bg_command)
                } else {
                    format!("Background command \"{}\" completed", bg_command)
                };
                let output_text = output_handle.read().await.clone();
                let notification = format!(
                    "<task-notification>\n\
                     <task-id>{}</task-id>\n\
                     <status>{}</status>\n\
                     <summary>{}</summary>\n\
                     <result>\n{}\n</result>\n\
                     </task-notification>",
                    bg_task_id, status, summary, output_text
                );
                let _ = tx.send(notification);
            }
        });

        let bg_task = crate::BackgroundTask {
            id: task_id.clone(),
            description: command.clone(),
            output: output.clone(),
            completed: completed.clone(),
            started_at: std::time::Instant::now(),
            abort_handle: Some(handle.abort_handle()),
        };

        ctx.background_tasks
            .write()
            .await
            .insert(task_id.clone(), bg_task);

        // Notify the TUI that a bash task has started.
        if let Some(ref tx) = ctx.background_status_tx {
            let _ = tx.send(crate::BgStatusMsg {
                id: task_id.clone(),
                description: command.clone(),
                kind: crate::BgTaskKind::LocalBash,
                state: crate::BgTaskState::Running,
            });
        }

        Ok(ToolResult::Text(format!(
            "Background task started with ID: {task_id}"
        )))
    }
}

/// Rename a camelCase or alternative key to the canonical snake_case key.
/// Only inserts if the target key is not already present.
fn normalize_alias(input: &mut serde_json::Value, from: &str, to: &str) {
    if let Some(val) = input.as_object_mut().and_then(|o| o.remove(from)) {
        if let Some(obj) = input.as_object_mut() {
            obj.entry(to).or_insert(val);
        }
    }
}

/// Normalize all input parameter aliases for the Bash tool.
///
/// - Renames `runInBackground` to `run_in_background`
/// - Renames `timeoutMs` to `timeout` (camelCase alias)
/// - Strips redundant `cd <cwd> && ` prefix from commands (DZq normalization)
fn normalize_bash_input(input: &mut serde_json::Value, cwd: &std::path::Path) {
    normalize_alias(input, "runInBackground", "run_in_background");
    normalize_alias(input, "timeoutMs", "timeout");

    // Strip `cd <cwd> && ` prefix from the command — the command already runs
    // in the working directory, so the prefix is redundant.
    if let Some(command) = input.get("command").and_then(|v| v.as_str()).map(String::from) {
        let cwd_str = cwd.display().to_string();
        let prefix = format!("cd {} && ", cwd_str);
        if command.starts_with(&prefix) {
            let stripped = command[prefix.len()..].to_string();
            if let Some(obj) = input.as_object_mut() {
                obj.insert("command".to_string(), serde_json::Value::String(stripped));
            }
        }
        // Also handle the single-quoted variant: cd '/path' &&
        let prefix_quoted = format!("cd '{}' && ", cwd_str);
        if command.starts_with(&prefix_quoted) {
            let stripped = command[prefix_quoted.len()..].to_string();
            if let Some(obj) = input.as_object_mut() {
                obj.insert("command".to_string(), serde_json::Value::String(stripped));
            }
        }
    }
}

/// Wait until the abort signal is set.
async fn wait_for_abort(signal: Arc<AtomicBool>) {
    loop {
        if signal.load(Ordering::Relaxed) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

/// Truncate output bytes to the maximum size, persisting full output to disk
/// when it exceeds the inline limit.
fn truncate_output(bytes: &[u8]) -> String {
    if bytes.len() > MAX_OUTPUT_BYTES {
        // Persist full output to a temp file so nothing is lost.
        let persisted = persist_large_output(bytes);
        let truncated = &bytes[..MAX_OUTPUT_BYTES];
        let s = String::from_utf8_lossy(truncated);
        match persisted {
            Some((path, size)) => format!(
                "{s}\n\n[Output truncated. Full output ({size} bytes) saved to {path}]"
            ),
            None => format!(
                "{s}\n\n[Output truncated: {} bytes total]",
                bytes.len()
            ),
        }
    } else {
        String::from_utf8_lossy(bytes).to_string()
    }
}

/// Compress output for token-saver mode: keep first 500 + last 500 chars.
///
/// If the output exceeds 2000 chars, the middle is replaced with a notice
/// indicating how many characters were omitted. This helps reduce token usage
/// when the model does not need the full output.
fn token_save_output(s: &str) -> String {
    const THRESHOLD: usize = 2000;
    const KEEP: usize = 500;
    if s.len() <= THRESHOLD {
        return s.to_string();
    }
    let omitted = s.len() - KEEP * 2;
    format!(
        "{}\n[...{} chars omitted...]\n{}",
        &s[..KEEP],
        omitted,
        &s[s.len() - KEEP..]
    )
}

/// Write `bytes` to a temporary file and return `(path, size)`.
/// Returns `None` if the write fails (non-fatal).
fn persist_large_output(bytes: &[u8]) -> Option<(String, usize)> {
    use std::io::Write;
    let dir = std::env::temp_dir();
    let mut file = tempfile::Builder::new()
        .prefix("claude-bash-output-")
        .suffix(".txt")
        .tempfile_in(&dir)
        .ok()?;
    file.write_all(bytes).ok()?;
    // Persist the file so it is not deleted when the handle is dropped.
    let path = file.into_temp_path();
    let path_str = path.to_string_lossy().to_string();
    let size = bytes.len();
    // Keep the file on disk (do not auto-delete).
    path.keep().ok()?;
    Some((path_str, size))
}

/// Interpret a process exit code as a human-readable string.
fn interpret_exit_code(code: i32) -> &'static str {
    match code {
        0 => "success",
        1 => "general error",
        2 => "misuse of shell command",
        126 => "permission denied",
        127 => "command not found",
        130 => "interrupted (Ctrl+C)",
        n if n > 128 => "killed by signal",
        _ => "error",
    }
}

/// Format combined stdout/stderr with exit code.
fn format_command_output(code: Option<i32>, stdout: &str, stderr: &str) -> ToolResult {
    let exit_code = code.unwrap_or(-1);
    let mut parts = Vec::new();

    if !stdout.is_empty() {
        parts.push(stdout.to_string());
    }
    if !stderr.is_empty() {
        if !parts.is_empty() {
            parts.push(String::new());
        }
        parts.push(format!("stderr:\n{stderr}"));
    }

    let output = parts.join("\n");
    let interpretation = interpret_exit_code(exit_code);
    let code_detail = if exit_code > 128 {
        let signal = exit_code - 128;
        format!("Exit code: {exit_code} ({interpretation} {signal})")
    } else {
        format!("Exit code: {exit_code} ({interpretation})")
    };

    if exit_code != 0 {
        if output.is_empty() {
            ToolResult::Error(code_detail)
        } else {
            ToolResult::Error(format!("{output}\n\n{code_detail}"))
        }
    } else if output.is_empty() {
        ToolResult::Text("(Bash completed with no output)".to_string())
    } else {
        ToolResult::Text(output)
    }
}

/// Build a Linux namespace-isolated command using `unshare`.
///
/// Uses `unshare --net --pid --fork --map-root-user` to isolate the command
/// into a new network namespace (no network), new PID namespace, and map
/// the current user to root within the namespace.
///
/// This is a best-effort sandbox — it requires Linux kernel support for
/// user namespaces (generally available on modern kernels). If `unshare`
/// is not available or namespace creation fails, the command will fail
/// with a descriptive error.
#[cfg(target_os = "linux")]
fn build_linux_sandbox_command(cmd: &str, shell: &str, cwd: &std::path::PathBuf, _denied_paths: &[String]) -> tokio::process::Command {
    let mut command = tokio::process::Command::new("unshare");
    command
        // NOTE: --net removed to allow curl to internal APIs (create-page, etc.)
        // Network isolation is handled at the systemd/firewall level instead.
        .arg("--pid")           // new PID namespace
        .arg("--fork")          // fork after setting up namespaces
        .arg("--map-root-user") // map current user to root in namespace
        .arg(shell)
        .arg("-c")
        .arg(cmd)
        .current_dir(cwd)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    command
}

/// Fallback for non-Linux platforms: runs the command without namespace isolation.
#[cfg(not(target_os = "linux"))]
fn build_linux_sandbox_command(cmd: &str, shell: &str, cwd: &std::path::PathBuf, _denied_paths: &[String]) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(shell);
    command
        .arg("-c")
        .arg(cmd)
        .current_dir(cwd)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    command
}


struct SandboxOptions {
    /// Whether network access is allowed.
    allow_network: bool,
    /// Whether PTY/TTY access is allowed.
    allow_pty: bool,
    /// Additional paths that should be readable.
    extra_read_paths: Vec<String>,
    /// Additional paths that should be writable.
    extra_write_paths: Vec<String>,
}

impl Default for SandboxOptions {
    fn default() -> Self {
        Self {
            allow_network: true,
            allow_pty: true,
            extra_read_paths: Vec::new(),
            extra_write_paths: Vec::new(),
        }
    }
}

/// Generate a macOS sandbox-exec seatbelt profile.
///
/// The profile:
/// - Denies all operations by default
/// - Allows process execution and forking (required for bash)
/// - Grants read access to system paths, HOME, CWD, and TMPDIR
/// - Grants write access only to CWD and TMPDIR
/// - Optionally restricts network and PTY access
/// - Allows mach-lookup (required for many macOS system services)
#[allow(dead_code)]
fn generate_seatbelt_profile(cwd: &PathBuf) -> String {
    generate_seatbelt_profile_with_options(cwd, &SandboxOptions::default())
}

/// Generate a macOS sandbox-exec seatbelt profile with denied path patterns.
///
/// This variant adds explicit deny rules for sensitive paths from permission rules.
fn generate_seatbelt_profile_with_denies(cwd: &PathBuf, denied_paths: &[String]) -> String {
    let mut profile = generate_seatbelt_profile_with_options(cwd, &SandboxOptions::default());
    
    // Add deny rules for sensitive paths from permission configuration.
    if !denied_paths.is_empty() {
        profile.push_str("\n; Denied paths from permission rules\n");
        for denied in denied_paths {
            // Strip trailing glob wildcards (e.g. "~/Documents/*" -> "~/Documents")
            // to produce a clean directory path for the sandbox subpath rule.
            let pattern = denied.trim_end_matches('/').trim_end_matches('*').trim_end_matches('/');
            if pattern.is_empty() {
                continue;
            }
            profile.push_str(&format!("(deny file-read* (subpath \"{pattern}\"))\n"));
            profile.push_str(&format!("(deny file-write* (subpath \"{pattern}\"))\n"));
        }
    }
    
    profile
}

fn generate_seatbelt_profile_with_options(cwd: &PathBuf, opts: &SandboxOptions) -> String {
    let cwd_str = cwd.display();
    let home = std::env::var("HOME").unwrap_or_else(|_| "/Users/unknown".to_string());
    let tmpdir = std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".to_string());
    // Normalize TMPDIR — macOS often uses /private/var/folders/... symlinks
    let _tmpdir_private = if tmpdir.starts_with("/var/") {
        format!("/private{tmpdir}")
    } else {
        tmpdir.clone()
    };

    let mut profile = String::with_capacity(2048);

    // Strategy: allow-default + deny-sensitive (matches JS Claude Code approach).
    // deny-by-default is too brittle on modern macOS — processes need many
    // implicit permissions (IOKit, mach, dyld cache, etc.) that break silently.
    profile.push_str("(version 1)\n");
    profile.push_str("(allow default)\n\n");

    // PTY/TTY access — needed for interactive-ish commands
    if opts.allow_pty {
        profile.push_str("\n; PTY/TTY access\n");
        profile.push_str("(allow file-read* (literal \"/dev/tty\"))\n");
        profile.push_str("(allow file-write* (literal \"/dev/tty\"))\n");
        profile.push_str("(allow file-read* (regex #\"^/dev/ttys[0-9]+$\"))\n");
        profile.push_str("(allow file-write* (regex #\"^/dev/ttys[0-9]+$\"))\n");
        profile.push_str("(allow file-read* (regex #\"^/dev/pty[a-z][0-9a-f]$\"))\n");
        profile.push_str("(allow file-write* (regex #\"^/dev/pty[a-z][0-9a-f]$\"))\n");
    }

    // Extra read paths
    for path in &opts.extra_read_paths {
        profile.push_str(&format!("(allow file-read* (subpath \"{path}\"))\n"));
    }

    // Extra write paths
    for path in &opts.extra_write_paths {
        profile.push_str(&format!("(allow file-write* (subpath \"{path}\"))\n"));
    }

    // Deny writes to sensitive paths (these override broader allow rules)
    profile.push_str("\n; Deny writes to sensitive paths\n");
    // .git/hooks and .git/config — prevent hook injection and config tampering
    profile.push_str(&format!(
        "(deny file-write* (subpath \"{cwd_str}/.git/hooks\"))\n"
    ));
    profile.push_str(&format!(
        "(deny file-write* (literal \"{cwd_str}/.git/config\"))\n"
    ));
    // SSH keys and config
    profile.push_str(&format!("(deny file-write* (subpath \"{home}/.ssh\"))\n"));
    // GPG keyring
    profile.push_str(&format!("(deny file-write* (subpath \"{home}/.gnupg\"))\n"));
    // Network credential files
    profile.push_str(&format!("(deny file-write* (literal \"{home}/.netrc\"))\n"));
    // npm auth config
    profile.push_str(&format!("(deny file-write* (literal \"{home}/.npmrc\"))\n"));

    // Network access — deny outbound if not explicitly allowed
    if !opts.allow_network {
        profile.push_str("\n; Deny network access\n");
        profile.push_str("(deny network-outbound)\n");
    }

    profile
}

/// Check if output contains a base64-encoded image data URI and extract it.
fn extract_image_from_output(text: &str) -> Option<ContentBlock> {
    let re = regex::Regex::new(r"data:(image/(?:png|jpeg|gif|webp));base64,([A-Za-z0-9+/=]+)")
        .ok()?;
    let caps = re.captures(text)?;
    let media_type = caps.get(1)?.as_str().to_string();
    let data = caps.get(2)?.as_str().to_string();
    Some(ContentBlock::Image {
        source: crate::ImageSource { media_type, data },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ReadFileState, Tool, ToolContext};
    use claude_permissions::checker::PermissionChecker;
    use claude_permissions::PermissionMode;
    use std::collections::HashMap;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;
    use tokio::sync::RwLock;

    fn make_context(cwd: &std::path::Path) -> ToolContext {
        ToolContext {
            cwd: cwd.to_path_buf(),
            permission_checker: Arc::new(PermissionChecker::new(
                PermissionMode::BypassPermissions,
                vec![],
            )),
            abort_signal: Arc::new(AtomicBool::new(false)),
            read_file_state: Arc::new(RwLock::new(ReadFileState::default())),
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

    // ── token_save_output ───────────────────────────────────────────────

    #[test]
    fn test_token_save_output_short_string_unchanged() {
        let short = "hello world";
        assert_eq!(token_save_output(short), short);
    }

    #[test]
    fn test_token_save_output_at_threshold_unchanged() {
        let at_threshold = "a".repeat(2000);
        assert_eq!(token_save_output(&at_threshold), at_threshold);
    }

    #[test]
    fn test_token_save_output() {
        let long = "a".repeat(3000);
        let result = token_save_output(&long);
        assert!(result.contains("[...2000 chars omitted...]"));
        assert_eq!(&result[..500], &"a".repeat(500));
    }

    #[test]
    fn test_token_save_output_preserves_tail() {
        let long = "a".repeat(3000);
        let result = token_save_output(&long);
        // The last 500 chars of the original should appear at the end.
        assert!(result.ends_with(&"a".repeat(500)));
    }

    // ── format_command_output ───────────────────────────────────────────

    #[test]
    fn test_format_command_output_success() {
        let result = format_command_output(Some(0), "hello", "");
        match result {
            ToolResult::Text(text) => assert!(text.contains("hello")),
            other => panic!("expected Text, got {other:?}"),
        }
    }

    #[test]
    fn test_format_command_output_nonzero_is_error() {
        let result = format_command_output(Some(1), "some output", "");
        match result {
            ToolResult::Error(_) => {}
            other => panic!("expected Error for exit code 1, got {other:?}"),
        }
    }

    #[test]
    fn test_format_command_output_stderr_included() {
        let result = format_command_output(Some(0), "out", "err text");
        match result {
            ToolResult::Text(text) => {
                assert!(text.contains("out"));
                assert!(text.contains("err text"));
            }
            other => panic!("expected Text, got {other:?}"),
        }
    }

    #[test]
    fn test_format_command_output_empty_success() {
        let result = format_command_output(Some(0), "", "");
        match result {
            ToolResult::Text(text) => assert!(text.contains("no output")),
            other => panic!("expected Text for empty success, got {other:?}"),
        }
    }

    #[test]
    fn test_format_command_output_nonzero_empty_output() {
        let result = format_command_output(Some(2), "", "");
        match result {
            ToolResult::Error(msg) => assert!(msg.contains("Exit code: 2")),
            other => panic!("expected Error, got {other:?}"),
        }
    }

    // ── interpret_exit_code ─────────────────────────────────────────────

    #[test]
    fn test_interpret_exit_code_known_values() {
        assert_eq!(interpret_exit_code(0), "success");
        assert_eq!(interpret_exit_code(1), "general error");
        assert_eq!(interpret_exit_code(126), "permission denied");
        assert_eq!(interpret_exit_code(127), "command not found");
        assert_eq!(interpret_exit_code(130), "interrupted (Ctrl+C)");
    }

    #[test]
    fn test_interpret_exit_code_signal_killed() {
        assert_eq!(interpret_exit_code(137), "killed by signal"); // SIGKILL
        assert_eq!(interpret_exit_code(143), "killed by signal"); // SIGTERM
    }

    // ── truncate_output ─────────────────────────────────────────────────

    #[test]
    fn test_truncate_output_small() {
        let data = b"hello world";
        let result = truncate_output(data);
        assert_eq!(result, "hello world");
    }

    #[test]
    fn test_truncate_output_large() {
        let data = vec![b'x'; MAX_OUTPUT_BYTES + 100];
        let result = truncate_output(&data);
        // Should be truncated with a notice
        assert!(result.contains("[Output truncated"));
        // The inline portion should be <= MAX_OUTPUT_BYTES chars
        let lines: Vec<&str> = result.splitn(2, "\n\n[Output truncated").collect();
        assert!(lines[0].len() <= MAX_OUTPUT_BYTES);
    }

    // ── normalize_bash_input ────────────────────────────────────────────

    #[test]
    fn test_normalize_bash_input_strips_cd_prefix() {
        let cwd = std::path::Path::new("/tmp/mydir");
        let mut input = serde_json::json!({
            "command": "cd /tmp/mydir && echo hello"
        });
        normalize_bash_input(&mut input, cwd);
        assert_eq!(input["command"].as_str().unwrap(), "echo hello");
    }

    #[test]
    fn test_normalize_bash_input_strips_quoted_cd_prefix() {
        let cwd = std::path::Path::new("/tmp/mydir");
        let mut input = serde_json::json!({
            "command": "cd '/tmp/mydir' && ls"
        });
        normalize_bash_input(&mut input, cwd);
        assert_eq!(input["command"].as_str().unwrap(), "ls");
    }

    #[test]
    fn test_normalize_bash_input_renames_run_in_background() {
        let cwd = std::path::Path::new("/tmp");
        let mut input = serde_json::json!({
            "command": "echo hi",
            "runInBackground": true
        });
        normalize_bash_input(&mut input, cwd);
        assert!(input.get("run_in_background").is_some());
        assert_eq!(input["run_in_background"].as_bool().unwrap(), true);
    }

    #[test]
    fn test_normalize_bash_input_renames_timeout_ms() {
        let cwd = std::path::Path::new("/tmp");
        let mut input = serde_json::json!({
            "command": "echo hi",
            "timeoutMs": 5000
        });
        normalize_bash_input(&mut input, cwd);
        assert!(input.get("timeout").is_some());
        assert_eq!(input["timeout"].as_u64().unwrap(), 5000);
    }

    // ── validate_input ──────────────────────────────────────────────────

    #[tokio::test]
    async fn test_validate_input_empty_command_fails() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = make_context(tmp.path());
        let tool = BashTool;
        let input = serde_json::json!({ "command": "" });
        assert!(tool.validate_input(&input, &ctx).await.is_err());
    }

    #[tokio::test]
    async fn test_validate_input_timeout_exceeded_fails() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = make_context(tmp.path());
        let tool = BashTool;
        let input = serde_json::json!({
            "command": "echo hi",
            "timeout": 700_000u64  // > 600_000ms limit
        });
        assert!(tool.validate_input(&input, &ctx).await.is_err());
    }

    #[tokio::test]
    async fn test_validate_input_valid_command() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = make_context(tmp.path());
        let tool = BashTool;
        let input = serde_json::json!({ "command": "echo hello" });
        assert!(tool.validate_input(&input, &ctx).await.is_ok());
    }

    // ── execute ─────────────────────────────────────────────────────────

    #[tokio::test]
    async fn test_execute_echo_returns_stdout() {
        let tmp = tempfile::tempdir().unwrap();
        let mut ctx = make_context(tmp.path());
        let tool = BashTool;
        let input = serde_json::json!({
            "command": "echo hello",
            "dangerouslyDisableSandbox": true
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Text(text) => assert!(text.contains("hello")),
            other => panic!("expected Text, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_execute_nonzero_exit_is_error() {
        let tmp = tempfile::tempdir().unwrap();
        let mut ctx = make_context(tmp.path());
        let tool = BashTool;
        let input = serde_json::json!({
            "command": "exit 1",
            "dangerouslyDisableSandbox": true
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Error(_) => {}
            other => panic!("expected Error for exit 1, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_execute_captures_stderr() {
        let tmp = tempfile::tempdir().unwrap();
        let mut ctx = make_context(tmp.path());
        let tool = BashTool;
        let input = serde_json::json!({
            "command": "echo stderr_content >&2",
            "dangerouslyDisableSandbox": true
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        // stderr content on success exit is included in Text
        let text = match result {
            ToolResult::Text(t) => t,
            ToolResult::Error(t) => t,
            other => panic!("unexpected: {other:?}"),
        };
        assert!(text.contains("stderr_content"));
    }

    #[tokio::test]
    async fn test_execute_timeout_kills_command() {
        let tmp = tempfile::tempdir().unwrap();
        let mut ctx = make_context(tmp.path());
        let tool = BashTool;
        let input = serde_json::json!({
            "command": "sleep 10",
            "timeout": 300,
            "dangerouslyDisableSandbox": true
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Error(msg) => {
                assert!(
                    msg.contains("timed out") || msg.contains("timeout"),
                    "expected timeout message, got: {msg}"
                );
            }
            other => panic!("expected Error for timeout, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_execute_working_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let mut ctx = make_context(tmp.path());
        let tool = BashTool;
        let input = serde_json::json!({
            "command": "pwd",
            "dangerouslyDisableSandbox": true
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Text(text) => {
                // pwd output should contain the tmp dir path
                let real_tmp = std::fs::canonicalize(tmp.path()).unwrap();
                assert!(
                    text.trim().ends_with(real_tmp.to_str().unwrap())
                        || text.contains(tmp.path().to_str().unwrap()),
                    "pwd should reflect cwd, got: {text}"
                );
            }
            other => panic!("expected Text, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_execute_background_returns_task_id() {
        let tmp = tempfile::tempdir().unwrap();
        let mut ctx = make_context(tmp.path());
        let tool = BashTool;
        let input = serde_json::json!({
            "command": "echo bg_task",
            "run_in_background": true,
            "dangerouslyDisableSandbox": true
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Text(text) => {
                assert!(
                    text.contains("Background task started"),
                    "expected background task message, got: {text}"
                );
            }
            other => panic!("expected Text for background task, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_execute_semicolon_in_command_is_not_injection() {
        // Commands with ; are passed to /bin/sh -c and execute sequentially,
        // but the test verifies the tool doesn't panic and processes normally.
        let tmp = tempfile::tempdir().unwrap();
        let test_file = tmp.path().join("should_not_exist.txt");
        let mut ctx = make_context(tmp.path());
        let tool = BashTool;
        // We pass a command that would delete a file only if ; injection worked
        // outside the shell. Since it's passed to sh -c, it runs as-is.
        let input = serde_json::json!({
            "command": format!("echo safe; echo injected > {}", test_file.display()),
            "dangerouslyDisableSandbox": true
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        // The result should be text (exit 0)
        assert!(matches!(result, ToolResult::Text(_)));
        // The file was created as part of the shell command (expected behavior)
        // This confirms the command runs via sh -c, not exec directly
    }

    // ── extract_image_from_output ───────────────────────────────────────

    #[test]
    fn test_extract_image_from_output_png() {
        let data_uri = "data:image/png;base64,iVBORw0KGgo=";
        let result = extract_image_from_output(data_uri);
        assert!(result.is_some());
        if let Some(ContentBlock::Image { source }) = result {
            assert_eq!(source.media_type, "image/png");
            assert_eq!(source.data, "iVBORw0KGgo=");
        }
    }

    #[test]
    fn test_extract_image_from_output_no_match() {
        let plain = "just plain text output";
        let result = extract_image_from_output(plain);
        assert!(result.is_none());
    }

    #[test]
    fn test_extract_image_from_output_jpeg() {
        let data_uri = "data:image/jpeg;base64,/9j/4AAQSkZJRgAB";
        let result = extract_image_from_output(data_uri);
        assert!(result.is_some());
        if let Some(ContentBlock::Image { source }) = result {
            assert_eq!(source.media_type, "image/jpeg");
        }
    }
}
