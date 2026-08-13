use crate::core::buffer::{CellBuffer, CellStyle};
use crate::core::layout::LayoutNode;
use crate::core::view::{BorderStyle, CellColor, Span, View, ViewContent};
use unicode_width::UnicodeWidthChar;

pub fn rasterize(root_view: &View, root_layout: &LayoutNode, width: u16, height: u16) -> CellBuffer {
    let mut buf = CellBuffer::new(width as usize, height as usize);
    render_node(root_view, root_layout, &mut buf, height as usize);
    buf
}

/// clip_bottom: absolute y coordinate beyond which nothing should render.
fn render_node(view: &View, layout: &LayoutNode, buf: &mut CellBuffer, clip_bottom: usize) {
    let x = layout.x as usize;
    let y = layout.y as usize;
    let w = layout.width as usize;
    let h = layout.height as usize;

    // Skip zero-sized nodes
    if w == 0 || h == 0 {
        return;
    }

    // Fill container background color (entire area) before anything else
    if let Some(bg) = view.flex.bg_color {
        let bg_style = CellStyle { bg: Some(bg), ..Default::default() };
        for row in y..y + h {
            for col in x..x + w {
                buf.set(col, row, ' ', bg_style.clone());
            }
        }
    }

    // Draw border if enabled
    if view.flex.border.show {
        draw_border(buf, x, y, w, h, &view.flex.border);
    }

    // Content area is inside border and padding (for this node's own text content).
    // Taffy already accounts for padding+border when positioning children, so we
    // only offset for text content rendering here.
    let border_offset = if view.flex.border.show { 1 } else { 0 };
    let content_x = x + border_offset + view.flex.padding.left as usize;
    let content_y = y + border_offset + view.flex.padding.top as usize;
    let content_w = w.saturating_sub(border_offset * 2)
        .saturating_sub(view.flex.padding.left as usize + view.flex.padding.right as usize);
    let content_h = h.saturating_sub(border_offset * 2)
        .saturating_sub(view.flex.padding.top as usize + view.flex.padding.bottom as usize)
        .min(clip_bottom.saturating_sub(content_y));

    // Render this node's own text content (if any)
    match &view.content {
        ViewContent::Text(spans) if !spans.is_empty() => {
            render_text_wrapped(buf, spans, content_x, content_y, content_w, content_h);
        }
        ViewContent::TextNoWrap(spans) if !spans.is_empty() => {
            render_text_nowrap(buf, spans, content_x, content_y, content_w);
        }
        _ => {}
    }

    // Render children at their taffy-computed positions (already includes parent padding).
    // When parent has overflow hidden, propagate tighter clip_bottom to all descendants.
    let clip = matches!(view.flex.overflow_y, crate::core::view::Overflow::Hidden | crate::core::view::Overflow::Scroll);
    let child_clip = if clip { clip_bottom.min(y + h) } else { clip_bottom };
    for (i, child_view) in view.children.iter().enumerate() {
        if let Some(child_layout) = layout.children.get(i) {
            // Skip children entirely below the clip boundary
            if child_layout.y as usize >= child_clip {
                continue;
            }
            render_node(child_view, child_layout, buf, child_clip);
        }
    }
}

