//! Skill execution and argument substitution.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use tracing::debug;

use crate::types::{Skill, SkillType};

/// A content block returned from skill execution.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ContentBlock {
    /// A text content block.
    Text { text: String },
    /// A tool-use request block.
    ToolUse {
        id: String,
        name: String,
        input: serde_json::Value,
    },
}

/// Context provided to skill execution.
#[derive(Debug, Clone)]
pub struct SkillContext {
    /// The current working directory.
    pub cwd: String,
    /// The session ID.
    pub session_id: String,
    /// The skill's source directory (for ${CLAUDE_SKILL_DIR}).
    pub skill_dir: Option<String>,
}

/// Execute a skill with the given arguments and context.
///
/// This performs argument substitution on the skill's prompt template
/// and returns content blocks ready for the conversation.
/// 
/// For Local skills (like /commit), this executes the actual workflow.
/// For Prompt skills, this expands the prompt template.
pub fn execute_skill(skill: &Skill, args: &str, ctx: &SkillContext) -> Result<Vec<ContentBlock>> {
    debug!("Executing skill '{}' with args: {}", skill.name, args);

    // Handle Local skills with direct execution
    if skill.skill_type == SkillType::Local {
        return execute_local_skill(skill, args, ctx);
    }

    // For Prompt skills, expand the template
    let mut prompt = skill.get_prompt(args);

    // Replace environment variables
    prompt = replace_env_vars(&prompt, ctx);

    // Check for embedded bash blocks (```! blocks)
    let blocks = extract_and_execute_bash_blocks(&prompt)?;

    Ok(blocks)
}

/// Execute a Local skill with actual workflow implementation.
fn execute_local_skill(skill: &Skill, args: &str, ctx: &SkillContext) -> Result<Vec<ContentBlock>> {
    match skill.name.as_str() {
        "commit" => {
            // Parse arguments for commit message
            let message = parse_commit_args(args);
            
            // Execute the commit workflow
            let cwd = std::path::Path::new(&ctx.cwd);
            let result = crate::builtin::commit::execute_commit(cwd, message)?;
            
            // Return the result as text
            Ok(vec![ContentBlock::Text {
                text: format!(
                    "✅ Created commit {}\n\n{}\n\nFiles changed: {}",
                    result.commit_hash,
                    result.message,
                    result.files_changed
                ),
            }])
        }
        "loop" => {
            // Execute the loop workflow — spawns a background task and
            // returns immediately. The receiver can be used by the caller
            // to consume iteration results; we drop it here since
            // execute_skill returns only the initial status message.
            let cwd = std::path::Path::new(&ctx.cwd);
            let (result, _rx) = crate::builtin::loop_skill::execute_loop(cwd, args, None)?;

            // Return the result as text
            Ok(vec![ContentBlock::Text {
                text: format!(
                    "Loop task started: {}\n\nCommand: {}\nInterval: every {} seconds\n\n{}",
                    result.task_id,
                    result.command,
                    result.interval_secs,
                    result.status
                ),
            }])
        }
        "batch" => {
            // Return the batch prompt which instructs the model to use the
            // Agent tool with `isolation: "worktree"` and
            // `run_in_background: true`. The actual agent spawning happens
            // via SubagentManager when the model processes the prompt.
            // For programmatic use, call `batch::execute_batch()` (async)
            // or `batch::execute_batch_swarm()` directly.
            let mut prompt = skill.get_prompt(args);
            prompt = replace_env_vars(&prompt, ctx);
            Ok(vec![ContentBlock::Text { text: prompt }])
        }
        "claude-api" => {
            // Build dynamic prompt with embedded SDK docs based on detected language
            let cwd = std::path::Path::new(&ctx.cwd);
            let prompt = crate::builtin::claude_api::build_prompt(cwd, args);
            Ok(vec![ContentBlock::Text { text: prompt }])
        }
        "compact" => {
            // Compact is handled by the agent loop, not here
            Ok(vec![ContentBlock::Text {
                text: "Compaction triggered".to_string(),
            }])
        }
        _ => {
            // Unknown Local skill - fall back to prompt expansion
            let mut prompt = skill.get_prompt(args);
            prompt = replace_env_vars(&prompt, ctx);
            Ok(vec![ContentBlock::Text { text: prompt }])
        }
    }
}

