//! Skill tool — invoke a skill by name and return its expanded prompt.

use anyhow::{bail, Result};
use async_trait::async_trait;
use claude_skills::{register_builtin_skills, SkillContext, SkillRegistry};

use crate::{Tool, ToolContext, ToolPromptContext, ToolResult};

pub struct SkillTool;

#[async_trait]
impl Tool for SkillTool {
    fn name(&self) -> &str {
        "Skill"
    }

    fn description(&self) -> &str {
        "Invoke a skill or slash command by name and return its expanded prompt"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "Execute a skill within the main conversation.\n\n\
         When users ask you to perform tasks, check if any of the available skills match. \
         Skills provide specialized capabilities and domain knowledge.\n\n\
         When users reference a \"slash command\" or \"/<something>\" (e.g., \"/commit\", \
         \"/review-pr\"), they are referring to a skill. Use this tool to invoke it.\n\n\
         How to invoke:\n\
         - Use this tool with the skill name and optional arguments\n\
         - Examples:\n\
           - `skill: \"pdf\"` - invoke the pdf skill\n\
           - `skill: \"commit\", args: \"-m 'Fix bug'\"` - invoke with arguments\n\
           - `skill: \"review-pr\", args: \"123\"` - invoke with arguments"
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["skill"],
            "properties": {
                "skill": {
                    "type": "string",
                    "description": "The skill name. E.g., \"commit\", \"review-pr\", or \"pdf\""
                },
                "args": {
                    "type": "string",
                    "description": "Optional arguments for the skill"
                }
            }
        })
    }

    fn should_defer(&self) -> bool { true }

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        if input
            .get("skill")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .is_empty()
        {
            bail!("skill is required");
        }
        Ok(())
    }

    async fn execute(
        &self,
        input: serde_json::Value,
        ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        let skill_name = input["skill"].as_str().unwrap_or("").trim().to_string();
        let args = input
            .get("args")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        // Use the registry from context or build a fresh builtin one.
        let builtin_registry;
        let registry: &SkillRegistry = match ctx.skill_registry.as_deref() {
            Some(r) => r,
            None => {
                builtin_registry = register_builtin_skills();
                &builtin_registry
            }
        };

        match registry.get(&skill_name) {
            Some(skill) => {
                let skill_ctx = SkillContext {
                    cwd: ctx.cwd.to_string_lossy().to_string(),
                    session_id: ctx.session_id.clone(),
                    skill_dir: skill.source_dir.clone(),
                };

                let blocks =
                    claude_skills::execution::execute_skill(skill, &args, &skill_ctx)?;

                let text = blocks
                    .iter()
                    .filter_map(|b| match b {
                        claude_skills::ContentBlock::Text { text } => Some(text.as_str()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join("\n");

                Ok(ToolResult::Text(text))
            }
            None => {
                let mut available: Vec<String> = registry
                    .list_invocable()
                    .iter()
                    .map(|s| s.name.clone())
                    .collect();
                available.sort();

                Ok(ToolResult::Error(format!(
                    "Skill '{}' not found. Available skills: {}",
                    skill_name,
                    if available.is_empty() {
                        "(none registered)".to_string()
                    } else {
                        available.join(", ")
                    }
                )))
            }
        }
    }
}
