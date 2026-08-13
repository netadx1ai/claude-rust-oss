//! Claude API skill — dynamically assembles SDK docs based on detected language.

use std::path::Path;

use crate::types::{Skill, SkillSource, SkillType};

use super::sdk_docs;

/// Returns the built-in claude-api skill with dynamic doc assembly.
pub fn claude_api_skill() -> Skill {
    Skill {
        name: "claude-api".to_string(),
        description: "Build apps with the Claude API or Anthropic SDK".to_string(),
        allowed_tools: vec![
            "Read".to_string(),
            "Grep".to_string(),
            "Glob".to_string(),
            "WebFetch".to_string(),
        ],
        argument_hint: Some("<question>".to_string()),
        when_to_use: Some(
            "TRIGGER when: code imports `anthropic`/`@anthropic-ai/sdk`/`claude_agent_sdk`, \
             or user asks to use Claude API, Anthropic SDKs, or Agent SDK. \
             DO NOT TRIGGER when: code imports `openai`/other AI SDK, general programming, \
             or ML/data-science tasks."
                .to_string(),
        ),
        model: None,
        user_invocable: true,
        source: SkillSource::Builtin,
        skill_type: SkillType::Local,
        is_enabled: true,
        paths: vec![],
        prompt: String::new(), // Dynamic — built by build_prompt()
        source_dir: None,
        disable_model_invocation: false,
        hooks: None,
        context: None,
        agent: None,
        version: None,
        tool_budget_tokens: None,
        content_hash: None,
    }
}

/// Build the claude-api skill prompt dynamically based on detected language.
///
/// This matches JS Claude Code behavior: detect language from project files,
/// then inject the overview + shared docs + language-specific docs into the prompt.
pub fn build_prompt(cwd: &Path, user_args: &str) -> String {
    let lang = sdk_docs::detect_language(cwd).unwrap_or("curl");
    let lang_docs = sdk_docs::get_docs_for_language(lang);

    let mut sections = Vec::new();

    // 1. Overview (reading guide, defaults, language detection, surface selection)
    sections.push(sdk_docs::OVERVIEW.to_string());

    // 2. Shared model catalog
    sections.push(sdk_docs::SHARED_MODELS.to_string());

    // 3. Shared error codes
    sections.push(sdk_docs::SHARED_ERROR_CODES.to_string());

    // 4. Shared tool use concepts (only include the first doc for the detected language
    // to avoid overwhelming context — the model can fetch more via WebFetch/Read)
    // For Python and TypeScript (primary SDKs), include the main API doc + tool use doc.
    // For other languages, include just the main API doc.
    match lang {
        "python" | "typescript" => {
            // Include main API doc + tool use doc
            for (name, content) in &lang_docs {
                if name.ends_with("claude-api") || name.ends_with("tool-use") {
                    sections.push(format!(
                        "\n---\n# Reference: {}\n\n{}",
                        name, content
                    ));
                }
            }
            // Include shared tool use concepts
            sections.push(sdk_docs::SHARED_TOOL_USE_CONCEPTS.to_string());
        }
        _ => {
            // Include just the main API doc
            if let Some((name, content)) = lang_docs.first() {
                sections.push(format!(
                    "\n---\n# Reference: {}\n\n{}",
                    name, content
                ));
            }
        }
    }

    // 5. Instruction footer
    sections.push(format!(
        "\n---\n\
         # Additional SDK docs available\n\n\
         Detected language: **{lang}**. The following additional docs are embedded and available \
         if needed for the user's specific question:\n\
         {}\n\n\
         If the user's question requires streaming, batches, files API, or Agent SDK details, \
         include those docs in your response.\n\n\
         # User Request\n\n\
         {user_args}",
        lang_docs
            .iter()
            .map(|(name, _)| format!("- {name}"))
            .collect::<Vec<_>>()
            .join("\n"),
    ));

    sections.join("\n\n")
}

/// Get the full content of a specific SDK doc by name.
///
/// Used when the model needs additional docs beyond what was included in the initial prompt.
pub fn get_doc_content(name: &str) -> Option<&'static str> {
    match name {
        "overview" => Some(sdk_docs::OVERVIEW),
        "shared-models" => Some(sdk_docs::SHARED_MODELS),
        "shared-error-codes" => Some(sdk_docs::SHARED_ERROR_CODES),
        "shared-tool-use-concepts" => Some(sdk_docs::SHARED_TOOL_USE_CONCEPTS),
        "shared-live-sources" => Some(sdk_docs::SHARED_LIVE_SOURCES),
        "python-claude-api" => Some(sdk_docs::PYTHON_CLAUDE_API),
        "python-tool-use" => Some(sdk_docs::PYTHON_TOOL_USE),
        "python-streaming" => Some(sdk_docs::PYTHON_STREAMING),
        "python-batches" => Some(sdk_docs::PYTHON_BATCHES),
        "python-files-api" => Some(sdk_docs::PYTHON_FILES_API),
        "python-agent-sdk" => Some(sdk_docs::PYTHON_AGENT_SDK),
        "python-agent-sdk-patterns" => Some(sdk_docs::PYTHON_AGENT_SDK_PATTERNS),
        "typescript-claude-api" => Some(sdk_docs::TYPESCRIPT_CLAUDE_API),
        "typescript-tool-use" => Some(sdk_docs::TYPESCRIPT_TOOL_USE),
        "typescript-streaming" => Some(sdk_docs::TYPESCRIPT_STREAMING),
        "typescript-batches" => Some(sdk_docs::TYPESCRIPT_BATCHES),
        "typescript-files-api" => Some(sdk_docs::TYPESCRIPT_FILES_API),
        "typescript-agent-sdk" => Some(sdk_docs::TYPESCRIPT_AGENT_SDK),
        "typescript-agent-sdk-patterns" => Some(sdk_docs::TYPESCRIPT_AGENT_SDK_PATTERNS),
        "java-claude-api" => Some(sdk_docs::JAVA_CLAUDE_API),
        "go-claude-api" => Some(sdk_docs::GO_CLAUDE_API),
        "ruby-claude-api" => Some(sdk_docs::RUBY_CLAUDE_API),
        "csharp-claude-api" => Some(sdk_docs::CSHARP_CLAUDE_API),
        "php-claude-api" => Some(sdk_docs::PHP_CLAUDE_API),
        "curl-examples" => Some(sdk_docs::CURL_EXAMPLES),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn build_prompt_detects_python() {
        let tmp = TempDir::new().unwrap();
        std::fs::write(tmp.path().join("main.py"), "import anthropic").unwrap();
        let prompt = build_prompt(tmp.path(), "How do I stream?");
        assert!(prompt.contains("python"));
        assert!(prompt.contains("How do I stream?"));
    }

    #[test]
    fn build_prompt_detects_typescript() {
        let tmp = TempDir::new().unwrap();
        std::fs::write(tmp.path().join("tsconfig.json"), "{}").unwrap();
        let prompt = build_prompt(tmp.path(), "Tool use example");
        assert!(prompt.contains("typescript"));
    }

    #[test]
    fn build_prompt_fallback_to_curl() {
        let tmp = TempDir::new().unwrap();
        let prompt = build_prompt(tmp.path(), "Basic API call");
        assert!(prompt.contains("curl"));
    }

    #[test]
    fn get_doc_content_returns_known_docs() {
        assert!(get_doc_content("overview").is_some());
        assert!(get_doc_content("python-claude-api").is_some());
        assert!(get_doc_content("nonexistent").is_none());
    }
}
