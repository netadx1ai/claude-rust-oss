//! Embedded SDK documentation from Claude Code v2.1.75.
//!
//! These docs are compiled into the binary using `include_str!()` and served
//! dynamically by the `claude-api` skill based on detected project language.

use std::path::Path;

// ---------------------------------------------------------------------------
// Shared docs (included for all languages)
// ---------------------------------------------------------------------------

pub const OVERVIEW: &str =
    include_str!("../../../../docs/claude-code/extracted/sdk-docs/overview.md");
pub const SHARED_MODELS: &str =
    include_str!("../../../../docs/claude-code/extracted/sdk-docs/shared-models.md");
pub const SHARED_ERROR_CODES: &str =
    include_str!("../../../../docs/claude-code/extracted/sdk-docs/shared-error-codes.md");
pub const SHARED_TOOL_USE_CONCEPTS: &str =
    include_str!("../../../../docs/claude-code/extracted/sdk-docs/shared-tool-use-concepts.md");
pub const SHARED_LIVE_SOURCES: &str =
    include_str!("../../../../docs/claude-code/extracted/sdk-docs/shared-live-sources.md");

// ---------------------------------------------------------------------------
// Python docs
// ---------------------------------------------------------------------------

pub const PYTHON_CLAUDE_API: &str =
    include_str!("../../../../docs/claude-code/extracted/sdk-docs/python-claude-api.md");
pub const PYTHON_TOOL_USE: &str =
    include_str!("../../../../docs/claude-code/extracted/sdk-docs/python-tool-use.md");
pub const PYTHON_STREAMING: &str =
    include_str!("../../../../docs/claude-code/extracted/sdk-docs/python-streaming.md");
pub const PYTHON_BATCHES: &str =
    include_str!("../../../../docs/claude-code/extracted/sdk-docs/python-batches.md");
pub const PYTHON_FILES_API: &str =
    include_str!("../../../../docs/claude-code/extracted/sdk-docs/python-files-api.md");
pub const PYTHON_AGENT_SDK: &str =
    include_str!("../../../../docs/claude-code/extracted/sdk-docs/python-agent-sdk.md");
pub const PYTHON_AGENT_SDK_PATTERNS: &str =
    include_str!("../../../../docs/claude-code/extracted/sdk-docs/python-agent-sdk-patterns.md");

// ---------------------------------------------------------------------------
// TypeScript docs
// ---------------------------------------------------------------------------

pub const TYPESCRIPT_CLAUDE_API: &str =
    include_str!("../../../../docs/claude-code/extracted/sdk-docs/typescript-claude-api.md");
pub const TYPESCRIPT_TOOL_USE: &str =
    include_str!("../../../../docs/claude-code/extracted/sdk-docs/typescript-tool-use.md");
pub const TYPESCRIPT_STREAMING: &str =
    include_str!("../../../../docs/claude-code/extracted/sdk-docs/typescript-streaming.md");
pub const TYPESCRIPT_BATCHES: &str =
    include_str!("../../../../docs/claude-code/extracted/sdk-docs/typescript-batches.md");
pub const TYPESCRIPT_FILES_API: &str =
    include_str!("../../../../docs/claude-code/extracted/sdk-docs/typescript-files-api.md");
pub const TYPESCRIPT_AGENT_SDK: &str =
    include_str!("../../../../docs/claude-code/extracted/sdk-docs/typescript-agent-sdk.md");
pub const TYPESCRIPT_AGENT_SDK_PATTERNS: &str =
    include_str!("../../../../docs/claude-code/extracted/sdk-docs/typescript-agent-sdk-patterns.md");

// ---------------------------------------------------------------------------
// Other language docs
// ---------------------------------------------------------------------------

pub const JAVA_CLAUDE_API: &str =
    include_str!("../../../../docs/claude-code/extracted/sdk-docs/java-claude-api.md");
pub const GO_CLAUDE_API: &str =
    include_str!("../../../../docs/claude-code/extracted/sdk-docs/go-claude-api.md");
pub const RUBY_CLAUDE_API: &str =
    include_str!("../../../../docs/claude-code/extracted/sdk-docs/ruby-claude-api.md");
pub const CSHARP_CLAUDE_API: &str =
    include_str!("../../../../docs/claude-code/extracted/sdk-docs/csharp-claude-api.md");
pub const PHP_CLAUDE_API: &str =
    include_str!("../../../../docs/claude-code/extracted/sdk-docs/php-claude-api.md");
