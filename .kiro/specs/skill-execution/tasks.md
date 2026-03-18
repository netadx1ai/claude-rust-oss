# Tasks: Skill Direct Execution

## T1 — Add `claude-skills` to `crates/claude-tools/Cargo.toml`
```toml
claude-skills = { workspace = true }
```

## T2 — Add `skill_registry` to `ToolContext` in `crates/claude-tools/src/lib.rs`
```rust
pub skill_registry: Option<Arc<claude_skills::SkillRegistry>>,
```
Add `use claude_skills::SkillRegistry;` at top. Update all `ToolContext { ... }` construction sites to include `skill_registry: None`.

## T3 — Rewrite `SkillTool.execute()` in `crates/claude-tools/src/skill.rs`
```rust
async fn execute(&self, input: serde_json::Value, ctx: &mut ToolContext) -> Result<ToolResult> {
    let skill_name = input["skill"].as_str().unwrap_or("");
    let args = input.get("args").and_then(|v| v.as_str()).unwrap_or("");

    // Get or build registry
    let builtin;
    let registry: &claude_skills::SkillRegistry = match ctx.skill_registry.as_deref() {
        Some(r) => r,
        None => { builtin = claude_skills::register_builtin_skills(); &builtin }
    };

    match registry.get(skill_name) {
        Some(skill) => {
            let skill_ctx = claude_skills::SkillContext {
                cwd: ctx.cwd.to_string_lossy().to_string(),
                session_id: ctx.session_id.clone(),
                skill_dir: None,
            };
            let blocks = claude_skills::execution::execute_skill(skill, args, &skill_ctx)?;
            let text = blocks.iter().filter_map(|b| match b {
                claude_skills::ContentBlock::Text { text } => Some(text.as_str()),
                _ => None,
            }).collect::<Vec<_>>().join("\n");
            Ok(ToolResult::Text(text))
        }
        None => {
            let available: Vec<&str> = registry.list_invocable().iter().map(|s| s.name.as_str()).collect();
            Ok(ToolResult::Error(format!(
                "Skill '{}' not found. Available: {}",
                skill_name, available.join(", ")
            )))
        }
    }
}
```

## T4 — Verify build passes
Run `cargo build` and fix any compilation errors.
