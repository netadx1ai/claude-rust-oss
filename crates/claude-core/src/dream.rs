//! Auto-Dream: background memory consolidation.
//!
//! Between-session background process that reviews recent sessions and
//! consolidates file-based memories. Fires after main-thread agent turns
//! when enough time/sessions have elapsed.
//!
//! JS parity: v2.1.81 modules/28-auto-dream.js

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{bail, Result};
use tracing::{debug, info};

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

/// Lock file placed in the memory directory.
const CONSOLIDATE_LOCK_FILE: &str = ".consolidate-lock";
/// Lock is stale after 1 hour.
const LOCK_STALENESS_MS: u64 = 3_600_000;
/// Minimum 10 minutes between scan attempts (in-memory throttle).
const SCAN_THROTTLE_MS: u64 = 600_000;
/// Default minimum hours since last dream.
const DEFAULT_MIN_HOURS: f64 = 24.0;
/// Default minimum sessions since last dream.
const DEFAULT_MIN_SESSIONS: usize = 5;
/// Maximum turns the dream sub-agent can take.
pub const MAX_DREAM_TURNS: usize = 30;
/// MEMORY.md max lines.
const MEMORY_INDEX_MAX_LINES: usize = 200;

// ---------------------------------------------------------------------------
// DreamConfig
// ---------------------------------------------------------------------------

/// Configuration for auto-dream, typically sourced from feature flags.
#[derive(Debug, Clone)]
pub struct DreamConfig {
    /// Minimum hours since last consolidation before another can fire.
    pub min_hours: f64,
    /// Minimum sessions since last consolidation.
    pub min_sessions: usize,
}

impl Default for DreamConfig {
    fn default() -> Self {
        Self {
            min_hours: DEFAULT_MIN_HOURS,
            min_sessions: DEFAULT_MIN_SESSIONS,
        }
    }
}

// ---------------------------------------------------------------------------
// DreamTrigger
// ---------------------------------------------------------------------------

/// Manages the auto-dream trigger state.
///
/// Shared (via `Arc`) across the agent loop. The `maybe_fire()` method is
/// called after each main-thread turn; it applies the 5-gate check and
/// spawns the dream task if eligible.
pub struct DreamTrigger {
    /// Timestamp (ms since epoch) of the last scan attempt (in-memory throttle).
    last_scan_ms: AtomicU64,
    /// Configuration (min_hours, min_sessions).
    config: DreamConfig,
    /// Path to the memory directory.
    memory_dir: PathBuf,
}

impl DreamTrigger {
    pub fn new(memory_dir: PathBuf, config: DreamConfig) -> Self {
        Self {
            last_scan_ms: AtomicU64::new(0),
            config,
            memory_dir,
        }
    }

    /// Check all 5 gates and spawn the dream task if eligible.
    ///
    /// This is designed to be called from `tokio::spawn` — it is non-blocking
    /// relative to the main agent loop.
    pub async fn maybe_fire(
        &self,
        is_remote_session: bool,
        auto_memory_enabled: bool,
        dream_enabled: bool,
    ) -> Result<bool> {
        // Gate 1: Not a remote/kairos session, auto-memory on, dream enabled.
        if is_remote_session || !auto_memory_enabled || !dream_enabled {
            return Ok(false);
        }

        // Gate 2: In-memory throttle (10 min between scan attempts).
        let now_ms = now_epoch_ms();
        let last = self.last_scan_ms.load(Ordering::Relaxed);
        if now_ms.saturating_sub(last) < SCAN_THROTTLE_MS {
            return Ok(false);
        }
        self.last_scan_ms.store(now_ms, Ordering::Relaxed);

        // Gate 3: Enough time since last dream.
        let lock = ConsolidateLock::new(self.memory_dir.join(CONSOLIDATE_LOCK_FILE));
        let last_dream_ms = lock.read_last().await;
        let hours_since = (now_ms.saturating_sub(last_dream_ms)) as f64 / 3_600_000.0;
        if hours_since < self.config.min_hours {
            debug!(
                "dream: only {:.1}h since last (need {:.1}h)",
                hours_since, self.config.min_hours
            );
            return Ok(false);
        }

        // Gate 4: Enough sessions since last dream.
        let sessions_since = count_sessions_since(&self.memory_dir, last_dream_ms).await;
        if sessions_since < self.config.min_sessions {
            debug!(
                "dream: only {} sessions since last (need {})",
                sessions_since, self.config.min_sessions
            );
            return Ok(false);
        }

        // Gate 5: Acquire lock.
        if !lock.try_acquire().await? {
            debug!("dream: lock held by another process");
            return Ok(false);
        }

        info!(
            "dream: firing ({}h since last, {} sessions)",
            hours_since as u32, sessions_since
        );

        // The actual dream execution is done by the caller (agent loop) which
        // spawns a sub-agent with the dream prompt and permission sandbox.
        // We return true to signal that the dream should execute.
        Ok(true)
    }

