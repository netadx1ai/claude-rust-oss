# JS vs Rust Tool Implementation Gap Analysis

Detailed comparison of the actual JS (Claude Code CLI) tool implementations against
the Rust reimplementation in `crates/claude-tools/`.

---

## 1. BashTool

### JS source: `05-tool-bash.js` (lines 138462-138705, 440262-440489)
### Rust source: `crates/claude-tools/src/bash.rs`

### 1.1 Sandbox Profile Generation

**JS**: The sandbox system is far more sophisticated:
- Configurable per-command: `readConfig`, `writeConfig`, `needsNetworkRestriction`,
  `allowUnixSockets`, `allowAllUnixSockets`, `allowLocalBinding`, `allowPty`,
  `allowGitConfig`, `enableWeakerNetworkIsolation`.
- Uses a `SandboxConfig` object that derives read/write/network rules from:
  permissions settings, CLAUDE.md configs, `.claude/settings.json`, and per-tool
  permission context.
- Generates deny-write-unlink rules for protected paths (`.git/hooks`,
  `.git/config`, credential files) using regex patterns.
- **Linux support**: Separate `aW7()` path that uses seccomp + namespace sandboxing
  with HTTP/SOCKS proxy bridges for network isolation.
- **Sandbox violation monitoring**: Spawns `log stream --predicate` to watch for
  macOS sandbox deny events and reports them. Violations are tracked in a store
  (`lM6` class) with per-command attribution via base64-encoded command tags
  (`CMD64_..._END`).
- **Quarantine removal**: On macOS, checks if bundled ripgrep binary is only
  linker-signed, and runs `codesign --sign -` + `xattr -d com.apple.quarantine`
  to fix it (line 41254-41271).
- Read config supports `allowAllExcept` / `denyAllExcept` patterns with glob
  matching.
- Write config uses deny-before-allow ordering with `file-write-unlink` deny
  rules that walk up parent directories.

**Rust**: Simple hardcoded seatbelt profile:
- Only supports macOS `sandbox-exec`.
- Hardcoded paths: `/usr`, `/bin`, `/sbin`, `/Library`, `/System`, `/dev`,
  `/private/tmp`, `/var`, `/opt`, `/nix`.
- Grants full read to `$HOME`, read+write to CWD and TMPDIR.
- No Linux sandboxing at all.
- No violation monitoring.
- No per-command customization of read/write configs.
- No protected path deny rules.

**Gaps**:
- [ ] Linux sandbox support (seccomp/namespace)
- [ ] Per-command read/write config from permission settings
- [ ] Deny-write-unlink rules for `.git/hooks`, `.git/config`, credentials
- [ ] Sandbox violation monitoring and attribution
- [ ] Network proxy bridge for sandbox network isolation
- [ ] Quarantine removal for bundled binaries
- [ ] `allowAllExcept` / `denyAllExcept` read/write patterns

### 1.2 Background Task Auto-Promotion (Ctrl+B)

**JS output schema** includes:
- `backgroundedByUser: boolean` - True when user manually backgrounds with Ctrl+B
- `assistantAutoBackgrounded: boolean` - True when assistant-mode auto-backgrounds
  a long-running blocking command (exceeded blocking budget `T3z/1000` seconds)

**Rust**: Only has basic `run_in_background` flag. No Ctrl+B mechanism. No
assistant-mode auto-backgrounding.

**Gaps**:
- [ ] Ctrl+B user-initiated backgrounding
- [ ] Assistant-mode auto-backgrounding with blocking budget
- [ ] Corresponding output fields

### 1.3 Token Saver Output

**JS**: Has `tokenSaverOutput` field - compressed output sent to the model when
token-saver mode is active, while the UI still shows full stdout.

**Rust**: No token-saver concept at all.

### 1.4 Structured Content Blocks

**JS**: Has `structuredContent: C.array(C.any())` - when present, the
`mapToolResultToToolResultBlockParam` returns these blocks directly as the tool
result content, bypassing normal text formatting.

**Rust**: No structured content support. Only `ToolResult::Text`, `ToolResult::Error`,
`ToolResult::Image`, `ToolResult::Mixed`.

### 1.5 Large Output Persistence

**JS**: Has `persistedOutputPath` and `persistedOutputSize` fields. When output is
too large for inline, it writes to disk and returns a reference with a preview:
```js
rX1({ filepath: $, originalSize: H ?? 0, isJson: !1, preview: P.preview, hasMore: P.hasMore })
```

