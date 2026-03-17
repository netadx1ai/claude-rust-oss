# Master Plan: Claude Code Rust — 100% Feature Parity

**Goal:** Close all remaining gaps between the Rust reimplementation and the original JS Claude Code.
**Started:** 2026-03-18
**Source:** `docs/claude-code/18-remaining-gaps.md` (~82% parity at start)

---

## Spec Execution Order

| # | Spec | Domain | Priority | Status |
|---|------|---------|----------|--------|
| 1 | `tools-completeness` | Tools layer | P0/P1/P2/P3 | ⏳ In Progress |
| 2 | `linux-sandbox` | Bash tool | P0 | ⬜ Pending |
| 3 | `mcp-integration` | MCP/Tools | P1 | ⬜ Pending |
| 4 | `plugin-runtime` | Config/Core | P1 | ⬜ Pending |
| 5 | `tui-enhancements` | TUI | P1/P2 | ⬜ Pending |
| 6 | `agent-improvements` | Core/API | P2/P3 | ⬜ Pending |
| 7 | `auth-dpop` | Auth/Config | P3 | ⬜ Pending |

**LSP client** — deferred (not part of JS Claude Code standard tool set; too complex for this sprint)

---

## Scope Boundaries

| Spec | Owns | Does NOT own |
|------|------|--------------|
| tools-completeness | cron scheduler, glob ignore, binary detect, line endings, encoding, PDF, image resize, structured blocks | Bash sandbox, MCP wiring |
| linux-sandbox | seccomp/namespace sandbox in BashTool | macOS seatbelt (already done) |
| mcp-integration | mcp_tools.rs client wiring, MCP session management | MCP transport protocol (already done) |
| plugin-runtime | plugin.rs lifecycle, plugin execution, hooks | Plugin discovery (already done) |
| tui-enhancements | fuzzy search, image paste, file attachment, dynamic autocomplete, TTFT display | Core TTFT tracking |
| agent-improvements | TTFT tracking, 529 tracking, structured blocks, tool descriptions, classifier | TUI display of TTFT |
| auth-dpop | DPoP key generation, DPoP headers in OAuth | OAuth PKCE flow (already done) |

---

## Deviations Log

_(Updated as specs complete)_
