//! # claude-skills
//!
//! Skill system for Claude Code, providing extensible slash-command capabilities.
//!
//! This crate handles:
//! - Skill type definitions and frontmatter parsing (`types`)
//! - Skill registry for lookup and management (`registry`)
//! - Filesystem-based skill loading (`loader`)
//! - Skill execution with argument substitution (`execution`)
//! - Hook system for lifecycle events (`hooks`)
//! - Built-in skill prompts (`builtin`)

pub mod builtin;
pub mod execution;
pub mod hooks;
pub mod loader;
pub mod registry;
pub mod types;

// Re-export key types at crate root.
pub use execution::{ContentBlock, SkillContext};
pub use hooks::{HookConfig, HookResult, HookRunner, HookType};
pub use loader::{is_skill_active_for_paths, load_all_skills};
pub use registry::{register_builtin_skills, SkillRegistry};
pub use types::{Skill, SkillFrontmatter, SkillSource, SkillType};
