//! WebFetchTool + WebSearchTool — web access tools.
//!
//! Features:
//! - WebFetch: HTTP GET with content extraction
//! - WebSearch: server-side search (delegates to API)
//! - Domain allow/block lists

use crate::{Tool, ToolContext, ToolPromptContext, ToolResult};
use anyhow::{bail, Result};
use async_trait::async_trait;

/// Domains that are blocked by default.
const BLOCKED_DOMAINS: &[&str] = &[
    "localhost",
    "127.0.0.1",
    "0.0.0.0",
    "169.254.169.254", // AWS metadata endpoint
];

// ---------------------------------------------------------------------------
// WebFetchTool
// ---------------------------------------------------------------------------

pub struct WebFetchTool;

#[async_trait]
impl Tool for WebFetchTool {
    fn name(&self) -> &str {
        "WebFetch"
    }

    fn description(&self) -> &str {
        "Fetch a web page and extract its content"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        r#"Fetches a URL and returns the page content as text. Extracts readable text from HTML pages.

Usage:
- Fetches the URL and returns a text representation of the page content
- HTML pages are converted to readable text with main content extracted
- Blocked from accessing localhost and cloud metadata endpoints
- Use this when you need to read documentation, check API responses, or get web content
- For searching the web, use WebSearch instead"#
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["url"],
            "properties": {
                "url": {
                    "type": "string",
                    "description": "The URL to fetch"
                },
                "prompt": {
                    "type": "string",
                    "description": "Optional prompt to process the fetched content"
                }
            }
        })
    }

    fn is_read_only(&self, _input: &serde_json::Value) -> bool {
        true
    }

    fn should_defer(&self) -> bool {
        true
    }

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        let url = input.get("url").and_then(|v| v.as_str()).unwrap_or("");
        if url.is_empty() {
            bail!("url is required");
        }
        if !url.starts_with("http://") && !url.starts_with("https://") {
            bail!("url must start with http:// or https://");
        }

        // Check blocked domains.
        if let Some(domain) = extract_domain(url) {
            if BLOCKED_DOMAINS.iter().any(|&d| domain == d || domain.ends_with(d)) {
                bail!("Access to {domain} is blocked");
            }
        }
        Ok(())
    }

    async fn execute(&self, input: serde_json::Value, _ctx: &mut ToolContext) -> Result<ToolResult> {
        let url = input["url"].as_str().unwrap_or("").to_string();

        // Use curl as a fallback since we don't have reqwest in this crate.
        let output = tokio::process::Command::new("curl")
            .args([
                "-sSL",
                "--max-time",
                "30",
                "--max-filesize",
                "5242880", // 5 MB
                "-H",
                "User-Agent: Claude-Code/1.0",
                "-H",
                "Accept: text/html,text/plain,application/json",
                &url,
            ])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .output()
            .await?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Ok(ToolResult::Error(format!(
                "Failed to fetch URL: {stderr}"
            )));
        }

        let body = String::from_utf8_lossy(&output.stdout).to_string();

        // Simple HTML stripping — extract text content.
        let text = if body.contains("<!DOCTYPE") || body.contains("<html") || body.contains("<HTML")
        {
            strip_html_tags(&body)
        } else {
            body
        };

        // Truncate very long content.
        let max_chars = 100_000;
        if text.len() > max_chars {
            let truncated = &text[..max_chars];
            Ok(ToolResult::Text(format!(
                "{truncated}\n\n[Content truncated: {} total chars]",
                text.len()
            )))
        } else {
            Ok(ToolResult::Text(text))
        }
    }

}

// ---------------------------------------------------------------------------
// WebSearchTool
// ---------------------------------------------------------------------------

pub struct WebSearchTool;

#[async_trait]
impl Tool for WebSearchTool {
    fn name(&self) -> &str {
        "WebSearch"
    }

    fn description(&self) -> &str {
        "Search the web for information"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        r#"Search the web for information using a search engine.

Usage:
- Returns search results with titles, URLs, and snippets
- Use this when you need to find current information not available in the codebase
- For reading a specific URL you already know, use WebFetch instead
- You can optionally filter by allowed_domains to restrict results to specific sites"#
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["query"],
            "properties": {
                "query": {
                    "type": "string",
                    "description": "The search query"
                },
                "allowed_domains": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Only return results from these domains"
                },
                "blocked_domains": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Exclude results from these domains"
                }
            }
        })
    }

    fn is_read_only(&self, _input: &serde_json::Value) -> bool {
        true
    }

    fn should_defer(&self) -> bool {
        true
    }

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        let query = input.get("query").and_then(|v| v.as_str()).unwrap_or("");
        if query.is_empty() {
            bail!("query is required");
        }
        Ok(())
    }

    async fn execute(
        &self,
        input: serde_json::Value,
        _ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        // WebSearch is a server-side tool — the actual search is performed by
        // the API. We return a structured request that the host application
        // will intercept and route to the search endpoint.
        let query = input["query"].as_str().unwrap_or("").to_string();
        let allowed_domains = input
            .get("allowed_domains")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str())
                    .map(String::from)
                    .collect::<Vec<_>>()
            });
        let blocked_domains = input
            .get("blocked_domains")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str())
                    .map(String::from)
                    .collect::<Vec<_>>()
            });

        let request = serde_json::json!({
            "type": "web_search_request",
            "query": query,
            "allowed_domains": allowed_domains,
            "blocked_domains": blocked_domains,
        });

        Ok(ToolResult::Text(
            serde_json::to_string(&request).unwrap_or_default(),
        ))
    }

}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Extract domain from a URL.
fn extract_domain(url: &str) -> Option<String> {
    let without_scheme = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let domain = without_scheme.split('/').next()?;
    let domain = domain.split(':').next()?; // Remove port.
    Some(domain.to_lowercase())
}

/// Very simple HTML tag stripping (for basic content extraction).
fn strip_html_tags(html: &str) -> String {
    let mut result = String::with_capacity(html.len());
    let mut in_tag = false;
    let mut in_script = false;
    let mut in_style = false;
    let lower = html.to_lowercase();
    let chars: Vec<char> = html.chars().collect();
    let lower_chars: Vec<char> = lower.chars().collect();

    let mut i = 0;
    while i < chars.len() {
        if in_script {
            // Look for </script>
            if i + 9 <= lower_chars.len()
                && lower_chars[i..i + 9].iter().collect::<String>() == "</script>"
            {
                in_script = false;
                i += 9;
                continue;
            }
            i += 1;
            continue;
        }
        if in_style {
            if i + 8 <= lower_chars.len()
                && lower_chars[i..i + 8].iter().collect::<String>() == "</style>"
            {
                in_style = false;
                i += 8;
                continue;
            }
            i += 1;
            continue;
        }
        if chars[i] == '<' {
            // Check for <script or <style
            if i + 7 <= lower_chars.len()
                && lower_chars[i..i + 7].iter().collect::<String>() == "<script"
            {
                in_script = true;
                in_tag = true;
            } else if i + 6 <= lower_chars.len()
                && lower_chars[i..i + 6].iter().collect::<String>() == "<style"
            {
                in_style = true;
                in_tag = true;
            } else {
                in_tag = true;
            }
            i += 1;
            continue;
        }
        if chars[i] == '>' {
            in_tag = false;
            // Add a space after block-level tags for readability.
            if !result.ends_with(' ') && !result.ends_with('\n') {
                result.push(' ');
            }
            i += 1;
            continue;
        }
        if !in_tag {
            result.push(chars[i]);
        }
        i += 1;
    }

    // Clean up excessive whitespace.
    let lines: Vec<&str> = result
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect();
    lines.join("\n")
}
