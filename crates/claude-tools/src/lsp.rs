//! LSP tool — Language Server Protocol client over JSON-RPC/stdio.
//!
//! Supports hover, definition, references, diagnostics, completion,
//! document symbols, rename, and formatting via auto-detected language servers.

use crate::{Tool, ToolContext, ToolPromptContext, ToolResult};
use anyhow::{anyhow, bail, Result};
use async_trait::async_trait;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, ChildStdout};
use tokio::sync::{oneshot, Mutex};
use tokio::time::{timeout, Duration};

// ---------------------------------------------------------------------------
// Global server registry
// ---------------------------------------------------------------------------

fn servers() -> &'static std::sync::Mutex<HashMap<String, Arc<LspClient>>> {
    static SERVERS: OnceLock<std::sync::Mutex<HashMap<String, Arc<LspClient>>>> = OnceLock::new();
    SERVERS.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

// ---------------------------------------------------------------------------
// LspClient
// ---------------------------------------------------------------------------

struct LspClient {
    stdin: Arc<Mutex<ChildStdin>>,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<serde_json::Value>>>>,
    /// Push-diagnostics store: URI → array of diagnostic objects
    diagnostics: Arc<Mutex<HashMap<String, Vec<serde_json::Value>>>>,
    /// URIs for which we have sent textDocument/didOpen
    opened: Arc<Mutex<HashSet<String>>>,
    next_id: Arc<AtomicU64>,
    alive: Arc<AtomicBool>,
}

impl LspClient {
    async fn request(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let msg = serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        let body = serde_json::to_string(&msg)?;
        let frame = format!("Content-Length: {}\r\n\r\n{}", body.len(), body);

        {
            let mut stdin = self.stdin.lock().await;
            stdin.write_all(frame.as_bytes()).await?;
            stdin.flush().await?;
        }

        let (tx, rx) = oneshot::channel();
        {
            let mut pending = self.pending.lock().await;
            pending.insert(id, tx);
        }

        let resp = timeout(Duration::from_secs(15), rx)
            .await
            .map_err(|_| anyhow!("LSP request '{}' timed out after 15s", method))?
            .map_err(|_| anyhow!("LSP response channel closed for '{}'", method))?;

        if let Some(err) = resp.get("error") {
            bail!("LSP error from '{}': {}", method, err);
        }

        Ok(resp.get("result").cloned().unwrap_or(serde_json::Value::Null))
    }

    async fn notify(&self, method: &str, params: serde_json::Value) -> Result<()> {
        let msg = serde_json::json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        });
        let body = serde_json::to_string(&msg)?;
        let frame = format!("Content-Length: {}\r\n\r\n{}", body.len(), body);
        let mut stdin = self.stdin.lock().await;
        stdin.write_all(frame.as_bytes()).await?;
        stdin.flush().await?;
        Ok(())
    }

    async fn ensure_opened(&self, uri: &str, language_id: &str, text: &str) -> Result<()> {
        let opened = self.opened.lock().await;
        if opened.contains(uri) {
            return Ok(());
        }
        drop(opened);

        self.notify(
            "textDocument/didOpen",
            serde_json::json!({
                "textDocument": {
                    "uri": uri,
                    "languageId": language_id,
                    "version": 1,
                    "text": text,
                }
            }),
        )
        .await?;

        let mut opened = self.opened.lock().await;
        opened.insert(uri.to_string());
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Reader task
// ---------------------------------------------------------------------------

async fn read_message(reader: &mut BufReader<ChildStdout>) -> Result<serde_json::Value> {
    let mut content_length: Option<usize> = None;

    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).await?;
        if n == 0 {
            bail!("LSP server EOF while reading headers");
        }
        let trimmed = line.trim_end_matches(|c| c == '\r' || c == '\n');
        if trimmed.is_empty() {
            break; // blank line = end of headers
        }
        if let Some(rest) = trimmed.strip_prefix("Content-Length:") {
            let val: usize = rest.trim().parse()?;
            content_length = Some(val);
        }
        // other headers (Content-Type) are ignored
    }

    let len = content_length.ok_or_else(|| anyhow!("No Content-Length header in LSP message"))?;
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).await?;
    let value: serde_json::Value = serde_json::from_slice(&buf)?;
    Ok(value)
}

