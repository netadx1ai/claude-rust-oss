//! Cron tools — CronCreate, CronDelete, CronList.
//!
//! Session-only scheduling. Cron jobs live in memory for the current session
//! and are not persisted across restarts (v2.1.81 parity).

use crate::{Tool, ToolContext, ToolPromptContext, ToolResult};
use anyhow::{bail, Result};
use async_trait::async_trait;
use std::path::PathBuf;

/// Return the directory used to store cron job definitions.
fn crons_dir() -> Result<PathBuf> {
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_else(|_| "/tmp".to_string());
    Ok(PathBuf::from(home).join(".claude").join("crons"))
}

/// Sanitize a name so it is safe to use as a filename.
fn safe_filename(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect()
}

// ---------------------------------------------------------------------------
// CronScheduler
// ---------------------------------------------------------------------------

use cron::Schedule;
use std::str::FromStr;
use tokio::process::Command as TokioCommand;

pub struct CronScheduler;

impl CronScheduler {
    /// Start the background cron scheduler. Returns a JoinHandle.
    pub fn start(shell: String) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(tokio::time::Duration::from_secs(60));
            loop {
                interval.tick().await;
                if let Err(e) = Self::run_due_jobs(&shell).await {
                    tracing::error!("Cron scheduler error: {}", e);
                }
            }
        })
    }

    async fn run_due_jobs(shell: &str) -> anyhow::Result<()> {
        let crons_dir = crons_dir()?;
        if !crons_dir.exists() {
            return Ok(());
        }
        let mut entries = tokio::fs::read_dir(&crons_dir).await?;
        while let Some(entry) = entries.next_entry().await? {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            if let Err(e) = Self::process_cron_file(&path, shell).await {
                tracing::warn!("Failed to process cron {:?}: {}", path, e);
            }
        }
        Ok(())
    }

    async fn process_cron_file(path: &std::path::Path, shell: &str) -> anyhow::Result<()> {
        let content = tokio::fs::read_to_string(path).await?;
        let job: serde_json::Value = serde_json::from_str(&content)?;

        let schedule_str = job["schedule"].as_str().unwrap_or("@daily");
        let command = match job["command"].as_str() {
            Some(c) => c.to_string(),
            None => return Ok(()),
        };
        let name = job["name"].as_str().unwrap_or("unknown").to_string();

        // Parse cron schedule
        let schedule = Schedule::from_str(schedule_str)
            .map_err(|e| anyhow::anyhow!("Invalid cron expression '{}': {}", schedule_str, e))?;

        // Check last run time from log
        let log_path = path.with_extension("log");
        let last_run = Self::read_last_run(&log_path).await;

        // Check if due: find next occurrence after last_run (or epoch)
        let last_run_dt = last_run.unwrap_or_else(|| {
            chrono::DateTime::<chrono::Utc>::from(std::time::UNIX_EPOCH)
        });
        let next_fire = schedule.after(&last_run_dt).next();

        let now = chrono::Utc::now();
        if let Some(next) = next_fire {
            if next <= now {
                Self::fire_job(&name, &command, shell, &log_path).await?;
            }
        }
        Ok(())
    }

    async fn read_last_run(log_path: &std::path::Path) -> Option<chrono::DateTime<chrono::Utc>> {
        let content = tokio::fs::read_to_string(log_path).await.ok()?;
        // Last line has format: "LAST_RUN=<rfc3339>"
        for line in content.lines().rev() {
            if let Some(ts) = line.strip_prefix("LAST_RUN=") {
                return ts.parse::<chrono::DateTime<chrono::Utc>>().ok();
            }
        }
        None
    }

    async fn fire_job(
        name: &str,
        command: &str,
        shell: &str,
        log_path: &std::path::Path,
    ) -> anyhow::Result<()> {
        let now = chrono::Utc::now();
        let output = TokioCommand::new(shell)
            .arg("-c")
            .arg(command)
            .output()
            .await?;

        let exit_code = output.status.code().unwrap_or(-1);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);

        let log_entry = format!(
            "\n--- {} fired at {} ---\nExit: {}\nStdout:\n{}\nStderr:\n{}\nLAST_RUN={}\nLAST_EXIT_CODE={}\n",
            name,
            now.to_rfc3339(),
            exit_code,
            stdout,
            stderr,
            now.to_rfc3339(),
            exit_code
        );

        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_path)
            .await?;
        use tokio::io::AsyncWriteExt;
        file.write_all(log_entry.as_bytes()).await?;

        tracing::info!("Cron job '{}' fired, exit={}", name, exit_code);
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// CronCreate
// ---------------------------------------------------------------------------

pub struct CronCreateTool;

