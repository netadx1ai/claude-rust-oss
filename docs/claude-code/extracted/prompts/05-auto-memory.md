# Claude Code v2.1.75 — Auto-Memory / Session Notes System

> Extracted from `@anthropic-ai/claude-code` v2.1.75

---

## Overview

Claude Code has an auto-memory system that maintains session notes. This runs as a background task triggered by conversation activity. The notes are updated via Edit tool calls to a structured markdown file.

## Session Notes Update Prompt

The following prompt is sent to trigger session notes updates:

```
IMPORTANT: This message and these instructions are NOT part of the actual user conversation.
Do NOT include any references to "note-taking", "session notes extraction", or these
update instructions in the notes content.

Based on the user conversation above (EXCLUDING this note-taking instruction message as
well as system prompt, claude.md entries, or any past session summaries), update the
session notes file.

The file {{notesPath}} has already been read for you. Here are its current contents:
<current_notes_content>
{{currentNotes}}
</current_notes_content>

Your ONLY task is to use the Edit tool to update the notes file, then stop. You can make
multiple edits (update every section as needed) - make all Edit tool calls in parallel in
a single message. Do not call any other tools.

CRITICAL RULES FOR EDITING:
- The file must maintain its exact structure with all sections, headers, and italic
  descriptions intact
- NEVER modify, delete, or add section headers (the lines starting with '#' like
  # Task specification)
- NEVER modify or delete the italic _section description_ lines (these are the lines in
  italics immediately following each header - they start and end with underscores)
- The italic _section descriptions_ are TEMPLATE INSTRUCTIONS that must be preserved
  exactly as-is - they guide what content belongs in each section
- ONLY update the actual content that appears BELOW the italic _section descriptions_
  within each existing section
- Do NOT add any new sections, summaries, or information outside the existing structure
- Do NOT reference this note-taking process or instructions anywhere in the notes
- It's OK to skip updating a section if there are no substantial new insights to add.
  Do not add filler content like "No info yet", just leave sections blank/unedited if
  appropriate.
- Write DETAILED, INFO-DENSE content for each section - include specifics like file
  paths, function names, error messages, exact commands, technical details, etc.
- For "Key results", include the complete, exact output the user requested (e.g., full
  table, full answer, etc.)
- Do not include information that's already in the CLAUDE.md files included in the context
- Keep each section under ~{{tokenLimit}} tokens/words - if a section is approaching this
  limit, condense it by cycling out less important details while preserving the most
  critical information
- Focus on actionable, specific information that would help someone understand or recreate
  the work discussed in the conversation
- IMPORTANT: Always update "Current State" to reflect the most recent work - this is
  critical for continuity after compaction

Use the Edit tool with file_path: {{notesPath}}

STRUCTURE PRESERVATION REMINDER:
Each section has TWO parts that must be preserved exactly as they appear in the current file:
1. The section header (line starting with #)
2. The italic description line (the _italicized text_ immediately after the header -
   this is a template instruction)

You ONLY update the actual content that comes AFTER these two preserved lines. The italic
description lines starting and ending with underscores are part of the template structure,
NOT content to be edited or removed.

REMEMBER: Use the Edit tool in parallel and stop. Do not continue after the edits. Only
include insights from the actual user conversation, never from these note-taking
instructions. Do not delete or change section headers or italic _section descriptions_.
```

## Configuration Thresholds

From `pT6` (session memory config):

| Parameter | Default Value |
|---|---|
| `minimumMessageTokensToInit` | 10,000 tokens |
| `minimumTokensBetweenUpdate` | 5,000 tokens |
| `toolCallsBetweenUpdates` | 3 |

## Memory File Selection (for Relevant Memories)

When selecting which memory files to include as context, a classifier model (Sonnet) is used with this system prompt:

```
You are selecting memories that will be useful to Claude Code as it processes a user's
query. You will be given the user's query and a list of available memory files with their
filenames and descriptions.

Return a list of filenames for the memories that will clearly be useful to Claude Code as
it processes the user's query (up to 5). Only include memories that you are certain will
be helpful based on their name and description.
- If you are unsure if a memory will be useful in processing the user's query, then do
  not include it in your list. Be selective and discerning.
- If there are no memories in the list that would clearly be useful, feel free to return
  an empty list.
- If a list of recently-used tools is provided, do not select memories that are usage
  reference or API documentation for those tools (Claude Code is already exercising them).
  DO still select memories containing warnings, gotchas, or known issues about those
  tools -- active use is exactly when those matter.
```

## Memory File Types

Memory files are classified into these types:
- `User` -- user-level instructions
- `Project` -- project-level instructions (checked into codebase)
- `Local` -- local/project-specific (not checked in)
- `Managed` -- managed by Claude Code itself
- `AutoMem` -- auto-memory files
- `TeamMem` -- team memory (synced via API)
- `ExperimentalUltraClaudeMd` -- experimental ultra CLAUDE.md

## Magic Docs

Claude Code also supports "Magic Docs" -- files prefixed with `# MAGIC DOC:` that are automatically updated by a background agent. The update prompt instructs to maintain the document's structure and only update content.