async fn run_reader(
    stdout: ChildStdout,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<serde_json::Value>>>>,
    diagnostics: Arc<Mutex<HashMap<String, Vec<serde_json::Value>>>>,
    stdin: Arc<Mutex<ChildStdin>>,
    alive: Arc<AtomicBool>,
) {
    let mut reader = BufReader::new(stdout);
    loop {
        let msg = match read_message(&mut reader).await {
            Ok(m) => m,
            Err(_) => {
                alive.store(false, Ordering::Relaxed);
                break;
            }
        };

        let has_id = msg.get("id").is_some();
        let has_method = msg.get("method").is_some();

        if has_id && !has_method {
            // Response to a request we sent
            if let Some(id_val) = msg.get("id") {
                let id = match id_val {
                    serde_json::Value::Number(n) => n.as_u64(),
                    _ => None,
                };
                if let Some(id) = id {
                    let mut pending_guard = pending.lock().await;
                    if let Some(tx) = pending_guard.remove(&id) {
                        let _ = tx.send(msg);
                    }
                }
            }
        } else if has_id && has_method {
            // Server-initiated request — reply with null result
            if let Some(id_val) = msg.get("id").cloned() {
                let reply = serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": id_val,
                    "result": null,
                });
                let body = match serde_json::to_string(&reply) {
                    Ok(b) => b,
                    Err(_) => continue,
                };
                let frame = format!("Content-Length: {}\r\n\r\n{}", body.len(), body);
                let mut guard = stdin.lock().await;
                let _ = guard.write_all(frame.as_bytes()).await;
                let _ = guard.flush().await;
            }
        } else if !has_id && has_method {
            // Notification
            if let Some(method) = msg.get("method").and_then(|v| v.as_str()) {
                if method == "textDocument/publishDiagnostics" {
                    if let Some(params) = msg.get("params") {
                        let uri = params
                            .get("uri")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let diags = params
                            .get("diagnostics")
                            .and_then(|v| v.as_array())
                            .cloned()
                            .unwrap_or_default();
                        if !uri.is_empty() {
                            let mut diag_guard = diagnostics.lock().await;
                            diag_guard.insert(uri, diags);
                        }
                    }
                }
                // else: ignore other notifications
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Language detection
// ---------------------------------------------------------------------------

fn detect_language(path: &std::path::Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "rs" => "rust",
        "py" | "pyi" => "python",
        "ts" | "tsx" => "typescript",
        "js" | "jsx" | "mjs" => "javascript",
        "go" => "go",
        "c" | "h" => "c",
        "cpp" | "cc" | "cxx" | "hpp" => "cpp",
        "lua" => "lua",
        "sh" | "bash" => "shellscript",
        "json" => "json",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "md" => "markdown",
        "rb" => "ruby",
        "zig" => "zig",
        _ => "plaintext",
    }
}

fn server_for_language(language: &str) -> Option<Vec<&'static str>> {
    match language {
        "rust" => Some(vec!["rust-analyzer"]),
        "python" => Some(vec!["pyright-langserver", "--stdio"]),
        "typescript" | "javascript" => Some(vec!["typescript-language-server", "--stdio"]),
        "go" => Some(vec!["gopls"]),
        "c" | "cpp" => Some(vec!["clangd"]),
        "lua" => Some(vec!["lua-language-server"]),
        "shellscript" => Some(vec!["bash-language-server", "start"]),
        "json" => Some(vec!["vscode-json-language-server", "--stdio"]),
        "yaml" => Some(vec!["yaml-language-server", "--stdio"]),
        "toml" => Some(vec!["taplo", "lsp", "stdio"]),
        "markdown" => Some(vec!["marksman"]),
        "ruby" => Some(vec!["ruby-lsp"]),
        "zig" => Some(vec!["zls"]),
        _ => None,
    }
}

