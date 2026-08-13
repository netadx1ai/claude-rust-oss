//! Elicitation dialog overlay — interactive form for MCP server elicitation requests.
//!
//! Renders a bordered dialog with text inputs, checkboxes, and select fields.
//! Tab cycles fields, Enter submits, Escape cancels, Space toggles checkboxes.

use crate::core::view::View;
use crate::theme::ThemeColors;

/// A single form field in the elicitation dialog.
#[derive(Debug, Clone)]
pub enum FormField {
    TextInput {
        label: String,
        value: String,
    },
    Checkbox {
        label: String,
        checked: bool,
    },
    Select {
        label: String,
        options: Vec<String>,
        selected: usize,
    },
}

impl FormField {
    pub fn label(&self) -> &str {
        match self {
            FormField::TextInput { label, .. } => label,
            FormField::Checkbox { label, .. } => label,
            FormField::Select { label, .. } => label,
        }
    }
}

/// State for the elicitation overlay.
#[derive(Debug, Clone, Default)]
pub struct ElicitationState {
    /// Title shown at the top of the dialog.
    pub title: String,
    /// The form fields to display.
    pub form_fields: Vec<FormField>,
    /// Index of the currently selected/focused field.
    pub selected_field: usize,
    /// Whether the form has been submitted (true) or cancelled (false/None).
    pub submitted: Option<bool>,
}

impl ElicitationState {
    /// Create a new elicitation state with the given title and fields.
    pub fn new(title: String, form_fields: Vec<FormField>) -> Self {
        Self {
            title,
            form_fields,
            selected_field: 0,
            submitted: None,
        }
    }

    /// Move focus to the next field (wraps around).
    pub fn next_field(&mut self) {
        if !self.form_fields.is_empty() {
            self.selected_field = (self.selected_field + 1) % self.form_fields.len();
        }
    }

    /// Move focus to the previous field (wraps around).
    pub fn prev_field(&mut self) {
        if !self.form_fields.is_empty() {
            if self.selected_field == 0 {
                self.selected_field = self.form_fields.len() - 1;
            } else {
                self.selected_field -= 1;
            }
        }
    }

    /// Toggle the checkbox at the currently selected field (no-op if not a checkbox).
    pub fn toggle_checkbox(&mut self) {
        if let Some(FormField::Checkbox { checked, .. }) = self.form_fields.get_mut(self.selected_field) {
            *checked = !*checked;
        }
    }

    /// Cycle the select field forward at the currently selected field.
    pub fn cycle_select(&mut self) {
        if let Some(FormField::Select { options, selected, .. }) = self.form_fields.get_mut(self.selected_field) {
            if !options.is_empty() {
                *selected = (*selected + 1) % options.len();
            }
        }
    }

    /// Push a character into the text input at the currently selected field.
    pub fn push_char(&mut self, ch: char) {
        if let Some(FormField::TextInput { value, .. }) = self.form_fields.get_mut(self.selected_field) {
            value.push(ch);
        }
    }

    /// Delete the last character from the text input at the currently selected field.
    pub fn pop_char(&mut self) {
        if let Some(FormField::TextInput { value, .. }) = self.form_fields.get_mut(self.selected_field) {
            value.pop();
        }
    }

    /// Mark the form as submitted.
    pub fn submit(&mut self) {
        self.submitted = Some(true);
    }

    /// Mark the form as cancelled.
    pub fn cancel(&mut self) {
        self.submitted = Some(false);
    }

    /// Returns true if the currently selected field is a text input.
    pub fn is_text_input_focused(&self) -> bool {
        matches!(self.form_fields.get(self.selected_field), Some(FormField::TextInput { .. }))
    }
}

/// Braille spinner frames for elicitation (matches JS `cSq`).
const SPINNER_FRAMES: &[char] = &[
    '\u{280B}', '\u{2819}', '\u{2839}', '\u{2838}',
    '\u{283C}', '\u{2834}', '\u{2826}', '\u{2827}',
    '\u{2807}', '\u{280F}',
];

/// Render the elicitation overlay dialog.
pub fn render_elicitation(state: &ElicitationState, colors: &ThemeColors, spinner_frame: usize) -> View {
    let mut children: Vec<View> = Vec::new();

    // Spinner + title
    let spinner_ch = SPINNER_FRAMES[spinner_frame % SPINNER_FRAMES.len()];
    let title_text = if state.title.is_empty() {
        "MCP Server Request".to_string()
    } else {
        state.title.clone()
    };
    children.push(
        View::text(format!("  {} {}  ", spinner_ch, title_text))
            .fg(colors.claude)
            .bold(),
    );
    children.push(View::empty());

    // Form fields
    for (i, field) in state.form_fields.iter().enumerate() {
        let is_focused = i == state.selected_field;
        let indicator = if is_focused { "\u{25B6} " } else { "  " };

        let field_view = match field {
            FormField::TextInput { label, value } => {
                let cursor = if is_focused { "\u{2588}" } else { "" };
                View::row()
                    .padding_h(1)
                    .child(
                        View::text(format!("{}{}: ", indicator, label))
                            .fg(if is_focused { colors.fg } else { colors.dim }),
                    )
                    .child(
                        View::text(format!("{}{}", value, cursor))
                            .fg(colors.fg)
                            .bold(),
                    )
            }
            FormField::Checkbox { label, checked } => {
                let check = if *checked { "[x]" } else { "[ ]" };
                View::text(format!("  {}{} {}", indicator, check, label))
                    .fg(if is_focused { colors.fg } else { colors.dim })
            }
            FormField::Select { label, options, selected } => {
                let current = options
                    .get(*selected)
                    .cloned()
                    .unwrap_or_else(|| "(none)".to_string());
                View::row()
                    .padding_h(1)
                    .child(
                        View::text(format!("{}{}: ", indicator, label))
                            .fg(if is_focused { colors.fg } else { colors.dim }),
                    )
                    .child(
                        View::text(format!("< {} >", current))
                            .fg(if is_focused { colors.accent } else { colors.dim }),
                    )
            }
        };

        children.push(field_view);
    }

    if state.form_fields.is_empty() {
        children.push(
            View::text("  (no fields)")
                .fg(colors.dim)
                .italic(),
        );
    }

    children.push(View::empty());

    // Button row: Submit / Cancel
    let submit_view = View::text(" [Enter] Submit ")
        .fg(colors.selection_fg)
        .bg(colors.selection_bg)
        .bold();
    let cancel_view = View::text(" [Esc] Cancel ")
        .fg(colors.dim);

    children.push(
        View::row()
            .padding_h(1)
            .child(submit_view)
            .child(View::text("  ").fg(colors.dim))
            .child(cancel_view),
    );

    // Navigation hint
    children.push(View::empty());
    children.push(
        View::text("  Tab: next field  Space: toggle  Arrows: cycle select")
            .fg(colors.dim)
            .italic(),
    );

    View::column()
        .border(true)
        .border_color(colors.border)
        .border_title("Elicitation")
        .children(children)
}
