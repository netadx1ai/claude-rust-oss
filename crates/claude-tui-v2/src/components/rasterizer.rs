use crate::core::buffer::{CellBuffer, CellStyle};
use crate::core::layout::LayoutNode;
use crate::core::view::{BorderStyle, CellColor, Span, View, ViewContent};
use unicode_width::UnicodeWidthChar;

pub fn rasterize(root_view: &View, root_layout: &LayoutNode, width: u16, height: u16) -> CellBuffer {
    let mut buf = CellBuffer::new(width as usize, height as usize);
    render_node(root_view, root_layout, &mut buf);
    buf
}

fn render_node(view: &View, layout: &LayoutNode, buf: &mut CellBuffer) {
    let x = layout.x as usize;
    let y = layout.y as usize;
    let w = layout.width as usize;
    let h = layout.height as usize;
    
    if view.flex.border.show {
        draw_border(buf, x, y, w, h, &view.flex.border);
    }
    
    let content_x = x + if view.flex.border.show { 1 } else { 0 } + view.flex.padding.left as usize;
    let content_y = y + if view.flex.border.show { 1 } else { 0 } + view.flex.padding.top as usize;
    let content_w = w.saturating_sub(if view.flex.border.show { 2 } else { 0 })
        .saturating_sub(view.flex.padding.left as usize + view.flex.padding.right as usize);
    let content_h = h.saturating_sub(if view.flex.border.show { 2 } else { 0 })
        .saturating_sub(view.flex.padding.top as usize + view.flex.padding.bottom as usize);
    
    match &view.content {
        ViewContent::Text(spans) => render_text_wrapped(buf, spans, content_x, content_y, content_w, content_h),
        ViewContent::TextNoWrap(spans) => render_text_nowrap(buf, spans, content_x, content_y, content_w),
        _ => {}
    }
    
    for (i, child_view) in view.children.iter().enumerate() {
        if let Some(child_layout) = layout.children.get(i) {
            render_node(child_view, child_layout, buf);
        }
    }
}

fn render_text_wrapped(buf: &mut CellBuffer, spans: &[Span], x: usize, y: usize, w: usize, h: usize) {
    if w == 0 || h == 0 { return; }
    let mut cy = y;
    let mut cx = x;
    
    for span in spans {
        let style = span_style_to_cell_style(&span.style);
        for ch in span.text.chars() {
            if ch == '\n' {
                cy += 1;
                cx = x;
                if cy >= y + h { return; }
                continue;
            }
            let char_width = ch.width().unwrap_or(1);
            if cx + char_width > x + w {
                cy += 1;
                cx = x;
            }
            if cy >= y + h { return; }
            buf.set(cx, cy, ch, style.clone());
            cx += char_width;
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
    buf.set(x, y, '┌', style.clone());
    buf.set(x + w - 1, y, '┐', style.clone());
    buf.set(x, y + h - 1, '└', style.clone());
    buf.set(x + w - 1, y + h - 1, '┘', style.clone());
    for i in 1..w-1 { 
        buf.set(x + i, y, '─', style.clone()); 
        buf.set(x + i, y + h - 1, '─', style.clone()); 
    }
    for i in 1..h-1 { 
        buf.set(x, y + i, '│', style.clone()); 
        buf.set(x + w - 1, y + i, '│', style.clone()); 
    }
    if let Some(title) = &border.title {
        for (i, ch) in title.chars().enumerate() {
            if x + 1 + i + 1 >= x + w { break; }
            buf.set(x + 1 + i, y, ch, style.clone());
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
