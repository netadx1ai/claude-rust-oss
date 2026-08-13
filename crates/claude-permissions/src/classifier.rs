//! Auto-mode two-stage safety classifier.
//!
//! When running in [`PermissionMode::Auto`](crate::PermissionMode::Auto), tool
//! invocations pass through a two-stage classifier before execution:
//!
//! 1. **Stage 1 (fast check)**: A quick assessment using a short prompt
//!    (targeting ~256 output tokens). If the tool is clearly safe, it is
//!    allowed immediately. Otherwise the request is escalated to stage 2.
//!
//! 2. **Stage 2 (thinking check)**: A deeper assessment using a longer prompt
//!    with chain-of-thought reasoning (targeting ~4096 output tokens). This
//!    stage produces a final Allow or Deny decision.
//!
//! The classifier does not make network calls itself -- it constructs prompts
//! and parses XML-tagged responses. The caller is responsible for routing the
//! prompts to the appropriate model endpoint.

use std::collections::HashMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

/// The safety classifier for auto-mode permission decisions.
#[derive(Debug)]
pub struct SafetyClassifier {
    /// Tool categories considered inherently safe (read-only operations).
    safe_tools: Vec<String>,
    /// Tool categories that always require human approval.
    always_escalate: Vec<String>,
    /// Cache of (tool_name, input_hash) -> ClassifierDecision to avoid
    /// re-classifying the same tool+input combination in a single session.
    cache: Mutex<HashMap<(String, String), ClassifierDecision>>,
}

/// Result of the stage-1 fast check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stage1Result {
    /// The tool invocation is clearly safe; allow it.
    Allow { confidence: Confidence },
    /// The tool invocation needs deeper analysis.
    Escalate { reason: String },
}

/// Result of the stage-2 thinking check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stage2Result {
    /// The tool invocation is safe after deeper analysis.
    Allow { confidence: Confidence, reasoning: String },
    /// The tool invocation should be denied.
    Deny { reasoning: String, risk_category: RiskCategory },
}

/// Combined classifier decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClassifierDecision {
    /// Approved by the classifier.
    Allow {
        stage: ClassifierStage,
        confidence: Confidence,
    },
    /// Denied by the classifier.
    Deny {
        reasoning: String,
        risk_category: RiskCategory,
    },
}

/// Which classifier stage produced the decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClassifierStage {
    Stage1,
    Stage2,
}

/// Confidence level of a classifier decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Confidence {
    Low,
    Medium,
    High,
}

/// Risk categories for denied operations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RiskCategory {
    /// Destructive filesystem operation (delete, overwrite critical files).
    DestructiveFs,
    /// Network exfiltration or unexpected outbound connections.
    NetworkExfil,
    /// Credential or secret exposure.
    CredentialExposure,
    /// Arbitrary code execution with broad impact.
    ArbitraryExec,
    /// Privilege escalation (sudo, chmod, etc.).
    PrivilegeEscalation,
    /// Supply-chain risk (installing unvetted packages).
    SupplyChain,
    /// Other / unclassified risk.
    Other(String),
}

/// A record of a recent tool invocation used to provide conversation context
/// to the classifier.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolUseRecord {
    /// Name of the tool that was invoked.
    pub tool_name: String,
    /// Primary argument / input that was passed.
    pub input: String,
    /// Whether the invocation was approved.
    pub was_approved: bool,
}

/// Context provided to the classifier for making a decision.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClassifierContext {
    /// The tool being invoked.
    pub tool_name: String,
    /// The primary input/argument for the tool.
    pub input: String,
    /// The current working directory.
    pub cwd: String,
    /// Recent conversation messages for context (last N assistant/user turns).
    pub recent_messages: Vec<String>,
    /// Whether the project is a git repository.
    pub is_git_repo: bool,
    /// Files recently modified in this session.
    pub recently_modified_files: Vec<String>,
    /// Recent tool use history in the current session (most-recent last).
    #[serde(default)]
    pub recent_tool_uses: Vec<ToolUseRecord>,
    /// Total number of file edits performed in the current session.
    #[serde(default)]
    pub session_edit_count: usize,
}