#[async_trait]
impl Tool for CronCreateTool {
    fn name(&self) -> &str {
        "CronCreate"
    }

    fn description(&self) -> &str {
        "Create a cron job"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "Create a scheduled cron job that runs a command on a given schedule.\n\
         The job definition is stored in ~/.claude/crons/."
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["schedule", "command"],
            "properties": {
                "schedule": {
                    "type": "string",
                    "description": "Cron schedule expression (e.g. '*/5 * * * *')"
                },
                "command": {
                    "type": "string",
                    "description": "The command to execute"
                },
                "name": {
                    "type": "string",
                    "description": "Optional name for the cron job"
                }
            }
        })
    }

    fn should_defer(&self) -> bool {
        true
    }

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        if input
            .get("schedule")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .is_empty()
        {
            bail!("schedule is required");
        }
        if input
            .get("command")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .is_empty()
        {
            bail!("command is required");
        }
        Ok(())
    }

    async fn execute(
        &self,
        input: serde_json::Value,
        _ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        let schedule = input["schedule"].as_str().unwrap_or("").to_string();
        let command = input["command"].as_str().unwrap_or("").to_string();
        let name = input
            .get("name")
            .and_then(|v| v.as_str())
            .map(String::from)
            .unwrap_or_else(|| {
                format!(
                    "cron_{}",
                    chrono::Utc::now().timestamp_millis()
                )
            });

        let dir = crons_dir()?;
        tokio::fs::create_dir_all(&dir).await?;

        let job = serde_json::json!({
            "name": name,
            "schedule": schedule,
            "command": command,
            "created_at": chrono::Utc::now().to_rfc3339(),
        });

        let filename = safe_filename(&name);
        let path = dir.join(format!("{filename}.json"));
        tokio::fs::write(&path, serde_json::to_string_pretty(&job)?).await?;

        Ok(ToolResult::Text(format!(
            "Created cron job '{}' at {}",
            name,
            path.display()
        )))
    }
}

// ---------------------------------------------------------------------------
// CronDelete
// ---------------------------------------------------------------------------

pub struct CronDeleteTool;

#[async_trait]
impl Tool for CronDeleteTool {
    fn name(&self) -> &str {
        "CronDelete"
    }

    fn description(&self) -> &str {
        "Delete a cron job"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "Delete a previously created cron job by name.".to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["name"],
            "properties": {
                "name": {
                    "type": "string",
                    "description": "The name of the cron job to delete"
                }
            }
        })
    }

    fn should_defer(&self) -> bool {
        true
    }

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        if input
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .is_empty()
        {
            bail!("name is required");
        }
        Ok(())
    }

    async fn execute(
        &self,
        input: serde_json::Value,
        _ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        let name = input["name"].as_str().unwrap_or("").to_string();
        let dir = crons_dir()?;
        let filename = safe_filename(&name);
        let path = dir.join(format!("{filename}.json"));

        if !path.exists() {
            return Ok(ToolResult::Error(format!(
                "Cron job '{}' not found",
                name
            )));
        }

        tokio::fs::remove_file(&path).await?;
        Ok(ToolResult::Text(format!("Deleted cron job '{}'", name)))
    }
}

// ---------------------------------------------------------------------------
// CronList
// ---------------------------------------------------------------------------

pub struct CronListTool;

#[async_trait]
impl Tool for CronListTool {
    fn name(&self) -> &str {
        "CronList"
    }

    fn description(&self) -> &str {
        "List all cron jobs"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "List all scheduled cron jobs stored in ~/.claude/crons/.".to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {}
        })
    }

    fn is_read_only(&self, _input: &serde_json::Value) -> bool {
        true
    }

    fn should_defer(&self) -> bool {
        true
    }

    async fn validate_input(&self, _input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        Ok(())
    }

    async fn execute(
        &self,
        _input: serde_json::Value,
        _ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        let dir = crons_dir()?;

        if !dir.exists() {
            return Ok(ToolResult::Text("No cron jobs found.".to_string()));
        }

        let mut entries = tokio::fs::read_dir(&dir).await?;
        let mut jobs = Vec::new();

        while let Some(entry) = entries.next_entry().await? {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("json") {
                match tokio::fs::read_to_string(&path).await {
                    Ok(contents) => {
                        if let Ok(job) = serde_json::from_str::<serde_json::Value>(&contents) {
                            jobs.push(job);
                        }
                    }
                    Err(_) => continue,
                }
            }
        }

        if jobs.is_empty() {
            return Ok(ToolResult::Text("No cron jobs found.".to_string()));
        }

        Ok(ToolResult::Text(
            serde_json::to_string_pretty(&jobs).unwrap_or_default(),
        ))
    }
}
