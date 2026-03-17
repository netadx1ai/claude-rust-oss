# Agent: Teammate (Agent Teams)

> Source: Claude Code v2.1.75 bundle, teammate system

## Overview

Teammates are agents spawned as part of the "Agent Teams" (swarm) feature. They can run either as in-process agents or in separate terminal panes (tmux/iTerm2).

## Configuration

Teammates are not a single agent definition but a runtime concept. Each teammate gets:
- An `agentType` of `"teammate"`
- A team name, agent name, and color
- Optional custom agent definition (from user config)
- The `TEAMMATE_SYSTEM_PROMPT_ADDENDUM` appended to their system prompt

## main-session Agent Type

For background sessions spawned via the Agent tool, a special `main-session` type is used:

```js
{
  agentType: "main-session",
  whenToUse: "Main session query",
  source: "userSettings",
  getSystemPrompt: () => ""  // empty -- uses the main thread's system prompt
}
```

## Teammate System Prompt Addendum

This is appended to every teammate's system prompt (`Jx8`):

```
# Agent Teammate Communication

IMPORTANT: You are running as an agent in a team. To communicate with anyone on your team:
- Use the SendMessage tool with `to: "<name>"` to send messages to specific teammates
- Use the SendMessage tool with `to: "*"` sparingly for team-wide broadcasts

Just writing a response in text is not visible to others on your team - you MUST use the SendMessage tool.

The user interacts primarily with the team lead. Your work is coordinated through the task system and teammate messaging.
```

## In-Process Teammate System Prompt Construction

For in-process teammates, the full system prompt is built as follows:

1. Start with the main system prompt (same as main thread: `x0()`)
2. Append `TEAMMATE_SYSTEM_PROMPT_ADDENDUM`
3. If the teammate has a custom agent definition with a system prompt:
   ```
   # Custom Agent Instructions
   [custom system prompt]
   ```
4. If `systemPromptMode` is `"append"`, append the custom system prompt
5. If `systemPromptMode` is `"replace"`, use only the custom system prompt

## Teammate Tools

Default: All tools (`["*"]`) plus team-specific tools:
- `SendMessage` -- send messages to other teammates
- `TaskGet` -- get task details
- `TaskList` -- list tasks
- Additional team tools

If the agent definition specifies tools, those are used but always include:
`SendMessage`, `TaskGet`, `TaskList`, and other team-required tools.

## Teammate Context

Each teammate runs with a `TeammateContext`:
- `agentId` -- unique ID
- `parentSessionId` -- the main session's ID
- `agentName` -- display name
- `teamName` -- team identifier
- `agentColor` -- display color
- `planModeRequired` -- whether plan mode is enforced
- `isTeamLead` -- whether this is the lead agent

## Communication Protocol

- Teammates communicate via a mailbox system (file-based message passing)
- Messages include: `text`, `from`, `color`, `timestamp`, `summary`
- Idle notifications include: `idleReason`, `summary`, `completedTaskId`
- Permission requests are forwarded to the team lead
- Shutdown requests can be sent to gracefully stop teammates

## Notes

- Teammates cannot spawn other teammates (no nested teams).
- The `run_in_background`, `name`, `team_name`, and `mode` parameters are not available in teammate context.
- Teammates auto-compact their conversation when context grows too large.
- Each teammate gets a periodic summary generated for display purposes.