pub const CURL_EXAMPLES: &str =
    include_str!("../../../../docs/claude-code/extracted/sdk-docs/curl-examples.md");

// ---------------------------------------------------------------------------
// Language detection
// ---------------------------------------------------------------------------

/// Detect the primary programming language from project files in `cwd`.
///
/// Matches the JS Claude Code detection flowchart from overview.md.
pub fn detect_language(cwd: &Path) -> Option<&'static str> {
    let has = |pattern: &str| -> bool {
        if let Ok(entries) = std::fs::read_dir(cwd) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if pattern.starts_with("*.") {
                    let ext = &pattern[1..]; // ".py", ".ts", etc.
                    if name.ends_with(ext) {
                        return true;
                    }
                } else if name.as_ref() == pattern {
                    return true;
                }
            }
        }
        false
    };

    // Check in order matching JS flowchart
    if has("*.py") || has("requirements.txt") || has("pyproject.toml") || has("setup.py") || has("Pipfile") {
        return Some("python");
    }
    if has("*.ts") || has("*.tsx") || has("tsconfig.json") {
        return Some("typescript");
    }
    if has("*.js") || has("*.jsx") || has("package.json") {
        return Some("typescript"); // JS uses same SDK as TS
    }
    if has("*.java") || has("pom.xml") || has("build.gradle") {
        return Some("java");
    }
    if has("*.go") || has("go.mod") {
        return Some("go");
    }
    if has("*.rb") || has("Gemfile") {
        return Some("ruby");
    }
    if has("*.cs") || has("*.csproj") {
        return Some("csharp");
    }
    if has("*.php") || has("composer.json") {
        return Some("php");
    }
    if has("Cargo.toml") {
        return Some("curl"); // Rust uses raw HTTP / community SDKs
    }
    None
}

/// Returns the language-specific SDK docs for the given language.
///
/// Each entry is `(doc_name, doc_content)`. The returned docs are ordered
/// from most to least important for the given language.
pub fn get_docs_for_language(lang: &str) -> Vec<(&'static str, &'static str)> {
    match lang {
        "python" => vec![
            ("python-claude-api", PYTHON_CLAUDE_API),
            ("python-tool-use", PYTHON_TOOL_USE),
            ("python-streaming", PYTHON_STREAMING),
            ("python-batches", PYTHON_BATCHES),
            ("python-files-api", PYTHON_FILES_API),
            ("python-agent-sdk", PYTHON_AGENT_SDK),
            ("python-agent-sdk-patterns", PYTHON_AGENT_SDK_PATTERNS),
        ],
        "typescript" => vec![
            ("typescript-claude-api", TYPESCRIPT_CLAUDE_API),
            ("typescript-tool-use", TYPESCRIPT_TOOL_USE),
            ("typescript-streaming", TYPESCRIPT_STREAMING),
            ("typescript-batches", TYPESCRIPT_BATCHES),
            ("typescript-files-api", TYPESCRIPT_FILES_API),
            ("typescript-agent-sdk", TYPESCRIPT_AGENT_SDK),
            ("typescript-agent-sdk-patterns", TYPESCRIPT_AGENT_SDK_PATTERNS),
        ],
        "java" => vec![("java-claude-api", JAVA_CLAUDE_API)],
        "go" => vec![("go-claude-api", GO_CLAUDE_API)],
        "ruby" => vec![("ruby-claude-api", RUBY_CLAUDE_API)],
        "csharp" => vec![("csharp-claude-api", CSHARP_CLAUDE_API)],
        "php" => vec![("php-claude-api", PHP_CLAUDE_API)],
        "curl" | _ => vec![("curl-examples", CURL_EXAMPLES)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overview_is_non_empty() {
        assert!(!OVERVIEW.is_empty());
        assert!(OVERVIEW.contains("Building LLM-Powered Applications"));
    }

    #[test]
    fn shared_models_is_non_empty() {
        assert!(!SHARED_MODELS.is_empty());
        assert!(SHARED_MODELS.contains("claude-opus-4-6"));
    }

    #[test]
    fn python_docs_available() {
        let docs = get_docs_for_language("python");
        assert!(docs.len() >= 5);
        assert!(docs[0].1.contains("Python"));
    }

    #[test]
    fn typescript_docs_available() {
        let docs = get_docs_for_language("typescript");
        assert!(docs.len() >= 5);
    }

    #[test]
    fn unknown_language_returns_curl() {
        let docs = get_docs_for_language("unknown");
        assert_eq!(docs[0].0, "curl-examples");
    }
}
