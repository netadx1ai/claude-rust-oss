# Tasks: tools-completeness

## Task List

- [ ] T1: Add `image` and `cron` crates to workspace Cargo.toml and claude-tools Cargo.toml
- [ ] T2: Implement CronScheduler tokio background task in cron.rs
- [ ] T3: Rewrite glob_tool.rs to use `ignore` crate (WalkBuilder) instead of `glob`
- [ ] T4: Add binary file detection and image block return to read.rs
- [ ] T5: Add PDF text extraction to read.rs (pdftotext shell command)
- [ ] T6: Add CRLF detection and preservation to edit.rs
- [ ] T7: Add token-saver output compression to bash.rs
- [ ] T8: Create image_resize.rs helper and apply in bash.rs image formatting
- [ ] T9: Fix convert_blocks_to_api in claude-core/agent_loop.rs to emit real image blocks
- [ ] T10: cargo build verification — zero errors
