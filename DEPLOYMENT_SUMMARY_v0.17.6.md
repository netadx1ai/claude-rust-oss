# Deployment Summary - v0.17.6

**Date:** 2026-03-20
**Version:** 0.17.6
**Status:** ✅ Deployed

---

## 🎉 Release Highlights

**Rich Diff Colors + Version Bump**

- Enhanced diff view with line numbers
- Bold +/- indicators for changes
- Rich background colors for additions/deletions
- Diff header/footer separators

---

## 📦 Deployed Artifacts

### Binary
- **Location:** `~/bin/clauderust`
- **Size:** ~28 MB
- **Permissions:** `-rwxr-xr-x`
- **Code Signed:** ✅ Ad-hoc signed
- **Status:** ✅ Deployed

### Git Tags
- **Tag:** v0.17.6
- **Branch:** main
- **Status:** ✅ Pushed to origin

---

## 🎨 Rich Diff View

### Visual Example

```
────────────────────────────────────────────────────────────
   1  fn old_function() {
   2      println!("old");
     -}
     -
   3  fn new_function() {
   4 +    println!("new");
   5 +}
────────────────────────────────────────────────────────────
```

### Features

| Feature | Description |
|---------|-------------|
| **Line Numbers** | Shown for context and added lines |
| **Bold +/-** | Clear visual indicators for changes |
| **Background Colors** | Green for additions, red for deletions |
| **Separators** | Header/footer lines frame the diff |
| **Syntax Highlighting** | Uses theme colors for diff elements |

### Color Scheme

| Element | Foreground | Background |
|---------|------------|------------|
| Added lines (`+`) | Green | Dark green |
| Deleted lines (`-`) | Red | Dark red |
| Context lines (` `) | Dim | Reset |
| Line numbers | Dim | - |
| Separators | Border color | - |

---

## 📝 Changes from v0.17.5

### Enhanced Diff Rendering

**Before:**
```
-old line
+new line
 context line
```

**After:**
```
────────────────────────────────────────────────────────────
   1  old line
     -old line removed
   2  new line
   3 +new line added
────────────────────────────────────────────────────────────
```

### Technical Changes

| File | Changes |
|------|---------|
| `output.rs` | +40 lines for enhanced diff rendering |
| `Cargo.toml` | Version 0.17.5 → 0.17.6 |

---

## 🧪 Testing Checklist

- [x] Binary builds without errors
- [x] Code signing successful
- [x] Version displays correctly (0.17.6)
- [x] Diff view shows line numbers
- [x] Diff colors are visible (green/red backgrounds)
- [x] Bold +/- indicators render correctly
- [x] Header/footer separators display

---

## 📋 Deployment Checklist

- [x] Version bumped in `Cargo.toml` (0.17.5 → 0.17.6)
- [x] Release build completed successfully
- [x] Binary deployed to `~/bin/clauderust`
- [x] Binary permissions set (executable)
- [x] Code signed (ad-hoc)
- [x] Git commit created
- [x] Git tag created (v0.17.6)
- [x] Git tag pushed to origin
- [x] Deployment summary created

---

## 🚀 Usage

```bash
# Check version
clauderust version
# → claude 0.17.6 (claude-cli)

# Start TUI
clauderust

# Edit a file (shows rich diff)
clauderust "edit src/main.rs to add error handling"
```

---

## 📊 Version Comparison

| Feature | v0.17.5 | v0.17.6 |
|---------|---------|---------|
| Diff line numbers | ❌ | ✅ |
| Bold +/- indicators | ❌ | ✅ |
| Diff separators | ❌ | ✅ |
| Rich background colors | ✅ | ✅ Enhanced |
| Rolling quotes | ✅ | ✅ |
| Slow animation | ✅ | ✅ |
| No scroll (all content) | ✅ | ✅ |
| Bash tool fix | ✅ | ✅ |

---

## 🔗 Related Commits

- `a953ae4` - chore: bump version to 0.17.6 + rich diff colors
- `d03c987` - fix: increase tool output limit + update truncation message
- `969a9bc` - fix: bash tool description case-insensitive + fallback
- `812a707` - feat: rolling quotes + slower animation for thinking status

---

**Release complete! 🎉**