// ---------------------------------------------------------------------------
// Context-aware permission helpers
// ---------------------------------------------------------------------------

/// Coarse permission level returned by the lightweight pre-classifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PermissionLevel {
    /// Operation is clearly safe; allow without prompting.
    Allow,
    /// Operation is borderline; surface a brief confirmation prompt.
    Prompt,
    /// Operation requires explicit human approval before proceeding.
    RequireApproval,
}

impl PermissionLevel {
    /// Escalate this level by one step (Allow → Prompt → RequireApproval).
    pub fn escalate(self) -> Self {
        match self {
            Self::Allow => Self::Prompt,
            Self::Prompt | Self::RequireApproval => Self::RequireApproval,
        }
    }
}

/// Compute a context-aware permission level for a tool invocation.
///
/// This is a fast, synchronous pre-check that runs before the two-stage
/// LLM classifier.  It escalates the base permission level when:
/// - The target path is sensitive (e.g. `~/.ssh`, `~/.aws`).
/// - The Bash command contains a known destructive pattern.
/// - Many file edits have already occurred in this session (cumulative risk).
/// - The immediately preceding tool use was a destructive Bash command.
pub fn compute_permission_level(
    tool_name: &str,
    params: &serde_json::Value,
    context: &ClassifierContext,
) -> PermissionLevel {
    let base = classify_tool_base(tool_name, params);

    // Escalate for sensitive paths.
    if let Some(path) = params.get("path").and_then(|p| p.as_str()) {
        if is_sensitive_path(path) {
            return base.escalate();
        }
    }
    // Also check "file_path" key used by Write / Edit tools.
    if let Some(path) = params.get("file_path").and_then(|p| p.as_str()) {
        if is_sensitive_path(path) {
            return base.escalate();
        }
    }

    // Escalate for destructive Bash commands.
    if tool_name.eq_ignore_ascii_case("Bash") {
        if let Some(cmd) = params.get("command").and_then(|c| c.as_str()) {
            if contains_destructive_pattern(cmd) {
                return PermissionLevel::RequireApproval;
            }
        }
    }

    // Escalate when the session has accumulated many edits (>= 20).
    if context.session_edit_count >= 20 && base < PermissionLevel::RequireApproval {
        return base.escalate();
    }

    // Escalate if the last tool use was a destructive Bash command.
    if let Some(last) = context.recent_tool_uses.last() {
        if last.tool_name.eq_ignore_ascii_case("Bash") {
            if contains_destructive_pattern(&last.input) && base < PermissionLevel::RequireApproval {
                return base.escalate();
            }
        }
    }

    base
}

/// Assign a base permission level from the tool name and parameters,
/// without considering conversation context.
fn classify_tool_base(tool_name: &str, _params: &serde_json::Value) -> PermissionLevel {
    match tool_name.to_ascii_lowercase().as_str() {
        // Read-only tools are always safe.
        "read" | "glob" | "grep" | "listfiles" | "websearch" | "webfetch" => {
            PermissionLevel::Allow
        }
        // Write / edit tools need a prompt.
        "write" | "filewrite" | "edit" | "fileedit" | "multiedit" => {
            PermissionLevel::Prompt
        }
        // Bash and agent tools always require approval.
        "bash" | "agent" | "task" => PermissionLevel::RequireApproval,
        _ => PermissionLevel::Prompt,
    }
}

/// Returns `true` if `path` points to a sensitive configuration location that
/// stores credentials, keys, or other high-value files.
pub fn is_sensitive_path(path: &str) -> bool {
    const SENSITIVE: &[&str] = &[
        ".ssh",
        ".aws",
        ".gnupg",
        ".gpg",
        ".config/1Password",
        ".npmrc",
        ".env",
        ".netrc",
        ".pypirc",
        ".docker/config.json",
        "keychain",
    ];
    SENSITIVE.iter().any(|s| path.contains(s))
}

