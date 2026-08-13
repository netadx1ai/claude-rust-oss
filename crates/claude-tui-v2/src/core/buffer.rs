use crate::core::view::CellColor;
use crossterm::style::{Attribute, Color as CtColor, ResetColor, SetAttribute, SetBackgroundColor, SetForegroundColor};
use crossterm::{cursor::{MoveTo, MoveToColumn, MoveUp}, queue};
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};

/// Global flag to disable all ANSI color output.
pub static DISABLE_COLORS: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    pub ch: char,
    pub style: CellStyle,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CellStyle {
    pub fg: Option<CellColor>,
    pub bg: Option<CellColor>,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
}

impl Default for Cell {
    fn default() -> Self { Self { ch: ' ', style: CellStyle::default() } }
}

pub struct CellBuffer {
    pub width: usize,
    pub height: usize,
    cells: Vec<Cell>,
}

impl CellBuffer {
    pub fn new(width: usize, height: usize) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        Self { width: w, height: h, cells: vec![Cell::default(); w * h] }
    }
    
    pub fn set(&mut self, x: usize, y: usize, ch: char, style: CellStyle) {
        if x < self.width && y < self.height {
            self.cells[y * self.width + x] = Cell { ch, style };
        }
    }
    
    pub fn get(&self, x: usize, y: usize) -> &Cell {
        &self.cells[y * self.width + x]
    }
    
    pub fn clear(&mut self) {
        self.cells.iter_mut().for_each(|c| *c = Cell::default());
    }
    
    pub fn diff_draw<W: Write>(&self, prev: &CellBuffer, out: &mut W) -> std::io::Result<()> {
        let min_h = self.height.min(prev.height);
        let min_w = self.width.min(prev.width);
        let mut last_style: Option<CellStyle> = None;
        
        for y in 0..min_h {
            for x in 0..min_w {
                let new_cell = self.get(x, y);
                let old_cell = prev.get(x, y);
                if new_cell == old_cell { continue; }
                
                queue!(out, MoveTo(x as u16, y as u16))?;
                
                if last_style.as_ref() != Some(&new_cell.style) {
                    write_style(out, &new_cell.style)?;
                    last_style = Some(new_cell.style.clone());
                }
                
                write!(out, "{}", new_cell.ch)?;
            }
        }
        
        queue!(out, ResetColor)?;
        out.flush()
    }
    
    pub fn full_draw<W: Write>(&self, out: &mut W) -> std::io::Result<()> {
        queue!(out, crossterm::terminal::Clear(crossterm::terminal::ClearType::All))?;
        let mut last_style: Option<CellStyle> = None;

        for y in 0..self.height {
            queue!(out, MoveTo(0, y as u16))?;
            for x in 0..self.width {
                let cell = self.get(x, y);
                if last_style.as_ref() != Some(&cell.style) {
                    write_style(out, &cell.style)?;
                    last_style = Some(cell.style.clone());
                }
                write!(out, "{}", cell.ch)?;
            }
        }

        queue!(out, ResetColor)?;
        out.flush()
    }

    /// Inline diff draw: only update changed cells (no flicker).
    /// Moves cursor to the TUI block start, diffs against prev, writes only changes.
    /// First frame (prev is None) does a full write.
    pub fn inline_draw<W: Write>(&self, prev_height: usize, out: &mut W) -> std::io::Result<()> {
        // Save cursor row for the block origin. We'll use relative moves.
        if prev_height > 0 {
            queue!(out, crossterm::cursor::MoveUp(prev_height as u16))?;
        }
        queue!(out, crossterm::cursor::MoveToColumn(0))?;

        // Full write — used for first frame or when no prev buffer available.
        let mut last_style: Option<CellStyle> = None;
        for y in 0..self.height {
            for x in 0..self.width {
                let cell = self.get(x, y);
                if last_style.as_ref() != Some(&cell.style) {
                    write_style(out, &cell.style)?;
                    last_style = Some(cell.style.clone());
                }
                write!(out, "{}", cell.ch)?;
            }
            if y + 1 < self.height {
                write!(out, "\r\n")?;
            }
        }

        if prev_height > self.height {
            for _ in 0..(prev_height - self.height) {
                write!(out, "\r\n")?;
                queue!(out, crossterm::terminal::Clear(crossterm::terminal::ClearType::CurrentLine))?;
            }
        }

        queue!(out, ResetColor)?;
        Ok(())
    }

    /// Diff-based inline draw: move to block start, write only changed cells.
    /// Much less terminal output than full inline_draw — eliminates flicker.
    pub fn inline_diff_draw<W: Write>(&self, prev: &CellBuffer, prev_height: usize, out: &mut W) -> std::io::Result<()> {
        // Query block origin: move up to start of previous block.
        // We'll use SavePosition/RestorePosition relative to this origin.
        // Instead, we track a "current_row" and use MoveUp/MoveDown + MoveToColumn.
        if prev_height > 0 {
            queue!(out, crossterm::cursor::MoveUp(prev_height as u16))?;
        }
        queue!(out, crossterm::cursor::MoveToColumn(0))?;

        let min_h = self.height.min(prev.height);
        let min_w = self.width.min(prev.width);
        let mut cursor_row: usize = 0;
        let mut cursor_col: usize = 0;
        let mut last_style: Option<CellStyle> = None;

        for y in 0..min_h {
            for x in 0..min_w {
                let new_cell = self.get(x, y);
                let old_cell = prev.get(x, y);
                if new_cell == old_cell { continue; }

                // Position cursor at (x, y) relative to block start.
                if y != cursor_row || x != cursor_col {
                    if y > cursor_row {
                        queue!(out, crossterm::cursor::MoveDown((y - cursor_row) as u16))?;
                    } else if y < cursor_row {
                        queue!(out, crossterm::cursor::MoveUp((cursor_row - y) as u16))?;
                    }
                    queue!(out, crossterm::cursor::MoveToColumn(x as u16))?;
                }

                if last_style.as_ref() != Some(&new_cell.style) {
                    write_style(out, &new_cell.style)?;
                    last_style = Some(new_cell.style.clone());
                }
                write!(out, "{}", new_cell.ch)?;
                cursor_row = y;
                cursor_col = x + 1;
            }
        }

        // If new buffer has extra rows beyond prev, write them fully.
        if self.height > prev.height {
            let target = prev.height;
            if target > cursor_row {
                queue!(out, crossterm::cursor::MoveDown((target - cursor_row) as u16))?;
            }
            queue!(out, crossterm::cursor::MoveToColumn(0))?;
            for y in prev.height..self.height {
                if y > prev.height {
                    write!(out, "\r\n")?;
                }
                for x in 0..self.width {
                    let cell = self.get(x, y);
                    if last_style.as_ref() != Some(&cell.style) {
                        write_style(out, &cell.style)?;
                        last_style = Some(cell.style.clone());
                    }
                    write!(out, "{}", cell.ch)?;
                }
                cursor_row = y;
            }
        }

        // Clear leftover lines if prev was taller.
        if prev_height > self.height {
            let target = self.height;
            if target > cursor_row {
                queue!(out, crossterm::cursor::MoveDown((target - cursor_row) as u16))?;
            }
            for _ in 0..(prev_height - self.height) {
                write!(out, "\r\n")?;
                queue!(out, crossterm::terminal::Clear(crossterm::terminal::ClearType::CurrentLine))?;
            }
        }

        // Move cursor to end of block so next inline_draw knows prev_height.
        let block_end = self.height.max(prev_height);
        if cursor_row < block_end.saturating_sub(1) {
            queue!(out, crossterm::cursor::MoveDown((block_end - 1 - cursor_row) as u16))?;
        }
        queue!(out, crossterm::cursor::MoveToColumn(0))?;

        queue!(out, ResetColor)?;
        Ok(())
    }
}