/// Parse commit arguments to extract optional message.
fn parse_commit_args(args: &str) -> Option<&str> {
    // Look for -m or --message flag
    if let Some(pos) = args.find("-m") {
        let after_m = &args[pos + 2..].trim_start();
        if after_m.starts_with('\'') {
            if let Some(end) = after_m[1..].find('\'') {
                return Some(&after_m[1..end + 1]);
            }
        } else if after_m.starts_with('"') {
            if let Some(end) = after_m[1..].find('"') {
                return Some(&after_m[1..end + 1]);
            }
        } else {
            // Single word message
            return Some(after_m.split_whitespace().next().unwrap_or(""));
        }
    }
    
    // No -m flag, use entire args as message if non-empty
    if args.trim().is_empty() {
        None
    } else {
        Some(args.trim())
    }
}

/// Replace skill-specific environment variables in the prompt.
fn replace_env_vars(prompt: &str, ctx: &SkillContext) -> String {
    let mut result = prompt.to_string();

    // Replace ${CLAUDE_SKILL_DIR}
    if let Some(ref skill_dir) = ctx.skill_dir {
        result = result.replace("${CLAUDE_SKILL_DIR}", skill_dir);
    }

    // Replace ${CLAUDE_SESSION_ID}
    result = result.replace("${CLAUDE_SESSION_ID}", &ctx.session_id);

    result
}

/// Extract and process embedded bash blocks (```! blocks).
///
/// Lines inside ```! ... ``` fences are treated as bash commands
/// whose output replaces the block in the prompt.
fn extract_and_execute_bash_blocks(prompt: &str) -> Result<Vec<ContentBlock>> {
    let mut result_text = String::new();
    let mut in_bash_block = false;
    let mut bash_command = String::new();

    for line in prompt.lines() {
        if line.trim_start().starts_with("```!") {
            in_bash_block = true;
            bash_command.clear();
            continue;
        }

        if in_bash_block {
            if line.trim_start().starts_with("```") {
                // Execute the accumulated bash command
                let output = execute_bash_command(&bash_command)
                    .with_context(|| format!("Executing embedded bash: {}", bash_command.trim()))?;
                result_text.push_str(&output);
                result_text.push('\n');
                in_bash_block = false;
                bash_command.clear();
            } else {
                bash_command.push_str(line);
                bash_command.push('\n');
            }
        } else {
            result_text.push_str(line);
            result_text.push('\n');
        }
    }

    Ok(vec![ContentBlock::Text {
        text: result_text.trim_end().to_string(),
    }])
}

/// Execute a bash command and capture its stdout.
fn execute_bash_command(command: &str) -> Result<String> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }

    let output = std::process::Command::new("sh")
        .arg("-c")
        .arg(trimmed)
        .output()
        .with_context(|| format!("Spawning bash command: {}", trimmed))?;

    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();

    if !output.status.success() {
        debug!(
            "Bash command failed (exit {}): stderr={}",
            output.status, stderr
        );
    }

    Ok(stdout)
}

