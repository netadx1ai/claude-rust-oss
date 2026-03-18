# Lessons Learned: Rich Tool Prompts & Model Autonomy

## Date: 2026-03-19

## Key Insight

**Tool descriptions are the model's brain.** The #1 factor determining whether an LLM agent acts autonomously vs asks for confirmation on every action is the richness of its tool descriptions — NOT the system prompt, NOT the permission system, NOT the agent loop logic.

## Lessons

### 1. Skeletal tool prompts = cautious model behavior

A 3-line tool description like "Reads a file from the filesystem. Returns text with line numbers." gives the model zero context about:
- When to use this tool vs alternatives
- How to chain it with other tools
- Whether it needs permission or can just proceed
- Edge cases and best practices

The model defaults to its base behavior: ask before acting.

### 2. JS Claude Code's intelligence lives in tool descriptions

The JS version sends 15-80 line descriptions per tool. These contain hundreds of micro-instructions:
- "ALWAYS use Grep for search tasks. NEVER invoke `grep` or `rg` as a Bash command"
- "You can call multiple tools in a single response. It is always better to speculatively perform multiple searches in parallel"
- "When NOT to use the Agent tool: If you want to read a specific file path, use the Read tool"

These instructions eliminate ambiguity → model acts decisively.

### 3. AskUserQuestion needs explicit "when NOT to use" guidance

Without it, the model treats every ambiguity as a reason to ask. The fix:
```
When NOT to use this tool:
- Do NOT ask for confirmation before performing safe, reversible actions
- Do NOT ask which approach to take when there is a clearly best option
- Do NOT ask clarifying questions you can resolve by reading the code
```

### 4. Dead tools create confusion

AskUserQuestion returned JSON that nobody handled. The model called it, got back `{"type":"user_question","question":"..."}`, couldn't parse the response, and entered a confused state. Either wire tools end-to-end or don't expose them.

### 5. The double-ask anti-pattern

When both the system prompt ("ask for confirmation") AND the permission system (approval dialog) gate the same action, users confirm twice. Solution: tool descriptions should tell the model which actions the permission system already gates, so the model doesn't ask redundantly.

### 6. Oneshot channels are the right pattern for blocking tool responses

AskUserQuestion needs to block execution while waiting for user input. Using `tokio::sync::oneshot` stored in a shared `Arc<Mutex<Option<Sender>>>` gives clean pause/resume semantics without complex refactoring of the agent loop.

## Anti-patterns to Avoid

- **Don't** write 3-line tool prompts and expect autonomous behavior
- **Don't** expose tools whose results aren't handled by the UI
- **Don't** have both prompt text AND permission system ask for the same confirmation
- **Don't** add "ask the user" tools without explicit "when NOT to use" guidance

## Metrics

- Before: model asked 3-5 confirmations per task
- After: model acts autonomously on safe operations, only asks for genuinely ambiguous requests
- Tool prompt sizes: 3-6 lines → 8-50 lines (3-10x increase)
- Total prompt size increase: ~2k tokens (negligible vs behavior improvement)