pub fn write_style<W: Write>(out: &mut W, style: &CellStyle) -> std::io::Result<()> {
    queue!(out, ResetColor)?;
    if DISABLE_COLORS.load(Ordering::Relaxed) {
        // Text attributes still apply (bold, italic, underline) but no colors.
        if style.bold { queue!(out, SetAttribute(Attribute::Bold))?; }
        if style.dim { queue!(out, SetAttribute(Attribute::Dim))?; }
        if style.italic { queue!(out, SetAttribute(Attribute::Italic))?; }
        if style.underline { queue!(out, SetAttribute(Attribute::Underlined))?; }
        if style.strikethrough { queue!(out, SetAttribute(Attribute::CrossedOut))?; }
        return Ok(());
    }
    if let Some(fg) = style.fg { queue!(out, SetForegroundColor(cell_color_to_ct(fg)))?; }
    if let Some(bg) = style.bg { queue!(out, SetBackgroundColor(cell_color_to_ct(bg)))?; }
    if style.bold { queue!(out, SetAttribute(Attribute::Bold))?; }
    if style.dim { queue!(out, SetAttribute(Attribute::Dim))?; }
    if style.italic { queue!(out, SetAttribute(Attribute::Italic))?; }
    if style.underline { queue!(out, SetAttribute(Attribute::Underlined))?; }
    if style.strikethrough { queue!(out, SetAttribute(Attribute::CrossedOut))?; }
    Ok(())
}

