# Skill: keybindings-help

## Metadata
- **Name**: `keybindings-help`
- **Type**: registered via `lw()` (runtime skill registration)
- **Description**: Use when the user wants to customize keyboard shortcuts, rebind keys, add chord bindings, or modify ~/.claude/keybindings.json. Examples: "rebind ctrl+s", "add a chord shortcut", "change the submit key", "customize keybindings".
- **Allowed Tools**: `Read`
- **User Invocable**: `false` (auto-triggered by model when relevant)
- **Is Enabled**: Based on `Ck` (likely a feature flag check)

## Full Prompt Text

The prompt is assembled from multiple sections (variables `qHz` through `$Hz`, plus dynamic context):

```
# Keybindings Skill

Create or modify `~/.claude/keybindings.json` to customize keyboard shortcuts.

## CRITICAL: Read Before Write

**Always read `~/.claude/keybindings.json` first** (it may not exist yet). Merge changes with existing bindings — never replace the entire file.

- Use **Edit** tool for modifications to existing files
- Use **Write** tool only if the file does not exist yet

## File Format

```json
{
  "$schema": "https://www.schemastore.org/claude-code-keybindings.json",
  "$docs": "https://code.claude.com/docs/en/keybindings",
  "bindings": [
    {
      "context": "Chat",
      "bindings": {
        "ctrl+e": "chat:externalEditor"
      }
    }
  ]
}
```

Always include the `$schema` and `$docs` fields.

## Keystroke Syntax

**Modifiers** (combine with `+`):
- `ctrl` (alias: `control`)
- `alt` (aliases: `opt`, `option`) — note: `alt` and `meta` are identical in terminals
- `shift`
- `meta` (aliases: `cmd`, `command`)

**Special keys**: `escape`/`esc`, `enter`/`return`, `tab`, `space`, `backspace`, `delete`, `up`, `down`, `left`, `right`

**Chords**: Space-separated keystrokes, e.g. `ctrl+k ctrl+s` (1-second timeout between keystrokes)

**Examples**: `ctrl+shift+p`, `alt+enter`, `ctrl+k ctrl+n`

## Unbinding Default Shortcuts

Set a key to `null` to remove its default binding:

```json
{
  "context": "Chat",
  "bindings": {
    "ctrl+s": null
  }
}
```

## How User Bindings Interact with Defaults

- User bindings are **additive** — they are appended after the default bindings
- To **move** a binding to a different key: unbind the old key (`null`) AND add the new binding
- A context only needs to appear in the user's file if they want to change something in that context

## Common Patterns

### Rebind a key
To change the external editor shortcut from `ctrl+g` to `ctrl+e`:
```json
{
  "context": "Chat",
  "bindings": {
    "ctrl+g": null,
    "ctrl+e": "chat:externalEditor"
  }
}
```

### Add a chord binding
```json
{
  "context": "Global",
  "bindings": {
    "ctrl+k ctrl+t": "app:toggleTodos"
  }
}
```

## Reserved Shortcuts

[DYNAMIC: List of non-rebindable keys with reasons, terminal-reserved keys, and macOS-reserved keys]

## Available Contexts

[DYNAMIC: Table of available keybinding contexts like Global, Chat, Autocomplete, Confirmation, Tabs, Transcript, etc.]

## Available Actions

[DYNAMIC: Table of all available action names with their current bindings and contexts]
```

### User Request

If the user provides arguments, they are appended under:
```
## User Request

[user arguments]
```

### Dynamic Parts

- **Reserved Shortcuts**: Generated from `dF6` (non-rebindable errors), `$V8` (terminal-reserved), `HV8` (macOS-reserved) arrays
- **Available Contexts**: Generated from current keybinding context definitions
- **Available Actions**: Generated from the action registry with current key assignments
