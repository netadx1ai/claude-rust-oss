# Deployment Summary - v0.17.3

**Date:** 2026-03-20
**Version:** 0.17.3
**Status:** ✅ Deployed

---

## 🎉 Release Highlights

**Thinking Animation + Bash Tool Fix**

- **Thinking animation** with text roll (typing) effect
- **Bordered box** containers for thinking blocks (responsive width)
- **Animated spinner** + dots in header
- **Blinking cursor** at end of rolling text
- **Bash tool fix** for macOS sandbox-exec compatibility

---

## 📦 Deployed Artifacts

### Binary
- **Location:** `~/bin/clauderust`
- **Size:** 28.6 MB
- **Permissions:** `-rwxr-xr-x`
- **Status:** ✅ Deployed

### Git Tags
- **Tag:** v0.17.3
- **Branch:** main
- **Status:** Ready to push

---

## 🚀 New Features

### Thinking Animation

#### Visual Effect
```
╭────────────── ⠋ Thinking... ───────────────╮
│ This is the thinking content that rolls   │
│ in character by character with a blinking │
│ cursor█                                   │
╰────────────────────────────────────────────╯
```

#### Features
- **Text Roll Animation**: Characters appear progressively (~20 chars/tick)
- **Spinner**: 10-frame Braille spinner (`⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏`)
- **Animated Dots**: Cycling dots in header ("Thinking", "Thinking.", "Thinking..", "Thinking...")
- **Bordered Box**: Rounded corners (╭─╮│╰─╯) with dynamic width (30-80 chars)
- **Blinking Cursor**: Block cursor (█) with rapid blink at text end
- **Auto-expand**: Box expands when thinking completes

#### Technical Implementation
- `tick_thinking()` called every frame (~30 FPS) during streaming/tool execution
- Text roll advances ~20 characters per tick for smooth effect
- Spinner frame cycles through 10 Braille characters
- Box width calculated based on content width (responsive)

---

## 🐛 Bug Fixes

### Bash Tool Exit Code -1 on macOS

**Problem:** Bash commands failing with exit code -1 on macOS.

**Root Cause:** `resolve_shell()` returned shell name ("bash") instead of full path ("/bin/bash"). macOS `sandbox-exec` couldn't locate the shell.

**Fix:** Modified `resolve_shell()` to return full paths:
- `bash` → `/bin/bash`
- `zsh` → `/bin/zsh`
- `sh` → `/bin/sh`
- `fish` → dynamically resolved via `which` crate

**Files Changed:**
- `crates/claude-tools/src/lib.rs`

---

## 📝 Files Modified

### Core Changes (Thinking Animation)
| File | Lines Changed | Description |
|------|---------------|-------------|
| `crates/claude-tui/src/output.rs` | +150 | ThinkingProgress message, rendering, tick_thinking() |
| `crates/claude-tui/src/app.rs` | +2 | tick_thinking() call in event loop |
| `crates/claude-tui/src/events.rs` | +2 | ThinkingText, ThinkingDone events |
| `crates/claude-tui/src/transcript.rs` | +3 | ThinkingProgress handling |
| `crates/claude-cli/src/repl.rs` | +5 | Forward StreamingThinking events |
| `crates/claude-cli/src/commands/replay.rs` | +2 | Map StreamingThinking |
| `crates/claude-cli/src/remote_viewer.rs` | +2 | Map StreamingThinking |

### Bug Fix
| File | Lines Changed | Description |
|------|---------------|-------------|
| `crates/claude-tools/src/lib.rs` | +30 | resolve_shell() full path fix |

---

## 🧪 Testing

### Manual Testing Checklist
- [ ] Thinking animation displays during complex queries
- [ ] Text rolls in smoothly (not instant)
- [ ] Spinner animates in header
- [ ] Dots animate (0-3 dots)
- [ ] Cursor blinks at end of text
- [ ] Box expands when thinking completes
- [ ] Box width adapts to content
- [ ] Bash commands work on macOS

### Build Status
```
✅ Debug build: Success
✅ Release build: Success (43.41s)
✅ Binary deployed: ~/bin/clauderust (28.6 MB)
```

---

## 📊 Version Comparison

| Metric | v0.17.2 | v0.17.3 |
|--------|---------|---------|
| Binary Size | 28.5 MB | 28.6 MB |
| Thinking Animation | ❌ | ✅ |
| Bordered Thinking Box | ❌ | ✅ |
| Bash macOS Fix | ❌ | ✅ |

---

## 🔗 Related Issues

- Thinking animation matches JS reference implementation
- Text roll effect similar to terminal typing animations
- Bordered boxes consistent with tool output styling

---

## 📋 Deployment Checklist

- [x] Version bumped in `Cargo.toml` (0.17.2 → 0.17.3)
- [x] CHANGELOG.md updated
- [x] Release build completed
- [x] Binary copied to ~/bin/clauderust
- [x] Binary permissions set (executable)
- [ ] Git tag created (v0.17.3)
- [ ] Git tag pushed to origin
- [ ] Deployment summary created

---

## 🚀 Next Steps

```bash
# Create and push git tag
git tag v0.17.3
git push origin v0.17.3

# Verify deployment
~/bin/clauderust --version
```
