//! Loop skill - runs tasks at recurring intervals.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

use crate::types::{Skill, SkillSource, SkillType};

/// Returns the built-in loop skill with executable workflow.
pub fn loop_skill() -> Skill {
    Skill {
        name: "loop".to_string(),
        description: "Run a recurring task at intervals".to_string(),
        allowed_tools: vec![
            "Bash".to_string(),
            "Read".to_string(),
        ],
        argument_hint: Some("<interval> <command>".to_string()),
        when_to_use: Some(
            "When the user wants to run a command repeatedly at intervals".to_string(),
        ),
        model: None,
        user_invocable: true,
        source: SkillSource::Builtin,
        skill_type: SkillType::Local,
        is_enabled: true,
        paths: vec![],
        prompt: LOOP_PROMPT.to_string(),
        source_dir: None,
        disable_model_invocation: false,
        hooks: None,
        context: None,
        agent: None,
        version: None,
        tool_budget_tokens: None,
        content_hash: None,
    }
}

const LOOP_PROMPT: &str = r#"# Loop Skill

Runs a command or prompt at recurring intervals.

## Argument Format
`<interval> <command_or_prompt>`

Examples:
- `/loop 5m /commit` — commit every 5 minutes
- `/loop 10s cargo test` — run tests every 10 seconds
- `/loop 1h check deploy status` — check deploy hourly

## Interval Parsing
- `Ns` or `Nsec` — seconds
- `Nm` or `Nmin` — minutes
- `Nh` or `Nhr` — hours

## Arguments
$ARGUMENTS
"#;

/// Result of starting a loop task.
#[derive(Debug, Clone)]
pub struct LoopResult {
    /// The task ID for tracking.
    pub task_id: String,
    /// The interval in seconds.
    pub interval_secs: u64,
    /// The command being run.
    pub command: String,
    /// Status message.
    pub status: String,
}

/// Parse interval string into Duration.
///
/// Supports formats:
/// - `5s`, `5sec` — seconds
/// - `5m`, `5min` — minutes
/// - `5h`, `5hr` — hours
/// - Plain number — defaults to minutes
pub fn parse_interval(interval_str: &str) -> Result<Duration> {
    let s = interval_str.trim().to_lowercase();
    
    // Try to extract number and unit
    let (num_str, unit) = if s.ends_with("sec") || s.ends_with("s") {
        let num = s.trim_end_matches(|c: char| !c.is_numeric());
        (num, "s")
    } else if s.ends_with("min") || s.ends_with("m") {
        let num = s.trim_end_matches(|c: char| !c.is_numeric());
        (num, "m")
    } else if s.ends_with("hr") || s.ends_with("h") {
        let num = s.trim_end_matches(|c: char| !c.is_numeric());
        (num, "h")
    } else {
        // Plain number - default to minutes
        (s.as_str(), "m")
    };
    
    let num: u64 = num_str.parse()
        .with_context(|| format!("Invalid interval number: {}", num_str))?;
    
    let duration = match unit {
        "s" => Duration::from_secs(num),
        "m" => Duration::from_secs(num * 60),
        "h" => Duration::from_secs(num * 3600),
        _ => Duration::from_secs(num * 60),
    };
    
    // Validate reasonable bounds (1 second to 24 hours)
    if duration < Duration::from_secs(1) {
        anyhow::bail!("Interval must be at least 1 second");
    }
    if duration > Duration::from_secs(24 * 3600) {
        anyhow::bail!("Interval must be at most 24 hours");
    }
    
    Ok(duration)
}

/// Parse loop arguments into interval and command.
pub fn parse_loop_args(args: &str) -> Result<(Duration, String)> {
    let args = args.trim();
    
    if args.is_empty() {
        // Default: 10 minute interval, no command
        return Ok((Duration::from_secs(600), String::new()));
    }
    
    // Check if starts with slash command
    if args.starts_with('/') {
        // It's a slash command with default interval
        return Ok((Duration::from_secs(600), args.to_string()));
    }
    
    // Split into interval and command
    let mut parts = args.splitn(2, ' ');
    let interval_str = parts.next().context("No interval provided")?;
    let command = parts.next().unwrap_or("").to_string();
    
    let interval = parse_interval(interval_str)?;
    
    Ok((interval, command))
}

