# Requirements: Skill Direct Execution

## Overview

`SkillTool.execute()` currently returns a JSON envelope `{"type":"skill_invoke",...}` that nothing in the current codebase intercepts. It should directly execute the skill via the `claude-skills` registry and return the expanded prompt text.

## User Stories

### US-1: Execute skill from tool call

**As an** AI agent using the Skill tool,
**I want** to invoke a skill by name and receive its expanded prompt,
**So that** I can follow the skill's instructions without host-side interception.

**Acceptance Criteria:**
- [ ] AC-1.1: `SkillTool.execute({skill:"commit"})` returns the commit skill prompt text
- [ ] AC-1.2: `SkillTool.execute({skill:"commit", args:"-m 'fix'"})` returns the prompt with `$ARGUMENTS` substituted
- [ ] AC-1.3: Unknown skill name returns a helpful error: "Skill 'foo' not found. Available: commit, simplify, ..."
- [ ] AC-1.4: If no registry is present in ToolContext, falls back to a built-in registry

## Out of Scope

- Executing embedded `\`\`\`!` bash blocks at tool-call time (keep current behaviour)
- Adding new skills
- Changing the skill frontmatter format

## Constraints

- `claude-tools` crate must add `claude-skills` as a dependency (no circular dep)
- `ToolContext` gets a new `skill_registry: Option<Arc<SkillRegistry>>` field
- Default (None) → fall back to `register_builtin_skills()` inside the tool
