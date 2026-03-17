# Tasks: tools-completeness

## Task List

- [x] T1: Add `image` and `cron` crates to workspace Cargo.toml and claude-tools Cargo.toml
- [x] T2: Implement CronScheduler tokio background task in cron.rs
- [x] T3: Rewrite glob_tool.rs to use `ignore` crate (WalkBuilder) instead of `glob`
- [x] T4: Add binary file detection and image block return to read.rs (was already done)
- [x] T5: Add PDF text extraction to read.rs (pdftotext shell command) (was already done)
- [x] T6: Add CRLF detection and preservation to edit.rs (was already done)
- [x] T7: Add token-saver output compression to bash.rs
- [x] T8: Create image_resize.rs helper and apply in bash.rs image formatting
- [x] T9: Fix convert_blocks_to_api in claude-core/agent_loop.rs to emit real image blocks
- [x] T10: cargo build verification — zero errors ✅