fn install_hint(prog: &str) -> &'static str {
    match prog {
        "rust-analyzer" => "  rustup component add rust-analyzer",
        "pyright-langserver" => "  pip install pyright  # or: npm install -g pyright",
        "typescript-language-server" => {
            "  npm install -g typescript typescript-language-server"
        }
        "gopls" => "  go install golang.org/x/tools/gopls@latest",
        "clangd" => "  brew install llvm  (macOS)\n  apt-get install clangd  (Linux)",
        "lua-language-server" => "  brew install lua-language-server",
        "bash-language-server" => "  npm install -g bash-language-server",
        "marksman" => "  brew install marksman",
        "taplo" => "  cargo install taplo-cli",
        "yaml-language-server" => "  npm install -g yaml-language-server",
        "vscode-json-language-server" => "  npm install -g vscode-langservers-extracted",
        "ruby-lsp" => "  gem install ruby-lsp",
        "zls" => "  See https://install.zigtools.org",
        _ => "  Check the language server documentation.",
    }
}

// ---------------------------------------------------------------------------
// Server lifecycle
// ---------------------------------------------------------------------------

async fn ensure_server(
    cwd: &std::path::Path,
    language: &str,
    server_override: Option<&str>,
) -> Result<Arc<LspClient>> {
    let key = format!("{}::{}", cwd.display(), language);

    {
        let guard = servers().lock().unwrap();
        if let Some(client) = guard.get(&key) {
            if client.alive.load(Ordering::Relaxed) {
                return Ok(Arc::clone(client));
            }
        }
    }

    // Determine command
    let cmd_parts: Vec<String> = if let Some(ov) = server_override {
        ov.split_whitespace().map(|s| s.to_string()).collect()
    } else {
        let parts = server_for_language(language)
            .ok_or_else(|| anyhow!("No known language server for language '{}'", language))?;
        parts.iter().map(|s| s.to_string()).collect()
    };

    let prog = &cmd_parts[0];
    let args = &cmd_parts[1..];

    // Check that the binary exists
    which::which(prog).map_err(|_| {
        anyhow!(
            "Language server '{}' not found in PATH.\nInstall it with:\n{}",
            prog,
            install_hint(prog)
        )
    })?;

    // Spawn process
    let mut child = tokio::process::Command::new(prog)
        .args(args)
        .current_dir(cwd)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()?;

    let child_stdin = child.stdin.take().ok_or_else(|| anyhow!("no stdin"))?;
    let child_stdout = child.stdout.take().ok_or_else(|| anyhow!("no stdout"))?;

    let stdin_arc = Arc::new(Mutex::new(child_stdin));
    let pending_arc: Arc<Mutex<HashMap<u64, oneshot::Sender<serde_json::Value>>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let diagnostics_arc: Arc<Mutex<HashMap<String, Vec<serde_json::Value>>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let opened_arc: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(HashSet::new()));
    let next_id = Arc::new(AtomicU64::new(1));
    let alive = Arc::new(AtomicBool::new(true));

    // Spawn reader task
    tokio::spawn(run_reader(
        child_stdout,
        Arc::clone(&pending_arc),
        Arc::clone(&diagnostics_arc),
        Arc::clone(&stdin_arc),
        Arc::clone(&alive),
    ));

    // Detach child wait
    tokio::spawn(async move {
        let _ = child.wait().await;
    });

    let client = Arc::new(LspClient {
        stdin: Arc::clone(&stdin_arc),
        pending: Arc::clone(&pending_arc),
        diagnostics: Arc::clone(&diagnostics_arc),
        opened: Arc::clone(&opened_arc),
        next_id: Arc::clone(&next_id),
        alive: Arc::clone(&alive),
    });

    // initialize
    let root_uri = path_to_uri(cwd);
    let pid = std::process::id();
    let _init_result = client
        .request(
            "initialize",
            serde_json::json!({
                "processId": pid,
                "rootUri": root_uri,
                "workspaceFolders": [{"uri": root_uri, "name": cwd.file_name().and_then(|n| n.to_str()).unwrap_or("workspace")}],
                "capabilities": {
                    "workspace": {"workspaceFolders": true},
                    "textDocument": {
                        "synchronization": {"openClose": true, "change": 1},
                        "hover": {"contentFormat": ["markdown", "plaintext"]},
                        "definition": {},
                        "references": {},
                        "documentSymbol": {"hierarchicalDocumentSymbolSupport": true},
                        "completion": {
                            "completionItem": {
                                "documentationFormat": ["markdown", "plaintext"],
                                "snippetSupport": false
                            }
                        },
                        "rename": {},
                        "formatting": {},
                        "publishDiagnostics": {"relatedInformation": true},
                        "diagnostic": {}
                    }
                },
                "initializationOptions": null,
            }),
        )
        .await?;

    // initialized notification
    client.notify("initialized", serde_json::json!({})).await?;

    // Store in global registry
    servers().lock().unwrap().insert(key, Arc::clone(&client));

    Ok(client)
}

