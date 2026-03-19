# Lessons Learned: Gap Analysis & Closure Sprint

**Date:** 2026-03-20
**Session:** P0/P1 Gap Closure (v0.13.0 → v0.14.0)

## What Went Well

### 1. Spec-Driven Development
- Reading actual JS source (decompiled bundle) was invaluable
- Gap analysis documents saved hours of guesswork
- Prioritization (P0/P1/P2/P3) kept focus on critical issues

### 2. Discovery: Many Gaps Already Closed
- 6 of 10 "gaps" were already implemented correctly
- GlobTool already uses ripgrep --files
- GrepTool already has --hidden + VCS exclusion
- Streaming execution (Pi6) already implemented
- Linux sandbox (unshare) already working

### 3. Clean Architecture
- Tool dispatch separation (dispatch.rs) made fixes isolated
- Provider enum pattern is extensible for future providers
- Conversation fork/rewind leveraged existing Conversation methods

## What Went Wrong

### 1. TUI Confusion
- Initially removed wrong TUI (deleted claude-tui-v2, should have kept it)
- Had to restore from git and remove claude-tui instead
- Lesson: Check which TUI is actually imported before deleting

### 2. TUI Architecture Assumption
- Tried to access `self.conversation` in TUI app.rs
- TUI doesn't have direct Conversation access (managed by agent loop)
- Had to revert /rewind and /branch changes
- Lesson: Understand event-driven architecture before implementing

### 3. Build Time
- Full release build takes ~1 hour from clean
- Should use `cargo check` for iteration, `cargo build --release` only for final

## Technical Insights

### 1. Tool Dispatch Algorithm (qbY)
```javascript
// JS original - groups consecutive concurrent tools
A.reduce((K, Y) => {
    let isSafe = tool.isConcurrencySafe(Y);
    if (isSafe && K[K.length-1]?.isConcurrencySafe)
        K[K.length-1].blocks.push(Y);  // extend batch
    else
        K.push({isConcurrencySafe: isSafe, blocks: [Y]});
    return K
}, [])
```
- Preserves interleaving: [Read, Edit, Read] → [[Read], [Edit], [Read]]
- NOT partition: [[Read, Read], [Edit]] ← wrong!

### 2. Provider Pattern
```rust
pub enum Provider {
    Anthropic,
    Bedrock { region: String },
    Vertex { project_id: String, location: String },
}
```
- Env var detection: `AWS_BEDROCK_REGION`, `GCP_VERTEX_PROJECT_ID`
- Base URL derived from provider
- Extensible for future providers (Azure, etc.)

### 3. Effort → Budget Mapping
```
low   → 2,000 tokens
med   → 5,000 tokens
high  → 10,000 tokens
max   → 20,000 tokens
```
- Wired through AgentLoopConfig.effort_level
- ThinkingConfig::enabled(budget) sent to API

## Best Practices Applied

### 1. Incremental Verification
- `cargo check` after each file change
- `cargo test -p claude-api -p claude-tools -p claude-core` for core logic
- Full `cargo build --release` only at end

### 2. Documentation First
- Created GAP_CLOSURE_PLAN_2026-03-20.md before coding
- Updated CHANGELOG.md with each version
- Session summary with W5H method

### 3. Clean Deployment
- macOS app bundle structure
- SHA256 checksums for archives
- Deployed to ~/bin for testing

## Recommendations for Next Sprint

### 1. P2 Gaps Priority
1. OAuth PKCE + token refresh (blocks fresh auth)
2. .claude/rules/*.md scanning (widely used feature)
3. Settings field coverage (type safety)
4. Auto-update (user experience)

### 2. Testing Strategy
- Add integration tests for tool dispatch ordering
- Test PDF extraction with poppler installed/uninstalled
- Test provider detection with env vars

### 3. Documentation Gaps
- API provider configuration guide
- PDF extraction requirements (poppler installation)
- /rewind and /branch usage examples

## Token Efficiency

### What Saved Tokens
- Many gaps already implemented (didn't need to code them)
- Clear spec reduced back-and-forth clarification
- Existing patterns (Provider enum) reused successfully

### What Wasted Tokens
- TUI confusion (deleted wrong crate, had to restore)
- Conversation access attempts (architecture mismatch)
- Multiple build attempts before success

### Estimated Usage
- **Total**: ~30,000 tokens
- **Effective**: ~20,000 tokens (actual gap closure)
- **Overhead**: ~10,000 tokens (fixing mistakes, exploration)

## Key Takeaways

1. **Read the source** - Gap analysis docs + actual JS source = clarity
2. **Verify assumptions** - Check what's already implemented before fixing
3. **Understand architecture** - Event-driven TUI vs direct state access
4. **Incremental builds** - `cargo check` > `cargo build` for iteration
5. **Document as you go** - Changelog, session summary, lessons learned

## Next Steps

1. Create git branch for v0.14.0 release
2. Commit all changes with clear message
3. Push and create PR
4. Merge to main
5. Plan P2 gap closure sprint
