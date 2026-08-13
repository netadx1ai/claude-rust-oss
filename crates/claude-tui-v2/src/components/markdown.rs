//! Markdown rendering — converts markdown text to a Vec<View> tree.
//!
//! Uses pulldown-cmark for parsing and syntect for code block highlighting.

use std::sync::LazyLock;

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd, CodeBlockKind};
use syntect::highlighting::{ThemeSet, Style as SyntectStyle};
use syntect::parsing::SyntaxSet;
use syntect::easy::HighlightLines;

use crate::core::view::{CellColor, Span, SpanStyle, View};
use crate::theme::ThemeColors;

/// Cached syntect resources for syntax highlighting.
static SYNTAX_SET: LazyLock<SyntaxSet> = LazyLock::new(|| SyntaxSet::load_defaults_newlines());
static THEME_SET: LazyLock<ThemeSet> = LazyLock::new(|| ThemeSet::load_defaults());

/// Render a markdown string into a list of `View`s suitable for output.
///
/// `max_width` is an optional width hint (in terminal columns) used for
/// horizontal rules and code block wrapping.
pub fn render_markdown(text: &str, colors: &ThemeColors, max_width: Option<u16>) -> Vec<View> {
    let mut views: Vec<View> = Vec::new();
    let width = max_width.unwrap_or(80) as usize;

    let opts = Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_HEADING_ATTRIBUTES;
    let parser = Parser::new_ext(text, opts);

    let mut in_code_block = false;
    let mut code_buf = String::new();
    let mut code_lang = String::new();
    let mut in_heading = false;
    let mut heading_level: u8 = 0;
    let mut heading_buf = String::new();
    let mut in_blockquote = false;
    let mut blockquote_buf = String::new();
    let mut list_depth: usize = 0;
    let mut ordered_index: Option<u64> = None;
    let mut task_marker: Option<bool> = None; // set by Event::TaskListMarker
    let mut in_bold = false;
    let mut in_italic = false;
    let mut in_strikethrough = false;
    let mut in_link = false;
    let mut link_url = String::new();
    let mut link_text = String::new();
    // Paragraph chunks: (text, bold, italic, strikethrough) preserving inline styles.
    let mut paragraph_chunks: Vec<(String, bool, bool, bool)> = Vec::new();
    let mut in_paragraph = false;
    let mut _in_table = false;
    let mut table_rows: Vec<Vec<String>> = Vec::new();
    let mut current_row: Vec<String> = Vec::new();
    let mut in_table_cell = false;
    let mut cell_buf = String::new();

    for event in parser {
        match event {
            // ── Code blocks ─────────────────────────────────────────
            Event::Start(Tag::CodeBlock(kind)) => {
                flush_paragraph(&mut paragraph_chunks, &mut in_paragraph, &mut views, colors);
                in_code_block = true;
                code_buf.clear();
                code_lang = match kind {
                    CodeBlockKind::Fenced(lang) => lang.to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
            }
            Event::End(TagEnd::CodeBlock) => {
                in_code_block = false;
                let lang_label = if code_lang.is_empty() {
                    String::new()
                } else {
                    code_lang.clone()
                };

                // Build code block with border
                let mut code_children: Vec<View> = Vec::new();
                if !lang_label.is_empty() {
                    code_children.push(
                        View::text(format!(" {} ", lang_label))
                            .fg(colors.code_language)
                            .bold(),
                    );
                }

                // Render code lines with syntect-based syntax highlighting
                let syntax_opt = if !code_lang.is_empty() {
                    SYNTAX_SET.find_syntax_by_token(&code_lang)
                } else {
                    None
                };

                if let Some(syntax) = syntax_opt {
                    let default_theme = if colors.is_dark { "base16-ocean.dark" } else { "InspiredGitHub" };
                    let theme_name = colors.syntax_theme_override.as_deref().unwrap_or(default_theme);
                    let theme = &THEME_SET.themes[theme_name];
                    let mut highlighter = HighlightLines::new(syntax, theme);
                    for line in code_buf.lines() {
                        let line_with_newline = format!("{}\n", line);
                        match highlighter.highlight_line(&line_with_newline, &SYNTAX_SET) {
                            Ok(ranges) => {
                                let mut spans = vec![Span {
                                    text: " ".to_string(),
                                    style: SpanStyle::default(),
                                }];
                                for (style, text) in ranges {
                                    let text = text.trim_end_matches('\n');
                                    if text.is_empty() {
                                        continue;
                                    }
                                    spans.push(Span {
                                        text: text.to_string(),
                                        style: SpanStyle {
                                            fg: Some(syntect_to_cell_color(style)),
                                            ..Default::default()
                                        },
                                    });
                                }
                                spans.push(Span {
                                    text: " ".to_string(),
                                    style: SpanStyle::default(),
                                });
                                code_children.push(View::from_spans_nowrap(spans));
                            }
                            Err(_) => {
                                code_children.push(
                                    View::text(format!(" {} ", line)).fg(colors.code_fg).nowrap(),
                                );
                            }
                        }
                    }
                } else {
                    // Language not recognized — fall back to plain code_fg
                    for line in code_buf.lines() {
                        code_children.push(
                            View::text(format!(" {} ", line)).fg(colors.code_fg).nowrap(),
                        );
                    }
                }

                views.push(
                    View::column()
                        .border(true)
                        .border_color(colors.code_border)
                        .children(code_children),
                );
                views.push(View::empty());
                code_buf.clear();
            }
            Event::Text(t) if in_code_block => {
                code_buf.push_str(&t);
            }

            // ── Headings ────────────────────────────────────────────
            Event::Start(Tag::Heading { level, .. }) => {
                flush_paragraph(&mut paragraph_chunks, &mut in_paragraph, &mut views, colors);
                in_heading = true;
                heading_level = level as u8;
                heading_buf.clear();
            }
            Event::End(TagEnd::Heading(_)) => {
                in_heading = false;
                let prefix = match heading_level {
                    1 => "# ",
                    2 => "## ",
                    3 => "### ",
                    _ => "#### ",
                };
                views.push(View::empty());
                views.push(
                    View::text(format!("{}{}", prefix, heading_buf.trim()))
                        .fg(colors.accent)
                        .bold(),
                );
                views.push(View::empty());
            }
            Event::Text(t) if in_heading => {
                heading_buf.push_str(&t);
            }

            // ── Blockquotes ─────────────────────────────────────────
            Event::Start(Tag::BlockQuote(_)) => {
                flush_paragraph(&mut paragraph_chunks, &mut in_paragraph, &mut views, colors);
                in_blockquote = true;
                blockquote_buf.clear();
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                in_blockquote = false;
                for line in blockquote_buf.lines() {
                    views.push(
                        View::row()
                            .child(View::text("│ ".to_string()).fg(colors.dim))
                            .child(View::text(line.to_string()).fg(colors.dim).italic()),
                    );
                }
                views.push(View::empty());
            }
            Event::Text(t) if in_blockquote => {
                blockquote_buf.push_str(&t);
            }

            // ── Lists ───────────────────────────────────────────────
            Event::Start(Tag::List(start)) => {
                flush_paragraph(&mut paragraph_chunks, &mut in_paragraph, &mut views, colors);
                list_depth += 1;
                ordered_index = start;
            }
            Event::End(TagEnd::List(_)) => {
                list_depth = list_depth.saturating_sub(1);
                if list_depth == 0 {
                    views.push(View::empty());
                }
                ordered_index = None;
            }
            Event::Start(Tag::Item) => {}
            Event::End(TagEnd::Item) => {
                if let Some(ref mut idx) = ordered_index {
                    *idx += 1;
                }
            }

            // ── Tables ──────────────────────────────────────────────
            Event::Start(Tag::Table(_)) => {
                flush_paragraph(&mut paragraph_chunks, &mut in_paragraph, &mut views, colors);
                _in_table = true;
                table_rows.clear();
            }
            Event::End(TagEnd::Table) => {
                _in_table = false;
                render_table(&table_rows, &mut views, colors, width);
                views.push(View::empty());
            }
            Event::Start(Tag::TableHead) | Event::Start(Tag::TableRow) => {
                current_row.clear();
            }
            Event::End(TagEnd::TableHead) | Event::End(TagEnd::TableRow) => {
                table_rows.push(current_row.clone());
            }
            Event::Start(Tag::TableCell) => {
                in_table_cell = true;
                cell_buf.clear();
            }
            Event::End(TagEnd::TableCell) => {
                in_table_cell = false;
                current_row.push(cell_buf.clone());
            }
            Event::Text(t) if in_table_cell => {
                cell_buf.push_str(&t);
            }

            // ── Inline styling ──────────────────────────────────────
            Event::Start(Tag::Strong) => in_bold = true,
            Event::End(TagEnd::Strong) => in_bold = false,
            Event::Start(Tag::Emphasis) => in_italic = true,
            Event::End(TagEnd::Emphasis) => in_italic = false,
            Event::Start(Tag::Strikethrough) => in_strikethrough = true,
            Event::End(TagEnd::Strikethrough) => in_strikethrough = false,
            Event::Start(Tag::Link { dest_url, .. }) => {
                in_link = true;
                link_url = dest_url.to_string();
                link_text.clear();
            }
            Event::End(TagEnd::Link) => {
                // Emit the accumulated link text as a styled View with OSC 8 wrapping.
                // Text was captured in Event::Text while in_link; do not double-push.
                in_link = false;
                link_url.clear();
                link_text.clear();
            }

            // ── Paragraphs ──────────────────────────────────────────
            Event::Start(Tag::Paragraph) => {
                in_paragraph = true;
                paragraph_chunks.clear();
            }
            Event::End(TagEnd::Paragraph) => {
                flush_paragraph(&mut paragraph_chunks, &mut in_paragraph, &mut views, colors);
                views.push(View::empty());
            }

            // ── Horizontal rule ─────────────────────────────────────
            Event::Rule => {
                flush_paragraph(&mut paragraph_chunks, &mut in_paragraph, &mut views, colors);
                views.push(View::text("─".repeat(width)).fg(colors.separator));
                views.push(View::empty());
            }

            // ── Inline code ─────────────────────────────────────────
            Event::Code(code) => {
                let formatted = format!("`{}`", code);
                if in_paragraph || in_heading {
                    if in_heading {
                        heading_buf.push_str(&formatted);
                    } else {
                        paragraph_chunks.push((formatted, in_bold, in_italic, in_strikethrough));
                    }
                } else if list_depth > 0 {
                    let indent = "  ".repeat(list_depth.saturating_sub(1));
                    let bullet = if let Some(checked) = task_marker.take() {
                        format!("{}{} ", indent, if checked { "[x]" } else { "[ ]" })
                    } else if let Some(idx) = ordered_index {
                        format!("{}{}. ", indent, idx)
                    } else {
                        format!("{}• ", indent)
                    };
                    views.push(
                        View::row()
                            .child(View::text(bullet).fg(colors.dim))
                            .child(View::text(formatted).fg(colors.code_text)),
                    );
                } else {
                    views.push(View::text(formatted).fg(colors.code_text));
                }
            }

            // ── Regular text ────────────────────────────────────────
            Event::Text(t) => {
                if in_link {
                    // Accumulate link text; emit as a styled OSC 8 View.
                    link_text.push_str(&t);

                    // Build OSC 8 display text.
                    // Skip OSC 8 for empty URLs or fragment-only anchors.
                    let url = link_url.trim();
                    let is_autolink = link_text == url;
                    let display_text = if url.is_empty() || url == "#" {
                        // Plain underlined text, no hyperlink escape.
                        link_text.clone()
                    } else {
                        // Wrap with OSC 8: ESC ] 8 ; ; url ST text ESC ] 8 ; ; ST
                        // For autolinks show the URL itself; for regular links show the link text.
                        let label = if is_autolink { url } else { link_text.as_str() };
                        format!("\x1b]8;;{}\x1b\\{}\x1b]8;;\x1b\\", url, label)
                    };

                    if in_paragraph {
                        // Flush styled chunks accumulated so far, then push the link.
                        if !paragraph_chunks.is_empty() {
                            flush_paragraph(&mut paragraph_chunks, &mut in_paragraph, &mut views, colors);
                            in_paragraph = true; // Re-enable since we're still in the paragraph
                        }
                        let mut v = View::text(display_text).fg(colors.link).underline();
                        if in_bold {
                            v = v.bold();
                        }
                        if in_italic {
                            v = v.italic();
                        }
                        views.push(v);
                    } else if list_depth > 0 {
                        let indent = "  ".repeat(list_depth.saturating_sub(1));
                        let bullet = if let Some(checked) = task_marker.take() {
                            format!("{}{} ", indent, if checked { "[x]" } else { "[ ]" })
                        } else if let Some(idx) = ordered_index {
                            format!("{}{}. ", indent, idx)
                        } else {
                            format!("{}• ", indent)
                        };
                        let mut item = View::text(display_text).fg(colors.link).underline();
                        if in_bold {
                            item = item.bold();
                        }
                        if in_italic {
                            item = item.italic();
                        }
                        views.push(
                            View::row()
                                .child(View::text(bullet).fg(colors.dim))
                                .child(item),
                        );
                    } else {
                        let mut v = View::text(display_text).fg(colors.link).underline();
                        if in_bold {
                            v = v.bold();
                        }
                        if in_italic {
                            v = v.italic();
                        }
                        views.push(v);
                    }
                } else {
                    let display_text = t.to_string();

                    if in_paragraph {
                        paragraph_chunks.push((display_text, in_bold, in_italic, in_strikethrough));
                    } else if list_depth > 0 {
                        let indent = "  ".repeat(list_depth.saturating_sub(1));
                        let bullet = if let Some(checked) = task_marker.take() {
                            format!("{}{} ", indent, if checked { "[x]" } else { "[ ]" })
                        } else if let Some(idx) = ordered_index {
                            format!("{}{}. ", indent, idx)
                        } else {
                            format!("{}• ", indent)
                        };
                        let mut item = View::text(display_text).fg(colors.fg);
                        if in_bold {
                            item = item.bold();
                        }
                        if in_italic {
                            item = item.italic();
                        }
                        if in_strikethrough {
                            item = item.strikethrough();
                        }
                        views.push(
                            View::row()
                                .child(View::text(bullet).fg(colors.dim))
                                .child(item),
                        );
                    } else {
                        let mut v = View::text(display_text).fg(colors.fg);
                        if in_bold {
                            v = v.bold();
                        }
                        if in_italic {
                            v = v.italic();
                        }
                        if in_strikethrough {
                            v = v.strikethrough();
                        }
                        views.push(v);
                    }
                }
            }

            Event::SoftBreak | Event::HardBreak => {
                if in_paragraph {
                    paragraph_chunks.push(("\n".to_string(), false, false, false));
                }
            }

            Event::TaskListMarker(checked) => {
                task_marker = Some(checked);
            }

            // ── HTML blocks — render as dim text ──────────────────────
            Event::Html(html) | Event::InlineHtml(html) => {
                flush_paragraph(&mut paragraph_chunks, &mut in_paragraph, &mut views, colors);
                let text = html.trim().to_string();
                if !text.is_empty() {
                    views.push(View::text(text).fg(colors.dim));
                }
            }

            // ── Inline images — render as placeholder ─────────────────
            Event::Start(Tag::Image { dest_url, .. }) => {
                in_link = true;
                link_url = dest_url.to_string();
                link_text.clear();
            }
            Event::End(TagEnd::Image) => {
                let alt = if link_text.is_empty() { &link_url } else { &link_text };
                views.push(View::text(format!("[image: {}]", alt)).fg(colors.dim).italic());
                in_link = false;
                link_url.clear();
                link_text.clear();
            }

            _ => {}
        }
    }

    // Flush any remaining paragraph
    flush_paragraph(&mut paragraph_chunks, &mut in_paragraph, &mut views, colors);

    views
}

/// Convert a syntect foreground color to our `CellColor`.
fn syntect_to_cell_color(style: SyntectStyle) -> CellColor {
    let c = style.foreground;
    CellColor::Rgb(c.r, c.g, c.b)
}

/// Flush accumulated paragraph chunks into styled Views, preserving inline formatting.
fn flush_paragraph(chunks: &mut Vec<(String, bool, bool, bool)>, active: &mut bool, views: &mut Vec<View>, colors: &ThemeColors) {
    if *active && !chunks.is_empty() {
        // Concatenate all chunks into a single styled string, then split by newlines.
        // Build lines where each line is a sequence of styled segments.
        let mut lines: Vec<Vec<(String, bool, bool, bool)>> = vec![Vec::new()];
        for (text, bold, italic, strike) in chunks.drain(..) {
            // Split by newlines within a single chunk
            for (i, part) in text.split('\n').enumerate() {
                if i > 0 {
                    lines.push(Vec::new());
                }
                if !part.is_empty() {
                    lines.last_mut().unwrap().push((part.to_string(), bold, italic, strike));
                }
            }
        }
        for line_chunks in lines {
            if line_chunks.is_empty() {
                continue;
            }
            // If entire line has uniform style, emit a single View
            if line_chunks.len() == 1 {
                let (text, bold, italic, strike) = &line_chunks[0];
                let mut v = View::text(text.clone()).fg(colors.fg);
                if *bold { v = v.bold(); }
                if *italic { v = v.italic(); }
                if *strike { v = v.strikethrough(); }
                views.push(v);
            } else {
                // Multiple style segments on one line — use a row of styled views
                let mut row = View::row();
                for (text, bold, italic, strike) in &line_chunks {
                    let mut v = View::text(text.clone()).fg(colors.fg);
                    if *bold { v = v.bold(); }
                    if *italic { v = v.italic(); }
                    if *strike { v = v.strikethrough(); }
                    row = row.child(v);
                }
                views.push(row);
            }
        }
    }
    *active = false;
}

fn render_table(rows: &[Vec<String>], views: &mut Vec<View>, colors: &ThemeColors, available_width: usize) {
    if rows.is_empty() {
        return;
    }

    // Calculate column widths, capped to fit available terminal width.
    let col_count = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    let mut widths = vec![0usize; col_count];
    for row in rows {
        for (i, cell) in row.iter().enumerate() {
            if i < col_count {
                widths[i] = widths[i].max(cell.len());
            }
        }
    }
    // Cap: each column has 2 padding chars + 1 separator between columns.
    // Total = sum(w+2) + (col_count-1) separators.
    if col_count > 0 {
        let total: usize = widths.iter().map(|w| w + 2).sum::<usize>() + col_count.saturating_sub(1);
        if total > available_width && col_count > 0 {
            let max_per_col = available_width.saturating_sub(col_count.saturating_sub(1)) / col_count;
            let max_content = max_per_col.saturating_sub(2).max(3); // at least 3 chars content
            for w in &mut widths {
                if *w > max_content {
                    *w = max_content;
                }
            }
        }
    }

    for (row_idx, row) in rows.iter().enumerate() {
        let mut cells: Vec<View> = Vec::new();
        for (i, cell) in row.iter().enumerate() {
            let w = widths.get(i).copied().unwrap_or(0);
            // Truncate cell content if wider than column width
            let display = if cell.len() > w { &cell[..w] } else { cell.as_str() };
            let padded = format!(" {:width$} ", display, width = w);
            let mut v = View::text(padded);
            if row_idx == 0 {
                v = v.fg(colors.accent).bold();
            } else {
                v = v.fg(colors.fg);
            }
            cells.push(v);
            if i + 1 < row.len() {
                cells.push(View::text("│".to_string()).fg(colors.dim));
            }
        }
        views.push(View::row().children(cells));

        // Separator after header
        if row_idx == 0 {
            let sep: String = widths
                .iter()
                .map(|w| "─".repeat(w + 2))
                .collect::<Vec<_>>()
                .join("┼");
            views.push(View::text(sep).fg(colors.dim));
        }
    }
}
