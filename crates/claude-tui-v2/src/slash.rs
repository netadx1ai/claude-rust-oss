//! Slash command parsing and local dispatch.
//!
//! All slash commands recognised by the TUI are defined here. Commands that can
//! be fully handled inside the TUI (e.g. `/help`, `/quit`, `/cost`) are
//! dispatched locally. Commands that need agent-side state send a
//! [`UserMessage::Control`] through the channel.

// ---------------------------------------------------------------------------
// UserMessage — typed channel payload replacing raw String
// ---------------------------------------------------------------------------

/// Message sent from the TUI to the agent task.
#[derive(Debug, Clone)]
pub enum UserMessage {
    /// A regular user prompt (may be a skill slash command to expand).
    Prompt(String),
    /// A control command handled by the agent task (clear, resume, etc.).
    Control(ControlCommand),
    /// Response to a diff dialog (true = accept, false = reject).
    DiffResponse(bool),
    /// An image pasted from clipboard or attached from a file.
    ImagePaste {
        /// MIME type, e.g. "image/png", "image/jpeg".
        media_type: String,
        /// Base64-encoded image data.
        base64_data: String,
        /// Optional text prompt to send alongside the image.
        prompt: Option<String>,
    },
}

/// Control commands that require agent-side state mutations.
#[derive(Debug, Clone)]
pub enum ControlCommand {
    /// Clear the conversation history and start fresh.
    ClearConversation,
    /// Compact the conversation history (with optional focus topic).
    CompactConversation(Option<String>),
    /// Resume a previous session by ID or name.
    ResumeSession(String),
    /// Rename the current session.
    RenameSession(String),
    /// Change the model mid-session.
    ChangeModel(String),
    /// Toggle brief mode on or off. When on, the system prompt includes
    /// a "be concise" instruction (matching JS behaviour).
    SetBriefMode(bool),
    /// Toggle fast mode (switch to small/fast model or back).
    ToggleFastMode(bool),
    /// Change the thinking effort level mid-session.
    ChangeEffort(String),
    /// Undo the last file modification (restore from checkpoint).
    Undo,
    /// Cycle the permission mode (Default → Auto → AcceptEdits → DontAsk → Default).
    ChangePermissionMode(String),
    /// Rewind the conversation to a specific message UUID (truncate everything after).
    RewindConversation(String),
}

// ---------------------------------------------------------------------------
// SlashCommand — parsed local commands
// ---------------------------------------------------------------------------

/// A parsed slash command. `Unknown` variants are passed through to the agent
/// task as regular prompts (where the skill registry may expand them).
#[derive(Debug, Clone)]
pub enum SlashCommand {
    // ── Core REPL ─────────────────────────────────────────────────────
    Clear,
    Compact(Option<String>),
    Exit,
    Help,
    Rename(Option<String>),
    Resume(Option<String>),
    Cost,
    Model(Option<String>),
    Status,
    Diff,
    Copy(Option<usize>),
    Export(Option<String>),

    // ── Configuration ─────────────────────────────────────────────────
    Config,
    Permissions,
    Fast(Option<bool>),
    Effort(Option<String>),
    Theme,
    Vim,
    Color(Option<String>),

    // ── Project & Memory ──────────────────────────────────────────────
    Init,
    Memory,
    Skills,
    Hooks,
    Mcp,
    AddDir(Option<String>),

    // ── Advanced ──────────────────────────────────────────────────────
    Context,
    Doctor,
    Feedback(Option<String>),
    Plan,
    Tasks,
    Branch(Option<String>),
    Rewind,
    Btw(Option<String>),
    ReleaseNotes,
    SecurityReview,
    PrComments(Option<String>),
    Ide,
    TerminalSetup,
    StatusLine,
    Upgrade,
    PrivacySettings,
    RemoteControl,
    Voice,
    Desktop,

    // -- Mode toggles --------------------------------------------------
    Brief,
    Verbose,

    /// Attach an image file to the next message.
    Attach(Option<String>),

    /// Not a recognised local command — pass through to agent/skill system.
    Unknown(String),
}