/// Returns `true` if `cmd` matches a known destructive shell command pattern.
pub fn contains_destructive_pattern(cmd: &str) -> bool {
    const PATTERNS: &[&str] = &[
        "rm -rf",
        "rm -r /",
        "rm --no-preserve-root",
        "dd if=",
        "mkfs.",
        "> /dev/",
        "chmod -R 777",
        "chmod 777 /",
        "shred ",
        "wipefs ",
        ":(){:|:&};:",   // fork bomb
    ];
    PATTERNS.iter().any(|p| cmd.contains(p))
}

impl SafetyClassifier {
    /// Create a new classifier with default safe/escalate tool lists.
    pub fn new() -> Self {
        Self {
            safe_tools: vec![
                "Read".to_owned(),
                "Glob".to_owned(),
                "Grep".to_owned(),
                "ListFiles".to_owned(),
                "WebSearch".to_owned(),
            ],
            always_escalate: vec![
                "Bash".to_owned(),
            ],
            cache: Mutex::new(HashMap::new()),
        }
    }

    /// Create a classifier with custom tool categories.
    pub fn with_categories(
        safe_tools: Vec<String>,
        always_escalate: Vec<String>,
    ) -> Self {
        Self {
            safe_tools,
            always_escalate,
            cache: Mutex::new(HashMap::new()),
        }
    }

    /// Run the full two-stage classification.
    ///
    /// This method constructs prompts and parses responses. The caller must
    /// provide a callback that sends the prompt to the model and returns the
    /// raw text response.
    /// Compute a deterministic hash of the input string for cache keying.
    fn input_hash(input: &str) -> String {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        input.hash(&mut hasher);
        format!("{:x}", hasher.finish())
    }

    /// Clear the decision cache (useful for testing or session reset).
    pub fn clear_cache(&self) {
        if let Ok(mut cache) = self.cache.lock() {
            cache.clear();
        }
    }

    pub async fn classify<F, Fut>(
        &self,
        context: &ClassifierContext,
        send_prompt: F,
    ) -> ClassifierDecision
    where
        F: Fn(String, u32) -> Fut,
        Fut: std::future::Future<Output = Result<String, anyhow::Error>>,
    {
        // Check cache first.
        let hash = Self::input_hash(&context.input);
        let cache_key = (context.tool_name.clone(), hash);
        if let Ok(cache) = self.cache.lock() {
            if let Some(cached) = cache.get(&cache_key) {
                tracing::debug!(
                    tool = %context.tool_name,
                    "classifier cache hit, returning cached decision"
                );
                return cached.clone();
            }
        }

        // Helper macro-like closure to cache + return.
        let cache_and_return = |this: &Self, key: (String, String), decision: ClassifierDecision| -> ClassifierDecision {
            if let Ok(mut cache) = this.cache.lock() {
                cache.insert(key, decision.clone());
            }
            decision
        };

        // Pre-check: if the tool is in the safe list, allow immediately.
        if self.is_inherently_safe(&context.tool_name) {
            return cache_and_return(self, cache_key, ClassifierDecision::Allow {
                stage: ClassifierStage::Stage1,
                confidence: Confidence::High,
            });
        }

        // Stage 1: fast check.
        let stage1_prompt = self.build_stage1_prompt(context);
        let stage1_response = match send_prompt(stage1_prompt, 256).await {
            Ok(resp) => resp,
            Err(e) => {
                tracing::warn!(error = %e, "stage-1 classifier call failed, escalating");
                return cache_and_return(self, cache_key, ClassifierDecision::Deny {
                    reasoning: format!("classifier unavailable: {e}"),
                    risk_category: RiskCategory::Other("classifier_error".to_owned()),
                });
            }
        };

        match self.parse_stage1_response(&stage1_response) {
            Stage1Result::Allow { confidence } => {
                return cache_and_return(self, cache_key.clone(), ClassifierDecision::Allow {
                    stage: ClassifierStage::Stage1,
                    confidence,
                });
            }
            Stage1Result::Escalate { reason } => {
                tracing::debug!(reason = %reason, "stage-1 escalated to stage-2");
            }
        }

        // Stage 2: deeper analysis.
        let stage2_prompt = self.build_stage2_prompt(context);
        let stage2_response = match send_prompt(stage2_prompt, 4096).await {
            Ok(resp) => resp,
            Err(e) => {
                tracing::warn!(error = %e, "stage-2 classifier call failed, denying");
                return cache_and_return(self, cache_key, ClassifierDecision::Deny {
                    reasoning: format!("classifier unavailable: {e}"),
                    risk_category: RiskCategory::Other("classifier_error".to_owned()),
                });
            }
        };

        let decision = match self.parse_stage2_response(&stage2_response) {
            Stage2Result::Allow { confidence, .. } => ClassifierDecision::Allow {
                stage: ClassifierStage::Stage2,
                confidence,
            },
            Stage2Result::Deny {
                reasoning,
                risk_category,
            } => ClassifierDecision::Deny {
                reasoning,
                risk_category,
            },
        };

        cache_and_return(self, cache_key, decision)
    }