/// Substitute positional arguments into a template string.
///
/// Replaces `$ARGUMENTS` with the full string, `$1`, `$2`, etc. with
/// individual whitespace-delimited tokens.
pub fn substitute_args(template: &str, args: &str) -> String {
    let mut result = template.replace("$ARGUMENTS", args);

    let parts: Vec<&str> = args.split_whitespace().collect();
    for (i, part) in parts.iter().enumerate() {
        let placeholder = format!("${}", i + 1);
        result = result.replace(&placeholder, part);
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Skill, SkillSource, SkillType};

    fn make_skill(prompt: &str) -> Skill {
        Skill {
            name: "test".to_string(),
            description: "Test skill".to_string(),
            allowed_tools: vec![],
            argument_hint: None,
            when_to_use: None,
            model: None,
            user_invocable: true,
            source: SkillSource::Builtin,
            skill_type: SkillType::Prompt,
            is_enabled: true,
            prompt: prompt.to_string(),
            paths: vec![],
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

    fn make_ctx() -> SkillContext {
        SkillContext {
            cwd: "/tmp".to_string(),
            session_id: "sess-001".to_string(),
            skill_dir: None,
        }
    }

    // --- substitute_args ---

    #[test]
    fn substitute_args_replaces_arguments_placeholder() {
        let result = substitute_args("Run $ARGUMENTS here", "my args");
        assert_eq!(result, "Run my args here");
    }

    #[test]
    fn substitute_args_empty_args_replaces_with_empty() {
        let result = substitute_args("Run $ARGUMENTS here", "");
        assert_eq!(result, "Run  here");
    }

    #[test]
    fn substitute_args_multiple_occurrences_all_replaced() {
        let result = substitute_args("$ARGUMENTS and $ARGUMENTS", "hello");
        assert_eq!(result, "hello and hello");
    }

    #[test]
    fn substitute_args_no_placeholder_returns_unchanged() {
        let result = substitute_args("No placeholder text", "ignored");
        assert_eq!(result, "No placeholder text");
    }

    #[test]
    fn substitute_args_positional_substitution() {
        let result = substitute_args("$1 loves $2", "cat fish");
        assert_eq!(result, "cat loves fish");
    }

    #[test]
    fn substitute_args_combined_arguments_and_positional() {
        let result = substitute_args("All: $ARGUMENTS; First: $1", "alpha beta");
        assert_eq!(result, "All: alpha beta; First: alpha");
    }

    // --- SkillContext ---

    #[test]
    fn skill_context_fields_accessible() {
        let ctx = SkillContext {
            cwd: "/workspace".to_string(),
            session_id: "test-session".to_string(),
            skill_dir: Some("/skills".to_string()),
        };
        assert_eq!(ctx.cwd, "/workspace");
        assert_eq!(ctx.session_id, "test-session");
        assert_eq!(ctx.skill_dir.as_deref(), Some("/skills"));
    }

    #[test]
    fn skill_context_skill_dir_optional() {
        let ctx = SkillContext {
            cwd: "/".to_string(),
            session_id: "s".to_string(),
            skill_dir: None,
        };
        assert!(ctx.skill_dir.is_none());
    }

    // --- execute_skill ---

    #[test]
    fn execute_skill_substitutes_arguments() {
        let skill = make_skill("Do $ARGUMENTS please");
        let ctx = make_ctx();
        let result = execute_skill(&skill, "something", &ctx).expect("execute");
        assert_eq!(result.len(), 1);
        match &result[0] {
            ContentBlock::Text { text } => assert_eq!(text, "Do something please"),
            _ => panic!("expected text block"),
        }
    }

    #[test]
    fn execute_skill_no_bash_block_returns_text() {
        let skill = make_skill("Static prompt without bash block");
        let ctx = make_ctx();
        let result = execute_skill(&skill, "", &ctx).expect("execute");
        assert_eq!(result.len(), 1);
        match &result[0] {
            ContentBlock::Text { text } => assert!(text.contains("Static prompt")),
            _ => panic!("expected text block"),
        }
    }

    #[test]
    fn execute_skill_replaces_session_id_env_var() {
        let skill = make_skill("Session: ${CLAUDE_SESSION_ID}");
        let ctx = SkillContext {
            cwd: "/".to_string(),
            session_id: "abc-123".to_string(),
            skill_dir: None,
        };
        let result = execute_skill(&skill, "", &ctx).expect("execute");
        match &result[0] {
            ContentBlock::Text { text } => assert!(text.contains("abc-123")),
            _ => panic!("expected text block"),
        }
    }

    #[test]
    fn execute_skill_replaces_skill_dir_env_var() {
        let skill = make_skill("Dir: ${CLAUDE_SKILL_DIR}");
        let ctx = SkillContext {
            cwd: "/".to_string(),
            session_id: "s".to_string(),
            skill_dir: Some("/my/skills".to_string()),
        };
        let result = execute_skill(&skill, "", &ctx).expect("execute");
        match &result[0] {
            ContentBlock::Text { text } => assert!(text.contains("/my/skills")),
            _ => panic!("expected text block"),
        }
    }

    // --- ContentBlock ---

    #[test]
    fn content_block_text_variant_accessible() {
        let block = ContentBlock::Text { text: "hello".to_string() };
        match block {
            ContentBlock::Text { text } => assert_eq!(text, "hello"),
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn content_block_tool_use_variant_accessible() {
        let block = ContentBlock::ToolUse {
            id: "id1".to_string(),
            name: "Bash".to_string(),
            input: serde_json::json!({"cmd": "ls"}),
        };
        match block {
            ContentBlock::ToolUse { id, name, input } => {
                assert_eq!(id, "id1");
                assert_eq!(name, "Bash");
                assert_eq!(input["cmd"], "ls");
            }
            _ => panic!("wrong variant"),
        }
    }
}
