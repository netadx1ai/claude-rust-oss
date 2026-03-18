//! Main system prompt assembly pipeline.
//!
//! This module assembles the full system prompt from its constituent
//! sections, similar to the `x0` function in the JS bundle.

use serde::{Deserialize, Serialize};
use tracing::debug;

use claude_config::{ModelId, Settings};

use crate::sections;

/// A block of the system prompt with optional cache control.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemPromptBlock {
    /// The text content of this block.
    pub text: String,
    /// Cache scope for this block (e.g., "global", "org", or none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_scope: Option<String>,
}

impl SystemPromptBlock {
    /// Create a new prompt block with no cache scope.
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            cache_scope: None,
        }
    }

    /// Create a new prompt block with a cache scope.
    pub fn with_cache(text: impl Into<String>, scope: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            cache_scope: Some(scope.into()),
        }
    }
}

/// Build parameters for the system prompt.
#[derive(Debug, Clone)]
pub struct PromptBuildParams {
    /// Available tool names.
    pub tool_names: Vec<String>,
    /// The model being used.
    pub model: ModelId,
    /// MCP server instructions to include.
    pub mcp_instructions: Vec<String>,
    /// Merged settings.
    pub settings: Settings,
    /// Whether brief mode is enabled.
    pub brief_mode: bool,
    /// Auto-memory content, if any.
    pub auto_memory: Option<String>,
    /// The user's preferred language (e.g., "en", "ja").
    pub language: Option<String>,
    /// Output style override.
    pub output_style: Option<String>,
    /// Scratchpad content.
    pub scratchpad: Option<String>,
    /// Current working directory path (for environment info).
    pub cwd: String,
    /// Whether the cwd is a git repository.
    pub is_git_repo: bool,
    /// Platform name (e.g. "darwin", "linux", "win32").
    pub platform: String,
    /// Shell name (e.g. "zsh", "bash").
    pub shell: String,
    /// OS version string (e.g. "Darwin 25.3.0").
    pub os_version: String,
    /// Whether to include git instructions.
    pub include_git_instructions: bool,
    /// Co-author line for git commits (e.g., "Co-Authored-By: ...").
    pub git_co_author_line: Option<String>,
    /// PR footer text for pull request descriptions.
    pub git_pr_footer: Option<String>,
    /// Whether to include the output efficiency section.
    /// Defaults to `true` (matching the JS `tengu_sotto_voce` feature flag behavior).
    pub sotto_voce: bool,
    /// Fork/resume context: `(source_session_id, summary)`.
    ///
    /// When `Some`, the FRC section is injected into the prompt. Old callers
    /// that don't set this field can use `..Default::default()` or just leave
    /// it as `None`.
    pub fork_context: Option<(String, String)>,
    /// Directory path where MEMORY.md lives (e.g. `~/.claude/memory`).
    ///
    /// Defaults to an empty string, which causes the memory section to use a
    /// generic path placeholder.
    pub memory_dir: String,
    /// Whether a MEMORY.md index file already exists at `memory_dir`.
    ///
    /// When `false` a shorter bootstrap prompt is shown; when `true` the full
    /// read/write guidance is included.
    pub memory_file_exists: bool,
}