impl SlashCommand {
    /// Parse user input into a `SlashCommand`.
    ///
    /// Input should be the raw text the user typed (including the leading `/`).
    /// Returns `None` if the input doesn't start with `/`.
    pub fn parse(input: &str) -> Option<Self> {
        let trimmed = input.trim();
        if !trimmed.starts_with('/') {
            return None;
        }

        let without_slash = &trimmed[1..];
        let (cmd, args) = match without_slash.find(' ') {
            Some(pos) => (&without_slash[..pos], Some(without_slash[pos + 1..].trim())),
            None => (without_slash.trim(), None),
        };

        let args_str = args.filter(|a| !a.is_empty());

        Some(match cmd {
            // Core REPL
            "clear" | "reset" | "new" => Self::Clear,
            "compact" => Self::Compact(args_str.map(String::from)),
            "exit" | "quit" | "q" => Self::Exit,
            "help" | "?" => Self::Help,
            "rename" => Self::Rename(args_str.map(String::from)),
            "resume" | "continue" => Self::Resume(args_str.map(String::from)),
            "cost" => Self::Cost,
            "model" => Self::Model(args_str.map(String::from)),
            "status" => Self::Status,
            "diff" => Self::Diff,
            "copy" => Self::Copy(args_str.and_then(|a| a.parse().ok())),
            "export" => Self::Export(args_str.map(String::from)),

            // Configuration
            "config" | "settings" => Self::Config,
            "permissions" | "allowed-tools" => Self::Permissions,
            "fast" => Self::Fast(args_str.map(|a| matches!(a, "on" | "true" | "1"))),
            "effort" => Self::Effort(args_str.map(String::from)),
            "theme" => Self::Theme,
            "vim" => Self::Vim,
            "color" => Self::Color(args_str.map(String::from)),

            // Project & Memory
            "init" => Self::Init,
            "memory" => Self::Memory,
            "skills" => Self::Skills,
            "hooks" => Self::Hooks,
            "mcp" => Self::Mcp,
            "add-dir" => Self::AddDir(args_str.map(String::from)),

            // Advanced
            "context" => Self::Context,
            "doctor" => Self::Doctor,
            "feedback" | "bug" => Self::Feedback(args_str.map(String::from)),
            "plan" => Self::Plan,
            "tasks" => Self::Tasks,
            "branch" | "fork" => Self::Branch(args_str.map(String::from)),
            "rewind" | "checkpoint" => Self::Rewind,
            "btw" => Self::Btw(args_str.map(String::from)),
            "release-notes" => Self::ReleaseNotes,
            "security-review" => Self::SecurityReview,
            "pr-comments" => Self::PrComments(args_str.map(String::from)),
            "ide" => Self::Ide,
            "terminal-setup" => Self::TerminalSetup,
            "statusline" => Self::StatusLine,
            "upgrade" => Self::Upgrade,
            "privacy-settings" => Self::PrivacySettings,
            "remote-control" | "rc" => Self::RemoteControl,
            "voice" => Self::Voice,
            "desktop" | "app" => Self::Desktop,

            // Mode toggles
            "brief" => Self::Brief,
            "verbose" => Self::Verbose,

            // Attachments
            "attach" | "image" => Self::Attach(args_str.map(String::from)),

            // Unknown — pass through
            _ => Self::Unknown(trimmed.to_string()),
        })
    }

    /// Whether this command is handled entirely within the TUI (no agent needed).
    pub fn is_local(&self) -> bool {
        matches!(
            self,
            Self::Clear
                | Self::Exit
                | Self::Help
                | Self::Cost
                | Self::Status
                | Self::Diff
                | Self::Copy(_)
                | Self::Export(_)
                | Self::Config
                | Self::Permissions
                | Self::Fast(_)
                | Self::Effort(_)
                | Self::Theme
                | Self::Vim
                | Self::Color(_)
                | Self::Init
                | Self::Memory
                | Self::Skills
                | Self::Hooks
                | Self::Mcp
                | Self::Context
                | Self::Doctor
                | Self::Feedback(_)
                | Self::ReleaseNotes
                | Self::Ide
                | Self::TerminalSetup
                | Self::StatusLine
                | Self::Upgrade
                | Self::PrivacySettings
                | Self::Voice
                | Self::Desktop
                | Self::Attach(_)
                | Self::AddDir(_)
                | Self::Brief
                | Self::Verbose
        )
    }
}

// ---------------------------------------------------------------------------
// Help text
// ---------------------------------------------------------------------------

/// Full help text displayed by `/help`.
pub const HELP_TEXT: &str = "\
Claude Code — Commands & Keybindings