/// Execute the loop skill workflow.
///
/// This starts a background tokio task that runs the command at the specified
/// interval. It returns immediately with a `LoopResult` and an
/// `mpsc::Receiver<IterationResult>` channel through which each iteration's
/// output is delivered.
///
/// The background task honours the `abort_flag`: setting it to `true` (or
/// dropping the receiver) will stop the loop. The loop also stops after 3
/// consecutive failures as a safety measure.
pub fn execute_loop(
    cwd: &Path,
    args: &str,
    abort_flag: Option<Arc<AtomicBool>>,
) -> Result<(LoopResult, mpsc::Receiver<IterationResult>)> {
    let (interval, command) = parse_loop_args(args)?;

    if command.is_empty() {
        anyhow::bail!("No command specified. Usage: /loop <interval> <command>");
    }

    // Generate task ID
    let task_id = format!("loop-{}", chrono::Utc::now().timestamp());

    tracing::info!("Starting loop task {} with interval {:?}", task_id, interval);

    let interval_secs = interval.as_secs();
    let interval_display = format_duration(interval);

    // Channel for streaming iteration results back to the caller.
    let (tx, rx) = mpsc::channel::<IterationResult>(32);

    // Prepare values for the spawned task.
    let abort = abort_flag.unwrap_or_else(|| Arc::new(AtomicBool::new(false)));
    let cwd_owned: PathBuf = cwd.to_path_buf();
    let cmd = command.clone();

    tokio::spawn(async move {
        let mut iteration: u32 = 0;
        let mut consecutive_failures: u32 = 0;

        loop {
            // Check abort before each iteration.
            if abort.load(Ordering::Relaxed) {
                tracing::info!("[loop] Aborted by user after {} iterations", iteration);
                break;
            }

            iteration += 1;

            let result = run_loop_iteration(&cwd_owned, &cmd, iteration);

            match &result {
                Ok(res) if res.success => {
                    consecutive_failures = 0;
                }
                Ok(_) => {
                    consecutive_failures += 1;
                }
                Err(_) => {
                    consecutive_failures += 1;
                }
            }

            // Forward the result through the channel. If the receiver has
            // been dropped the send will fail and we stop the loop.
            if let Ok(res) = result {
                if tx.send(res).await.is_err() {
                    tracing::info!("[loop] Receiver dropped, stopping loop");
                    break;
                }
            }

            // Stop after 3 consecutive failures.
            if consecutive_failures >= 3 {
                tracing::warn!("[loop] Stopping due to 3 consecutive failures");
                break;
            }

            // Sleep for the interval (check abort periodically so we can
            // react faster than the full interval).
            let sleep_chunk = Duration::from_secs(1);
            let mut remaining = interval;
            while remaining > Duration::ZERO {
                if abort.load(Ordering::Relaxed) {
                    tracing::info!("[loop] Aborted during sleep after {} iterations", iteration);
                    return;
                }
                let chunk = remaining.min(sleep_chunk);
                tokio::time::sleep(chunk).await;
                remaining = remaining.saturating_sub(chunk);
            }
        }
    });

    let status = format!(
        "Loop started: running `{}` every {}. Use Ctrl+C to stop.",
        command, interval_display,
    );

    Ok((
        LoopResult {
            task_id,
            interval_secs,
            command,
            status,
        },
        rx,
    ))
}

/// Human-readable duration formatting (e.g. "5m", "1h", "30s").
fn format_duration(d: Duration) -> String {
    let secs = d.as_secs();
    if secs >= 3600 && secs % 3600 == 0 {
        format!("{}h", secs / 3600)
    } else if secs >= 60 && secs % 60 == 0 {
        format!("{}m", secs / 60)
    } else {
        format!("{}s", secs)
    }
}

/// Run a loop iteration.
fn run_loop_iteration(
    cwd: &Path,
    command: &str,
    iteration: u32,
) -> Result<IterationResult> {
    let start = std::time::Instant::now();
    
    let output = std::process::Command::new("sh")
        .arg("-c")
        .arg(command)
        .current_dir(cwd)
        .output()?;
    
    let duration = start.elapsed();
    
    Ok(IterationResult {
        iteration,
        success: output.status.success(),
        duration,
        stdout: String::from_utf8_lossy(&output.stdout).to_string(),
        stderr: String::from_utf8_lossy(&output.stderr).to_string(),
    })
}

/// Result of a single loop iteration.
#[derive(Debug, Clone)]
pub struct IterationResult {
    /// The iteration number (1-based).
    pub iteration: u32,
    /// Whether the command succeeded.
    pub success: bool,
    /// How long the command took.
    pub duration: Duration,
    /// Standard output.
    pub stdout: String,
    /// Standard error.
    pub stderr: String,
}