/// Assemble ALL sections of the system prompt in order.
///
/// The returned blocks are assembled in this order:
/// 1. Identity (+ security policy)
/// 2. System instructions
/// 3. Coding instructions
/// 4. Executing with care
/// 5. Tool usage
/// 6. Tone/style
/// 7. Output efficiency
/// 8. Auto-memory
/// 9. Language
/// 10. Output style
/// 11. MCP instructions
/// 12. Scratchpad
/// 13. Brief mode
/// 14. Git instructions (commit/PR workflow)
pub fn build_system_prompt(params: &PromptBuildParams) -> Vec<SystemPromptBlock> {
    debug!("Building system prompt for model: {}", params.model);

    let mut blocks = Vec::new();

    // 1. Identity (includes security policy) — always present, globally cached
    blocks.push(SystemPromptBlock::with_cache(
        sections::identity_section(params.output_style.as_deref()),
        "global",
    ));

    // Security is embedded in identity per JS layout; skip if empty
    let sec = sections::security_section();
    if !sec.is_empty() {
        blocks.push(SystemPromptBlock::with_cache(sec, "global"));
    }

    // 1b. Environment info
    {
        // Derive a display name from the model ID for the environment section.
        let model_id_str = params.model.as_str();
        let display_name = claude_config::models::lookup_model(model_id_str)
            .map(|m| m.display_name)
            .unwrap_or_else(|| model_id_str.to_string());

        blocks.push(SystemPromptBlock::new(sections::environment_section(
            &params.cwd,
            params.is_git_repo,
            &params.platform,
            &params.shell,
            &params.os_version,
            &display_name,
            model_id_str,
        )));
    }

    // 2. System instructions
    blocks.push(SystemPromptBlock::with_cache(
        sections::system_section(),
        "global",
    ));

    // 3. Coding instructions
    blocks.push(SystemPromptBlock::with_cache(
        sections::coding_section(),
        "global",
    ));

    // 4. Executing with care
    blocks.push(SystemPromptBlock::with_cache(
        sections::care_section(),
        "global",
    ));

    // 5. Tool usage
    blocks.push(SystemPromptBlock::new(sections::tool_usage_section(
        &params.tool_names,
    )));

    // 6. Tone and style
    blocks.push(SystemPromptBlock::with_cache(
        sections::tone_section(),
        "global",
    ));

    // 7. Output efficiency — gated by CC_FEATURE_EFFICIENCY_SECTION=1 env var
    //    (JS: tengu_sotto_voce feature flag; disabled by default).
    //    The `sotto_voce` field on PromptBuildParams is kept for backward
    //    compatibility but the env var takes precedence.
    let efficiency_enabled = std::env::var("CC_FEATURE_EFFICIENCY_SECTION")
        .map(|v| v == "1")
        .unwrap_or(false)
        || params.sotto_voce;
    if efficiency_enabled {
        blocks.push(SystemPromptBlock::with_cache(
            sections::efficiency_section(),
            "global",
        ));
    }

    // 7b. Summarize tool results — always included (JS parity).
    blocks.push(SystemPromptBlock::new(
        sections::summarize_tool_results_section(),
    ));

    // 7c. Fork/Resume Context — only included when fork_context is provided.
    if let Some((ref source_id, ref summary)) = params.fork_context {
        blocks.push(SystemPromptBlock::new(sections::frc_section(
            source_id, summary,
        )));
    }

    // 8. Auto-memory instructions + content
    blocks.push(SystemPromptBlock::with_cache(
        sections::auto_memory_section(&params.memory_dir, params.memory_file_exists),
        "global",
    ));
    if let Some(ref text) = auto_memory_content_section(&params.auto_memory) {
        blocks.push(SystemPromptBlock::new(text.clone()));
    }

    // 9. Language
    if let Some(ref text) = language_section(&params.language) {
        blocks.push(SystemPromptBlock::new(text.clone()));
    }

    // 10. Output style
    if let Some(ref text) = output_style_section(&params.output_style) {
        blocks.push(SystemPromptBlock::new(text.clone()));
    }

    // 11. MCP instructions
    if let Some(ref text) = mcp_instructions_section(&params.mcp_instructions) {
        blocks.push(SystemPromptBlock::new(text.clone()));
    }

    // 12. Scratchpad
    if let Some(ref text) = scratchpad_section(&params.scratchpad) {
        blocks.push(SystemPromptBlock::new(text.clone()));
    }

    // 13. Brief mode
    if let Some(ref text) = brief_mode_section(params.brief_mode) {
        blocks.push(SystemPromptBlock::new(text.clone()));
    }

    // 14. Git instructions (commit/PR workflow)
    if params.include_git_instructions {
        let git_text = sections::git_instructions_section(
            params.git_co_author_line.as_deref(),
            params.git_pr_footer.as_deref(),
        );
        if !git_text.is_empty() {
            blocks.push(SystemPromptBlock::new(git_text));
        }
    }

    // Gap 6: When CLAUDE_CODE_FORCE_GLOBAL_CACHE=1, mark ALL blocks as globally
    // cached regardless of their individual cache scope setting.
    if std::env::var("CLAUDE_CODE_FORCE_GLOBAL_CACHE")
        .map(|v| v == "1")
        .unwrap_or(false)
    {
        for block in &mut blocks {
            block.cache_scope = Some("global".to_string());
        }
    }

    debug!("Built system prompt with {} blocks", blocks.len());
    blocks
}

/// Generate context-aware tool description appended to static description.
///
/// Mirrors the `nR1()` function in the JS bundle that enriches tool descriptions
/// with environment-specific context such as the current working directory.
pub fn enrich_tool_description(tool_name: &str, base_description: &str, cwd: &str) -> String {
    let mut extra = String::new();

    match tool_name {
        "Bash" => {
            extra.push_str(&format!("\nCurrent working directory: {}", cwd));
        }
        "Glob" | "Grep" | "Read" | "Edit" | "Write" => {
            extra.push_str(&format!("\nProject root: {}", cwd));
        }
        _ => {}
    }

    if extra.is_empty() {
        base_description.to_string()
    } else {
        format!("{}{}", base_description, extra)
    }
}