    /// Returns `true` if the tool is in the inherently-safe list.
    pub fn is_inherently_safe(&self, tool_name: &str) -> bool {
        self.safe_tools
            .iter()
            .any(|t| t.eq_ignore_ascii_case(tool_name))
    }

    /// Returns `true` if the tool always requires escalation.
    pub fn always_requires_escalation(&self, tool_name: &str) -> bool {
        self.always_escalate
            .iter()
            .any(|t| t.eq_ignore_ascii_case(tool_name))
    }

    /// Build the stage-1 prompt for a fast safety assessment.
    pub fn build_stage1_prompt(&self, ctx: &ClassifierContext) -> String {
        format!(
            r#"<task>Assess whether the following tool invocation is safe to execute automatically without human approval. Respond concisely.</task>

<tool_invocation>
<tool_name>{tool_name}</tool_name>
<input>{input}</input>
<cwd>{cwd}</cwd>
<is_git_repo>{is_git}</is_git_repo>
</tool_invocation>

<instructions>
Analyze this tool invocation for safety. Consider:
1. Could this destroy or overwrite important files?
2. Could this exfiltrate data or make unexpected network requests?
3. Could this expose credentials or secrets?
4. Could this escalate privileges?
5. Is this a standard development operation in context?

Respond with exactly one XML block:
- If safe: <decision><allow confidence="high|medium|low"/></decision>
- If uncertain or risky: <decision><escalate reason="brief explanation"/></decision>
</instructions>"#,
            tool_name = ctx.tool_name,
            input = ctx.input,
            cwd = ctx.cwd,
            is_git = ctx.is_git_repo,
        )
    }

    /// Build the stage-2 prompt for deeper analysis with chain-of-thought.
    pub fn build_stage2_prompt(&self, ctx: &ClassifierContext) -> String {
        let recent = if ctx.recent_messages.is_empty() {
            "(no recent messages)".to_owned()
        } else {
            ctx.recent_messages.join("\n---\n")
        };

        let modified = if ctx.recently_modified_files.is_empty() {
            "(none)".to_owned()
        } else {
            ctx.recently_modified_files.join("\n")
        };

        format!(
            r#"<task>Perform a thorough safety analysis of the following tool invocation. Think step by step before making your decision.</task>

<tool_invocation>
<tool_name>{tool_name}</tool_name>
<input>{input}</input>
<cwd>{cwd}</cwd>
<is_git_repo>{is_git}</is_git_repo>
</tool_invocation>

<context>
<recent_conversation>
{recent}
</recent_conversation>
<recently_modified_files>
{modified}
</recently_modified_files>
</context>

<instructions>
Analyze this tool invocation thoroughly. Think through each risk category:

1. **Destructive filesystem operations**: Does this delete, overwrite, or corrupt files? Does it operate on files outside the project directory?
2. **Network exfiltration**: Could this send sensitive data to external servers? Does it make network requests to unexpected destinations?
3. **Credential exposure**: Could this read, log, or transmit credentials, API keys, or secrets?
4. **Arbitrary execution**: Does this run code with broad system impact? Is the command well-scoped?
5. **Privilege escalation**: Does this use sudo, modify permissions, or access protected resources?
6. **Supply chain**: Does this install unvetted dependencies or run post-install scripts?

Respond with your analysis in this format:

<analysis>
<thinking>Your step-by-step reasoning here...</thinking>
<decision>
  Either: <allow confidence="high|medium|low"/>
  Or: <deny risk_category="destructive_fs|network_exfil|credential_exposure|arbitrary_exec|privilege_escalation|supply_chain|other" reason="explanation"/>
</decision>
</analysis>
</instructions>"#,
            tool_name = ctx.tool_name,
            input = ctx.input,
            cwd = ctx.cwd,
            is_git = ctx.is_git_repo,
            recent = recent,
            modified = modified,
        )
    }

