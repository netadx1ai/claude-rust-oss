# Spec-Driven Development Skill (Kiro Method)

## Overview

This skill guides spec-driven development following the Kiro method. It helps create comprehensive specifications **before** implementation, ensuring clarity and reducing rework.

The Kiro method uses a three-document structure for each feature/spec:
- `requirements.md` — User stories and acceptance criteria
- `design.md` — Architecture and implementation approach
- `tasks.md` — Actionable task checklist

## Commands

### `/spec new <name>` — Create new spec

Creates a new spec directory with template files.

**Usage:**
```
/spec new my-feature-name
```

**What it does:**
1. Validates spec name (alphanumeric, dashes, underscores only)
2. Creates `.kiro/specs/<name>/` directory
3. Generates `requirements.md`, `design.md`, and `tasks.md` templates
4. Fails gracefully if spec already exists

**Example:**
```
/spec new user-authentication
```

---

### `/spec list` — List all specs

Shows all existing specs with their completion status.

**Output includes:**
- Spec name
- Completion percentage (based on task checkboxes)
- Files present (requirements, design, tasks)
- Last modified date

---

### `/spec status <name>` — Show spec status

Displays detailed progress for a specific spec.

**Shows:**
- Which files exist
- Acceptance criteria completion (from requirements.md)
- Task completion (from tasks.md)
- Overall completion percentage

---

### `/spec validate <name>` — Validate spec completeness

Checks if a spec is complete enough to start implementation.

**Validates:**
- All three files exist (requirements, design, tasks)
- At least one user story in requirements
- Architecture section in design
- At least one task in tasks.md

---

### `/spec plan <name>` — Generate implementation plan

Extracts tasks from spec for implementation tracking.

**Output:**
- Acceptance criteria as todo items
- Files to be modified (from design.md)
- Implementation steps

---

## Templates

### requirements.md Template

```markdown
# Requirements: <Spec Name>

## Overview

<Describe what this spec covers and why it's needed>

## User Stories

### US-1: <User Story Title>

**As a** <role>,
**I want** <goal>,
**So that** <benefit>.

**Acceptance Criteria:**
- [ ] AC-1.1: <criterion>
- [ ] AC-1.2: <criterion>

## Out of Scope

- <item>

## Constraints

- <constraint>
```

---

### design.md Template

```markdown
# Design: <Spec Name>

## Architecture

```
<ASCII architecture diagram>
```

## Key Functions

### `function_name()`

<Description>

## Files

| File | Change |
|------|--------|
| <path> | <description> |

## Testing Strategy

<Testing approach>
```

---

### tasks.md Template

```markdown
# Tasks: <Spec Name>

## T1 — <Task Title>
- [ ] Subtask 1
- [ ] Subtask 2

## T2 — <Task Title>
- [ ] Subtask 1
```

---

## Workflow

### 1. Start with Requirements

Before writing any code:
1. Run `/spec new <feature-name>`
2. Fill in user stories with clear acceptance criteria
3. Define what's out of scope
4. List constraints

### 2. Design Before Implementing

1. Create architecture diagram (ASCII is fine)
2. List key functions/components
3. Identify files to modify
4. Define testing strategy

### 3. Break into Tasks

1. Create task checklist in tasks.md
2. Each task should be actionable and testable
3. Order tasks logically

### 4. Track Progress

1. Check off tasks as you complete them
2. Use `/spec status <name>` to see progress
3. Update acceptance criteria in requirements.md

### 5. Validate Before Coding

Run `/spec validate <name>` to ensure:
- Requirements are complete
- Design is documented
- Tasks are defined

---

## Example Session

```
# Create new spec for a feature
/spec new mcp-oauth

# Fill in requirements.md with user stories...
# Fill in design.md with architecture...
# Fill in tasks.md with task checklist...

# Validate the spec is complete
/spec validate mcp-oauth

# Check status
/spec status mcp-oauth

# Now start implementation, checking off tasks as you go
```

---

## Best Practices

1. **Write specs first** — Never start coding without a spec
2. **Keep specs small** — One feature per spec, split large specs
3. **Acceptance criteria are tests** — Write them so they're verifiable
4. **Update as you go** — If implementation diverges, update the spec
5. **Use the master plan** — Maintain `_master-plan.md` for tracking multiple specs

---

## Files

- Spec directory: `.kiro/specs/`
- Master plan (optional): `.kiro/specs/_master-plan.md`
- Each spec: `.kiro/specs/<name>/{requirements.md, design.md, tasks.md}`