**Rust**: Only truncates output at `MAX_OUTPUT_BYTES` (1MB). No persistence to disk,
no preview+reference system.

### 1.6 Image Detection Regex

**JS**: `q.trim().match(/^data:([^;]+);base64,(.+)$/)` - matches the entire stdout
as a single base64 data URI. Trims whitespace first.

**Rust**: `data:(image/(?:png|jpeg|gif|webp));base64,([A-Za-z0-9+/=]+)` -
searches anywhere in text (not just the whole output). Restricts to specific
image types. Does not trim first.

**Gaps**:
- [ ] JS matches ANY media type; Rust only matches 4 image types
- [ ] JS matches entire trimmed output; Rust searches within text
- [ ] JS does not restrict to image types (could match `application/octet-stream`)

### 1.7 Return Code Interpretation

**JS**: Has `returnCodeInterpretation` and `noOutputExpected` fields for semantic
interpretation of non-error exit codes (e.g., `grep` returning 1 means "no matches").

**Rust**: Not implemented.

### 1.8 Simulated Sed Edit

**JS**: Has `_simulatedSedEdit` field - internal pre-computed sed edit result from
preview that skips actual command execution: `if (A._simulatedSedEdit) return await S3z(...)`.

**Rust**: Not implemented.

### 1.9 Shell Environment

**JS**: Reads shell from environment, supports configured shell path (`binShell`),
resolves via `KU()` (which checks PATH).

**Rust**: Always uses `/bin/bash`. No shell configuration.

---

## 2. ReadTool

### JS source: `06-tool-files.js` (lines 235433-235696)
### Rust source: `crates/claude-tools/src/read.rs`

### 2.1 Device File Blocklist

**JS**: Comprehensive blocklist:
```js
new Set(["/dev/zero", "/dev/random", "/dev/urandom", "/dev/full",
         "/dev/stdin", "/dev/tty", "/dev/console", "/dev/stdout",
         "/dev/stderr", "/dev/fd/0", "/dev/fd/1", "/dev/fd/2"])
```

**Rust**: Simple prefix check: `file_path.starts_with("/dev/")` - blocks ALL
`/dev/` paths, which is actually MORE restrictive.

**Difference**: Rust is stricter (blocks all /dev/), JS is more targeted but
allows non-listed /dev/ paths.

### 2.2 Binary File Extension List

**JS**: Uses `l54` for images: `new Set(["png", "jpg", "jpeg", "gif", "webp"])`.
Binary detection is different - the JS checks file content with magic bytes
(`NF6(Y)` function) rather than extension-based rejection.

**Rust**: Explicit binary extension list:
```rust
["exe", "dll", "so", "dylib", "o", "a", "lib", "bin", "class", "jar",
 "war", "ear", "pyc", "pyo", "wasm", "zip", "tar", "gz", "bz2", "xz",
 "7z", "rar", "iso", "dmg"]
```

**Gap**: JS uses content-based detection (magic bytes) for binary detection,
falling back gracefully when `read_to_string` fails. Rust uses extension list
which can miss unlisted binary files or reject text files with unusual extensions.

### 2.3 PDF Page Extraction

**JS**: Full PDF processing pipeline:
- Counts pages with `sX1()` and enforces max page limit (`eD1`/`R06`)
- Uses `wV8()` for page extraction (poppler-based: `pdftoppm` to JPEG images)
- Supports `pages` parameter that converts specific pages to images
- Falls back to whole-PDF base64 when poppler unavailable
- Returns typed result: either `type: "pdf"` or `type: "parts"` (extracted pages)
- Image processing with `Rk()` for resizing/compression

**Rust**: Sends entire PDF as base64 `application/pdf`. No page extraction. No
poppler integration. No page counting.

**Gaps**:
- [ ] Poppler-based page extraction (`pdftoppm`)
- [ ] Page range parsing and per-page JPEG conversion
- [ ] Page count validation
- [ ] Image resizing for extracted pages

### 2.4 Notebook Cell Rendering

**JS**: Returns structured `{ type: "notebook", file: { filePath, cells } }` where
`cells` is the parsed cell array. Respects `maxResultSizeChars` limit. Uses
`g6(u)` (JSON serialization) for size checking.

**Rust**: Returns plain text with `--- Cell N (type) ---` headers, outputs cell
sources and `[Output]` blocks. No structured format. No size limit check for
notebooks.

