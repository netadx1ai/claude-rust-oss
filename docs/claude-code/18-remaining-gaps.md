# Remaining Gaps: Rust vs JS Claude Code (Post-Sprint Analysis)

**Date:** 2026-03-18
**Build status:** ✅ Compiles clean (2 dead_code warnings only)
**Estimated parity:** ~82%

---

## What Was Completed (This Sprint)

| Area | Feature | Status |
|------|---------|--------|
| Agent loop | Correct consecutive-group tool dispatch ordering | ✅ Done |
| Agent loop | Streaming tool execution (Pi6 equivalent) | ✅ Done |
| Agent loop | Stop hook feedback loop re-injection | ✅ Done |
| Agent loop | Max-output exact JS resume message | ✅ Done |
| Agent loop | Non-streaming fallback on stream error | ✅ Done |
| Auth | OAuth PKCE browser flow | ✅ Done |
| Auth | Token refresh (refresh_token grant) | ✅ Done |
| Auth | `ANTHROPIC_API_KEY` env var fallback | ✅ Done |
| Auth | macOS Keychain storage | ✅ Done |
| Config | `rules/*.md` discovery (user + project) | ✅ Done |
| Config | `managed-settings.json` policy filename | ✅ Done |
| Config | 5-tier settings merge with deep object merge | ✅ Done |
| Config | 60+ settings fields typed | ✅ Done |
| Config | Feature flag env vars (`CC_FEATURE_*`) | ✅ Done |
| Tools | Grep: `--hidden`, `--max-columns 500`, VCS exclusion | ✅ Done |
| Tools | Bash: macOS seatbelt sandbox | ✅ Done |
| Tools | Bash: large output persistence to disk | ✅ Done |
| Tools | Bash: background execution with task IDs | ✅ Done |
| Tools | Checkpoint (file versioning for undo) | ✅ Done |
| Tools | State store (Zustand-like reactive) | ✅ Done |
| TUI | All 12+ AppMode variants defined | ✅ Done |
| TUI | 7 themes with full color tokens | ✅ Done |
| TUI | Keybinding manager with 18 contexts | ✅ Done |
| TUI | Permission dialog | ✅ Done |
| TUI | Settings overlay | ✅ Done |
| TUI | Model picker overlay | ✅ Done |
| TUI | Theme picker overlay (live preview) | ✅ Done |
| TUI | History search overlay (Ctrl+R) | ✅ Done |
| TUI | Todo panel overlay | ✅ Done |
| TUI | Diff dialog with y/n accept/reject | ✅ Done |
| TUI | Transcript view overlay (Ctrl+O) | ✅ Done |
| TUI | Autocomplete popup for `/` commands | ✅ Done |
| TUI | External editor (Ctrl+G → $VISUAL/$EDITOR) | ✅ Done |
| TUI | Clipboard read/write (arboard) | ✅ Done |
| TUI | Double-Ctrl+C quit guard | ✅ Done |
| TUI | Terminal title with spinner | ✅ Done |
| TUI | Vim mode input | ✅ Done |

---

## Remaining Gaps by Priority

### P0 — Functional Blockers

| Gap | File | Description |
|-----|------|-------------|
| **Cron scheduling engine** | `claude-tools/src/cron.rs` | CronCreate stores JSON but never schedules execution. Need a tokio background task that reads `~/.claude/crons/` and fires commands on schedule. Use `tokio-cron-scheduler` or parse cron expressions manually. |
| **LSP client** | `claude-tools/src/lsp.rs` | Returns "LSP not configured" stub. Need actual LSP client using `tower-lsp` or `lsp-types` + JSON-RPC transport. Used for code diagnostics/completions as tool context. |
| **Linux sandbox** | `claude-tools/src/bash.rs` | macOS seatbelt ✅ but Linux seccomp/namespace sandbox is unimplemented. Requires `libseccomp` or `nix` crate for syscall filtering. |

### P1 — Major Feature Gaps

| Gap | File | Description |
|-----|------|-------------|
| **MCP client integration** | `claude-tools/src/mcp_tools.rs` | `mcp_tools.rs` returns JSON envelopes for host routing but doesn't connect to actual MCP servers. `claude-mcp` crate has the transport layer; needs wiring into tool dispatch. |
| **Plugin runtime** | `claude-config/src/plugin.rs` | Plugin manifest parsing exists but no execution lifecycle. Need: load `.claude-plugin/plugin.json`, invoke plugin entry points, manage plugin state. |
| **Image attachment paste** | `claude-tui/src/app.rs:1047` | Clipboard image detection works but `TODO: image attachments not yet supported`. Need base64 encoding and API content block construction. |
| **File attachment UI** | `claude-tui/src/app.rs` | `Action::AttachFile` has no handler. Need file picker (using `ratatui-filepicker` or custom) to select files for attachment as context. |
| **History search fuzzy match** | `claude-tui/src/app.rs` | History search uses `contains()` substring match. JS uses fuzzy match (fzf-style). Switch to `nucleo` or `fuzzy-matcher` crate for better UX. |
| **TTFT tracking** | `claude-core/src/turn.rs` | Time-to-first-token not tracked. JS tracks this for telemetry/status display. |
| **Citations delta** | `claude-api/src/streaming.rs` | `citations_delta` SSE event silently dropped. Need to accumulate and surface citation data. |

