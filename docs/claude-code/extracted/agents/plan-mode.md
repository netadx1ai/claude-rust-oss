# Plan Mode

> Source: Claude Code v2.1.75 bundle, plan mode system

## Overview

Plan mode (`permissionMode: "plan"`) restricts the agent to read-only exploration and planning. The agent cannot execute write operations but can use a special `PlanModeRespond` tool to present plans for user approval.

## How Plan Mode is Activated

1. Via permission mode setting: `--permission-mode plan`
2. Via teammate configuration: `planModeRequired: true`
3. Via environment variable: `CLAUDE_CODE_PLAN_MODE_REQUIRED`
4. Via agent definition: `permissionMode: "plan"`

## Tool Restrictions

In plan mode:
- Write tools (Edit, Write, NotebookEdit, Bash with modifications) are **blocked**
- The `PlanModeRespond` tool is **enabled** (only available in plan mode)
- Read tools (Read, Glob, Grep, Bash read-only) remain available
- The Agent tool is available for spawning read-only subagents

## Elicitation Tool Note (Plan Mode)

The Elicitation tool has a special plan mode instruction:

```
Plan mode note: In plan mode, use this tool to clarify requirements or choose between approaches BEFORE finalizing your plan. Do NOT use this tool to ask "Is my plan ready?" or "Should I proceed?" - use PlanModeRespond for plan approval. IMPORTANT: Do not reference "the plan" in your questions (e.g., "Do you have feedback about the plan?", "Does the plan look good?") because the user cannot see the plan in the UI until you call PlanModeRespond. If you need plan approval, use PlanModeRespond instead.
```

## PlanModeRespond Tool

This tool (referenced as `bk`/`oJ` in the minified code) is the mechanism for presenting plans to the user. It is only available when `permissionMode === "plan"`.

## Plan Agent (Subagent Type)

The built-in `Plan` subagent (see `agents/plan.md`) is a read-only architect agent designed for planning workflows. It uses the `inherit` model and has the same tool restrictions as the Explore agent.

## Notes

- Plan mode is distinct from the Plan subagent -- plan mode is a permission setting, while the Plan agent is a specialized subagent type.
- In plan mode, the main conversation loop uses the `PlanModeRespond` tool instead of allowing direct code edits.
- Plan mode can be combined with teammate configuration to create teams where some agents plan and others execute.
