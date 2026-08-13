//! Permission prompt overlay — centered dialog asking the user to allow/deny a
//! tool invocation.

use crate::core::view::View;
use crate::permission::PermissionState;
use crate::theme::ThemeColors;

/// Render the permission prompt overlay.
pub fn render_permission_prompt(state: &PermissionState, colors: &ThemeColors, frame: usize) -> View {
    let mut children: Vec<View> = Vec::new();

    // Title
    children.push(
        View::text("  Permission Required  ".to_string())
            .fg(colors.permission)
            .bold(),
    );
    children.push(View::empty());

    // Tool name
    children.push(
        View::row()
            .padding_h(1)
            .child(View::text("Tool: ".to_string()).fg(colors.dim))
            .child(View::text(state.tool_name.clone()).fg(colors.fg).bold()),
    );

    // Description
    if !state.description.is_empty() {
        children.push(
            View::text(format!("  {}", state.description))
                .fg(colors.fg),
        );
    }

    // Command or file path
    if let Some(ref cmd) = state.command {
        children.push(View::empty());
        children.push(
            View::row()
                .padding_h(1)
                .child(View::text("Command: ".to_string()).fg(colors.dim))
                .child(View::text(cmd.clone()).fg(colors.warning)),
        );
    }
    if let Some(ref path) = state.file_path {
        children.push(
            View::row()
                .padding_h(1)
                .child(View::text("Path: ".to_string()).fg(colors.dim))
                .child(View::text(path.clone()).fg(colors.fg)),
        );
    }

    children.push(View::empty());

    // Button row
    let buttons = [
        (0, "[Y]es", "Allow once"),
        (1, "[A]lways", "Allow always"),
        (2, "[N]o", "Deny"),
        (3, "[D]eny always", "Deny always"),
    ];

    let button_views: Vec<View> = buttons
        .iter()
        .map(|(idx, label, _desc)| {
            let is_selected = state.selected == *idx;
            if is_selected {
                View::text(format!(" {} ", label))
                    .fg(colors.selection_fg)
                    .bg(colors.selection_bg)
                    .bold()
            } else {
                View::text(format!(" {} ", label))
                    .fg(colors.dim)
            }
        })
        .collect();

    children.push(View::row().padding_h(1).children(button_views));

    // Explanation toggle hint
    children.push(View::empty());
    children.push(
        View::text("  Ctrl+E to toggle explanation".to_string())
            .fg(colors.dim)
            .italic(),
    );

    // Show explanation if toggled
    if state.show_explanation {
        children.push(View::empty());
        if let Some(ref json) = state.tool_input_json {
            // Truncate long JSON for display
            let display = if json.len() > 500 {
                format!("{}...", &json[..500])
            } else {
                json.clone()
            };
            for line in display.lines() {
                children.push(
                    View::text(format!("  {}", line))
                        .fg(colors.code_text),
                );
            }
        }
        if let Some(ref rule) = state.matched_rule {
            children.push(
                View::text(format!("  Matched rule: {}", rule))
                    .fg(colors.dim)
                    .italic(),
            );
        }
    }

    let border_color = if frame % 2 == 1 {
        colors.permission_shimmer
    } else {
        colors.permission_border
    };

    View::column()
        .border(true)
        .border_color(border_color)
        .border_title("Permission")
        .children(children)
}
