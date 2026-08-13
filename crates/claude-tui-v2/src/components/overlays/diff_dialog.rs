use similar::{ChangeTag, TextDiff};

use crate::core::view::View;
use crate::theme::ThemeColors;

/// A pre-computed line for the diff display.
struct DiffLine {
    /// The change tag: Equal, Insert, or Delete.
    tag: ChangeTag,
    /// Optional left (old) line number.
    old_lineno: Option<usize>,
    /// Optional right (new) line number.
    new_lineno: Option<usize>,
    /// The text content of the line (without prefix).
    text: String,
}

pub struct DiffDialogState {
    pub file_path: String,
    pub old_content: String,
    pub new_content: String,
    pub scroll: usize,
    /// Cached diff lines, recomputed when content changes.
    lines: Vec<DiffLine>,
    pub additions: usize,
    pub deletions: usize,
}

impl Default for DiffDialogState {
    fn default() -> Self {
        Self {
            file_path: String::new(),
            old_content: String::new(),
            new_content: String::new(),
            scroll: 0,
            lines: Vec::new(),
            additions: 0,
            deletions: 0,
        }
    }
}

impl DiffDialogState {
    /// Recompute the cached diff lines from old/new content.
    /// Call this after setting file_path / old_content / new_content.
    pub fn recompute(&mut self) {
        self.lines.clear();
        self.additions = 0;
        self.deletions = 0;

        let diff = TextDiff::from_lines(&self.old_content, &self.new_content);

        for change in diff.iter_all_changes() {
            let old_lineno = change.old_index().map(|i| i + 1);
            let new_lineno = change.new_index().map(|i| i + 1);
            let tag = change.tag();

            match tag {
                ChangeTag::Insert => self.additions += 1,
                ChangeTag::Delete => self.deletions += 1,
                ChangeTag::Equal => {}
            }

            // Strip trailing newline for display.
            let raw = change.value();
            let text = raw.trim_end_matches('\n').to_string();

            self.lines.push(DiffLine {
                tag,
                old_lineno,
                new_lineno,
                text,
            });
        }
    }

    /// Load a pre-formatted unified diff (e.g. from `git diff`).
    /// Parses the raw text into colored diff lines with line numbers.
    pub fn load_unified_diff(&mut self, title: &str, raw: &str) {
        self.file_path = title.to_string();
        self.old_content.clear();
        self.new_content.clear();
        self.scroll = 0;
        self.lines.clear();
        self.additions = 0;
        self.deletions = 0;

        let mut old_lineno: usize = 0;
        let mut new_lineno: usize = 0;

        for line in raw.lines() {
            if line.starts_with("@@") {
                // Parse hunk header: @@ -old_start,count +new_start,count @@
                if let Some(rest) = line.strip_prefix("@@ -") {
                    let parts: Vec<&str> = rest.splitn(2, '+').collect();
                    if parts.len() == 2 {
                        old_lineno = parts[0]
                            .split(',')
                            .next()
                            .and_then(|s| s.trim().parse::<usize>().ok())
                            .unwrap_or(1);
                        new_lineno = parts[1]
                            .split(|c: char| c == ',' || c == ' ')
                            .next()
                            .and_then(|s| s.trim().parse::<usize>().ok())
                            .unwrap_or(1);
                    }
                }
                self.lines.push(DiffLine {
                    tag: ChangeTag::Equal,
                    old_lineno: None,
                    new_lineno: None,
                    text: line.to_string(),
                });
            } else if line.starts_with("diff ")
                || line.starts_with("index ")
                || line.starts_with("--- ")
                || line.starts_with("+++ ")
            {
                self.lines.push(DiffLine {
                    tag: ChangeTag::Equal,
                    old_lineno: None,
                    new_lineno: None,
                    text: line.to_string(),
                });
            } else if let Some(content) = line.strip_prefix('+') {
                self.additions += 1;
                self.lines.push(DiffLine {
                    tag: ChangeTag::Insert,
                    old_lineno: None,
                    new_lineno: Some(new_lineno),
                    text: content.to_string(),
                });
                new_lineno += 1;
            } else if let Some(content) = line.strip_prefix('-') {
                self.deletions += 1;
                self.lines.push(DiffLine {
                    tag: ChangeTag::Delete,
                    old_lineno: Some(old_lineno),
                    new_lineno: None,
                    text: content.to_string(),
                });
                old_lineno += 1;
            } else {
                let content = line.strip_prefix(' ').unwrap_or(line);
                self.lines.push(DiffLine {
                    tag: ChangeTag::Equal,
                    old_lineno: Some(old_lineno),
                    new_lineno: Some(new_lineno),
                    text: content.to_string(),
                });
                old_lineno += 1;
                new_lineno += 1;
            }
        }
    }

