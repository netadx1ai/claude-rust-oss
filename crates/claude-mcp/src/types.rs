//! MCP protocol types.

use serde::{Deserialize, Serialize};

/// An MCP resource exposed by a server.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpResource {
    /// The resource URI.
    pub uri: String,
    /// Human-readable name.
    pub name: String,
    /// MIME type of the resource content.
    #[serde(default)]
    pub mime_type: Option<String>,
    /// Description of the resource.
    #[serde(default)]
    pub description: Option<String>,
    /// The server that provides this resource.
    #[serde(default)]
    pub server: Option<String>,
}

/// Content returned from reading an MCP resource.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpResourceContent {
    /// The resource URI.
    pub uri: String,
    /// MIME type.
    #[serde(default)]
    pub mime_type: Option<String>,
    /// Text content (for text resources).
    #[serde(default)]
    pub text: Option<String>,
    /// Path where binary content was saved (for blob resources).
    #[serde(default)]
    pub blob_saved_to: Option<String>,
}

/// A tool definition advertised by an MCP server.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpToolDefinition {
    /// The tool's name (server-local).
    pub name: String,
    /// Human-readable description.
    #[serde(default)]
    pub description: Option<String>,
    /// JSON Schema for the tool's input parameters.
    #[serde(default, alias = "inputSchema")]
    pub input_schema: serde_json::Value,
}

/// A prompt definition advertised by an MCP server.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpPromptDefinition {
    /// The prompt's name (server-local).
    pub name: String,
    /// Human-readable description.
    #[serde(default)]
    pub description: Option<String>,
    /// JSON Schema for the prompt's arguments.
    #[serde(default)]
    pub arguments: Option<Vec<McpPromptArgument>>,
}

/// An argument definition for an MCP prompt.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpPromptArgument {
    /// Argument name.
    pub name: String,
    /// Description.
    #[serde(default)]
    pub description: Option<String>,
    /// Whether this argument is required.
    #[serde(default)]
    pub required: bool,
}

/// A resolved MCP prompt message returned by prompts/get.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpPromptMessage {
    /// Role (user or assistant).
    pub role: String,
    /// Content of the message.
    pub content: McpPromptContent,
}

/// Content within an MCP prompt message.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum McpPromptContent {
    /// Text content.
    Text { text: String },
    /// Resource content reference.
    Resource { resource: McpResourceContent },
}

/// A JSON-RPC 2.0 request.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcRequest {
    /// Protocol version, always "2.0".
    pub jsonrpc: String,
    /// Request ID.
    pub id: JsonRpcId,
    /// The method name.
    pub method: String,
    /// Optional parameters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<serde_json::Value>,
}

/// A JSON-RPC 2.0 response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcResponse {
    /// Protocol version.
    pub jsonrpc: String,
    /// Response ID matching the request.
    pub id: JsonRpcId,
    /// The result, if successful.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    /// The error, if failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

/// A JSON-RPC 2.0 notification (no ID, no response expected).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcNotification {
    /// Protocol version.
    pub jsonrpc: String,
    /// The method name.
    pub method: String,
    /// Optional parameters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<serde_json::Value>,
}

/// A JSON-RPC error object.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcError {
    /// Error code.
    pub code: i64,
    /// Error message.
    pub message: String,
    /// Additional data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
}

/// A JSON-RPC request/response ID (can be string or number).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(untagged)]
pub enum JsonRpcId {
    /// Numeric ID.
    Number(i64),
    /// String ID.
    String(String),
}

impl std::fmt::Display for JsonRpcId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            JsonRpcId::Number(n) => write!(f, "{}", n),
            JsonRpcId::String(s) => write!(f, "{}", s),
        }
    }
}

impl JsonRpcRequest {
    /// Create a new JSON-RPC request.
    pub fn new(id: i64, method: impl Into<String>, params: Option<serde_json::Value>) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id: JsonRpcId::Number(id),
            method: method.into(),
            params,
        }
    }
}