**Gaps**:
- [ ] Structured notebook output (cells array)
- [ ] Size limit enforcement for notebook content
- [ ] Error/traceback output rendering from notebook cells

### 2.5 Max Token Calculation

**JS**: Has `T56().maxTokens` configuration and `d54()` function that estimates
token count from file content and rejects files exceeding the token limit. Also
has `bV8(Y)` - bytes-per-token ratio by file extension. When feature flag
`tengu_pewter_gull` is enabled, calculates `maxBytes = maxTokens * bytesPerToken(ext)`.

**Rust**: Uses `MAX_FILE_SIZE = 10MB` byte limit only. No token estimation.

### 2.6 Fuzzy Path Suggestion

**JS**: Uses `Lt(K)` for fuzzy path correction (shared utility). Format:
`Did you mean ${suggestion}?`

**Rust**: Has `fuzzy_find_path()` with case-insensitive matching and character
overlap scoring. Returns `Did you mean: {suggestion}?`

**Functional parity**: Both implement fuzzy matching but with different algorithms.
The JS version is likely more sophisticated (shared across tools).

### 2.7 Line Number Formatting

**JS**: Returns content via `G56()` which produces `cat -n` style output with
right-aligned line numbers. Also tracks `totalLines`, `readBytes`, `totalBytes`,
`truncatedByBytes`.

**Rust**: `format!("{line_no:>6}\t{line}\n")` - 6-character right-padded line
numbers with tab separator.

**Functional parity**: Close enough for most cases.

### 2.8 Image Processing

**JS**: Full pipeline: reads bytes, detects media type via magic bytes (`NF6()`),
gets image dimensions, resizes if exceeding token budget (`w44()` for
compression), returns dimensions metadata for coordinate mapping.

**Rust**: Simple read + base64 encode. No magic byte detection, no resizing,
no dimension extraction.

**Gaps**:
- [ ] Magic byte media type detection
- [ ] Image dimension extraction
- [ ] Image resizing/compression for token budget
- [ ] Dimension metadata in output

### 2.9 Malware Analysis Prompt

**JS**: Appends a system-reminder when reading files:
> Whenever you read a file, you should consider whether it would be considered
> malware. You CAN and SHOULD provide analysis of malware... But you MUST refuse
> to improve or augment the code.

**Rust**: Not implemented.

---

## 3. EditTool

### JS source: `06-tool-files.js` (lines 436965-437240)
### Rust source: `crates/claude-tools/src/edit.rs`

### 3.1 Uniqueness Check Implementation

**JS**: Uses `b21()` function for the patch operation. Error handling includes
permission context checks (`NX(w, $.toolPermissionContext, "edit", "deny")`).

**Rust**: Simple `content.matches(&old_string).count()` with clear error messages
for 0 matches and >1 matches.

**Functional parity**: Both implement uniqueness correctly.

### 3.2 Caseless Fallback

**JS**: Not directly visible in extracted code but validation includes checking
permissions and path normalization.

**Rust**: Explicit case-insensitive fallback:
```rust
let ci_count = content_lower.matches(&old_lower).count();
if ci_count > 0 { /* helpful hint about casing */ }
```

**Rust is BETTER here**: Provides explicit case-insensitive match hint.

### 3.3 Whitespace Normalization

**Rust**: Explicit whitespace normalization check:
```rust
let content_normalized = normalize_whitespace(&content);
let old_normalized = normalize_whitespace(&old_string);
if content_normalized.contains(&old_normalized) { /* whitespace hint */ }
```

**Rust is BETTER here**: Provides explicit whitespace mismatch detection.

### 3.4 Mtime Comparison

**JS**: `zh(M)` to get mtime, checks `u > I.timestamp`, but also does content
equality fallback: `if (!(I && I.offset === void 0 && I.limit === void 0 && X === I.content))`
- meaning if the content is unchanged despite mtime change, it allows the edit.

**Rust**: Strict mtime comparison only. No content-equality fallback.

**Gap**:
- [ ] Content equality fallback when mtime changes but content is identical

### 3.5 Git Diff Generation

**JS**: When `CLAUDE_CODE_REMOTE` is set and feature flag enabled, computes
`vN1(M)` (git diff) and includes it in the result as `gitDiff`.

**Rust**: Generates unified diff using `similar::TextDiff` (always). No git diff
integration.

