//! Main system prompt assembly pipeline.
//!
//! This module assembles the full system prompt from its constituent
//! sections, similar to the `x0` function in the JS bundle.

use serde::{Deserialize, Serialize};
use tracing::debug;

use claude_config::{ModelId, Settings};

use crate::sections;

/// Memory backend mode for prompt section selection.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MemoryMode {
    /// File-based auto-memory (MEMORY.md). Default.
    #[default]
    File,
    /// Memorix backend — slim prompt section, per-turn injection.
    Memorix,
}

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
    /// Available skill descriptions for the system prompt.
    ///
    /// Each entry is `(command_with_slash, description)`, e.g.
    /// `("/commit".to_string(), "stage and commit changes")`.
    /// When non-empty, a skill descriptions section is injected into the prompt
    /// so the model knows what slash commands are available.
    pub skill_descriptions: Vec<(String, String)>,
    /// Memory mode: File (default, MEMORY.md) or Memorix (slim prompt, per-turn injection).
    pub memory_mode: MemoryMode,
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
    let model_display_name = {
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
        display_name
    };

    // 1c. Fast mode info — tells the model about /fast toggle
    blocks.push(SystemPromptBlock::new(
        sections::fast_mode_info_section(&model_display_name),
    ));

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

    // 8. Memory instructions — mode-dependent
    match params.memory_mode {
        MemoryMode::File => {
            // File mode: full auto-memory instructions + MEMORY.md content
            blocks.push(SystemPromptBlock::with_cache(
                sections::auto_memory_section(&params.memory_dir, params.memory_file_exists),
                "global",
            ));
            if let Some(text) = auto_memory_content_section(&params.auto_memory) {
                blocks.push(SystemPromptBlock::new(text));
            }
        }
        MemoryMode::Memorix => {
            // Memorix mode: slim prompt (~100 tokens), context injected per-turn
            blocks.push(SystemPromptBlock::with_cache(
                claude_memory::MEMORIX_PROMPT_SECTION.to_string(),
                "global",
            ));
        }
    }

    // 9. Language
    if let Some(text) = language_section(&params.language) {
        blocks.push(SystemPromptBlock::new(text));
    }

    // 10. Output style
    if let Some(text) = output_style_section(&params.output_style) {
        blocks.push(SystemPromptBlock::new(text));
    }

    // 11. MCP instructions
    if let Some(text) = mcp_instructions_section(&params.mcp_instructions) {
        blocks.push(SystemPromptBlock::new(text));
    }

    // 12. Scratchpad
    if let Some(text) = scratchpad_section(&params.scratchpad) {
        blocks.push(SystemPromptBlock::new(text));
    }

    // 13. Brief mode
    if let Some(text) = brief_mode_section(params.brief_mode) {
        blocks.push(SystemPromptBlock::new(text));
    }

    // 14. Skill descriptions — list available skills so the model knows what
    //     slash commands exist and can suggest them.
    if !params.skill_descriptions.is_empty() {
        let skill_text = sections::skill_descriptions_section(&params.skill_descriptions);
        if !skill_text.is_empty() {
            blocks.push(SystemPromptBlock::new(skill_text));
        }
    }

    // 14b. Teammate mode — when enabled, inject collaborative behavior guidance.
    //      Reads from the `settings.teammate_mode` field passed via PromptBuildParams.
    if params.settings.teammate_mode.as_deref() == Some("enabled") {
        blocks.push(SystemPromptBlock::new(
            "You are operating in teammate mode. Behave as a collaborative teammate: \
             proactively suggest improvements, ask clarifying questions when requirements \
             are ambiguous, and communicate your reasoning. Prefer incremental changes \
             with clear explanations over large opaque diffs."
                .to_string(),
        ));
    }

    // 15. Git instructions (commit/PR workflow)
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
        format!(
            "# Scratchpad\n\n\
             IMPORTANT: Always use this scratchpad directory for temporary files instead of /tmp \
             or other system temp directories: {text}\n\n\
             Use this directory for ALL temporary file needs:\n\
             - Storing intermediate results or data during multi-step tasks\n\
             - Writing temporary scripts or configuration files\n\
             - Saving outputs that don't belong in the user's project\n\
             - Creating working files during analysis or processing\n\
             - Any file that would otherwise go to /tmp\n\n\
             Only use /tmp if the user explicitly requests it.\n\n\
             The scratchpad directory is session-specific, isolated from the user's project, \
             and can be used freely without permission prompts."
        )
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
            skill_descriptions: vec![],
            memory_mode: MemoryMode::File,
        }
    }

    // --- build_system_prompt tests ---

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
    fn build_system_prompt_includes_cwd_in_environment_block() {
        let mut params = default_params();
        params.cwd = "/projects/my-app".to_string();
        let blocks = build_system_prompt(&params);
        let combined: String = blocks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join("\n");
        assert!(combined.contains("/projects/my-app"), "prompt should include cwd");
    }

    #[test]
    fn build_system_prompt_includes_shell_in_environment_block() {
        let mut params = default_params();
        params.shell = "fish".to_string();
        let blocks = build_system_prompt(&params);
        let combined: String = blocks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join("\n");
        assert!(combined.contains("fish"), "prompt should include shell name");
    }

    #[test]
    fn build_system_prompt_includes_platform_in_environment_block() {
        let mut params = default_params();
        params.platform = "linux".to_string();
        let blocks = build_system_prompt(&params);
        let combined: String = blocks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join("\n");
        assert!(combined.contains("linux"), "prompt should include platform");
    }

    #[test]
    fn build_system_prompt_with_brief_mode_includes_brief_section() {
        let mut params = default_params();
        params.brief_mode = true;
        let blocks = build_system_prompt(&params);
        let combined: String = blocks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join("\n");
        assert!(combined.contains("Brief Mode"), "brief mode section should be present");
    }

    #[test]
    fn build_system_prompt_without_brief_mode_omits_brief_section() {
        let mut params = default_params();
        params.brief_mode = false;
        let blocks = build_system_prompt(&params);
        let combined: String = blocks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join("\n");
        assert!(!combined.contains("Brief Mode"), "brief mode section should be absent");
    }

    #[test]
    fn build_system_prompt_with_language_includes_language_section() {
        let mut params = default_params();
        params.language = Some("Japanese".to_string());
        let blocks = build_system_prompt(&params);
        let combined: String = blocks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join("\n");
        assert!(combined.contains("Japanese"), "language section should mention the language");
    }

    #[test]
    fn build_system_prompt_with_auto_memory_includes_saved_memories() {
        let mut params = default_params();
        params.auto_memory = Some("User prefers concise responses.".to_string());
        let blocks = build_system_prompt(&params);
        let combined: String = blocks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join("\n");
        assert!(combined.contains("User prefers concise responses."), "saved memory content should appear");
    }

    #[test]
    fn build_system_prompt_with_scratchpad_includes_scratchpad_section() {
        let mut params = default_params();
        params.scratchpad = Some("Work in progress on feature X.".to_string());
        let blocks = build_system_prompt(&params);
        let combined: String = blocks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join("\n");
        assert!(combined.contains("Work in progress on feature X."));
    }

    #[test]
    fn build_system_prompt_with_fork_context_includes_frc_section() {
        let mut params = default_params();
        params.fork_context = Some(("session-abc".to_string(), "Prior summary text.".to_string()));
        let blocks = build_system_prompt(&params);
        let combined: String = blocks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join("\n");
        assert!(combined.contains("session-abc"), "fork context should include source session id");
        assert!(combined.contains("Prior summary text."), "fork context should include summary");
    }

    #[test]
    fn build_system_prompt_with_mcp_instructions_includes_mcp_section() {
        let mut params = default_params();
        params.mcp_instructions = vec!["Use the Slack MCP for notifications.".to_string()];
        let blocks = build_system_prompt(&params);
        let combined: String = blocks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join("\n");
        assert!(combined.contains("Use the Slack MCP for notifications."));
    }

    #[test]
    fn build_system_prompt_identity_block_has_global_cache() {
        let params = default_params();
        let blocks = build_system_prompt(&params);
        assert_eq!(
            blocks[0].cache_scope.as_deref(),
            Some("global"),
            "identity block should have global cache scope"
        );
    }

    #[test]
    fn build_system_prompt_environment_block_has_no_cache() {
        // The environment block (cwd, shell, etc.) is dynamic and should NOT be cached.
        let params = default_params();
        let blocks = build_system_prompt(&params);
        // Find the environment block — it contains the cwd string
        let env_block = blocks.iter().find(|b| b.text.contains("/tmp/test") && b.text.contains("Environment"));
        assert!(env_block.is_some(), "environment block must exist");
        assert!(
            env_block.unwrap().cache_scope.is_none(),
            "environment block should have no cache scope"
        );
    }

    // --- enrich_tool_description tests ---

    #[test]
    fn enrich_tool_description_bash_adds_cwd_context() {
        let result = enrich_tool_description("Bash", "Run shell commands.", "/home/user/project");
        assert!(result.contains("Run shell commands."), "should keep base description");
        assert!(result.contains("/home/user/project"), "should add cwd for Bash");
        assert!(result.contains("Current working directory"), "should label the cwd for Bash");
    }

    #[test]
    fn enrich_tool_description_read_adds_project_root() {
        let result = enrich_tool_description("Read", "Read a file.", "/workspace/myrepo");
        assert!(result.contains("Read a file."), "should keep base description");
        assert!(result.contains("/workspace/myrepo"), "should add cwd for Read");
        assert!(result.contains("Project root"), "should use Project root label for Read");
    }

    #[test]
    fn enrich_tool_description_edit_adds_project_root() {
        let result = enrich_tool_description("Edit", "Edit a file.", "/workspace/myrepo");
        assert!(result.contains("Project root"), "should add project root for Edit");
    }

    #[test]
    fn enrich_tool_description_write_adds_project_root() {
        let result = enrich_tool_description("Write", "Write a file.", "/workspace/myrepo");
        assert!(result.contains("Project root"), "should add project root for Write");
    }

    #[test]
    fn enrich_tool_description_glob_adds_project_root() {
        let result = enrich_tool_description("Glob", "Find files by pattern.", "/workspace/myrepo");
        assert!(result.contains("Project root"), "should add project root for Glob");
    }

    #[test]
    fn enrich_tool_description_grep_adds_project_root() {
        let result = enrich_tool_description("Grep", "Search file contents.", "/workspace/myrepo");
        assert!(result.contains("Project root"), "should add project root for Grep");
    }

    #[test]
    fn enrich_tool_description_unknown_tool_returns_unchanged() {
        let base = "Some tool description.";
        let result = enrich_tool_description("Agent", base, "/home/user");
        assert_eq!(result, base, "unknown tool should return base description unchanged");
    }

    #[test]
    fn enrich_tool_description_mcp_tool_returns_unchanged() {
        let base = "Fetch data from Slack.";
        let result = enrich_tool_description("mcp__slack__send", base, "/home/user");
        assert_eq!(result, base, "MCP tool should return base description unchanged");
    }

    #[test]
    fn enrich_tool_description_preserves_exact_cwd() {
        let cwd = "/very/deep/nested/path/to/project";
        let result = enrich_tool_description("Bash", "desc", cwd);
        assert!(result.contains(cwd), "exact cwd path must appear in enriched description");
    }

    // --- private helper section tests ---

    #[test]
    fn brief_mode_section_returns_some_when_enabled() {
        assert!(brief_mode_section(true).is_some());
        assert!(brief_mode_section(false).is_none());
    }

    #[test]
    fn brief_mode_section_content_mentions_concise() {
        let text = brief_mode_section(true).unwrap();
        assert!(text.contains("concise"), "brief mode section should mention concise");
    }

    #[test]
    fn language_section_returns_some_when_set() {
        assert!(language_section(&Some("ja".to_string())).is_some());
        assert!(language_section(&None).is_none());
    }

    #[test]
    fn language_section_includes_language_value() {
        let text = language_section(&Some("French".to_string())).unwrap();
        assert!(text.contains("French"), "language section should contain the language");
    }

    #[test]
    fn output_style_section_returns_some_when_set() {
        let result = output_style_section(&Some("brief".to_string()));
        assert!(result.is_some());
        assert!(result.unwrap().contains("brief"));
    }

    #[test]
    fn output_style_section_returns_none_when_unset() {
        assert!(output_style_section(&None).is_none());
    }

    #[test]
    fn mcp_instructions_section_returns_none_when_empty() {
        assert!(mcp_instructions_section(&[]).is_none());
        let result = mcp_instructions_section(&["Do something".to_string()]);
        assert!(result.is_some());
        assert!(result.unwrap().contains("Do something"));
    }

    #[test]
    fn mcp_instructions_section_joins_multiple_instructions() {
        let instructions = vec![
            "Use ToolA for X.".to_string(),
            "Use ToolB for Y.".to_string(),
        ];
        let text = mcp_instructions_section(&instructions).unwrap();
        assert!(text.contains("Use ToolA for X."));
        assert!(text.contains("Use ToolB for Y."));
    }

    #[test]
    fn scratchpad_section_returns_some_when_set() {
        let result = scratchpad_section(&Some("My notes here.".to_string()));
        assert!(result.is_some());
        assert!(result.unwrap().contains("My notes here."));
    }

    #[test]
    fn scratchpad_section_returns_none_when_unset() {
        assert!(scratchpad_section(&None).is_none());
    }

    #[test]
    fn auto_memory_content_section_formats_with_header() {
        let result = auto_memory_content_section(&Some("- Prefers tabs.".to_string()));
        assert!(result.is_some());
        let text = result.unwrap();
        assert!(text.contains("Saved Memories"), "should include Saved Memories header");
        assert!(text.contains("Prefers tabs."), "should include memory content");
    }

    #[test]
    fn system_prompt_block_new_has_no_cache_scope() {
        let block = SystemPromptBlock::new("hello");
        assert!(block.cache_scope.is_none());
        assert_eq!(block.text, "hello");
    }

    #[test]
    fn system_prompt_block_with_cache_has_scope() {
        let block = SystemPromptBlock::with_cache("hello", "global");
        assert_eq!(block.cache_scope.as_deref(), Some("global"));
    }
}
