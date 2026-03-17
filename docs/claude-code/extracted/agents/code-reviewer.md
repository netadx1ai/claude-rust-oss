# Agent: code-reviewer

> Source: Claude Code v2.1.75 bundle

## Status: NOT a built-in agent

`code-reviewer` is **not** a built-in agent type. It appears in the bundle only as an **example name** in the Agent tool description and usage examples.

### Where it appears

1. **Agent tool usage example** (line ~1862):
```
user: "Can you get a second opinion on whether this migration is safe?"
assistant: <thinking>I'll ask the code-reviewer agent -- it won't see my analysis, so it can give an independent read.</thinking>
Agent({
  description: "Independent migration review",
  subagent_type: "code-reviewer",
  prompt: "Review migration 0042_user_schema.sql for safety. Context: we're adding a NOT NULL column to a 50M-row table. Existing rows get a backfill default. I want a second opinion on whether the backfill approach is safe under concurrent writes -- I've checked locking behavior but want independent verification. Report: is this safe, and if not, what specifically breaks?"
})
```

2. **Plugin marketplace UI** -- referenced as an example agent type in plugin configuration screens.

## How it would work

If a user defines a custom agent with `agentType: "code-reviewer"` in their project's `.claude/agents/` directory or via a plugin, it would be available as a subagent type. The Agent tool prompt explains:

> When using the Agent tool, specify a subagent_type parameter to select which agent type to use. If omitted, the general-purpose agent is used.

Custom agents are defined via plugin SKILL.md files or agent definition JSON in settings.
