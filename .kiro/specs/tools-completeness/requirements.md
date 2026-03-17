# Requirements: tools-completeness

## Overview

Close the remaining tool-layer gaps between the Rust Claude Code and the JS original. Covers: cron scheduling execution, glob .gitignore awareness, binary file detection in Read, line-ending preservation in Edit, encoding detection in Write, image resizing for token budget, PDF page extraction, structured multi-block tool results, and token-saver output mode for Bash.

## User Stories

### US-1: Cron Scheduling Execution
**As a** Claude agent, **I want** `CronCreate` to actually schedule and run commands on the specified cron schedule, **so that** periodic tasks execute without user intervention.

**Acceptance Criteria:**
- [ ] AC-1.1: A `CronScheduler` tokio task starts at application launch and reads `~/.claude/crons/*.json`.
- [ ] AC-1.2: Jobs are triggered at their cron schedule expression using a parsed cron timer.
- [ ] AC-1.3: Job output is logged to `~/.claude/crons/<name>.log`.
- [ ] AC-1.4: The scheduler hot-reloads when cron files are added/deleted.
- [ ] AC-1.5: `CronList` shows `last_run` and `last_exit_code` from the log.

### US-2: Glob Respects .gitignore
**As a** Claude agent, **I want** the `Glob` tool to exclude files ignored by `.gitignore`, **so that** glob results match what a developer expects (no `node_modules`, `target/`, etc.).

**Acceptance Criteria:**
- [ ] AC-2.1: Glob tool uses the `ignore` crate (same as ripgrep) instead of the `glob` crate.
- [ ] AC-2.2: Files listed in `.gitignore`, `.ignore`, `.git/info/exclude` are excluded by default.
- [ ] AC-2.3: A `no_ignore` boolean parameter allows opting out of ignore rules.
- [ ] AC-2.4: Hidden files (dotfiles) are included when glob pattern starts with `.` or `**/.`.

### US-3: Binary File Detection in Read
**As a** Claude agent, **I want** the `Read` tool to detect binary files and refuse gracefully, **so that** binary content is not sent as garbled text to the model.

**Acceptance Criteria:**
- [ ] AC-3.1: Read tool checks the first 8 KB for null bytes to detect binary files.
- [ ] AC-3.2: If binary is detected, return an error: `"This appears to be a binary file. Use Bash to inspect it with 'xxd' or 'file'."`.
- [ ] AC-3.3: Files with `.png`, `.jpg`, `.jpeg`, `.gif`, `.webp` extensions are returned as image content blocks (base64).
- [ ] AC-3.4: Files with `.pdf` extension trigger PDF text extraction (see US-5).

### US-4: Line-Ending Preservation in Edit
**As a** Claude agent, **I want** the `Edit` tool to preserve the original line ending style (LF vs CRLF), **so that** edits don't convert Windows files to Unix format.

**Acceptance Criteria:**
- [ ] AC-4.1: Edit tool detects whether the file uses CRLF or LF before editing.
- [ ] AC-4.2: After applying the edit, line endings are normalized back to the detected style.
- [ ] AC-4.3: Files with mixed line endings preserve the majority style.

### US-5: PDF Text Extraction in Read
**As a** Claude agent, **I want** to read PDF files and get their text content, **so that** I can analyze documents without external tools.

**Acceptance Criteria:**
- [ ] AC-5.1: Reading a `.pdf` file extracts text content using `pdf-extract` or `lopdf`.
- [ ] AC-5.2: A `pages` parameter (e.g. `"1-5"`) limits extraction to specific pages.
- [ ] AC-5.3: If extraction fails, return a helpful error suggesting `pdftotext` as fallback.
- [ ] AC-5.4: Page count is included in the result header.

### US-6: Image Resize for Token Budget
**As a** Claude agent, **I want** images attached to tool results to be automatically resized if they exceed the token budget, **so that** large screenshots don't consume excessive context.

**Acceptance Criteria:**
- [ ] AC-6.1: Images wider than 1568px or taller than 1568px are resized proportionally.
- [ ] AC-6.2: Resizing uses the `image` crate with Lanczos3 filter.
- [ ] AC-6.3: The result includes original and resized dimensions in a comment.
- [ ] AC-6.4: JPEG quality is set to 85 for lossy compression; PNG stays lossless.

### US-7: Structured Multi-Block Tool Results
**As a** Claude agent, **I want** tool results to support mixed content (text + image blocks), **so that** tools like Read can return images alongside text descriptions.

**Acceptance Criteria:**
- [ ] AC-7.1: `ToolResult::Mixed(Vec<ContentBlock>)` correctly serializes to API `content` array.
- [ ] AC-7.2: `convert_blocks_to_api` in agent_loop correctly converts image blocks (base64) instead of `[Image: ...]` placeholder text.
- [ ] AC-7.3: Read tool returns `ToolResult::Mixed` for image files (image block + metadata text).

### US-8: Token-Saver Output Mode for Bash
**As a** Claude agent, **I want** Bash to produce compact output summaries when `token_saver` mode is enabled, **so that** long command outputs don't consume the context window.

**Acceptance Criteria:**
- [ ] AC-8.1: A `token_saver` boolean setting (from Settings) enables compact mode.
- [ ] AC-8.2: In token-saver mode, stdout > 2000 chars is summarized: first 500 + `[...N chars omitted...]` + last 500.
- [ ] AC-8.3: Exit code and stderr are always included in full regardless of mode.
- [ ] AC-8.4: The full output is still persisted to disk (existing behavior).

## Out of Scope

- LSP client implementation
- Linux seccomp sandbox (separate spec)
- MCP client wiring (separate spec)
- DPoP auth (separate spec)
- Encoding auto-detection for Write (complex, deferred to P3 spec)

## Constraints

- Must compile with `cargo build` at zero errors after each task.
- New crates added to `Cargo.toml` must be pinned with `= "x.y"` version.
- The `image` crate is already a common dependency — check before adding.