### P2 — Polish / Behavioral Gaps

| Gap | File | Description |
|-----|------|-------------|
| **Glob: .gitignore respect** | `claude-tools/src/glob_tool.rs` | Uses `glob` crate which ignores `.gitignore`. JS uses `rg --files`. Switch to `ignore` crate (same as ripgrep) for gitignore-aware globbing. |
| **Structured tool result blocks** | `claude-core/src/agent_loop.rs` | Tool results with multiple blocks (image + text) serialized as text instead of proper API content block array. |
| **Image resize for token budget** | `claude-tools/src/bash.rs` | JS resizes images that exceed token budget before sending to API. Need image dimension check + downsample using `image` crate. |
| **PDF page extraction** | `claude-tools/src/read.rs` | PDF reading not implemented. JS uses `pdfjs-dist` for page extraction. Need `lopdf` or `pdf-extract` crate. |
| **Autocomplete: dynamic discovery** | `claude-tui/src/autocomplete.rs` | Hardcoded slash command list. Should discover from skills registry at runtime. |
| **Consecutive 529 tracking** | `claude-api/src/retry.rs` | JS tracks consecutive 529 errors across calls for backoff. Current retry is per-call only. |
| **Tool description generation** | `claude-prompt/src/builder.rs` | JS has `nR1()` which generates rich tool descriptions from context. Rust uses static descriptions. |
| **Classifier sophistication** | `claude-permissions/src/classifier.rs` | Simplified classifier vs JS full conversation context. |
| **Feature flag gating** | Multiple | `tengu_*` feature flags hardcoded in JS are ignored in Rust. |

### P3 — Edge Cases

| Gap | File | Description |
|-----|------|-------------|
| **Line ending preservation** | `claude-tools/src/edit.rs` | Edit tool may not preserve CRLF on Windows files. |
| **Binary file detection** | `claude-tools/src/read.rs` | No magic byte detection for binary files — JS refuses to read and explains. |
| **Encoding detection** | `claude-tools/src/write.rs` | Write always uses UTF-8. JS detects existing file encoding and preserves it. |
| **Tool parameter aliases** | Multiple | Some tool parameters have camelCase/alternate names in JS; Rust normalizes for Bash but not all tools. |
| **Voice input/output** | `claude-tui/src/app.rs:1068` | `PushToTalk` returns "not available". Voice support would need microphone → Whisper → text pipeline. |
| **Notification sounds** | `claude-config/src/settings.rs` | `notifications_enabled` field exists but no notification system wired. |
| **DPoP key support** | `claude-config/src/auth.rs` | DPoP (Demonstrating Proof-of-Possession) for console OAuth not implemented. Required for enterprise SSO. |
| **Token-saver output mode** | `claude-tools/src/bash.rs` | JS has a "token-saver" mode that produces compact output summaries. Not in Rust. |

---

## Completion Roadmap

```
Phase 1 (1-2 weeks): P0 Blockers
  □ Implement cron scheduling engine (tokio-cron-scheduler)
  □ Wire MCP client into mcp_tools.rs
  □ Implement Linux seccomp sandbox in bash.rs

Phase 2 (2-3 weeks): P1 Feature Parity
  □ Plugin runtime execution lifecycle
  □ Image attachment from clipboard
  □ File attachment UI with picker
  □ Fuzzy history search (nucleo)
  □ TTFT tracking + telemetry

Phase 3 (1-2 weeks): P2 Polish
  □ Glob tool: switch to ignore crate
  □ Image resize for token budget
  □ PDF page extraction
  □ Dynamic autocomplete from skills registry
  □ Structured tool result blocks

Phase 4 (1 week): P3 Edge Cases
  □ Binary file detection
  □ Line ending preservation
  □ Encoding detection
  □ DPoP key support
```

---

## Compile Verification

```
$ cargo build
warning: field `url` is never read  (claude-mcp/src/transport.rs:176)
warning: field `url` is never read  (claude-mcp/src/transport.rs:591)
warning: `claude-mcp` (lib) generated 2 warnings
Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.71s
```

No errors. 2 pre-existing dead_code warnings in claude-mcp (unrelated to gap work).