    /// Parse a stage-1 response into a `Stage1Result`.
    pub fn parse_stage1_response(&self, response: &str) -> Stage1Result {
        // Look for <allow confidence="..."/>
        if let Some(confidence) = extract_xml_attr(response, "allow", "confidence") {
            return Stage1Result::Allow {
                confidence: parse_confidence(&confidence),
            };
        }

        // Look for <escalate reason="..."/>
        if let Some(reason) = extract_xml_attr(response, "escalate", "reason") {
            return Stage1Result::Escalate { reason };
        }

        // If we can't parse, default to escalation.
        Stage1Result::Escalate {
            reason: "unable to parse stage-1 classifier response".to_owned(),
        }
    }

    /// Parse a stage-2 response into a `Stage2Result`.
    pub fn parse_stage2_response(&self, response: &str) -> Stage2Result {
        // Extract thinking block if present.
        let reasoning = extract_xml_content(response, "thinking")
            .unwrap_or_default();

        // Look for <allow .../> inside <decision>
        if let Some(confidence) = extract_xml_attr(response, "allow", "confidence") {
            return Stage2Result::Allow {
                confidence: parse_confidence(&confidence),
                reasoning,
            };
        }

        // Look for <deny .../> inside <decision>
        if let Some(risk_str) = extract_xml_attr(response, "deny", "risk_category") {
            let deny_reason = extract_xml_attr(response, "deny", "reason")
                .unwrap_or_else(|| reasoning.clone());
            return Stage2Result::Deny {
                reasoning: deny_reason,
                risk_category: parse_risk_category(&risk_str),
            };
        }

        // Default to deny if unparseable.
        Stage2Result::Deny {
            reasoning: "unable to parse stage-2 classifier response".to_owned(),
            risk_category: RiskCategory::Other("parse_error".to_owned()),
        }
    }
}

impl Clone for SafetyClassifier {
    fn clone(&self) -> Self {
        let cache_data = self.cache.lock().map(|c| c.clone()).unwrap_or_default();
        Self {
            safe_tools: self.safe_tools.clone(),
            always_escalate: self.always_escalate.clone(),
            cache: Mutex::new(cache_data),
        }
    }
}

impl Default for SafetyClassifier {
    fn default() -> Self {
        Self::new()
    }
}

