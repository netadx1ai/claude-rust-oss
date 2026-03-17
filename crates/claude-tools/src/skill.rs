//! Skill tool — invoke a skill/slash command.
//!
//! Returns a JSON envelope that the host intercepts to look up the skill
//! registry and load the skill prompt.

use crate::{Tool, ToolContext, ToolPromptContext, ToolResult};
use anyhow::{bail, Result};
use async_trait::async_trait;

// ---------------------------------------------------------------------------
// Skill
// ---------------------------------------------------------------------------

pub struct SkillTool;

#[async_trait]
impl Tool for SkillTool {
    fn name(&self) -> &str {
        "Skill"
    }

    fn description(&self) -> &str {
        "Invoke a skill or slash command"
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
           - skill: \"pdf\" - invoke the pdf skill\n\
           - skill: \"commit\", args: \"-m 'Fix bug'\" - invoke with arguments\n\
           - skill: \"review-pr\", args: \"123\" - invoke with arguments"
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
        _ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        let skill = input["skill"].as_str().unwrap_or("").to_string();
        let args = input.get("args").and_then(|v| v.as_str()).map(String::from);

        let request = serde_json::json!({
            "type": "skill_invoke",
            "skill": skill,
            "args": args,
        });

        Ok(ToolResult::Text(
            serde_json::to_string(&request).unwrap_or_default(),
        ))
    }
}
