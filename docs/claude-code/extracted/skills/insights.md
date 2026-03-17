# Skill: insights

## Metadata
- **Name**: `insights`
- **Type**: `prompt`
- **Description**: Generate a report analyzing your Claude Code sessions
- **Allowed Tools**: `Bash(find:*)`, `Read`, `Bash(wc:*)`, `Bash(cat:*)`, `Bash(ls:*)`, `Bash(stat:*)`, `Bash(head:*)`, `Bash(tail:*)`, `Bash(jq:*)`, `Bash(node:*)`, `Bash(open:*)`, `Bash(xdg-open:*)`, `Write`, `Bash(cp:*)`, `Glob`, `Grep`, `Bash(sort:*)`, `Bash(uniq:*)`, `Bash(sqlite3:*)`, `Bash(python3:*)`, `Bash(python:*)`, `Bash(curl:*)`, `Bash(pbcopy:*)`, `Bash(git log:*)`, `Bash(git shortlog:*)`, `Bash(git diff:*)`, `Bash(git rev-list:*)`, `Bash(npx ts-node:*)`, `Bash(npx tsx:*)`, `Bash(cat transcript:*)`
- **Source**: `builtin`
- **Is Hidden**: `false`

## Full Prompt Text

The insights skill first collects session data and generates an HTML report, then presents a prompt to the LLM:

```
The user just ran /insights to generate a usage report analyzing their Claude Code sessions.

Here is the full insights data:
[DYNAMIC: JSON stringified insights object containing session analysis, patterns, recommendations]

Report URL: [DYNAMIC: file:// URL to generated HTML report]
HTML file: [DYNAMIC: path to HTML report file]
Facets directory: [DYNAMIC: path to facets directory]

Here is what the user sees:
[DYNAMIC: rendered insights summary including:]
# Claude Code Insights

[DYNAMIC: stats line, e.g. "523 sessions total · 200 analyzed · 12,345 messages · 45h · 89 commits"]
[DYNAMIC: date range]

## At a Glance

**What's working:** [DYNAMIC: from insights analysis] See _Impressive Things You Did_.

**What's hindering you:** [DYNAMIC: from insights analysis] See _Where Things Go Wrong_.

**Quick wins to try:** [DYNAMIC: from insights analysis] See _Features to Try_.

**Ambitious workflows:** [DYNAMIC: from insights analysis] See _On the Horizon_.

Your full shareable insights report is ready: [DYNAMIC: file URL]

Now output the following message exactly:

<message>
Your shareable insights report is ready:
[DYNAMIC: file URL]

Want to dig into any section or try one of the suggestions?
</message>
```

### Dynamic Parts

- The insights data is pre-computed by `d7z()` which scans local session transcripts
- The HTML report is generated and saved to disk before the prompt is constructed
- The `at_a_glance` section comes from LLM-generated analysis of session patterns
- Stats include: total sessions scanned, sessions analyzed, total messages, duration hours, git commits