pub fn cell_color_to_ct(c: CellColor) -> CtColor {
    match c {
        CellColor::Reset => CtColor::Reset,
        CellColor::Black => CtColor::Black,
        CellColor::Red => CtColor::DarkRed,
        CellColor::Green => CtColor::DarkGreen,
        CellColor::Yellow => CtColor::DarkYellow,
        CellColor::Blue => CtColor::DarkBlue,
        CellColor::Magenta => CtColor::DarkMagenta,
        CellColor::Cyan => CtColor::DarkCyan,
        CellColor::White => CtColor::Grey,
        CellColor::BrightBlack => CtColor::DarkGrey,
        CellColor::BrightRed => CtColor::Red,
        CellColor::BrightGreen => CtColor::Green,
        CellColor::BrightYellow => CtColor::Yellow,
        CellColor::BrightBlue => CtColor::Blue,
        CellColor::BrightMagenta => CtColor::Magenta,
        CellColor::BrightCyan => CtColor::Cyan,
        CellColor::BrightWhite => CtColor::White,
        CellColor::Rgb(r, g, b) => CtColor::Rgb { r, g, b },
        CellColor::AnsiValue(n) => CtColor::AnsiValue(n),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_buffer_dimensions_and_default_cells() {
        let buf = CellBuffer::new(10, 5);
        assert_eq!(buf.width, 10);
        assert_eq!(buf.height, 5);
        let cell = buf.get(0, 0);
        assert_eq!(cell.ch, ' ');
        assert_eq!(cell.style, CellStyle::default());
    }

    #[test]
    fn new_buffer_minimum_size() {
        let buf = CellBuffer::new(0, 0);
        assert_eq!(buf.width, 1);
        assert_eq!(buf.height, 1);
    }

    #[test]
    fn set_and_get_cell() {
        let mut buf = CellBuffer::new(5, 5);
        let style = CellStyle { fg: Some(CellColor::Red), bold: true, ..Default::default() };
        buf.set(2, 3, 'X', style.clone());
        let cell = buf.get(2, 3);
        assert_eq!(cell.ch, 'X');
        assert_eq!(cell.style, style);
    }

    #[test]
    fn set_out_of_bounds_is_noop() {
        let mut buf = CellBuffer::new(3, 3);
        buf.set(5, 5, 'Z', CellStyle::default());
        // Should not panic; cell at (0,0) unchanged
        assert_eq!(buf.get(0, 0).ch, ' ');
    }

    #[test]
    fn clear_resets_all_cells() {
        let mut buf = CellBuffer::new(3, 3);
        buf.set(1, 1, 'A', CellStyle { bold: true, ..Default::default() });
        buf.clear();
        let cell = buf.get(1, 1);
        assert_eq!(cell.ch, ' ');
        assert_eq!(cell.style, CellStyle::default());
    }
}