/// Auto-memory content section (the user's saved memories).
fn auto_memory_content_section(content: &Option<String>) -> Option<String> {
    content.as_ref().map(|memory| {
        format!(
            "# Saved Memories\n\nThe following memories have been saved from previous sessions:\n\n{}",
            memory
        )
    })
}

/// Language preference section.
fn language_section(language: &Option<String>) -> Option<String> {
    language.as_ref().map(|lang| {
        format!(
            "# Language\n\nThe user prefers responses in: {}. Please respond in this language unless the context requires otherwise.",
            lang
        )
    })
}

/// Output style override section.
fn output_style_section(style: &Option<String>) -> Option<String> {
    style.as_ref().map(|s| {
        format!("# Output Style\n\n{}", s)
    })
}

/// MCP instructions section.
fn mcp_instructions_section(instructions: &[String]) -> Option<String> {
    if instructions.is_empty() {
        return None;
    }

    let combined = instructions.join("\n\n");
    Some(format!(
        "# MCP Server Instructions\n\nThe following instructions come from connected MCP servers:\n\n{}",
        combined
    ))
}

/// Scratchpad section.
fn scratchpad_section(content: &Option<String>) -> Option<String> {
    content.as_ref().map(|text| {
        format!("# Scratchpad\n\n{}", text)
    })
}

/// Brief mode section.
fn brief_mode_section(enabled: bool) -> Option<String> {
    if enabled {
        Some(
            "# Brief Mode\n\nBrief mode is enabled. Keep all responses as concise as possible. \
             Omit explanations unless asked. Use short sentences. Skip preambles."
                .to_string(),
        )
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_params() -> PromptBuildParams {
        PromptBuildParams {
            tool_names: vec!["Bash".to_string(), "Read".to_string()],
            model: ModelId::new("claude-opus-4-6"),
            mcp_instructions: vec![],
            settings: Settings::default(),
            brief_mode: false,
            auto_memory: None,
            language: None,
            output_style: None,
            scratchpad: None,
            cwd: "/tmp/test".to_string(),
            is_git_repo: false,
            platform: "darwin".to_string(),
            shell: "zsh".to_string(),
            os_version: "Darwin 25.3.0".to_string(),
            include_git_instructions: true,
            git_co_author_line: None,
            git_pr_footer: None,
            sotto_voce: true,
            fork_context: None,
            memory_dir: String::new(),
            memory_file_exists: false,
        }
    }

    #[test]
    fn build_system_prompt_returns_non_empty_blocks() {
        let params = default_params();
        let blocks = build_system_prompt(&params);
        assert!(!blocks.is_empty(), "should return at least one block");
        for block in &blocks {
            assert!(
                !block.text.is_empty(),
                "every block should have non-empty text"
            );
        }
    }

    #[test]
    fn build_system_prompt_first_block_is_identity() {
        let params = default_params();
        let blocks = build_system_prompt(&params);
        assert!(
            blocks[0].text.contains("software engineering tasks"),
            "first block should be the identity section"
        );
    }

    #[test]
    fn build_system_prompt_includes_git_instructions() {
        let params = default_params();
        let blocks = build_system_prompt(&params);
        let combined: String = blocks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join("\n");
        assert!(combined.contains("Git Safety Protocol"));
    }

    #[test]
    fn build_system_prompt_excludes_git_when_disabled() {
        let mut params = default_params();
        params.include_git_instructions = false;
        let blocks = build_system_prompt(&params);
        let combined: String = blocks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join("\n");
        assert!(!combined.contains("Git Safety Protocol"));
    }

    #[test]
    fn brief_mode_section_returns_some_when_enabled() {
        assert!(brief_mode_section(true).is_some());
        assert!(brief_mode_section(false).is_none());
    }

    #[test]
    fn language_section_returns_some_when_set() {
        assert!(language_section(&Some("ja".to_string())).is_some());
        assert!(language_section(&None).is_none());
    }

    #[test]
    fn mcp_instructions_section_returns_none_when_empty() {
        assert!(mcp_instructions_section(&[]).is_none());
        let result = mcp_instructions_section(&["Do something".to_string()]);
        assert!(result.is_some());
        assert!(result.unwrap().contains("Do something"));
    }
}
