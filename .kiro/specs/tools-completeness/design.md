# Design: tools-completeness

## Architecture

```
┌─────────────────────────────────────────────────────────┐
│                   claude-tools crate                    │
│                                                         │
│  cron.rs ──► CronScheduler (tokio background task)      │
│              ├── watches ~/.claude/crons/*.json         │
│              └── fires shell commands on schedule       │
│                                                         │
│  glob_tool.rs ──► switch glob→ignore crate              │
│                                                         │
│  read.rs ──► binary detect → image block → PDF extract  │
│                                                         │
│  edit.rs ──► detect/preserve CRLF                       │
│                                                         │
│  bash.rs ──► token_saver output truncation              │
│                                                         │
│  image_resize.rs (new) ──► resize helper                │
│                                                         │
│  agent_loop.rs ──► fix image block conversion           │
└─────────────────────────────────────────────────────────┘
```

## New Crates Required

| Crate | Version | Purpose |
|-------|---------|---------|
| `image` | `0.25` | Image resize (Lanczos3) |
| `cron` | `0.13` | Cron expression parsing |

`ignore = "0.4"` already in workspace.

## Key Changes

### 1. CronScheduler (cron.rs)
- `CronScheduler::start(shell: String) -> JoinHandle<()>` — tokio task
- Loop: every 60s, scan `~/.claude/crons/*.json`, check next-fire time
- Parse cron expression with `cron::Schedule::from_str()`
- Track last-run in `<name>.log` file alongside definition
- On fire: spawn `tokio::process::Command`, append output to log

### 2. Glob tool (glob_tool.rs)
- Replace `glob::glob()` with `ignore::WalkBuilder`
- `WalkBuilder::new(root).standard_filters(true)` respects .gitignore
- `no_ignore: bool` param → `WalkBuilder::ignore(!no_ignore)`
- Sort results by mtime (already done in current code)

### 3. Read tool (read.rs)
- `is_binary(bytes: &[u8]) -> bool` — checks first 8KB for null bytes
- Image extensions (.png/.jpg/.jpeg/.gif/.webp) → read raw → base64 → `ToolResult::Image`
- `.pdf` → call `extract_pdf_text(path, pages)` → `ToolResult::Text`
- `extract_pdf_text` tries `pdftotext` binary first, falls back to error with instructions

### 4. Edit tool (edit.rs)
- `detect_line_endings(content: &str) -> LineEnding` enum (Lf, CrLf, Mixed)
- After applying edit, normalize to detected style
- Majority-style wins for Mixed

### 5. Bash token-saver (bash.rs)
- Check `ctx.token_saver_mode: bool` (read from Settings)
- `token_save_output(s: &str) -> String` — if > 2000 chars: first 500 + omission + last 500
- Applied after `truncate_output()` when mode enabled

### 6. Image resize (new file: image_resize.rs)
- `resize_image_if_needed(data: &[u8], media_type: &str) -> Vec<u8>`
- If width or height > 1568px → resize proportionally with Lanczos3
- JPEG: encode at quality 85; PNG: lossless

### 7. Structured blocks fix (agent_loop.rs in claude-core)
- `convert_blocks_to_api`: Image variant → `ContentBlock::Image` with base64 source, not placeholder text

## Error Handling

- Cron: log errors to `<name>.log`, never panic the scheduler task
- PDF: graceful fallback to error message with human-readable instructions
- Image resize: on failure return original bytes unchanged
- Binary detect: always return a clean error string, never panic

## Testing Strategy

- Unit tests for `is_binary()`, `detect_line_endings()`, `token_save_output()`
- Unit test for cron expression parsing (valid/invalid expressions)
- Integration test for glob with a temp dir containing a `.gitignore`
