//! # claude-config
//!
//! Foundation crate for Claude Code configuration management.
//!
//! This crate provides:
//! - Directory layout management (`dirs`)
//! - 5-tier settings system (`settings`)
//! - File checkpointing / rewind system (`checkpoint`)
//! - Session persistence (`session`)
//! - CLAUDE.md discovery and loading (`claude_md`)
//! - Authentication credential resolution (`auth`)
//! - Auto-memory system (`memory`)
//! - Environment variable handling (`env`)
//! - Model definitions and metadata (`models`)
//!
//! This crate has NO internal workspace dependencies and serves as the
//! foundation layer for all other Claude Code crates.

pub mod auth;
pub mod checkpoint;
pub mod claude_md;
pub mod dirs;
pub mod env;
pub mod memory;
pub mod models;
pub mod plugin;
pub mod session;
pub mod settings;
pub mod state;
pub mod token_manager;

// Re-export key types at crate root for convenience.
pub use auth::{AuthCredential, AuthMethod, OAuthConfig};
pub use token_manager::TokenManager;
pub use checkpoint::{CheckpointManager, FileCheckpoint};
pub use claude_md::{ClaudeMdFile, ClaudeMdType};
pub use dirs::{claude_dir, ensure_dirs, project_dir, session_dir};
pub use env::EnvVars;
pub use memory::{Memory, MemoryIndex, MemoryType};
pub use models::{ModelId, ModelInfo};
pub use plugin::{PluginManifest, PluginManager, PluginPrompt, PluginServer, PluginState, PluginTool};
pub use session::{SessionMessage, SessionMetadata, SessionStore};
pub use settings::{Settings, SettingsManager, SettingsTier};
pub use state::AppState;
