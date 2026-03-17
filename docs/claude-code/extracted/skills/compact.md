# Skill: compact

## Metadata
- **Name**: `compact`
- **Type**: `local`
- **Description**: Clear conversation history but keep a summary in context. Optional: /compact [instructions for summarization]
- **Is Hidden**: `false`
- **Supports Non-Interactive**: `true`
- **Argument Hint**: `<optional custom summarization instructions>`
- **Is Enabled**: `true` (unless `DISABLE_COMPACT` env var is set)

## Behavior

The `compact` skill is a **local** (non-prompt) skill. It does NOT send a prompt to the LLM. Instead, it directly invokes a compaction function that:

1. Runs pre-compact hooks (if configured)
2. Takes the current conversation messages
3. Sends them to the LLM for summarization/compaction, reducing context size while preserving key information
4. Replaces the conversation history with the compacted version
5. Clears internal caches

If the user provides arguments (e.g., `/compact focus on the API changes`), those are passed as custom summarization instructions to guide what the compaction should emphasize or preserve.

### Output

After compaction, the user sees a dimmed message:
```
Compacted (ctrl+o to see full summary)
```

Optionally followed by a user-facing display message and/or a tip.

## No LLM Prompt

This skill has no `getPromptForCommand` function and does not inject a prompt into the conversation. The compaction is handled by internal SDK functions (`reactiveCompactOnPromptTooLong` or `TG6`).
