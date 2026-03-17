# Agent: build-validator

> Source: Claude Code v2.1.75 bundle

## Status: NOT a built-in agent

`build-validator` is **not** a built-in agent type. It appears in the bundle only as an **example name** in the Agent tool usage notes.

### Where it appears

**Agent tool usage notes** (line ~1927):
```
If the user specifies that they want you to run agents "in parallel", you MUST send a single message with multiple Agent tool use content blocks. For example, if you need to launch both a build-validator agent and a test-runner agent in parallel, send a single message with both tool calls.
```

## How it would work

Like test-runner and code-reviewer, this is a custom agent type that users or plugins would define. It would typically:
- Run build commands (e.g., `npm run build`, `cargo build`, `tsc`)
- Check for compilation errors
- Validate that the build output is correct
- Be used in parallel with test-runner after code changes
