#!/usr/bin/env node
/**
 * split.js — Split cli.beautified.js into structured module files.
 *
 * For each module category, we grep for characteristic strings/patterns,
 * then extract matching lines + surrounding context (CONTEXT_LINES before/after).
 * Overlapping extractions are merged into contiguous ranges.
 */

const fs = require("fs");
const path = require("path");

const INPUT = path.join(__dirname, "cli.beautified.js");
const OUT_DIR = path.join(__dirname, "modules");

// How many lines of context to include around each match
const CONTEXT_LINES = 50;

// ---------- Module definitions ----------
// Each module has: filename, title, patterns (array of regex or string)
const MODULES = [
  {
    file: "00-bootstrap.js",
    title: "Bootstrap — module system, imports, require shim",
    // For bootstrap, just take lines 1–600 directly
    fixedRange: [1, 600],
    patterns: [],
  },
  {
    file: "01-anthropic-sdk.js",
    title: "Anthropic SDK client — API calls, auth headers, error handling",
    patterns: [
      /messages\.create/,
      /"x-api-key"/,
      /"anthropic-version"/,
      /APIError/,
      /api\.anthropic\.com/,
      /APIConnectionError/,
      /APIConnectionTimeoutError/,
      /AuthenticationError/,
      /RateLimitError/,
      /InternalServerError/,
      /BadRequestError/,
      /PermissionDeniedError/,
      /NotFoundError/,
      /UnprocessableEntityError/,
      /class\s+\w+\s+extends\s+Y4/,
      /fz\.APIError/,
      /castToError/,
      /buildHeaders/,
      /fetchWithTimeout/,
      /retryRequest/,
      /maxRetries/,
    ],
  },
  {
    file: "02-sse-stream.js",
    title: "SSE stream processing — message events, content blocks, deltas",
    patterns: [
      /"message_start"/,
      /"message_delta"/,
      /"message_stop"/,
      /"content_block_start"/,
      /"content_block_delta"/,
      /"content_block_stop"/,
      /"text_delta"/,
      /"input_json_delta"/,
      /SSEDecoder/,
      /LineDecoder/,
      /Stream.*iterator/,
      /readableStream/,
      /\.on\("data"/,
      /event:\s*"message/,
      /ServerSentEvent/,
    ],
  },
  {
    file: "03-agent-loop.js",
    title: "Main agent loop — turn management, message handling, conversation flow",
    patterns: [
      /"next_turn"/,
      /"completed"/,
      /"aborted_streaming"/,
      /"max_turns"/,
      /"blocking_limit"/,
      /agentLoop/,
      /runTurn/,
      /processMessages/,
      /handleAssistantMessage/,
      /handleToolResults/,
      /\.type\s*===\s*"tool_use"/,
      /\.type\s*===\s*"tool_result"/,
      /toolUseBlocks/,
      /toolResultBlocks/,
      /filter.*tool_use/,
      /filter.*tool_result/,
      /endTurn/,
      /cancelTurn/,
      /hasPendingToolUse/,
    ],
  },
  {
    file: "04-tool-dispatch.js",
    title: "Tool dispatch — tool execution, concurrency, routing",
    patterns: [
      /isConcurrencySafe/,
      /executeTool/,
      /dispatchTool/,
      /toolHandler/,
      /getToolDefinition/,
      /allTools/,
      /toolDefinitions/,
      /tool_choice/,
      /runTool/,
      /toolExecution/,
      /toolCallQueue/,
      /toolParallelism/,
      /processToolCall/,
    ],
  },
  {
    file: "05-tool-bash.js",
    title: "Bash tool — command execution, sandbox, shell management",
    patterns: [
      /"sandbox-exec"/,
      /"sandbox_profile"/,
      /"seatbelt"/,
      /var U7\s*=\s*"Bash"/,
      /BashTool/,
      /runCommand/,
      /spawnProcess/,
      /shellExec/,
      /commandTimeout/,
      /run_in_background/,
      /sandbox.*profile/,
      /shellFlag/,
      /"bash".*shellFlag/,
      /\.kill\(/,
      /process\.spawn/,
      /child_process/,
      /execCommand/,
    ],
  },
  {
    file: "06-tool-files.js",
    title: "File tools — Read, Edit, Write, file operations",
    patterns: [
      /FileReadTool/,
      /FileEditTool/,
      /FileWriteTool/,
      /"file_path"/,
      /"old_string"/,
      /"new_string"/,
      /readFileContent/,
      /writeFileContent/,
      /applyEdit/,
      /filePath.*parameter/,
      /MaxFileReadTokenExceededError/,
      /NotebookRead/,
    ],
  },
  {
    file: "07-tool-search.js",
    title: "Glob + Grep tools — file search, ripgrep integration",
    patterns: [
      /"ripgrep"/,
      /vendor.*ripgrep/,
      /"files_with_matches"/,
      /GlobTool/,
      /GrepTool/,
      /globPattern/,
      /rgPath/,
      /runRipgrep/,
      /output_mode/,
      /head_limit/,
      /matchingFiles/,
    ],
  },
  {
    file: "08-tool-agent.js",
    title: "Agent tool — sub-agent spawning, isolation, worktree",
    patterns: [
      /"subagent_type"/,
      /AgentTool/,
      /spawnSubagent/,
      /subAgent/,
      /isolation.*worktree/,
      /general-purpose/,
      /claude-code-guide/,
      /subagentLoop/,
      /EnterWorktree/,
      /ExitWorktree/,
    ],
  },
  {
    file: "09-tool-web.js",
    title: "WebFetch + WebSearch tools",
    patterns: [
      /var tO\s*=\s*"WebFetch"/,
      /var \$v\s*=\s*"WebSearch"/,
      /WebFetchTool/,
      /WebSearchTool/,
      /fetchUrl/,
      /searchQuery/,
      /webSearch/,
      /webFetch/,
    ],
  },
  {
    file: "10-tool-misc.js",
    title: "Misc tools — NotebookEdit, TodoWrite, TaskOutput, TaskStop, AskUserQuestion",
    patterns: [
      /var CJ\s*=\s*"NotebookEdit"/,
      /var wB\s*=\s*"TodoWrite"/,
      /var aS\s*=\s*"TaskStop"/,
      /var sS\s*=\s*"TaskOutput"/,
      /var xw\s*=\s*"AskUserQuestion"/,
      /NotebookEditTool/,
      /TodoWriteTool/,
      /TaskOutputTool/,
      /AskUserQuestion/,
      /elicitation/i,
    ],
  },
  {
    file: "11-tool-search-deferred.js",
    title: "ToolSearch — deferred tool loading, tool references",
    patterns: [
      /"select:"/,
      /tool_reference/,
      /defer_loading/,
      /"available-deferred-tools"/,
      /ToolSearch/,
      /deferredTools/,
      /loadDeferredTool/,
      /toolSearchResults/,
    ],
  },
  {
    file: "12-permissions.js",
    title: "Permission system — tool permissions, allow/deny, classifiers",
    patterns: [
      /"permission"/,
      /can_use_tool/,
      /"denied"/,
      /"granted"/,
      /classifier/,
      /alwaysAllow/,
      /alwaysDeny/,
      /permissionMode/,
      /bypassPermissions/,
      /acceptEdits/,
      /PermissionRequest/,
      /askPermission/,
      /checkPermission/,
      /permissionExplainer/,
    ],
  },
  {
    file: "13-prompt-engine.js",
    title: "Prompt construction — system prompt, sections, guidelines",
    patterns: [
      /"# System"/,
      /"# Doing tasks"/,
      /"# Executing actions"/,
      /"# Using your tools"/,
      /"# Tone and style"/,
      /You are Claude Code/,
      /systemPrompt/,
      /buildSystemPrompt/,
      /promptSections/,
      /getSystemPrompt/,
      /currentDate/,
    ],
  },
  {
    file: "14-claude-md.js",
    title: "CLAUDE.md loading — project instructions, includes, memory",
    patterns: [
      /CLAUDE\.md/,
      /"system-reminder"/,
      /@include/,
      /"claudeMd"/,
      /loadClaudeMd/,
      /parseClaudeMd/,
      /CLAUDE\.local\.md/,
      /instructionsLoaded/,
    ],
  },
  {
    file: "15-skills.js",
    title: "Skill system — slash commands, SKILL.md, command dispatch",
    patterns: [
      /SKILL\.md/,
      /getPromptForCommand/,
      /lw\(/,
      /skillRoot/,
      /skillPrompt/,
      /parseSkill/,
      /loadSkill/,
      /slashCommand/,
      /userInvocable/,
      /disableModelInvocation/,
    ],
  },
  {
    file: "16-hooks.js",
    title: "Hook system — PreToolUse, PostToolUse, hook execution",
    patterns: [
      /"PreToolUse"/,
      /"PostToolUse"/,
      /"PostToolUseFailure"/,
      /blockingError/,
      /hookEvent/,
      /executeHook/,
      /runHook/,
      /hookResult/,
      /hookLabel/,
      /stop_hook_summary/,
      /matcher.*hooks/,
    ],
  },
  {
    file: "17-mcp.js",
    title: "MCP client — server management, tool/resource calls, transport",
    patterns: [
      /mcp__/,
      /"tools\/call"/,
      /"resources\/list"/,
      /McpServer/,
      /\.mcp\.json/,
      /mcpServer/,
      /mcpClient/,
      /mcpTransport/,
      /"stdio"/,
      /startMcpServer/,
      /stopMcpServer/,
      /mcpTool/,
    ],
  },
  {
    file: "18-session.js",
    title: "Session persistence — save/load, history, checkpoints",
    patterns: [
      /\.jsonl/,
      /parentUuid/,
      /sessionId/,
      /resumeSession/,
      /saveSession/,
      /loadSession/,
      /sessionFile/,
      /checkpoint/,
      /file-history/,
      /sessionStorage/,
      /messageHistory/,
    ],
  },
  {
    file: "19-settings.js",
    title: "Settings — settings.json, user preferences, config scopes",
    patterns: [
      /settings\.json/,
      /settings\.local\.json/,
      /autoCompactEnabled/,
      /thinkingEnabled/,
      /"theme"/,
      /userSettings/,
      /projectSettings/,
      /localSettings/,
      /settingsPath/,
      /loadSettings/,
      /saveSettings/,
      /settingsSchema/,
    ],
  },
  {
    file: "20-tui.js",
    title: "TUI / React / Ink — UI components, rendering, terminal UI",
    patterns: [
      /\.createElement\(/,
      /useEffect\(/,
      /useState\(/,
      /useRef\(/,
      /useCallback\(/,
      /useMemo\(/,
      /p1\.createElement/,
      /rw\.default\.createElement/,
      /ink/i,
      /Box.*Text/,
      /renderToString/,
      /FullScreen/,
    ],
    // TUI is huge; limit context to reduce output
    contextOverride: 20,
    // Only take lines in the 300k-513k range where most React code lives
    lineFilter: [280000, 520000],
  },
  {
    file: "21-cli.js",
    title: "CLI / Commander — command-line parsing, options, commands",
    patterns: [
      /Commander/,
      /\.option\("/,
      /\.command\("/,
      /"--model"/,
      /"--print"/,
      /"--resume"/,
      /"--verbose"/,
      /"--output-format"/,
      /\.parse\(/,
      /program\.name/,
      /cliMain/,
      /parseArgs/,
    ],
  },
  {
    file: "22-telemetry.js",
    title: "Telemetry — event tracking, analytics",
    patterns: [
      /tengu_/,
      /telemetry/,
      /analytics/,
      /trackEvent/,
      /sendEvent/,
      /eventQueue/,
      /flushEvents/,
      /reportUsage/,
    ],
  },
  {
    file: "23-compaction.js",
    title: "Context compaction — auto-compact, micro-compact, reactive truncation",
    patterns: [
      /"compact"/,
      /autocompact/i,
      /microcompact/i,
      /reactive.*compact/i,
      /compactMessages/,
      /compactConversation/,
      /shouldCompact/,
      /compactionThreshold/,
      /truncateMessages/,
      /PreCompact/,
    ],
  },
  {
    file: "24-auth.js",
    title: "Authentication — API keys, OAuth, keychain, tokens",
    patterns: [
      /ANTHROPIC_API_KEY/,
      /oauth/,
      /security.*add-generic-password/,
      /keychain/,
      /SESSION_ACCESS_TOKEN/,
      /apiKeyHelper/,
      /refreshToken/,
      /accessToken/,
      /authFlow/,
      /loginUrl/,
      /tokenEndpoint/,
    ],
  },
  {
    file: "25-subagents.js",
    title: "Sub-agent types and team — teammate, SendMessage, orchestration",
    patterns: [
      /var TI\s*=\s*"SendMessage"/,
      /"teammate"/,
      /"team"/,
      /SendMessage/,
      /TeammateIdle/,
      /SubagentStart/,
      /SubagentStop/,
      /teamOrchestrator/,
      /spawnTeammate/,
      /teammateConfig/,
    ],
  },
];

// ---------- Main ----------
async function main() {
  console.log("Reading input file...");
  const raw = fs.readFileSync(INPUT, "utf-8");
  const lines = raw.split("\n");
  const totalLines = lines.length;
  console.log(`Total lines: ${totalLines}`);

  if (!fs.existsSync(OUT_DIR)) fs.mkdirSync(OUT_DIR, { recursive: true });

  const indexEntries = [];
  const usedRanges = new Map(); // track which lines each module covers

  for (const mod of MODULES) {
    console.log(`\nProcessing ${mod.file}...`);
    let ranges = [];

    // Fixed range (for bootstrap)
    if (mod.fixedRange) {
      ranges.push(mod.fixedRange);
    }

    const ctx = mod.contextOverride ?? CONTEXT_LINES;

    // Pattern-based search
    for (const pat of mod.patterns) {
      const regex = typeof pat === "string" ? new RegExp(escapeRegExp(pat)) : pat;
      for (let i = 0; i < totalLines; i++) {
        // Apply line filter if present
        if (mod.lineFilter) {
          const lineNum = i + 1;
          if (lineNum < mod.lineFilter[0] || lineNum > mod.lineFilter[1]) continue;
        }
        if (regex.test(lines[i])) {
          const start = Math.max(1, i + 1 - ctx);
          const end = Math.min(totalLines, i + 1 + ctx);
          ranges.push([start, end]);
        }
      }
    }

    if (ranges.length === 0) {
      console.log(`  No matches found, skipping.`);
      continue;
    }

    // Sort and merge overlapping ranges
    ranges.sort((a, b) => a[0] - b[0]);
    const merged = [ranges[0]];
    for (let i = 1; i < ranges.length; i++) {
      const last = merged[merged.length - 1];
      if (ranges[i][0] <= last[1] + 1) {
        last[1] = Math.max(last[1], ranges[i][1]);
      } else {
        merged.push([...ranges[i]]);
      }
    }

    // Collect output lines
    const outputLines = [];
    let totalExtracted = 0;
    for (const [start, end] of merged) {
      outputLines.push(`// ============================================================`);
      outputLines.push(`// Lines ${start}–${end} from cli.beautified.js`);
      outputLines.push(`// ============================================================`);
      for (let i = start - 1; i < end && i < totalLines; i++) {
        outputLines.push(`/* ${String(i + 1).padStart(6)} */ ${lines[i]}`);
      }
      outputLines.push("");
      totalExtracted += end - start + 1;
    }

    // Write module file
    const header = [
      `// ${mod.file}`,
      `// ${mod.title}`,
      `//`,
      `// Extracted from cli.beautified.js (${totalLines} lines total)`,
      `// Ranges: ${merged.map(([s, e]) => `${s}–${e}`).join(", ")}`,
      `// Total extracted lines: ${totalExtracted}`,
      `// Overlapping with other modules is expected.`,
      `//`,
      `// Generated by split.js on ${new Date().toISOString()}`,
      "",
    ];

    const outPath = path.join(OUT_DIR, mod.file);
    fs.writeFileSync(outPath, header.join("\n") + "\n" + outputLines.join("\n") + "\n");

    const fileSizeKB = Math.round(fs.statSync(outPath).size / 1024);
    console.log(`  Wrote ${outPath} (${merged.length} ranges, ${totalExtracted} lines, ${fileSizeKB} KB)`);

    indexEntries.push({
      file: mod.file,
      title: mod.title,
      ranges: merged,
      totalExtracted,
      fileSizeKB,
    });

    usedRanges.set(mod.file, merged);
  }

  // ---------- Remainder ----------
  console.log("\nProcessing 99-remainder.js...");
  const covered = new Set();
  for (const [, ranges] of usedRanges) {
    for (const [start, end] of ranges) {
      for (let i = start; i <= end; i++) covered.add(i);
    }
  }

  // Find uncovered ranges (skip single blank lines, group into chunks)
  let remainderRanges = [];
  let currentStart = null;
  for (let i = 1; i <= totalLines; i++) {
    if (!covered.has(i)) {
      if (currentStart === null) currentStart = i;
    } else {
      if (currentStart !== null) {
        remainderRanges.push([currentStart, i - 1]);
        currentStart = null;
      }
    }
  }
  if (currentStart !== null) remainderRanges.push([currentStart, totalLines]);

  // Merge small gaps (< 10 lines) between remainder ranges
  const mergedRemainder = remainderRanges.length > 0 ? [remainderRanges[0]] : [];
  for (let i = 1; i < remainderRanges.length; i++) {
    const last = mergedRemainder[mergedRemainder.length - 1];
    if (remainderRanges[i][0] - last[1] <= 10) {
      last[1] = remainderRanges[i][1];
    } else {
      mergedRemainder.push([...remainderRanges[i]]);
    }
  }

  // Only write remainder chunks > 200 lines to keep it manageable
  const significantRemainder = mergedRemainder.filter(([s, e]) => e - s + 1 > 200);

  if (significantRemainder.length > 0) {
    const outputLines = [];
    let totalExtracted = 0;
    for (const [start, end] of significantRemainder) {
      outputLines.push(`// ============================================================`);
      outputLines.push(`// Lines ${start}–${end} from cli.beautified.js (${end - start + 1} lines)`);
      outputLines.push(`// ============================================================`);
      // For remainder, just output the first 100 + last 20 lines of each range
      // to keep file size manageable, with a marker in between
      const rangeSize = end - start + 1;
      if (rangeSize > 200) {
        for (let i = start - 1; i < start - 1 + 100 && i < end; i++) {
          outputLines.push(`/* ${String(i + 1).padStart(6)} */ ${lines[i]}`);
        }
        outputLines.push(`// ... (${rangeSize - 120} lines omitted) ...`);
        for (let i = end - 20; i < end; i++) {
          outputLines.push(`/* ${String(i + 1).padStart(6)} */ ${lines[i]}`);
        }
      } else {
        for (let i = start - 1; i < end && i < totalLines; i++) {
          outputLines.push(`/* ${String(i + 1).padStart(6)} */ ${lines[i]}`);
        }
      }
      outputLines.push("");
      totalExtracted += rangeSize;
    }

    const header = [
      `// 99-remainder.js`,
      `// Everything else — uncovered regions (significant chunks only)`,
      `//`,
      `// Extracted from cli.beautified.js (${totalLines} lines total)`,
      `// ${significantRemainder.length} significant uncovered regions (>200 lines each)`,
      `// Total uncovered lines: ${totalExtracted}`,
      `//`,
      `// Generated by split.js on ${new Date().toISOString()}`,
      "",
    ];

    const outPath = path.join(OUT_DIR, "99-remainder.js");
    fs.writeFileSync(outPath, header.join("\n") + "\n" + outputLines.join("\n") + "\n");
    const fileSizeKB = Math.round(fs.statSync(outPath).size / 1024);
    console.log(`  Wrote ${outPath} (${significantRemainder.length} regions, ${totalExtracted} uncovered lines, ${fileSizeKB} KB)`);

    indexEntries.push({
      file: "99-remainder.js",
      title: "Everything else — uncovered regions",
      ranges: significantRemainder,
      totalExtracted,
      fileSizeKB,
    });
  }

  // ---------- INDEX.md ----------
  console.log("\nWriting INDEX.md...");
  const indexLines = [
    "# Module Index",
    "",
    `Generated from \`cli.beautified.js\` (${totalLines} lines) on ${new Date().toISOString()}`,
    "",
    "## Modules",
    "",
    "| File | Title | Ranges | Lines | Size |",
    "|------|-------|--------|-------|------|",
  ];

  for (const entry of indexEntries) {
    const rangeStr = entry.ranges.length <= 5
      ? entry.ranges.map(([s, e]) => `${s}–${e}`).join(", ")
      : `${entry.ranges.length} ranges`;
    indexLines.push(
      `| \`${entry.file}\` | ${entry.title} | ${rangeStr} | ${entry.totalExtracted} | ${entry.fileSizeKB} KB |`
    );
  }

  indexLines.push("");
  indexLines.push("## Range Details");
  indexLines.push("");

  for (const entry of indexEntries) {
    indexLines.push(`### \`${entry.file}\` — ${entry.title}`);
    indexLines.push("");
    for (const [start, end] of entry.ranges) {
      indexLines.push(`- Lines ${start}–${end} (${end - start + 1} lines)`);
    }
    indexLines.push("");
  }

  fs.writeFileSync(path.join(OUT_DIR, "INDEX.md"), indexLines.join("\n") + "\n");
  console.log(`  Wrote INDEX.md`);

  console.log("\nDone!");
}

function escapeRegExp(str) {
  return str.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
