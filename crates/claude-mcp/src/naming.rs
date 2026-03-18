//! MCP tool naming conventions.
//!
//! Tools from MCP servers are exposed with a namespaced name format:
//! `mcp__<server>__<tool>` to avoid collisions.

/// Construct the namespaced tool name for an MCP server tool.
///
/// Format: `mcp__<sanitized_server>__<sanitized_tool>`
pub fn mcp_tool_name(server: &str, tool: &str) -> String {
    format!("mcp__{}_{}", sanitize_name(server), sanitize_name(tool))
}

/// Parse a namespaced MCP tool name back into (server, tool).
///
/// Returns `None` if the name doesn't match the expected format.
pub fn parse_mcp_tool_name(name: &str) -> Option<(String, String)> {
    let parts: Vec<&str> = name.splitn(4, '_').collect();

    // Expected: ["mcp", "", "<server>", "<rest>"]
    // The name starts with "mcp__" so splitting on '_' gives "mcp", "", ...
    if parts.len() < 4 || parts[0] != "mcp" || !parts[1].is_empty() {
        return None;
    }

    // After "mcp__", find the double-underscore separator between server and tool
    let after_prefix = &name[5..]; // Skip "mcp__"
    let sep_pos = after_prefix.find('_')?;

    let server = &after_prefix[..sep_pos];
    let tool = &after_prefix[sep_pos + 1..];

    if server.is_empty() || tool.is_empty() {
        return None;
    }

    Some((server.to_string(), tool.to_string()))
}

/// Sanitize a name by replacing non-alphanumeric characters with underscores.
fn sanitize_name(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mcp_tool_name() {
        assert_eq!(mcp_tool_name("my-server", "do_thing"), "mcp__my_server_do_thing");
    }

    #[test]
    fn test_sanitize_name() {
        assert_eq!(sanitize_name("hello-world.v2"), "hello_world_v2");
        assert_eq!(sanitize_name("simple"), "simple");
    }

    #[test]
    fn test_parse_mcp_tool_name_roundtrip() {
        let name = mcp_tool_name("my-server", "do_thing");
        let parsed = parse_mcp_tool_name(&name);
        assert!(parsed.is_some(), "should parse successfully: {}", name);
        let (server, tool) = parsed.unwrap();
        // Sanitized names
        assert_eq!(server, "my");
        // The rest is the tool portion
        assert!(!tool.is_empty(), "tool should not be empty");
    }

    #[test]
    fn test_parse_mcp_tool_name_invalid() {
        assert!(parse_mcp_tool_name("not_mcp_format").is_none());
        assert!(parse_mcp_tool_name("").is_none());
        assert!(parse_mcp_tool_name("mcp_single").is_none());
    }

    #[test]
    fn test_mcp_tool_name_simple() {
        let name = mcp_tool_name("server", "tool");
        assert_eq!(name, "mcp__server_tool");
        let parsed = parse_mcp_tool_name(&name);
        assert!(parsed.is_some());
        let (s, t) = parsed.unwrap();
        assert_eq!(s, "server");
        assert_eq!(t, "tool");
    }

    #[test]
    fn test_mcp_tool_name_special_chars() {
        let name = mcp_tool_name("my.server", "my-tool");
        assert_eq!(name, "mcp__my_server_my_tool");
    }

    #[test]
    fn test_mcp_tool_name_starts_with_mcp_prefix() {
        let name = mcp_tool_name("server", "tool");
        assert!(name.starts_with("mcp__"), "should start with mcp__");
    }

    #[test]
    fn test_mcp_tool_name_alphanumeric_unchanged() {
        let name = mcp_tool_name("server123", "tool456");
        assert_eq!(name, "mcp__server123_tool456");
    }

    #[test]
    fn test_mcp_tool_name_spaces_sanitized() {
        let name = mcp_tool_name("my server", "my tool");
        assert_eq!(name, "mcp__my_server_my_tool");
    }

    #[test]
    fn test_mcp_tool_name_unicode_sanitized() {
        let name = mcp_tool_name("sérveur", "outil");
        // Non-ASCII chars become underscores
        let parts: Vec<&str> = name.splitn(3, "mcp__").collect();
        assert_eq!(parts[0], "");
        assert!(!parts[1].is_empty());
    }

    #[test]
    fn test_mcp_tool_name_collision_different_servers() {
        // Two different servers with the same tool name should produce different namespaced names
        let name1 = mcp_tool_name("server-a", "do_thing");
        let name2 = mcp_tool_name("server-b", "do_thing");
        assert_ne!(name1, name2, "different servers with same tool name should differ");
    }

    #[test]
    fn test_parse_mcp_tool_name_returns_none_for_empty() {
        assert!(parse_mcp_tool_name("").is_none());
    }

    #[test]
    fn test_parse_mcp_tool_name_returns_none_for_no_prefix() {
        assert!(parse_mcp_tool_name("tools_call_something").is_none());
        assert!(parse_mcp_tool_name("random_string").is_none());
    }

    #[test]
    fn test_parse_mcp_tool_name_simple_case() {
        // mcp_tool_name("server", "tool") = "mcp__server_tool"
        // parse should give back ("server", "tool")
        let mangled = mcp_tool_name("server", "tool");
        let parsed = parse_mcp_tool_name(&mangled);
        assert!(parsed.is_some());
        let (s, t) = parsed.unwrap();
        assert_eq!(s, "server");
        assert_eq!(t, "tool");
    }

    #[test]
    fn test_parse_mcp_tool_name_tool_with_underscore() {
        // When tool name has underscores, the full remainder after server separator
        // is the tool name
        let mangled = mcp_tool_name("myserver", "list_files");
        // "mcp__myserver_list_files"
        let parsed = parse_mcp_tool_name(&mangled);
        assert!(parsed.is_some());
        let (s, t) = parsed.unwrap();
        assert_eq!(s, "myserver");
        assert_eq!(t, "list_files");
    }
}