    /// Memory directory path.
    pub fn memory_dir(&self) -> &Path {
        &self.memory_dir
    }

    /// Get the consolidate lock for external use (e.g., rollback on failure).
    pub fn lock(&self) -> ConsolidateLock {
        ConsolidateLock::new(self.memory_dir.join(CONSOLIDATE_LOCK_FILE))
    }
}

// ---------------------------------------------------------------------------
// ConsolidateLock
// ---------------------------------------------------------------------------

/// PID-based file lock with mtime tracking.
///
/// - Content: PID of holding process
/// - Mtime: timestamp of last successful dream
/// - CAS: write PID, re-read to verify ownership
/// - Staleness: 1 hour (if lock older + PID dead, steal it)
pub struct ConsolidateLock {
    path: PathBuf,
}

impl ConsolidateLock {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// Read the mtime of the lock file as epoch ms.
    /// Returns 0 if the file doesn't exist.
    pub async fn read_last(&self) -> u64 {
        match tokio::fs::metadata(&self.path).await {
            Ok(meta) => meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0),
            Err(_) => 0,
        }
    }

    /// Try to acquire the lock using compare-and-swap semantics.
    ///
    /// 1. Write our PID to the file.
    /// 2. Re-read to verify we hold it.
    /// 3. If another PID holds it and is alive and lock is not stale, fail.
    pub async fn try_acquire(&self) -> Result<bool> {
        let our_pid = std::process::id().to_string();

        // Check if lock exists and is held by a live process.
        if let Ok(content) = tokio::fs::read_to_string(&self.path).await {
            let held_pid: u32 = content.trim().parse().unwrap_or(0);
            if held_pid != 0 && is_pid_alive(held_pid) {
                // Check staleness.
                let age_ms = self.age_ms().await;
                if age_ms < LOCK_STALENESS_MS {
                    return Ok(false); // Lock is held and not stale.
                }
                debug!("dream: stealing stale lock from PID {held_pid}");
            }
        }

        // Write our PID.
        if let Some(parent) = self.path.parent() {
            tokio::fs::create_dir_all(parent).await.ok();
        }
        tokio::fs::write(&self.path, &our_pid).await?;

        // CAS: re-read to verify we hold it.
        let readback = tokio::fs::read_to_string(&self.path).await?;
        if readback.trim() != our_pid {
            return Ok(false); // Another process won the race.
        }

        Ok(true)
    }

    /// Release the lock by updating mtime (marks successful completion).
    pub async fn release_success(&self) -> Result<()> {
        // Touch the file to update mtime (marks last successful dream time).
        let our_pid = std::process::id().to_string();
        tokio::fs::write(&self.path, &our_pid).await?;
        Ok(())
    }

    /// Rollback: restore old mtime so next attempt isn't delayed.
    pub async fn rollback(&self, _original_mtime_ms: u64) -> Result<()> {
        // On failure, remove the lock file so it doesn't block future attempts.
        tokio::fs::remove_file(&self.path).await.ok();
        Ok(())
    }

    async fn age_ms(&self) -> u64 {
        let now = now_epoch_ms();
        let mtime = self.read_last().await;
        now.saturating_sub(mtime)
    }
}