Session:
  /clear, /reset, /new         clear conversation history
  /rename [name]               rename the current session
  /resume, /continue [id]      resume a previous conversation
  /exit, /quit                 exit claude
  /compact [focus]             compact conversation to save context
  /branch, /fork [name]        branch the conversation at this point
  /rewind, /checkpoint         rewind to a previous point

Configuration:
  /model [model]               switch the active model
  /theme                       pick a colour theme
  /config, /settings           open settings overlay
  /permissions, /allowed-tools view/update tool permissions
  /fast [on|off]               toggle fast mode
  /effort [low|med|high|max]   set model effort level
  /vim                         toggle vim editing mode
  /brief                       toggle brief (concise) mode
  /verbose                     disable brief mode
  /color [color]               set prompt bar colour

Info & Tools:
  /help                        show this help
  /cost                        show token usage and cost
  /status                      show version, model, account info
  /diff                        show uncommitted git changes
  /context                     visualise context window usage
  /doctor                      diagnose installation
  /copy [N]                    copy last response to clipboard
  /export [file]               export conversation as text
  /attach [path]               attach an image file

Project & Memory:
  /init                        initialise CLAUDE.md guide
  /memory                      edit memory files
  /skills                      list available skills
  /hooks                       view hook configurations
  /mcp                         manage MCP server connections

Development:
  /commit                      stage and commit with AI message
  /commit-push-pr              commit, push, and open a PR
  /simplify                    review code for quality
  /batch                       run prompt on multiple files
  /debug                       diagnose and fix errors
  /security-review             security analysis of changes
  /pr-comments [PR]            fetch PR comments

Other:
  /feedback, /bug [report]     submit feedback
  /release-notes               view the changelog
  /btw <question>              ask a quick side question
  /plan                        enter plan mode
  /tasks                       list background tasks
  /ide                         manage IDE integrations
  /upgrade                     check for updates

Navigation:
  Ctrl+R         fuzzy search history
  Ctrl+O         open transcript view
  Ctrl+T         toggle task panel
  Ctrl+B         run current turn in background
  Ctrl+Alt+C     toggle copy mode (text selection)
  PgUp/PgDn      scroll output
  Ctrl+C         abort streaming / quit
  Ctrl+D         quit

Input:
  Enter          send message
  Shift+Enter    newline in message
  Ctrl+E         open external editor
  Tab            autocomplete slash command

Vim mode (when enabled):
  i/a/A/I/o/O    enter insert mode
  h/l/j/k        movement
  w/b/e          word movement
  0/$/^          line movement
  dd/yy/p/u      delete/yank/paste/undo
  v              visual mode
  Esc            exit insert/visual mode";

// ---------------------------------------------------------------------------
// Autocomplete entries — all known slash commands
// ---------------------------------------------------------------------------

