# Qwen Alibaba OAuth Integration

## Overview

This implementation adds support for Qwen (Alibaba Cloud) OAuth 2.0 authentication and DashScope web search provider to Claude Code Rust implementation.

## Features

### 1. Qwen OAuth 2.0 Device Flow

- Implements RFC 8628 (OAuth 2.0 Device Authorization Grant)
- PKCE support (RFC 7636) with SHA-256 code challenge
- Automatic token refresh
- Persistent credential caching (`~/.qwen/oauth_creds.json`)

### 2. DashScope Web Search Provider

- Server-side web search via Alibaba Cloud DashScope API
- Returns structured search results with titles, URLs, and snippets
- Supports result filtering by domain

## OAuth Flow

```
┌─────────┐                    ┌─────────┐                    ┌──────────┐
│  Client │                    │  Qwen   │                    │  Browser │
│         │                    │  Server │                    │          │
└────┬────┘                    └────┬────┘                    └────┬─────┘
     │                              │                              │
     │  1. Request Device Code      │                              │
     │─────────────────────────────>│                              │
     │                              │                              │
     │  2. Return device_code,      │                              │
     │     user_code, verification  │                              │
     │     URI                      │                              │
     │<─────────────────────────────│                              │
     │                              │                              │
     │  3. Open browser             │                              │
     │────────────────────────────────────────────────────────────>│
     │                              │                              │
     │                              │  4. User enters user_code    │
     │                              │<─────────────────────────────│
     │                              │                              │
     │                              │  5. User authorizes          │
     │                              │<─────────────────────────────│
     │                              │                              │
     │  6. Poll for token           │                              │
     │─────────────────────────────>│                              │
     │                              │                              │
     │  7. authorization_pending    │                              │
     │<─────────────────────────────│                              │
     │                              │                              │
     │  ... (polling continues) ... │                              │
     │                              │                              │
     │  8. Return access_token      │                              │
     │<─────────────────────────────│                              │
     │                              │                              │
```

## Configuration

### OAuth Endpoints

- Base URL: `https://chat.qwen.ai`
- Device Code: `/api/v1/oauth2/device/code`
- Token: `/api/v1/oauth2/token`

### Client Configuration

```rust
const QWEN_OAUTH_CLIENT_ID: &str = "f0304373b74a44d2b584a3fb70ca9e56";
const QWEN_OAUTH_SCOPE: &str = "openid profile email model.completion";
```

## Usage

### Authentication

```rust
use claude_qwen::{QwenOAuth2Client, run_device_flow, AuthResult};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = QwenOAuth2Client::new();
    
    // Run device authorization flow
    let result = run_device_flow(&client, false).await?;
    
    match result {
        AuthResult::Success => println!("Authentication successful!"),
        AuthResult::Timeout { message } => println!("Timeout: {}", message),
        AuthResult::Cancelled { message } => println!("Cancelled: {}", message),
        AuthResult::Error { message } => println!("Error: {}", message),
        AuthResult::RateLimit { message } => println!("Rate limited: {}", message),
    }
    
    Ok(())
}
```

### Web Search

```rust
use claude_qwen::dashscope::dashscope_search;

let result = dashscope_search(
    "Rust programming",
    &access_token,
    &resource_url,
    10, // max results
).await?;

for item in result.results {
    println!("Title: {}", item.title);
    println!("URL: {}", item.url);
    println!("Snippet: {}", item.content);
}
```

## Credential Storage

Credentials are stored in `~/.qwen/oauth_creds.json`:

```json
{
  "access_token": "eyJ...",
  "refresh_token": "eyJ...",
  "expiry_date": 1234567890000,
  "token_type": "Bearer",
  "resource_url": "https://api.qwen.ai"
}
```

## Error Handling

The implementation handles various error conditions:

- **401 Unauthorized**: Device code expired or invalid
- **429 Too Many Requests**: Rate limiting from server
- **authorization_pending**: User has not yet authorized
- **slow_down**: Server requests slower polling
- **expired_token**: Automatic refresh attempted

## Testing

```bash
cargo test -p claude-qwen
```

## References

- [RFC 8628 - OAuth 2.0 Device Authorization Grant](https://tools.ietf.org/html/rfc8628)
- [RFC 7636 - PKCE](https://tools.ietf.org/html/rfc7636)
- JS Reference: `qwen-code/packages/core/src/qwen/qwenOAuth2.ts`
- JS Reference: `qwen-code/packages/core/src/tools/web-search/providers/dashscope-provider.ts`
