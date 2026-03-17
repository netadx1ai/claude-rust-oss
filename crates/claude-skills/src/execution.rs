//! Skill execution and argument substitution.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use tracing::debug;

use crate::types::Skill;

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
pub fn execute_skill(skill: &Skill, args: &str, ctx: &SkillContext) -> Result<Vec<ContentBlock>> {
    debug!("Executing skill '{}' with args: {}", skill.name, args);

    let mut prompt = skill.get_prompt(args);

    // Replace environment variables
    prompt = replace_env_vars(&prompt, ctx);

    // Check for embedded bash blocks (```! blocks)
    let blocks = extract_and_execute_bash_blocks(&prompt)?;

    Ok(blocks)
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
