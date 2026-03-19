---
name: clauderust-dev
description: Build, test, install, and deploy clauderust (the Rust Claude Code CLI)
user_invocable: true
---

# Clauderust Dev & Deploy

Perform the requested development action for the clauderust project at `/Volumes/T7Shield/Work2026/claude-rust`.

## Workflow

Determine the user's intent from any arguments provided:

| Keyword(s) | Action |
|------------|--------|
| `build` | `cargo build` (debug) |
| `release` | `cargo build --release` |
| `test` | `cargo test --workspace` |
| `check` / `lint` | `cargo clippy --workspace` |
| `install` | Install debug binary to `~/.cargo/bin` |
| `bundle` / `mac` / `universal` | Build macOS universal binary via `scripts/bundle-mac.sh` |
| `deploy` | Install release binary to `~/.cargo/bin/clauderust` |
| `full` / `all` | test → bundle → deploy |
| (no args) | Run the standard dev cycle: build → test → install |

### Standard Dev Cycle (no args)

```bash
cd /Volumes/T7Shield/Work2026/claude-rust

# 1. Build
cargo build 2>&1 | tail -5

# 2. Test
cargo test --workspace 2>&1 | tail -20

# 3. Install locally (debug build, fast)
cargo install --path crates/claude-cli --locked 2>&1 | tail -5

# 4. Verify
clauderust --version
```

### Install (debug, fast iteration)

```bash
cd /Volumes/T7Shield/Work2026/claude-rust
cargo install --path crates/claude-cli --locked 2>&1 | tail -5
clauderust --version
```

### Bundle macOS Universal Binary

```bash
cd /Volumes/T7Shield/Work2026/claude-rust
bash scripts/bundle-mac.sh 2>&1 | tail -20

# Output: dist/mac/clauderust (arm64 + x86_64 universal)
# Archive: dist/mac/clauderust-v{VERSION}-macos-universal.tar.gz
ls -lh dist/mac/
file dist/mac/clauderust
```

### Deploy (universal binary to PATH)

```bash
cp /Volumes/T7Shield/Work2026/claude-rust/dist/mac/clauderust ~/.cargo/bin/clauderust
clauderust --version
file ~/.cargo/bin/clauderust
```

### Full Release Cycle

```bash
cd /Volumes/T7Shield/Work2026/claude-rust

# 1. Run tests
cargo test --workspace 2>&1 | tail -20

# 2. Bundle universal binary
bash scripts/bundle-mac.sh 2>&1 | tail -10

# 3. Deploy
cp dist/mac/clauderust ~/.cargo/bin/clauderust

# 4. Verify
clauderust --version
file ~/.cargo/bin/clauderust
```

## Key Paths

| Path | Purpose |
|------|---------|
| `/Volumes/T7Shield/Work2026/claude-rust` | Project root |
| `crates/claude-cli` | Main binary crate |
| `scripts/bundle-mac.sh` | macOS universal binary builder |
| `dist/mac/clauderust` | Built universal binary |
| `~/.cargo/bin/clauderust` | Deployed binary (on PATH) |
| `~/.claude/skills/` | User skills directory |
| `~/.config/clauderust/` | User config |

## After Deploying

Verify the deployment worked:
```bash
clauderust --version
which clauderust
```

If testing skills after deploy, confirm skill loading works:
```bash
clauderust -p "/help"
```
