//! # claude-prompt
//!
//! System prompt assembly pipeline for Claude Code.
//!
//! This crate handles:
//! - Main prompt builder with all sections (`builder`)
//! - Individual prompt sections (`sections`)
//! - System-reminder context injection (`context`)
//! - Git status snapshot (`git_status`)
//! - Deferred tools block (`deferred`)
//! - Thinking/effort configuration (`thinking`)
//! - Prompt caching strategy (`cache`)

pub mod builder;
pub mod cache;
pub mod context;
pub mod deferred;
pub mod git_status;
pub mod sections;
pub mod thinking;

// Re-export key types at crate root.
pub use builder::{MemoryMode, build_system_prompt, PromptBuildParams, SystemPromptBlock};
pub use cache::{CacheControl, CacheScope, CacheableBlock};
pub use context::{build_system_reminder, build_system_reminder_with_options};
pub use deferred::{build_deferred_tools_block, DeferredTool};
pub use git_status::capture_git_status;
pub use thinking::{EffortLevel, ThinkingConfig, ThinkingMode};