**Gap**:
- [ ] Actual `git diff` output (vs synthetic unified diff)

### 3.6 Line Ending Preservation

**JS**: `RKz(M)` reads file and detects `encoding` and `lineEndings`. The
replacement respects detected line endings via `cq6(X, $)` which converts
old_string line endings, and `JD6($, f, H)` for new_string.

**Rust**: No line ending handling in Edit. The replacement is pure string
replacement.

**Gap**:
- [ ] Line ending detection and conversion in Edit tool

### 3.7 LSP Notification

**JS**: After edit, notifies LSP server: `L.changeFile(M, V)` and `L.saveFile(M)`.

**Rust**: No LSP integration.

### 3.8 User Modification Tracking

**JS**: `userModified` flag when user modifies proposed changes before accepting.
Result message includes `.  The user modified your proposed changes before accepting them.`

**Rust**: No user modification concept.

---

## 4. WriteTool

### JS source: `07-tool-search.js` (lines 140416-140424), `06-tool-files.js`
### Rust source: `crates/claude-tools/src/write.rs`

### 4.1 Line Ending Detection Algorithm

**JS**: Detects line endings from existing file content via `RKz()` function
which returns `{ content, fileExists, encoding, lineEndings }`.

**Rust**: `detect_line_ending()` counts `\r\n` vs `\n` occurrences, uses majority.
`normalize_line_endings()` converts accordingly.

**Functional parity**: Similar approach, Rust is clean and correct.

### 4.2 Parent Directory Creation

Both JS and Rust create parent directories. Functional parity.

### 4.3 External Modification Check

Both check mtime against stored value. Functional parity.

### 4.4 Encoding Detection

**JS**: Detects file encoding (UTF-8, etc.) and preserves it on write.

**Rust**: Always UTF-8. No encoding detection.

**Gap**:
- [ ] Non-UTF-8 encoding support

---

## 5. GlobTool

### JS source: `07-tool-search.js` (lines 41316-41332), `04-tool-dispatch.js` (lines 345766-345849)
### Rust source: `crates/claude-tools/src/glob_tool.rs`

### 5.1 Implementation Engine

**CRITICAL DIFFERENCE**: JS uses `rg --files --hidden` (ripgrep file listing)
for glob matching, not a glob library. This means:
- It respects `.gitignore` by default
- It uses ripgrep's file type detection
- It supports ripgrep's globbing syntax (not POSIX glob)
- It runs as a subprocess

**Rust**: Uses the `glob` crate (POSIX-style globbing):
- Does NOT respect `.gitignore`
- Different pattern syntax
- Pure Rust, no subprocess
- May have different behavior for edge cases

**Gap**:
- [ ] Use ripgrep `--files` for glob matching (matching JS behavior)
- [ ] `.gitignore` respect
- [ ] VCS directory exclusion (`.git`, `.svn`, `.hg`, `.bzr`)

### 5.2 Mtime Sorting

Both sort by mtime (newest first). Functional parity.

### 5.3 Result Cap

**JS**: `truncated` field in output schema. Caps at 100 per the output schema
definition.

**Rust**: `MAX_RESULTS = 100`. Shows `[Showing 100 of N matches]` when capped.

**Functional parity**.

### 5.4 Permission Deny Filter

**JS**: Applies permission-based deny globs:
```js
for (let u of G) { let I = u.startsWith("/") ? `!${u}` : `!**/${u}`; Z.push("--glob", I) }
for (let u of await Kz6(W)) Z.push("--glob", u);
```

**Rust**: No permission-based filtering.

**Gap**:
- [ ] Permission deny rules integration

### 5.5 Path Validation with Fuzzy Suggestion

**JS**: `validateInput` includes fuzzy path suggestion via `Lt(K)`:
`Did you mean ${_}?`

**Rust**: No fuzzy suggestion in Glob validation (only checks if directory exists).

### 5.6 Input Param Aliases

**JS**: `inputParamAliases: { directory: "path" }`

**Rust**: No input parameter aliases.

---

## 6. GrepTool

### JS source: `07-tool-search.js` (lines 345359-345696)
### Rust source: `crates/claude-tools/src/grep_tool.rs`

### 6.1 Ripgrep Binary Resolution

**JS** (three-tier resolution via `C81()`):
1. **System**: Check `USE_BUILTIN_RIPGREP` env var, try system `rg`
2. **Embedded**: If running in Bun (`UY()`), use `process.execPath --no-config`
   with `argv0: "rg"` - the Node/Bun binary itself IS ripgrep
