# TUI E2E Fix Issues: {APP_NAME}

| Field | Value |
|-------|-------|
| **Date** | {DATE} |
| **Binary** | `{BINARY}` |
| **Spec** | `.kiro/specs/{SPEC_NAME}/` |
| **Tmux session** | `tui-e2e-test` |
| **Features tested** | {FEATURE_LIST} |
| **Source root** | {SOURCE_ROOT} |

---

## Summary

| Severity | Found | Fixed | Blocked | Skipped | Remaining |
|----------|-------|-------|---------|---------|-----------|
| Critical | 0 | 0 | 0 | 0 | 0 |
| High | 0 | 0 | 0 | 0 | 0 |
| Medium | 0 | 0 | 0 | 0 | 0 |
| Low | 0 | 0 | 0 | 0 | 0 |
| **Total** | **0** | **0** | **0** | **0** | **0** |

**Overall status:** 🔴 In progress

**Last session:** {DATE} — {what was last worked on, or "initial exploration"}

**Static checks:**
- Build: ⬜ pending
- Tests: ⬜ pending
- Clippy: ⬜ pending

---

## Resuming This Session

If this file already exists when the skill initializes:

1. Read this file to determine current state.
2. Reconstruct `task_list` from issues below:
   - `FOUND` / `IN_PROGRESS` → `pending`
   - `FIXED` → `done`
   - `BLOCKED` → `blocked`
   - `WONT-FIX` / `SKIPPED` → skipped
3. Continue from Fix Loop — do not re-explore already-found issues.
4. Run Regression Check (Phase 4) only after all open tasks are closed.

---

## Issues

<!-- For each issue:
     - Append immediately when found.
     - Update [FIX] and [AFTER] after fixing and verifying.
     - Never delete or reorder.
     - Status values: FOUND | IN_PROGRESS | FIXED | BLOCKED | WONT-FIX | SKIPPED
-->

### ISSUE-001: {Short title}

**Status:** `FOUND`

| Field | Value |
|-------|-------|
| **Severity** | critical / high / medium / low |
| **Category** | crash / logic / channel / state / rendering / input / persistence / tool |
| **Found in** | Phase A (static) / Phase B (audit) / Phase C (live) |
| **File** | `{source file:line}` |

**Description**

{What is wrong. What was expected. What actually happened.}

#### [BEFORE] Repro Evidence

| Evidence | Path |
|----------|------|
| Repro recording | `evidence/recordings/issue-001-repro.cast` or N/A |
| Pane capture | `evidence/captures/issue-001-before.txt` |
| Test output | `evidence/logs/issue-001-test.log` or N/A |

**Repro Steps**

1. {Start the app / run the command}
2. {Action}
3. **Observe:** {what goes wrong}

#### [FIX] Code Change

| Field | Value |
|-------|-------|
| **File(s) edited** | — |
| **Root cause** | — |
| **Change made** | — |
| **Build command** | `cargo build` / `cargo install --path ... --locked` |
| **Attempt** | 1 of 2 |

#### [AFTER] Verification Evidence

| Evidence | Path |
|----------|------|
| Verify recording | `evidence/recordings/issue-001-after.cast` or N/A |
| Pane capture | `evidence/captures/issue-001-after.txt` |
| Diff | `evidence/captures/issue-001-diff.txt` |

**Verification Steps**

1. Kill and restart the app
2. {Same action as repro}
3. **Observe:** {what now works correctly}

**Pane diff:** Changed as expected / {note unexpected changes}
**Test suite after:** Pass / {list failures}

---

<!-- ── COPY THIS BLOCK FOR EACH ADDITIONAL ISSUE ──────────────────────────

### ISSUE-NNN: {Short title}

**Status:** `FOUND`

| Field | Value |
|-------|-------|
| **Severity** | |
| **Category** | |
| **Found in** | |
| **File** | |

**Description**

#### [BEFORE] Repro Evidence

| Evidence | Path |
|----------|------|
| Repro recording | `evidence/recordings/issue-NNN-repro.cast` or N/A |
| Pane capture | `evidence/captures/issue-NNN-before.txt` |
| Test output | `evidence/logs/issue-NNN-test.log` or N/A |

**Repro Steps**

1.
2.
3. **Observe:**

#### [FIX] Code Change

| Field | Value |
|-------|-------|
| **File(s) edited** | |
| **Root cause** | |
| **Change made** | |
| **Build command** | |
| **Attempt** | 1 of 2 |

#### [AFTER] Verification Evidence

| Evidence | Path |
|----------|------|
| Verify recording | `evidence/recordings/issue-NNN-after.cast` or N/A |
| Pane capture | `evidence/captures/issue-NNN-after.txt` |
| Diff | `evidence/captures/issue-NNN-diff.txt` |

**Verification Steps**

1.
2.
3. **Observe:**

**Pane diff:**
**Test suite after:**

---

-->

## Final Smoke Test

| Field | Value |
|-------|-------|
| **Recording** | `evidence/recordings/final-smoke.cast` |
| **Test suite** | Pass / Fail |
| **Result** | Pass / Pass with known issues / — |
| **Notes** | — |

---

## Evidence Index

### Pane Captures

| File | Issue | Stage | Description |
|------|-------|-------|-------------|
| | | before / after / diff / smoke | |

### Recordings

| File | Issue | Stage | Description |
|------|-------|-------|-------------|
| | | repro / after / smoke | |

### Logs

| File | Issue | Type | Description |
|------|-------|------|-------------|
| build.log | — | build | Initial build output |
| test-run.log | — | tests | Full cargo test output |
| | | audit / rebuild / headless | |
