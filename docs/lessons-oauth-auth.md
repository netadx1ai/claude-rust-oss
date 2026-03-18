# Lessons Learned: OAuth Authentication (2026-03-18)

## Context
Implementing OAuth token authentication for clauderust to work with Claude Max/Pro subscriptions without requiring a manual API key.

## Key Discoveries

### 1. Claude Code stores credentials in TWO keychain entries
- `"Claude Code-credentials"` — JSON blob with `claudeAiOauth.accessToken` (OAuth token)
- `"Claude Code"` — hex-encoded API key (from `org:create_api_key` flow, only for console users)

### 2. OAuth tokens REQUIRE Claude Code system prompt
The Anthropic API validates that OAuth token requests include `"You are Claude Code, Anthropic's official CLI for Claude."` as the first system prompt block. Without it, returns generic `400 invalid_request_error: "Error"` with no details.

**This took hours to discover.** The fix was found by studying CLIProxyAPI's `checkSystemInstructions()` function in `claude_executor.go`.

### 3. OAuth tokens also require
- URL: `/v1/messages?beta=true`
- Header: `anthropic-beta: claude-code-20250219,oauth-2025-04-20,interleaved-thinking-2025-05-14`
- Body: `thinking: {type: "enabled", budget_tokens: N}` with `max_tokens > budget_tokens`
- Header: `Authorization: Bearer <token>` (NOT `x-api-key`)

### 4. TLS implementation doesn't matter
Initially suspected TLS fingerprinting (JA3/JA4) was blocking requests. Tested `rustls` vs `native-tls` vs Go's `net/http` vs Node.js `fetch` vs `curl` — all got the same `400 Error`. The issue was always the missing system prompt.

### 5. `org:create_api_key` scope unavailable for Max/Pro
Max/Pro subscription accounts cannot create API keys via the OAuth `org:create_api_key` scope. This is only available for API console accounts. The workaround is using the OAuth token directly with proper headers.

### 6. CLIProxyAPI is an invaluable reference
When stuck on undocumented API behavior, studying CLIProxyAPI's Go implementation (`claude_executor.go`) revealed the solution. The unpacked Claude Code JS source was also critical for understanding the OAuth flow.

## What Went Wrong
- Spent ~3 hours testing curl/node/go with identical headers, thinking it was TLS fingerprinting
- The generic `400 "Error"` response hides the real issue — no way to debug without a working reference implementation
- Initially tried routing through CLIProxyAPI as a proxy instead of learning from its implementation

## What Went Right
- Unpacking Claude Code's bundled JS revealed the exact OAuth flow, URLs, scopes, and client ID
- CLIProxyAPI's `checkSystemInstructions()` was the breakthrough discovery
- The final solution is clean: no proxy dependency, direct API calls with correct headers

## Follow-up Fix (2026-03-19): Auth Resolution Order & Default Model

### 7. Auth resolution order matters
CLIProxyAPI auth files (`~/.cli-proxy-api/claude-*.json`) can contain stale/expired tokens. When these are checked before the Claude Code keychain, they shadow valid credentials and cause 401 errors. **Fix**: moved keychain OAuth (step 4) before CLIProxyAPI files (step 5).

### 8. Default model IDs must be real
`claude-sonnet-4-5-20250929` was a fabricated model ID that doesn't exist in the API. The API returns `400 unknown provider` for invalid model IDs. **Fix**: default to `claude-sonnet-4-6`.

### 9. Clap `env` attribute treats empty strings as values
`#[arg(env = "CC_MODEL")]` in clap will parse `CC_MODEL=""` as `Some("")`, not `None`. This bypasses the `get_non_empty` filtering in `EnvVars`. **Fix**: removed `env` from clap, use `EnvVars::model_override()` explicitly in `resolve_model()`.

### 10. Shell env vars survive `unset` in subshells
Setting `CC_MODEL=` only clears the var for the current command prefix. Parent process env vars persist in Claude Code's Bash tool. The real fix is removing them from `~/.zshrc` and `~/.bash_profile`, then starting a new shell.