    pub fn scroll_up(&mut self) {
        self.scroll = self.scroll.saturating_sub(1);
    }

    pub fn scroll_down(&mut self) {
        if !self.lines.is_empty() {
            self.scroll = self
                .scroll
                .saturating_add(1)
                .min(self.lines.len().saturating_sub(1));
        }
    }

    pub fn page_up(&mut self, page_size: usize) {
        self.scroll = self.scroll.saturating_sub(page_size);
    }

    pub fn page_down(&mut self, page_size: usize) {
        if !self.lines.is_empty() {
            self.scroll = self
                .scroll
                .saturating_add(page_size)
                .min(self.lines.len().saturating_sub(1));
        }
    }
}

pub fn render_diff_dialog(state: &DiffDialogState, colors: &ThemeColors, height: u16) -> View {
    let title = format!(" Diff: {} ", state.file_path);

    // File header line with stats
    let header_line = View::row()
        .child(
            View::text(format!("  {}", state.file_path))
                .fg(colors.diff_header)
                .bold(),
        )
        .child(View::text("  ".to_string()).fg(colors.dim))
        .child(View::text(format!("+{}", state.additions)).fg(colors.diff_added_word))
        .child(View::text(format!(" -{}", state.deletions)).fg(colors.diff_removed_word));

    // Reserve lines for: border top/bottom + header + separator + spacer + help
    let visible = (height as usize).saturating_sub(6);

    // Compute gutter width from max line number.
    let max_lineno = state
        .lines
        .iter()
        .filter_map(|l| l.old_lineno.into_iter().chain(l.new_lineno).max())
        .max()
        .unwrap_or(1);
    let gutter_width = format!("{}", max_lineno).len();

    let mut diff_views: Vec<View> = Vec::new();
    let end = state.scroll.saturating_add(visible).min(state.lines.len());

    for line in state.lines.get(state.scroll..end).unwrap_or(&[]) {
        let (prefix, fg_color) = match line.tag {
            ChangeTag::Insert => ("+", colors.diff_added_word),
            ChangeTag::Delete => ("-", colors.diff_removed_word),
            ChangeTag::Equal => (" ", colors.diff_context),
        };

        let old_no = line
            .old_lineno
            .map(|n| format!("{:>w$}", n, w = gutter_width))
            .unwrap_or_else(|| " ".repeat(gutter_width));
        let new_no = line
            .new_lineno
            .map(|n| format!("{:>w$}", n, w = gutter_width))
            .unwrap_or_else(|| " ".repeat(gutter_width));

        let display = format!("{} {} {} {}", old_no, new_no, prefix, line.text);
        diff_views.push(View::text(display).fg(fg_color));
    }

    // Scroll indicator
    let total = state.lines.len();
    let scroll_info = if total > visible {
        format!(" [{}-{} of {}] ", state.scroll + 1, end, total)
    } else {
        String::new()
    };

    // Help bar
    let help = View::row()
        .child(View::text("[y]".to_string()).fg(colors.accent).bold())
        .child(View::text(" Accept  ".to_string()).fg(colors.dim))
        .child(View::text("[n]".to_string()).fg(colors.accent).bold())
        .child(View::text(" Reject  ".to_string()).fg(colors.dim))
        .child(View::text("[q]".to_string()).fg(colors.accent).bold())
        .child(View::text(" Cancel  ".to_string()).fg(colors.dim))
        .child(
            View::text("[Up/Down]".to_string())
                .fg(colors.accent)
                .bold(),
        )
        .child(View::text(" Scroll".to_string()).fg(colors.dim))
        .child(View::text(scroll_info).fg(colors.dim));

    let sep = View::text(String::from("────────────────────────────────────────")).fg(colors.dim);

    let mut root = View::column()
        .border(true)
        .border_color(colors.accent)
        .border_title(title)
        .padding(1)
        .child(header_line)
        .child(sep);

    for v in diff_views {
        root = root.child(v);
    }

    root = root.child(View::text(String::new()));
    root = root.child(help);

    root
}
