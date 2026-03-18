# Master Plan: Stub Elimination Sprint

**Goal:** Replace every JS-parity stub/placeholder with working implementations.
**Date:** 2026-03-18

---

## Specs

| # | Spec | Domain | Priority | Status |
|---|------|---------|----------|--------|
| 1 | `mcp-serve` | MCP / CLI | P0 | ✅ Done |
| 2 | `skill-execution` | Tools / Skills | P1 | ✅ Done |
| 3 | `team-ipc` | Tools / IPC | P1 | ✅ Done |
| 4 | `mcp-oauth` | MCP / Auth | P2 | ✅ Done |

All 4 specs are independent (non-overlapping file sets). Executed in parallel.

---

## File ownership per spec

| Spec | Files touched |
|------|---------------|
| `mcp-serve` | `claude-cli/src/commands/mcp.rs`, `claude-core/src/mcp_server.rs` (new) |
| `skill-execution` | `claude-tools/src/skill.rs`, `claude-tools/src/lib.rs`, `claude-tools/Cargo.toml` |
| `team-ipc` | `claude-tools/src/team.rs` |
| `mcp-oauth` | `claude-mcp/src/manager.rs` |

---

## Deferred

- Voice input — hardware-dependent (microphone + Whisper pipeline)
- Remote sessions — requires enterprise cloud infrastructure