/// Run the loop until aborted or max iterations reached.
pub fn run_loop_until_complete(
    cwd: &Path,
    command: &str,
    interval: Duration,
    max_iterations: Option<u32>,
    abort_flag: Arc<AtomicBool>,
) -> Result<LoopSummary> {
    let max_iterations = max_iterations.unwrap_or(100);
    let mut iterations = Vec::new();
    let mut consecutive_failures = 0;
    
    println!("[loop] Starting loop: {} every {:?}", command, interval);
    
    for i in 1..=max_iterations {
        // Check abort
        if abort_flag.load(Ordering::Relaxed) {
            println!("[loop] Aborted by user after {} iterations", i - 1);
            break;
        }
        
        // Print iteration header
        let timestamp = chrono::Local::now().format("%H:%M:%S");
        println!("[loop] [iteration {}] [{}]", i, timestamp);
        
        // Run the command
        match run_loop_iteration(cwd, command, i) {
            Ok(result) => {
                if result.success {
                    consecutive_failures = 0;
                    println!(
                        "[loop] ✓ Completed in {:.2}s",
                        result.duration.as_secs_f64()
                    );
                } else {
                    consecutive_failures += 1;
                    println!(
                        "[loop] ✗ Failed (failure {}/3): {}",
                        consecutive_failures,
                        result.stderr.lines().next().unwrap_or("unknown error")
                    );
                }
                
                iterations.push(result);
                
                // Stop after 3 consecutive failures
                if consecutive_failures >= 3 {
                    println!("[loop] Stopping due to 3 consecutive failures");
                    break;
                }
            }
            Err(e) => {
                consecutive_failures += 1;
                println!("[loop] ✗ Error: {}", e);
                
                if consecutive_failures >= 3 {
                    println!("[loop] Stopping due to 3 consecutive errors");
                    break;
                }
            }
        }
        
        // Sleep (unless this is the last iteration or aborted)
        if i < max_iterations && !abort_flag.load(Ordering::Relaxed) {
            std::thread::sleep(interval);
        }
    }
    
    Ok(LoopSummary {
        total_iterations: iterations.len(),
        successful_iterations: iterations.iter().filter(|i| i.success).count(),
        failed_iterations: iterations.iter().filter(|i| !i.success).count(),
        total_duration: iterations.iter().map(|i| i.duration).sum(),
    })
}

/// Summary of loop execution.
#[derive(Debug, Clone)]
pub struct LoopSummary {
    /// Total iterations completed.
    pub total_iterations: usize,
    /// Number of successful iterations.
    pub successful_iterations: usize,
    /// Number of failed iterations.
    pub failed_iterations: usize,
    /// Total time spent executing commands.
    pub total_duration: Duration,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_interval_seconds() {
        assert_eq!(parse_interval("5s").unwrap(), Duration::from_secs(5));
        assert_eq!(parse_interval("10sec").unwrap(), Duration::from_secs(10));
        assert_eq!(parse_interval("60s").unwrap(), Duration::from_secs(60));
    }

    #[test]
    fn test_parse_interval_minutes() {
        assert_eq!(parse_interval("5m").unwrap(), Duration::from_secs(300));
        assert_eq!(parse_interval("10min").unwrap(), Duration::from_secs(600));
        assert_eq!(parse_interval("1m").unwrap(), Duration::from_secs(60));
    }

    #[test]
    fn test_parse_interval_hours() {
        assert_eq!(parse_interval("1h").unwrap(), Duration::from_secs(3600));
        assert_eq!(parse_interval("2hr").unwrap(), Duration::from_secs(7200));
    }

    #[test]
    fn test_parse_interval_default_minutes() {
        assert_eq!(parse_interval("10").unwrap(), Duration::from_secs(600));
        assert_eq!(parse_interval("5").unwrap(), Duration::from_secs(300));
    }

    #[test]
    fn test_parse_interval_invalid() {
        assert!(parse_interval("abc").is_err());
        assert!(parse_interval("").is_err());
    }

    #[test]
    fn test_parse_interval_bounds() {
        // Too small
        assert!(parse_interval("0s").is_err());
        
        // Too large (> 24 hours)
        assert!(parse_interval("25h").is_err());
        assert!(parse_interval("100h").is_err());
    }

    #[test]
    fn test_parse_loop_args() {
        let (interval, cmd) = parse_loop_args("5m cargo test").unwrap();
        assert_eq!(interval, Duration::from_secs(300));
        assert_eq!(cmd, "cargo test");
        
        let (interval, cmd) = parse_loop_args("/commit").unwrap();
        assert_eq!(interval, Duration::from_secs(600));
        assert_eq!(cmd, "/commit");
        
        let (interval, cmd) = parse_loop_args("").unwrap();
        assert_eq!(interval, Duration::from_secs(600));
        assert_eq!(cmd, "");
    }
}