fn path_to_uri(path: &std::path::Path) -> String {
    let s = path.to_string_lossy();
    if s.starts_with('/') {
        format!("file://{}", s)
    } else {
        format!("file:///{}", s)
    }
}

// ---------------------------------------------------------------------------
// Result formatters
// ---------------------------------------------------------------------------

fn format_hover(v: &serde_json::Value) -> String {
    if v.is_null() {
        return "(no hover information)".to_string();
    }
    let contents = match v.get("contents") {
        Some(c) => c,
        None => return "(no hover information)".to_string(),
    };

    match contents {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Object(map) => {
            map.get("value")
                .and_then(|v| v.as_str())
                .unwrap_or("(no hover information)")
                .to_string()
        }
        serde_json::Value::Array(arr) => arr
            .iter()
            .filter_map(|item| {
                if let serde_json::Value::String(s) = item {
                    Some(s.as_str())
                } else if let Some(s) = item.get("value").and_then(|v| v.as_str()) {
                    Some(s)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
            .join("\n\n"),
        _ => "(no hover information)".to_string(),
    }
}

fn format_locations(v: &serde_json::Value) -> String {
    if v.is_null() {
        return "(no locations found)".to_string();
    }

    let locs: Vec<&serde_json::Value> = match v {
        serde_json::Value::Array(arr) => arr.iter().collect(),
        obj @ serde_json::Value::Object(_) => vec![obj],
        _ => return "(no locations found)".to_string(),
    };

    if locs.is_empty() {
        return "(no locations found)".to_string();
    }

    locs.iter()
        .filter_map(|loc| {
            // Handle both Location {uri, range} and LocationLink {targetUri, targetRange}
            let uri = loc
                .get("uri")
                .or_else(|| loc.get("targetUri"))
                .and_then(|v| v.as_str())?;
            let range = loc
                .get("range")
                .or_else(|| loc.get("targetSelectionRange"))
                .or_else(|| loc.get("targetRange"))?;
            let line = range.get("start")?.get("line")?.as_u64()? + 1;
            let col = range.get("start")?.get("character")?.as_u64()? + 1;
            let path = uri.strip_prefix("file://").unwrap_or(uri);
            Some(format!("{}:{}:{}", path, line, col))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn severity_str(sev: Option<u64>) -> &'static str {
    match sev {
        Some(1) => "error",
        Some(2) => "warning",
        Some(3) => "information",
        Some(4) => "hint",
        _ => "diagnostic",
    }
}

fn format_diagnostics(diags: &[serde_json::Value]) -> String {
    if diags.is_empty() {
        return "(no diagnostics)".to_string();
    }
    diags
        .iter()
        .filter_map(|d| {
            let range = d.get("range")?;
            let line = range.get("start")?.get("line")?.as_u64()? + 1;
            let col = range.get("start")?.get("character")?.as_u64()? + 1;
            let sev = d.get("severity").and_then(|v| v.as_u64());
            let sev_str = severity_str(sev);
            let source = d
                .get("source")
                .and_then(|v| v.as_str())
                .unwrap_or("lsp");
            let msg = d
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("(no message)");
            Some(format!("{}:{} {}: [{}] {}", line, col, sev_str, source, msg))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn format_symbols(v: &serde_json::Value, indent: usize) -> String {
    let arr = match v.as_array() {
        Some(a) => a,
        None => return String::new(),
    };

    let prefix = "  ".repeat(indent);
    let mut lines = Vec::new();

    for sym in arr {
        let name = sym
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("?");
        let kind = sym
            .get("kind")
            .and_then(|v| v.as_u64())
            .map(symbol_kind_str)
            .unwrap_or("Symbol");
        // DocumentSymbol uses selectionRange; SymbolInformation uses location.range
        let line = sym
            .get("selectionRange")
            .or_else(|| sym.get("location").and_then(|l| l.get("range")))
            .and_then(|r| r.get("start"))
            .and_then(|s| s.get("line"))
            .and_then(|l| l.as_u64())
            .map(|l| l + 1)
            .unwrap_or(0);

        lines.push(format!("{}{} {}:{}", prefix, kind, name, line));

        // Recurse into children (DocumentSymbol)
        if let Some(children) = sym.get("children") {
            let child_str = format_symbols(children, indent + 1);
            if !child_str.is_empty() {
                lines.push(child_str);
            }
        }
    }

    lines.join("\n")
}

fn symbol_kind_str(kind: u64) -> &'static str {
    match kind {
        1 => "File",
        2 => "Module",
        3 => "Namespace",
        4 => "Package",
        5 => "Class",
        6 => "Method",
        7 => "Property",
        8 => "Field",
        9 => "Constructor",
        10 => "Enum",
        11 => "Interface",
        12 => "Function",
        13 => "Variable",
        14 => "Constant",
        15 => "String",
        16 => "Number",
        17 => "Boolean",
        18 => "Array",
        19 => "Object",
        20 => "Key",
        21 => "Null",
        22 => "EnumMember",
        23 => "Struct",
        24 => "Event",
        25 => "Operator",
        26 => "TypeParameter",
        _ => "Symbol",
    }
}

fn format_completions(v: &serde_json::Value) -> String {
    let items: &[serde_json::Value] = if let Some(arr) = v.as_array() {
        arr
    } else if let Some(arr) = v.get("items").and_then(|i| i.as_array()) {
        arr
    } else {
        return "(no completions)".to_string();
    };

    if items.is_empty() {
        return "(no completions)".to_string();
    }

    items
        .iter()
        .take(20)
        .filter_map(|item| {
            let label = item.get("label")?.as_str()?;
            let detail = item
                .get("detail")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if detail.is_empty() {
                Some(label.to_string())
            } else {
                Some(format!("{}  — {}", label, detail))
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn format_edits(v: &serde_json::Value, is_rename: bool) -> String {
    if v.is_null() {
        return "(no edits)".to_string();
    }

    if is_rename {
        // WorkspaceEdit: {changes: {uri: [TextEdit]}} or {documentChanges: [...]}
        if let Some(changes) = v.get("changes").and_then(|c| c.as_object()) {
            let mut parts = Vec::new();
            for (uri, edits) in changes {
                let path = uri.strip_prefix("file://").unwrap_or(uri);
                let n = edits.as_array().map(|a| a.len()).unwrap_or(0);
                parts.push(format!("{}: {} edits", path, n));
            }
            if parts.is_empty() {
                return "(no edits)".to_string();
            }
            return parts.join("\n");
        }
        if let Some(doc_changes) = v.get("documentChanges").and_then(|c| c.as_array()) {
            let mut parts = Vec::new();
            for dc in doc_changes {
                let uri = dc
                    .get("textDocument")
                    .and_then(|td| td.get("uri"))
                    .and_then(|u| u.as_str())
                    .unwrap_or("?");
                let path = uri.strip_prefix("file://").unwrap_or(uri);
                let n = dc.get("edits").and_then(|e| e.as_array()).map(|a| a.len()).unwrap_or(0);
                parts.push(format!("{}: {} edits", path, n));
            }
            if parts.is_empty() {
                return "(no edits)".to_string();
            }
            return parts.join("\n");
        }
        return "(no edits)".to_string();
    }

    // Formatting result: array of TextEdit
    let n = v.as_array().map(|a| a.len()).unwrap_or(0);
    format!("{} text edits", n)
}

// ---------------------------------------------------------------------------
// Tool implementation
// ---------------------------------------------------------------------------

pub struct LspTool;

#[async_trait]
impl Tool for LspTool {
    fn name(&self) -> &str {
        "LSP"
    }

    fn description(&self) -> &str {
        "Language Server Protocol operations (hover, definition, references, diagnostics, completion, symbols, rename, format)"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        r#"Perform Language Server Protocol operations using auto-detected language servers.

Supported actions:
- hover: Show type/documentation at a position
- definition: Go to definition
- references: Find all references
- diagnostics: Show errors/warnings for a file
- completion: Get completions at a position
- symbols: List document symbols
- rename: Rename a symbol across the workspace
- format: Format a document

Language servers are started on demand and cached per workspace + language.
Supported languages: Rust (rust-analyzer), Python (pyright), TypeScript/JavaScript (typescript-language-server),
Go (gopls), C/C++ (clangd), Lua (lua-language-server), Shell (bash-language-server),
JSON (vscode-json-language-server), YAML (yaml-language-server), TOML (taplo),
Markdown (marksman), Ruby (ruby-lsp), Zig (zls)."#
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["action", "file"],
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["hover", "definition", "references", "diagnostics", "completion", "symbols", "rename", "format"],
                    "description": "The LSP action to perform"
                },
                "file": {
                    "type": "string",
                    "description": "Path to the file (absolute or relative to cwd)"
                },
                "line": {
                    "type": "integer",
                    "description": "0-based line number (required for hover, definition, references, completion, rename)"
                },
                "character": {
                    "type": "integer",
                    "description": "0-based character offset (required for hover, definition, references, completion, rename)"
                },
                "new_name": {
                    "type": "string",
                    "description": "New name for rename action"
                },
                "server": {
                    "type": "string",
                    "description": "Override language server command (optional)"
                }
            }
        })
    }

    fn should_defer(&self) -> bool {
        true
    }

    fn is_read_only(&self, input: &serde_json::Value) -> bool {
        let action = input.get("action").and_then(|v| v.as_str()).unwrap_or("");
        !matches!(action, "rename" | "format")
    }

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        let action = input
            .get("action")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if action.is_empty() {
            bail!("action is required");
        }

        if input.get("file").and_then(|v| v.as_str()).unwrap_or("").is_empty() {
            bail!("file is required");
        }

        match action {
            "hover" | "definition" | "references" | "completion" => {
                if input.get("line").is_none() {
                    bail!("line is required for action '{}'", action);
                }
                if input.get("character").is_none() {
                    bail!("character is required for action '{}'", action);
                }
            }
            "rename" => {
                if input.get("line").is_none() {
                    bail!("line is required for rename");
                }
                if input.get("character").is_none() {
                    bail!("character is required for rename");
                }
                if input.get("new_name").and_then(|v| v.as_str()).unwrap_or("").is_empty() {
                    bail!("new_name is required for rename");
                }
            }
            "diagnostics" | "symbols" | "format" => {}
            other => bail!("Unknown action '{}'. Valid actions: hover, definition, references, diagnostics, completion, symbols, rename, format", other),
        }

        Ok(())
    }

    async fn execute(&self, input: serde_json::Value, ctx: &mut ToolContext) -> Result<ToolResult> {
        let action = input["action"].as_str().unwrap_or("").to_string();
        let file_str = input["file"].as_str().unwrap_or("").to_string();
        let server_override = input.get("server").and_then(|v| v.as_str()).map(|s| s.to_string());

        // Resolve file path
        let file_path = if std::path::Path::new(&file_str).is_absolute() {
            std::path::PathBuf::from(&file_str)
        } else {
            ctx.cwd.join(&file_str)
        };

        let file_path = match file_path.canonicalize() {
            Ok(p) => p,
            Err(e) => bail!("Cannot resolve file '{}': {}", file_str, e),
        };

        let language = detect_language(&file_path);
        let uri = path_to_uri(&file_path);

        // Ensure server is running
        let client = ensure_server(&ctx.cwd, language, server_override.as_deref()).await?;

        // Read file text and ensure it's opened
        let text = std::fs::read_to_string(&file_path)
            .map_err(|e| anyhow!("Cannot read file '{}': {}", file_path.display(), e))?;

        client.ensure_opened(&uri, language, &text).await?;

        // Build text document position params
        let line = input.get("line").and_then(|v| v.as_u64()).unwrap_or(0);
        let character = input.get("character").and_then(|v| v.as_u64()).unwrap_or(0);

        let text_doc_pos = serde_json::json!({
            "textDocument": {"uri": uri},
            "position": {"line": line, "character": character}
        });

        let result_text = match action.as_str() {
            "hover" => {
                let v = client.request("textDocument/hover", text_doc_pos).await?;
                format_hover(&v)
            }

            "definition" => {
                let v = client.request("textDocument/definition", text_doc_pos).await?;
                format_locations(&v)
            }

            "references" => {
                let params = serde_json::json!({
                    "textDocument": {"uri": uri},
                    "position": {"line": line, "character": character},
                    "context": {"includeDeclaration": true}
                });
                let v = client.request("textDocument/references", params).await?;
                format_locations(&v)
            }

            "diagnostics" => {
                // Try pull diagnostics (LSP 3.17) first
                let pull_result = client
                    .request(
                        "textDocument/diagnostic",
                        serde_json::json!({"textDocument": {"uri": uri}}),
                    )
                    .await;

                match pull_result {
                    Ok(v) if !v.is_null() => {
                        let diags = v
                            .get("items")
                            .and_then(|i| i.as_array())
                            .cloned()
                            .unwrap_or_default();
                        format_diagnostics(&diags)
                    }
                    _ => {
                        // Fallback: wait 300ms for push diagnostics after didOpen
                        tokio::time::sleep(Duration::from_millis(300)).await;
                        let diag_guard = client.diagnostics.lock().await;
                        let diags = diag_guard.get(&uri).cloned().unwrap_or_default();
                        format_diagnostics(&diags)
                    }
                }
            }

            "completion" => {
                let params = serde_json::json!({
                    "textDocument": {"uri": uri},
                    "position": {"line": line, "character": character},
                    "context": {"triggerKind": 1}
                });
                let v = client.request("textDocument/completion", params).await?;
                format_completions(&v)
            }

            "symbols" => {
                let params = serde_json::json!({"textDocument": {"uri": uri}});
                let v = client.request("textDocument/documentSymbol", params).await?;
                let sym_str = format_symbols(&v, 0);
                if sym_str.is_empty() {
                    "(no symbols found)".to_string()
                } else {
                    sym_str
                }
            }

            "rename" => {
                let new_name = input["new_name"].as_str().unwrap_or("").to_string();
                let params = serde_json::json!({
                    "textDocument": {"uri": uri},
                    "position": {"line": line, "character": character},
                    "newName": new_name
                });
                let v = client.request("textDocument/rename", params).await?;
                format_edits(&v, true)
            }

            "format" => {
                let params = serde_json::json!({
                    "textDocument": {"uri": uri},
                    "options": {"tabSize": 4, "insertSpaces": true}
                });
                let v = client.request("textDocument/formatting", params).await?;
                format_edits(&v, false)
            }

            other => bail!("Unknown action: {}", other),
        };

        Ok(ToolResult::Text(result_text))
    }
}
