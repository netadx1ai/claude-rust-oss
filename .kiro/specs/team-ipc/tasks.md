# Tasks: Team IPC (SendMessage + ReadMessages)

## T1 — Rewrite `SendMessageTool.execute()` in `crates/claude-tools/src/team.rs`

Replace JSON envelope with file-based IPC:
```rust
async fn execute(&self, input: serde_json::Value, ctx: &mut ToolContext) -> Result<ToolResult> {
    let to = input["to"].as_str().unwrap_or("");
    let message = input["message"].as_str().unwrap_or("");
    let summary = input.get("summary").and_then(|v| v.as_str()).unwrap_or("");

    let messages_dir = dirs::claude_home().join("messages");
    std::fs::create_dir_all(&messages_dir)?;
    let queue_file = messages_dir.join(format!("{to}.jsonl"));

    let entry = serde_json::json!({
        "from": ctx.session_id,
        "to": to,
        "message": message,
        "summary": summary,
        "timestamp": chrono::Utc::now().to_rfc3339(),
    });

    use std::io::Write as _;
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&queue_file)?;
    writeln!(f, "{}", serde_json::to_string(&entry)?)?;

    Ok(ToolResult::Text(format!("Message sent to '{to}'.")))
}
```

## T2 — Add `ReadMessagesTool` in `crates/claude-tools/src/team.rs`

New tool that reads + drains the queue for the current session:
```rust
pub struct ReadMessagesTool;
// name: "ReadMessages"
// description: "Read pending messages sent to this agent"
// input_schema: {"type":"object","properties":{"clear":{"type":"boolean","description":"Clear messages after reading (default true)"}}}
// execute: read ~/.claude/messages/{session_id}.jsonl, optionally truncate, return as text
```

## T3 — Register `ReadMessagesTool` in `crates/claude-tools/src/lib.rs`
Add `registry.register(Box::new(team::ReadMessagesTool));` in `register_builtin_tools()`.

## T4 — Verify build passes
Run `cargo build` and fix any compilation errors.
