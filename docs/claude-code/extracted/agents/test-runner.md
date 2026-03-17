# Agent: test-runner

> Source: Claude Code v2.1.75 bundle

## Status: NOT a built-in agent

`test-runner` is **not** a built-in agent type. It appears in the bundle only as an **example name** in the Agent tool description and usage examples.

### Where it appears

1. **Agent tool example agent descriptions** (line ~1869):
```
<example_agent_descriptions>
"test-runner": use this agent after you are done writing code to run tests
"greeting-responder": use this agent to respond to user greetings with a friendly joke
</example_agent_descriptions>
```

2. **Agent tool usage example** (line ~1886-1888):
```
assistant: Uses the Agent tool to launch the test-runner agent
```
After writing code, the assistant is shown launching the test-runner agent to verify tests pass.

3. **Agent tool usage notes** (line ~1927):
```
If the user specifies that they want you to run agents "in parallel", you MUST send a single message with multiple Agent tool use content blocks. For example, if you need to launch both a build-validator agent and a test-runner agent in parallel, send a single message with both tool calls.
```

## How it would work

This is a custom agent type that users or plugins can define. When defined, it would:
- Be listed in the Agent tool's available agent types
- Have its own system prompt, tool restrictions, and model override
- Typically have access to Bash for running test commands
- Be proactively launched after code changes if its `whenToUse` description suggests it
