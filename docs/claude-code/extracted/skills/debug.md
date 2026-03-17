# Skill: debug

## Metadata
- **Name**: `debug`
- **Type**: registered via `lw()` (runtime skill registration)
- **Description**: Enable debug logging for this session and help diagnose issues
- **Allowed Tools**: `Read`, `Grep`, `Glob`
- **Argument Hint**: `[issue description]`
- **Disable Model Invocation**: `true` (skill activates debug logging as a side effect)
- **User Invocable**: `true`

## Full Prompt Text

```
# Debug Skill

Help the user debug an issue they're encountering in this current Claude Code session.

[DYNAMIC: If debug logging was just enabled (was OFF before /debug was invoked):]

## Debug Logging Just Enabled

Debug logging was OFF for this session until now. Nothing prior to this /debug invocation was captured.

Tell the user that debug logging is now active at `[DYNAMIC: debug log file path]`, ask them to reproduce the issue, then re-read the log. If they can't reproduce, they can also restart with `claude --debug` to capture logs from startup.

[END DYNAMIC SECTION - only shown if logging was just enabled]

## Session Debug Log

The debug log for the current session is at: `[DYNAMIC: debug log file path, e.g. ~/.claude/debug/<session-id>.txt]`

[DYNAMIC: Either the last 20 lines of the debug log file, or "No debug log exists yet — logging was just enabled." if file doesn't exist, or error message if file can't be read]

For additional context, grep for [ERROR] and [WARN] lines across the full file.

## Issue Description

[DYNAMIC: User's issue description from arguments, OR "The user did not describe a specific issue. Read the debug log and summarize any errors, warnings, or notable issues." if no arguments provided]

## Settings

Remember that settings are in:
* user - [DYNAMIC: path to userSettings, e.g. ~/.claude/settings.json]
* project - [DYNAMIC: path to projectSettings, e.g. .claude/settings.json]
* local - [DYNAMIC: path to localSettings, e.g. .claude/settings.local.json]

## Instructions

1. Review the user's issue description
2. The last 20 lines show the debug file format. Look for [ERROR] and [WARN] entries, stack traces, and failure patterns across the file
3. Consider launching the claude-code-guide subagent to understand the relevant Claude Code features
4. Explain what you found in plain language
5. Suggest concrete fixes or next steps
```

### Dynamic Parts

- **Debug log path**: From `t86()`, typically `~/.claude/debug/<session-id>.txt`
- **Debug log content**: Last 20 lines of the log file (reads up to 64KB from end of file)
- **Debug logging state**: `s8A()` checks if debug logging was already enabled
- **Settings paths**: From `F_()` function for userSettings, projectSettings, localSettings
- **Subagent reference**: `claude-code-guide` agent type for understanding Claude Code internals