/// All slash commands for autocomplete, grouped by category.
pub const ALL_SLASH_COMMANDS: &[(&str, &str)] = &[
    // Session
    ("/clear",              "clear conversation history"),
    ("/rename",             "rename the current session"),
    ("/resume",             "resume a previous conversation"),
    ("/exit",               "exit claude"),
    ("/compact",            "compact conversation to save context"),
    ("/branch",             "branch conversation at this point"),
    ("/rewind",             "rewind to a previous point"),
    // Configuration
    ("/model",              "switch the active claude model"),
    ("/theme",              "pick a colour theme"),
    ("/config",             "open settings overlay"),
    ("/permissions",        "view/update tool permissions"),
    ("/fast",               "toggle fast mode"),
    ("/effort",             "set model effort level"),
    ("/vim",                "toggle vim editing mode"),
    ("/color",              "set prompt bar colour"),
    ("/brief",              "toggle brief (concise) mode"),
    ("/verbose",            "disable brief mode"),
    // Info & Tools
    ("/help",               "show available commands and keybindings"),
    ("/cost",               "show token usage and cost"),
    ("/status",             "show version, model, account info"),
    ("/diff",               "show uncommitted git changes"),
    ("/context",            "visualise context window usage"),
    ("/doctor",             "diagnose installation health"),
    ("/copy",               "copy last response to clipboard"),
    ("/export",             "export conversation as text"),
    ("/attach",             "attach an image file to the next message"),
    // Project & Memory
    ("/init",               "initialise CLAUDE.md guide"),
    ("/memory",             "edit memory files"),
    ("/skills",             "list available skills"),
    ("/hooks",              "view hook configurations"),
    ("/mcp",                "manage MCP server connections"),
    // Development (skill-based)
    ("/commit",             "stage and commit changes with ai message"),
    ("/commit-push-pr",     "commit, push, and open a pull request"),
    ("/simplify",           "review changed code for quality and reuse"),
    ("/batch",              "run a prompt on multiple files in batch"),
    ("/loop",               "run a command on a recurring interval"),
    ("/claude-api",         "help with claude api / anthropic sdk"),
    ("/debug",              "diagnose and fix errors in the codebase"),
    ("/summary",            "summarise conversation — decisions, changes, next steps"),
    ("/insights",           "summarise key learnings from this session"),
    ("/init-verifiers",     "scaffold test and lint verification hooks"),
    ("/security-review",    "analyse pending changes for vulnerabilities"),
    ("/pr-comments",        "fetch and display PR comments"),
    // Other
    ("/feedback",           "submit feedback about claude code"),
    ("/release-notes",      "view the changelog"),
    ("/btw",                "ask a quick side question"),
    ("/plan",               "enter plan mode"),
    ("/tasks",              "list and manage background tasks"),
    ("/ide",                "manage IDE integrations"),
    ("/upgrade",            "check for updates"),
    ("/privacy-settings",   "view/update privacy settings"),
    ("/terminal-setup",     "configure terminal keybindings"),
    ("/statusline",         "configure status line"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_basic_commands() {
        assert!(matches!(SlashCommand::parse("/quit"), Some(SlashCommand::Exit)));
        assert!(matches!(SlashCommand::parse("/exit"), Some(SlashCommand::Exit)));
        assert!(matches!(SlashCommand::parse("/q"), Some(SlashCommand::Exit)));
        assert!(matches!(SlashCommand::parse("/help"), Some(SlashCommand::Help)));
        assert!(matches!(SlashCommand::parse("/?"), Some(SlashCommand::Help)));
        assert!(matches!(SlashCommand::parse("/clear"), Some(SlashCommand::Clear)));
        assert!(matches!(SlashCommand::parse("/reset"), Some(SlashCommand::Clear)));
        assert!(matches!(SlashCommand::parse("/new"), Some(SlashCommand::Clear)));
    }

    #[test]
    fn parse_with_args() {
        match SlashCommand::parse("/rename my session") {
            Some(SlashCommand::Rename(Some(name))) => assert_eq!(name, "my session"),
            other => panic!("expected Rename, got {:?}", other),
        }
        match SlashCommand::parse("/model claude-sonnet-4-20250514") {
            Some(SlashCommand::Model(Some(m))) => assert_eq!(m, "claude-sonnet-4-20250514"),
            other => panic!("expected Model, got {:?}", other),
        }
        match SlashCommand::parse("/copy 3") {
            Some(SlashCommand::Copy(Some(n))) => assert_eq!(n, 3),
            other => panic!("expected Copy(3), got {:?}", other),
        }
    }

    #[test]
    fn parse_aliases() {
        assert!(matches!(SlashCommand::parse("/continue"), Some(SlashCommand::Resume(None))));
        assert!(matches!(SlashCommand::parse("/settings"), Some(SlashCommand::Config)));
        assert!(matches!(SlashCommand::parse("/allowed-tools"), Some(SlashCommand::Permissions)));
        assert!(matches!(SlashCommand::parse("/bug"), Some(SlashCommand::Feedback(None))));
        assert!(matches!(SlashCommand::parse("/fork"), Some(SlashCommand::Branch(None))));
        assert!(matches!(SlashCommand::parse("/checkpoint"), Some(SlashCommand::Rewind)));
    }

    #[test]
    fn parse_unknown() {
        match SlashCommand::parse("/foobar") {
            Some(SlashCommand::Unknown(s)) => assert_eq!(s, "/foobar"),
            other => panic!("expected Unknown, got {:?}", other),
        }
    }

    #[test]
    fn not_a_slash_command() {
        assert!(SlashCommand::parse("hello").is_none());
        assert!(SlashCommand::parse("").is_none());
    }

    #[test]
    fn fast_toggle() {
        assert!(matches!(SlashCommand::parse("/fast on"), Some(SlashCommand::Fast(Some(true)))));
        assert!(matches!(SlashCommand::parse("/fast off"), Some(SlashCommand::Fast(Some(false)))));
        assert!(matches!(SlashCommand::parse("/fast"), Some(SlashCommand::Fast(None))));
    }
}