3. **Bundled vendor**: `vendor/ripgrep/${arch}-${platform}/rg`

Also handles macOS code signing and quarantine removal for vendor binary.

**Rust**: `find_ripgrep()` using `which::which("rg")` then hardcoded fallback
paths: `/usr/local/bin/rg`, `/usr/bin/rg`, `/opt/homebrew/bin/rg`.

**Gaps**:
- [ ] Embedded mode (Bun binary IS ripgrep)
- [ ] Vendored binary resolution
- [ ] Code signing / quarantine handling
- [ ] `USE_BUILTIN_RIPGREP` env var support

### 6.2 Default Flags

**JS** always includes:
```js
["--hidden"]
for (let u of lEY) Z.push("--glob", `!${u}`);  // lEY = [".git", ".svn", ".hg", ".bzr"]
Z.push("--max-columns", "500");
```

**Rust**: Does NOT add `--hidden`, `--max-columns`, or VCS exclusion globs.

**Gaps**:
- [ ] `--hidden` flag (search hidden files)
- [ ] `--max-columns 500` (truncate long lines)
- [ ] VCS directory exclusion (`!.git`, `!.svn`, `!.hg`, `!.bzr`)

### 6.3 Pattern Escaping

**JS**: `if (A.startsWith("-")) Z.push("-e", A)` - uses `-e` flag to prevent
patterns starting with `-` from being interpreted as flags.

**Rust**: Uses `--` separator: `cmd.arg("--").arg(&pattern)` - which also works
but is different syntax.

**Functional parity**: Both handle this case, different approach.

### 6.4 Glob Parameter Splitting

**JS**: Splits glob on whitespace and commas (but preserves `{...}` groups):
```js
let I = K.split(/\s+/);
for (let g of I)
    if (g.includes("{") && g.includes("}")) u.push(g);
    else u.push(...g.split(",").filter(Boolean));
for (let g of u.filter(Boolean)) Z.push("--glob", g)
```

**Rust**: Passes glob as single `--glob` argument.

**Gap**:
- [ ] Multi-glob splitting (whitespace and comma separated)

### 6.5 Permission-Based Deny Globs

**JS**: Applies deny globs from permission context:
```js
let G = cG6(lG6(f.toolPermissionContext), G1());
for (let u of G) { Z.push("--glob", `!${I}`) }
for (let u of await Kz6(W)) Z.push("--glob", u);
```

**Rust**: No permission-based filtering.

### 6.6 files_with_matches Mtime Sorting

**JS**: After getting ripgrep results, stats all files and sorts by mtime:
```js
let V = await Promise.all(v.map((u) => $1().stat(u)));
let N = v.map((u, I) => [u, V[I]]).sort((u, I) => {
    let g = (I[1].mtimeMs ?? 0) - (u[1].mtimeMs ?? 0);
    if (g === 0) return u[0].localeCompare(I[0]);
    return g
}).map((u) => u[0]);
```

**Rust**: `sort_files_by_mtime()` does the same thing.

**Functional parity**: Both sort by mtime with name as tiebreaker (JS uses
`localeCompare`, Rust uses default `cmp`).

### 6.7 Relative Path Conversion

**JS**: `fm8(U)` converts absolute paths to relative (from cwd) for display.

**Rust**: Returns absolute paths as-is.

**Gap**:
- [ ] Convert paths to relative for display

### 6.8 Structured Output

**JS**: Returns structured `{ mode, numFiles, filenames, content, numLines,
numMatches, appliedLimit, appliedOffset }`.

**Rust**: Returns plain text output. The pagination metadata is embedded in text.

### 6.9 Input Parameter Aliases

**JS**: Extensive aliases:
```js
inputParamAliases: {
    c: "-C", C: "-C", a: "-A", A: "-A", b: "-B", B: "-B",
    n: "-n", i: "-i", include: "glob", regex: "pattern",
    search: "pattern", directory: "path"
}
```

**Rust**: No input parameter aliases.

---

## 7. ToolDispatcher

### JS source: `04-tool-dispatch.js` (lines 370543-370625, 375131-375234)
### Rust source: `crates/claude-tools/src/dispatch.rs`

### 7.1 Concurrency Grouping Algorithm