impl JsonRpcResponse {
    /// Whether this response indicates an error.
    pub fn is_error(&self) -> bool {
        self.error.is_some()
    }

    /// Extract the result or return the error.
    pub fn into_result(self) -> Result<serde_json::Value, JsonRpcError> {
        if let Some(error) = self.error {
            Err(error)
        } else {
            Ok(self.result.unwrap_or(serde_json::Value::Null))
        }
    }
}

impl std::fmt::Display for JsonRpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "JSON-RPC error {}: {}", self.code, self.message)
    }
}

impl std::error::Error for JsonRpcError {}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // --- McpToolDefinition ---

    #[test]
    fn mcp_tool_definition_serialize_minimal() {
        let tool = McpToolDefinition {
            name: "my_tool".to_string(),
            description: None,
            input_schema: serde_json::Value::Null,
        };
        let json = serde_json::to_string(&tool).unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["name"], "my_tool");
    }

    #[test]
    fn mcp_tool_definition_serialize_with_description() {
        let tool = McpToolDefinition {
            name: "search".to_string(),
            description: Some("Search the web".to_string()),
            input_schema: json!({ "type": "object", "properties": { "query": { "type": "string" } } }),
        };
        let json_str = serde_json::to_string(&tool).unwrap();
        let decoded: McpToolDefinition = serde_json::from_str(&json_str).unwrap();
        assert_eq!(decoded.name, "search");
        assert_eq!(decoded.description.as_deref(), Some("Search the web"));
        assert_eq!(decoded.input_schema["type"], "object");
    }

    #[test]
    fn mcp_tool_definition_roundtrip() {
        let tool = McpToolDefinition {
            name: "do_thing".to_string(),
            description: Some("Does a thing".to_string()),
            input_schema: json!({ "type": "object" }),
        };
        let json_str = serde_json::to_string(&tool).unwrap();
        let decoded: McpToolDefinition = serde_json::from_str(&json_str).unwrap();
        assert_eq!(decoded.name, tool.name);
        assert_eq!(decoded.description, tool.description);
    }

    #[test]
    fn mcp_tool_definition_deserialize_from_json() {
        let json_str = r#"{"name": "list_files", "description": "List files", "input_schema": {"type": "object"}}"#;
        let tool: McpToolDefinition = serde_json::from_str(json_str).unwrap();
        assert_eq!(tool.name, "list_files");
        assert_eq!(tool.description.as_deref(), Some("List files"));
    }

    // --- JsonRpcRequest ---

    #[test]
    fn jsonrpc_request_new_creates_correct_fields() {
        let req = JsonRpcRequest::new(42, "tools/list", None);
        assert_eq!(req.jsonrpc, "2.0");
        assert_eq!(req.id, JsonRpcId::Number(42));
        assert_eq!(req.method, "tools/list");
        assert!(req.params.is_none());
    }

    #[test]
    fn jsonrpc_request_with_params_serializes_correctly() {
        let params = json!({ "name": "my_tool", "arguments": {} });
        let req = JsonRpcRequest::new(1, "tools/call", Some(params.clone()));
        let serialized = serde_json::to_value(&req).unwrap();
        assert_eq!(serialized["jsonrpc"], "2.0");
        assert_eq!(serialized["id"], 1);
        assert_eq!(serialized["method"], "tools/call");
        assert_eq!(serialized["params"]["name"], "my_tool");
    }

    #[test]
    fn jsonrpc_request_no_params_omits_params_field() {
        let req = JsonRpcRequest::new(5, "tools/list", None);
        let serialized = serde_json::to_value(&req).unwrap();
        assert!(serialized.get("params").is_none(), "params should be omitted when None");
    }

    #[test]
    fn jsonrpc_request_roundtrip() {
        let req = JsonRpcRequest::new(7, "initialize", Some(json!({ "version": "1.0" })));
        let json_str = serde_json::to_string(&req).unwrap();
        let decoded: JsonRpcRequest = serde_json::from_str(&json_str).unwrap();
        assert_eq!(decoded.id, JsonRpcId::Number(7));
        assert_eq!(decoded.method, "initialize");
        assert!(decoded.params.is_some());
    }

    // --- JsonRpcResponse ---

    #[test]
    fn jsonrpc_response_with_result_is_not_error() {
        let resp = JsonRpcResponse {
            jsonrpc: "2.0".to_string(),
            id: JsonRpcId::Number(1),
            result: Some(json!({ "tools": [] })),
            error: None,
        };
        assert!(!resp.is_error());
    }

    #[test]
    fn jsonrpc_response_with_error_is_error() {
        let resp = JsonRpcResponse {
            jsonrpc: "2.0".to_string(),
            id: JsonRpcId::Number(1),
            result: None,
            error: Some(JsonRpcError {
                code: -32601,
                message: "Method not found".to_string(),
                data: None,
            }),
        };
        assert!(resp.is_error());
    }

    #[test]
    fn jsonrpc_response_into_result_ok() {
        let resp = JsonRpcResponse {
            jsonrpc: "2.0".to_string(),
            id: JsonRpcId::Number(1),
            result: Some(json!({ "value": 42 })),
            error: None,
        };
        let result = resp.into_result().unwrap();
        assert_eq!(result["value"], 42);
    }

    #[test]
    fn jsonrpc_response_into_result_err() {
        let resp = JsonRpcResponse {
            jsonrpc: "2.0".to_string(),
            id: JsonRpcId::Number(1),
            result: None,
            error: Some(JsonRpcError {
                code: -32600,
                message: "Invalid Request".to_string(),
                data: None,
            }),
        };
        let err = resp.into_result().unwrap_err();
        assert_eq!(err.code, -32600);
        assert_eq!(err.message, "Invalid Request");
    }

    #[test]
    fn jsonrpc_response_error_field_present_in_json() {
        let resp = JsonRpcResponse {
            jsonrpc: "2.0".to_string(),
            id: JsonRpcId::Number(2),
            result: None,
            error: Some(JsonRpcError {
                code: -32601,
                message: "Method not found".to_string(),
                data: None,
            }),
        };
        let serialized = serde_json::to_value(&resp).unwrap();
        assert!(serialized.get("error").is_some(), "error field should be present");
        assert!(serialized.get("result").is_none(), "result field should be omitted");
    }

    #[test]
    fn jsonrpc_response_result_field_present_in_json() {
        let resp = JsonRpcResponse {
            jsonrpc: "2.0".to_string(),
            id: JsonRpcId::Number(3),
            result: Some(json!({ "ok": true })),
            error: None,
        };
        let serialized = serde_json::to_value(&resp).unwrap();
        assert!(serialized.get("result").is_some(), "result field should be present");
        assert!(serialized.get("error").is_none(), "error field should be omitted");
    }

    // --- JsonRpcError ---

    #[test]
    fn jsonrpc_error_serialize_deserialize() {
        let err = JsonRpcError {
            code: -32700,
            message: "Parse error".to_string(),
            data: Some(json!({ "detail": "unexpected token" })),
        };
        let json_str = serde_json::to_string(&err).unwrap();
        let decoded: JsonRpcError = serde_json::from_str(&json_str).unwrap();
        assert_eq!(decoded.code, -32700);
        assert_eq!(decoded.message, "Parse error");
        assert!(decoded.data.is_some());
    }

    #[test]
    fn jsonrpc_error_display() {
        let err = JsonRpcError {
            code: -32601,
            message: "Method not found".to_string(),
            data: None,
        };
        let display = format!("{}", err);
        assert!(display.contains("-32601"));
        assert!(display.contains("Method not found"));
    }

    #[test]
    fn jsonrpc_error_data_omitted_when_none() {
        let err = JsonRpcError {
            code: -32600,
            message: "err".to_string(),
            data: None,
        };
        let serialized = serde_json::to_value(&err).unwrap();
        assert!(serialized.get("data").is_none(), "data should be omitted when None");
    }

    // --- JsonRpcId ---

    #[test]
    fn jsonrpc_id_number_display() {
        let id = JsonRpcId::Number(99);
        assert_eq!(format!("{}", id), "99");
    }

    #[test]
    fn jsonrpc_id_string_display() {
        let id = JsonRpcId::String("req-abc".to_string());
        assert_eq!(format!("{}", id), "req-abc");
    }

    #[test]
    fn jsonrpc_id_number_roundtrip() {
        let id = JsonRpcId::Number(123);
        let json_str = serde_json::to_string(&id).unwrap();
        let decoded: JsonRpcId = serde_json::from_str(&json_str).unwrap();
        assert_eq!(decoded, JsonRpcId::Number(123));
    }

    #[test]
    fn jsonrpc_id_string_roundtrip() {
        let id = JsonRpcId::String("abc-123".to_string());
        let json_str = serde_json::to_string(&id).unwrap();
        let decoded: JsonRpcId = serde_json::from_str(&json_str).unwrap();
        assert_eq!(decoded, JsonRpcId::String("abc-123".to_string()));
    }

    // --- JsonRpcNotification ---

    #[test]
    fn jsonrpc_notification_serialize() {
        let notif = JsonRpcNotification {
            jsonrpc: "2.0".to_string(),
            method: "notifications/initialized".to_string(),
            params: None,
        };
        let serialized = serde_json::to_value(&notif).unwrap();
        assert_eq!(serialized["jsonrpc"], "2.0");
        assert_eq!(serialized["method"], "notifications/initialized");
        assert!(serialized.get("params").is_none());
    }

    #[test]
    fn jsonrpc_notification_with_params_roundtrip() {
        let notif = JsonRpcNotification {
            jsonrpc: "2.0".to_string(),
            method: "tools/changed".to_string(),
            params: Some(json!({ "reason": "update" })),
        };
        let json_str = serde_json::to_string(&notif).unwrap();
        let decoded: JsonRpcNotification = serde_json::from_str(&json_str).unwrap();
        assert_eq!(decoded.method, "tools/changed");
        assert!(decoded.params.is_some());
    }

    // --- McpResource ---

    #[test]
    fn mcp_resource_roundtrip() {
        let resource = McpResource {
            uri: "file:///path/to/file".to_string(),
            name: "My File".to_string(),
            mime_type: Some("text/plain".to_string()),
            description: Some("A text file".to_string()),
            server: Some("filesystem".to_string()),
        };
        let json_str = serde_json::to_string(&resource).unwrap();
        let decoded: McpResource = serde_json::from_str(&json_str).unwrap();
        assert_eq!(decoded.uri, "file:///path/to/file");
        assert_eq!(decoded.name, "My File");
        assert_eq!(decoded.mime_type.as_deref(), Some("text/plain"));
        assert_eq!(decoded.server.as_deref(), Some("filesystem"));
    }

    #[test]
    fn mcp_resource_optional_fields_default_to_none() {
        let json_str = r#"{"uri": "file:///foo", "name": "foo"}"#;
        let resource: McpResource = serde_json::from_str(json_str).unwrap();
        assert_eq!(resource.uri, "file:///foo");
        assert!(resource.mime_type.is_none());
        assert!(resource.description.is_none());
        assert!(resource.server.is_none());
    }

    // --- McpResourceContent ---

    #[test]
    fn mcp_resource_content_roundtrip() {
        let content = McpResourceContent {
            uri: "file:///readme.txt".to_string(),
            mime_type: Some("text/plain".to_string()),
            text: Some("Hello, world!".to_string()),
            blob_saved_to: None,
        };
        let json_str = serde_json::to_string(&content).unwrap();
        let decoded: McpResourceContent = serde_json::from_str(&json_str).unwrap();
        assert_eq!(decoded.uri, "file:///readme.txt");
        assert_eq!(decoded.text.as_deref(), Some("Hello, world!"));
        assert!(decoded.blob_saved_to.is_none());
    }
}