fn render_text_wrapped(buf: &mut CellBuffer, spans: &[Span], x: usize, y: usize, w: usize, h: usize) {
    if w == 0 || h == 0 { return; }
    let mut cy = y;
    let mut cx = x;

    // Collect all (char, style) pairs from spans, then wrap word-aware.
    // A "word" is a run of non-space, non-newline characters.
    let mut items: Vec<(char, CellStyle)> = Vec::new();
    for span in spans {
        let style = span_style_to_cell_style(&span.style);
        for ch in span.text.chars() {
            items.push((ch, style.clone()));
        }
    }

    let mut i = 0;
    while i < items.len() {
        let (ch, _) = items[i];

        // Hard newline
        if ch == '\n' {
            cy += 1;
            cx = x;
            i += 1;
            if cy >= y + h { return; }
            continue;
        }

        // Space: render directly, no special wrapping
        if ch == ' ' {
            if cx + 1 > x + w {
                cy += 1;
                cx = x;
            }
            if cy >= y + h { return; }
            buf.set(cx, cy, ' ', items[i].1.clone());
            cx += 1;
            i += 1;
            continue;
        }

        // Measure the upcoming word (non-space, non-newline run)
        let word_start = i;
        let mut word_width = 0usize;
        let mut j = i;
        while j < items.len() {
            let (wc, _) = items[j];
            if wc == ' ' || wc == '\n' { break; }
            word_width += wc.width().unwrap_or(1);
            j += 1;
        }

        // If word doesn't fit on current line but would fit on a fresh line, wrap
        if cx > x && cx - x + word_width > w && word_width <= w {
            cy += 1;
            cx = x;
            if cy >= y + h { return; }
        }

        // Render word characters (char-level break for words wider than w)
        while i < j {
            let (wc, ref ws) = items[i];
            let cw = wc.width().unwrap_or(1);
            if cx + cw > x + w {
                cy += 1;
                cx = x;
            }
            if cy >= y + h { return; }
            buf.set(cx, cy, wc, ws.clone());
            cx += cw;
            i += 1;
        }
    }
}

fn render_text_nowrap(buf: &mut CellBuffer, spans: &[Span], x: usize, y: usize, w: usize) {
    if w == 0 { return; }
    let mut cx = x;
    for span in spans {
        let style = span_style_to_cell_style(&span.style);
        for ch in span.text.chars() {
            if ch == '\n' { return; }
            let char_width = ch.width().unwrap_or(1);
            if cx + char_width > x + w { return; }
            buf.set(cx, y, ch, style.clone());
            cx += char_width;
        }
    }
}

fn draw_border(buf: &mut CellBuffer, x: usize, y: usize, w: usize, h: usize, border: &BorderStyle) {
    if w < 2 || h < 2 { return; }
    let style = CellStyle { fg: border.color, ..Default::default() };
    // Rounded corners to match JS Claude Code (╭ ╮ ╰ ╯)
    buf.set(x, y, '\u{256D}', style.clone());
    buf.set(x + w - 1, y, '\u{256E}', style.clone());
    buf.set(x, y + h - 1, '\u{2570}', style.clone());
    buf.set(x + w - 1, y + h - 1, '\u{256F}', style.clone());
    for i in 1..w - 1 {
        buf.set(x + i, y, '\u{2500}', style.clone());
        buf.set(x + i, y + h - 1, '\u{2500}', style.clone());
    }
    for i in 1..h - 1 {
        buf.set(x, y + i, '\u{2502}', style.clone());
        buf.set(x + w - 1, y + i, '\u{2502}', style.clone());
    }
    // Title rendered as: ╭─ Title ─────────╮
    if let Some(title) = &border.title {
        let title_style = CellStyle { fg: border.color, bold: true, ..Default::default() };
        let mut cx = x + 1;
        buf.set(cx, y, '\u{2500}', style.clone());
        cx += 1;
        buf.set(cx, y, ' ', style.clone());
        cx += 1;
        for ch in title.chars() {
            if cx + 2 >= x + w - 1 { break; }
            buf.set(cx, y, ch, title_style.clone());
            cx += 1;
        }
        buf.set(cx, y, ' ', style.clone());
        cx += 1;
        while cx < x + w - 1 {
            buf.set(cx, y, '\u{2500}', style.clone());
            cx += 1;
        }
    }
}

pub fn span_style_to_cell_style(s: &crate::core::view::SpanStyle) -> CellStyle {
    CellStyle {
        fg: s.fg,
        bg: s.bg,
        bold: s.bold,
        dim: s.dim,
        italic: s.italic,
        underline: s.underline,
        strikethrough: s.strikethrough,
    }
}