**JS** (`qbY()`): Groups consecutive concurrency-safe tool uses into batches.
Non-concurrent tools break the sequence:
```js
A.reduce((K, Y) => {
    let w = isConcurrencySafe(Y);
    if (w && K[K.length - 1]?.isConcurrencySafe) K[K.length - 1].blocks.push(Y);
    else K.push({ isConcurrencySafe: w, blocks: [Y] });
    return K
}, [])
```
This means: `[Read, Read, Bash, Read, Read]` becomes
`[[Read,Read], [Bash], [Read,Read]]`.

**Rust**: Partitions ALL tools into two flat lists (concurrent vs sequential),
executes all concurrent first, then all sequential. Does NOT preserve interleaving.

**CRITICAL GAP**: Rust destroys the ordering guarantee. If the model sends
`[Read, Edit, Read]`, JS runs: Read (concurrent) -> Edit (sequential) -> Read
(concurrent). Rust runs: Read+Read (concurrent) -> Edit (sequential). The second
Read might see stale data.

### 7.2 Max Concurrency

**JS**: `parseInt(process.env.CLAUDE_CODE_MAX_TOOL_USE_CONCURRENCY || "", 10) || 10`
- configurable via environment variable.

**Rust**: `const MAX_CONCURRENCY: usize = 10` - hardcoded.

**Gap**:
- [ ] Configurable concurrency via env var

### 7.3 Streaming Tool Execution (Pi6)

**JS**: The `Pi6` class is a streaming tool executor that:
- Accepts tools as they arrive from the streaming response
- Queues and processes concurrency-safe tools immediately
- Blocks non-concurrent tools until preceding tools complete
- Can discard pending tools (`this.discarded = true`)
- Handles sibling abort (cancels parallel tools if one errors)
- Reports progress via pending progress events
- Creates synthetic error messages for cancelled/discarded tools

**Rust**: No streaming execution. All tool uses must be collected before dispatch.

**Gap**:
- [ ] Streaming tool execution (process tools as they arrive)
- [ ] Sibling abort on error
- [ ] Progress reporting during execution
- [ ] Discard mechanism for streaming fallback

### 7.4 Context Modification

**JS**: Tools can return `contextModifier` functions that update the execution
context for subsequent tools:
```js
if ($.contextModifier) {
    O[H].push(j)  // accumulate modifiers per tool use
}
// After concurrent batch completes:
for (let j of H) z = j(z)  // apply modifiers
```

**Rust**: No context modification mechanism.

### 7.5 Tool Lookup

**JS**: `dK(q.options.tools, Y.name)` - looks up from the options context.
Also applies `Fk1(K, A.input)` for input parameter alias normalization.

**Rust**: `find_tool(&self, name: &str)` - case-insensitive name + aliases check.
No input alias normalization at dispatch level.

### 7.6 In-Progress Tracking

**JS**: `Y.setInProgressToolUseIDs((w) => new Set([...w, _.id]))` - tracks which
tools are currently executing for UI progress display.

**Rust**: No in-progress tracking.

---

## Summary of Critical Gaps (Priority Order)

### P0 - Correctness Issues
1. **Dispatch ordering**: Rust flattens concurrent/sequential instead of preserving
   interleaved groups -- can cause data races between Edit and Read
2. **Glob uses wrong engine**: JS uses `rg --files` (respects .gitignore); Rust
   uses `glob` crate (does not)
3. **Grep missing `--hidden` flag**: JS always searches hidden files; Rust does not
4. **Grep missing VCS exclusion**: JS excludes `.git/.svn/.hg/.bzr`; Rust does not

### P1 - Feature Gaps
5. **No Linux sandbox support** (seccomp/namespace)
6. **Sandbox configuration** is hardcoded, not derived from permissions
7. **No streaming tool execution** (Pi6)
8. **No PDF page extraction** (poppler integration)
9. **No image resizing** for token budget in Read tool
10. **No token-saver output** in Bash
11. **No structured content** in Bash results
12. **No large output persistence** to disk

### P2 - Polish Gaps
13. Grep: missing `--max-columns 500`, relative path output, glob splitting
14. Grep: missing vendored ripgrep resolution
15. Edit: no content-equality fallback for mtime check
16. Edit: no line ending preservation
17. Write: no encoding detection
18. Read: no magic-byte binary detection
19. Input parameter aliases missing across all tools
20. No `CLAUDE_CODE_MAX_TOOL_USE_CONCURRENCY` env var
