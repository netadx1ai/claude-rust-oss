# Skill: brief

## Metadata
- **Name**: `brief`
- **Type**: `local-jsx`
- **Description**: Toggle brief-only mode
- **Is Hidden**: `false`
- **Immediate**: `true`
- **Is Enabled**: Controlled by `tengu_kairos_brief_config.enable_slash_command` (feature flag, default `false`)

## Behavior

The `brief` skill is a **local-jsx** (non-prompt) skill. It does NOT send a prompt to the LLM. Instead, it toggles the `isBriefOnly` flag in app state.

### Toggle Logic

1. Reads the current `isBriefOnly` state
2. Inverts it
3. Checks if the Brief tool is enabled for the account (feature gate)
4. If not enabled: logs telemetry, shows "Brief tool is not enabled for your account", returns
5. If enabled: updates app state with the new `isBriefOnly` value
6. Shows either "Brief-only mode enabled" or "Brief-only mode disabled" as a system message

### Telemetry

Emits `tengu_brief_mode_toggled` event with:
- `enabled`: boolean (new state)
- `gated`: boolean (whether feature gate blocked it)
- `source`: "slash_command"

## No LLM Prompt

This skill has no `getPromptForCommand` function and does not inject a prompt into the conversation. It directly modifies app state to toggle brief output mode.