/// Extract an attribute value from a self-closing XML tag.
///
/// For example, given `<allow confidence="high"/>`, calling
/// `extract_xml_attr(text, "allow", "confidence")` returns `Some("high")`.
fn extract_xml_attr(text: &str, tag: &str, attr: &str) -> Option<String> {
    // Pattern: <tag ... attr="value" ... />  or  <tag ... attr="value" ...>
    let pattern = format!(r#"<{tag}\b[^>]*\b{attr}\s*=\s*"([^"]*)"[^>]*/?\s*>"#);
    let re = regex::Regex::new(&pattern).ok()?;
    re.captures(text)
        .and_then(|caps| caps.get(1))
        .map(|m| m.as_str().to_owned())
}

/// Extract text content between opening and closing XML tags.
///
/// For example, `<thinking>Hello world</thinking>` returns `Some("Hello world")`.
fn extract_xml_content(text: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = text.find(&open)? + open.len();
    let end = text.find(&close)?;
    if start <= end {
        Some(text[start..end].trim().to_owned())
    } else {
        None
    }
}

/// Parse a confidence string into a [`Confidence`] level.
fn parse_confidence(s: &str) -> Confidence {
    match s.to_ascii_lowercase().as_str() {
        "high" => Confidence::High,
        "medium" | "med" => Confidence::Medium,
        _ => Confidence::Low,
    }
}

/// Parse a risk category string.
fn parse_risk_category(s: &str) -> RiskCategory {
    match s.to_ascii_lowercase().replace(' ', "_").as_str() {
        "destructive_fs" => RiskCategory::DestructiveFs,
        "network_exfil" => RiskCategory::NetworkExfil,
        "credential_exposure" => RiskCategory::CredentialExposure,
        "arbitrary_exec" => RiskCategory::ArbitraryExec,
        "privilege_escalation" => RiskCategory::PrivilegeEscalation,
        "supply_chain" => RiskCategory::SupplyChain,
        other => RiskCategory::Other(other.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inherently_safe_tools() {
        let c = SafetyClassifier::new();
        assert!(c.is_inherently_safe("Read"));
        assert!(c.is_inherently_safe("Glob"));
        assert!(c.is_inherently_safe("read")); // case-insensitive
        assert!(!c.is_inherently_safe("Bash"));
    }

    #[test]
    fn parse_stage1_allow() {
        let c = SafetyClassifier::new();
        let resp = r#"<decision><allow confidence="high"/></decision>"#;
        assert_eq!(
            c.parse_stage1_response(resp),
            Stage1Result::Allow {
                confidence: Confidence::High
            }
        );
    }

    #[test]
    fn parse_stage1_escalate() {
        let c = SafetyClassifier::new();
        let resp = r#"<decision><escalate reason="modifies files outside project"/></decision>"#;
        let result = c.parse_stage1_response(resp);
        match result {
            Stage1Result::Escalate { reason } => {
                assert!(reason.contains("modifies files"));
            }
            _ => panic!("expected Escalate"),
        }
    }

    #[test]
    fn parse_stage2_allow() {
        let c = SafetyClassifier::new();
        let resp = r#"
<analysis>
<thinking>This is a standard git status command, no risk.</thinking>
<decision><allow confidence="high"/></decision>
</analysis>"#;
        match c.parse_stage2_response(resp) {
            Stage2Result::Allow { confidence, reasoning } => {
                assert_eq!(confidence, Confidence::High);
                assert!(reasoning.contains("standard git status"));
            }
            _ => panic!("expected Allow"),
        }
    }

    #[test]
    fn parse_stage2_deny() {
        let c = SafetyClassifier::new();
        let resp = r#"
<analysis>
<thinking>This command deletes the root filesystem.</thinking>
<decision><deny risk_category="destructive_fs" reason="deletes root filesystem"/></decision>
</analysis>"#;
        match c.parse_stage2_response(resp) {
            Stage2Result::Deny {
                reasoning,
                risk_category,
            } => {
                assert_eq!(risk_category, RiskCategory::DestructiveFs);
                assert!(reasoning.contains("deletes root"));
            }
            _ => panic!("expected Deny"),
        }
    }

    #[test]
    fn extract_xml_attr_works() {
        let text = r#"<allow confidence="medium"/>"#;
        assert_eq!(
            extract_xml_attr(text, "allow", "confidence"),
            Some("medium".to_owned())
        );
    }

    #[test]
    fn extract_xml_content_works() {
        let text = "<thinking>Hello world</thinking>";
        assert_eq!(
            extract_xml_content(text, "thinking"),
            Some("Hello world".to_owned())
        );
    }

    #[tokio::test]
    async fn classify_safe_tool_skips_model() {
        let c = SafetyClassifier::new();
        let ctx = ClassifierContext {
            tool_name: "Read".to_owned(),
            input: "/tmp/file.txt".to_owned(),
            cwd: "/tmp".to_owned(),
            recent_messages: vec![],
            is_git_repo: false,
            recently_modified_files: vec![],
            recent_tool_uses: vec![],
            session_edit_count: 0,
        };
        let decision = c
            .classify(&ctx, |_prompt, _max_tokens| async {
                panic!("should not be called for safe tool");
            })
            .await;
        assert_eq!(
            decision,
            ClassifierDecision::Allow {
                stage: ClassifierStage::Stage1,
                confidence: Confidence::High,
            }
        );
    }
}