// ---------------------------------------------------------------------------
// Dream prompt
// ---------------------------------------------------------------------------

/// Build the system prompt for the dream sub-agent.
///
/// The prompt instructs the model to consolidate memories in 4 phases.
pub fn dream_system_prompt(memory_dir: &Path) -> String {
    format!(
        r#"You are a memory consolidation agent. Your job is to review recent session transcripts and organize the file-based memory system.

## Memory directory
{memory_dir}

## Process (4 phases)

### Phase 1: Orient
- List the memory directory contents
- Read MEMORY.md (the index file)
- Skim existing topic files to understand current state

### Phase 2: Gather signal
- Use Bash (read-only: grep, cat, head, tail, find, ls) to scan recent session transcript files
- Look for: decisions made, corrections given, new project context, user preferences, important patterns

### Phase 3: Consolidate
- Merge duplicate or overlapping memories
- Update topic files with new information from sessions
- Create new topic files for genuinely new themes
- Convert any relative dates to absolute dates
- Remove stale or incorrect information

### Phase 4: Prune and index
- Update MEMORY.md to reflect current topic files
- Keep MEMORY.md under {max_lines} lines (it gets truncated beyond that)
- Remove topic files that are no longer relevant
- Ensure every topic file has proper frontmatter (name, description, type)

## Rules
- Only modify files within the memory directory
- Use Read for any file, but Edit/Write only within {memory_dir}
- Bash commands must be read-only (grep, cat, find, head, tail, ls, wc)
- Do not create files outside the memory directory
- Be conservative: only consolidate what you're confident about"#,
        memory_dir = memory_dir.display(),
        max_lines = MEMORY_INDEX_MAX_LINES,
    )
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn is_pid_alive(pid: u32) -> bool {
    // Check /proc/{pid} on Linux or use kill -0 via command on macOS/Unix.
    #[cfg(unix)]
    {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(true)
    }
    #[cfg(not(unix))]
    {
        true // Conservative: assume alive on non-Unix.
    }
}

/// Count the number of session transcript files newer than `since_ms`.
async fn count_sessions_since(memory_dir: &Path, since_ms: u64) -> usize {
    // Session transcripts are stored in the parent .claude directory.
    let claude_dir = memory_dir
        .parent()
        .unwrap_or(memory_dir);
    let sessions_dir = claude_dir.join("projects");

    // Walk looking for session JSONL files.
    let mut count = 0;
    if let Ok(mut entries) = tokio::fs::read_dir(&sessions_dir).await {
        while let Ok(Some(entry)) = entries.next_entry().await {
            if let Ok(meta) = entry.metadata().await {
                let mtime_ms = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                if mtime_ms > since_ms {
                    count += 1;
                }
            }
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dream_config_defaults() {
        let config = DreamConfig::default();
        assert_eq!(config.min_hours, 24.0);
        assert_eq!(config.min_sessions, 5);
    }

    #[test]
    fn dream_prompt_contains_phases() {
        let prompt = dream_system_prompt(Path::new("/tmp/memory"));
        assert!(prompt.contains("Phase 1: Orient"));
        assert!(prompt.contains("Phase 2: Gather signal"));
        assert!(prompt.contains("Phase 3: Consolidate"));
        assert!(prompt.contains("Phase 4: Prune and index"));
        assert!(prompt.contains("/tmp/memory"));
    }

    #[tokio::test]
    async fn lock_acquire_release() {
        let tmp = tempfile::tempdir().unwrap();
        let lock = ConsolidateLock::new(tmp.path().join(".consolidate-lock"));

        // Should acquire.
        assert!(lock.try_acquire().await.unwrap());
        // Release.
        lock.release_success().await.unwrap();
        // Mtime should be recent.
        let last = lock.read_last().await;
        assert!(last > 0);
    }
}
