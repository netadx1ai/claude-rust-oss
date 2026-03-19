use crate::core::view::CellColor;
use crossterm::style::{Attribute, Color as CtColor, ResetColor, SetAttribute, SetBackgroundColor, SetForegroundColor};
use crossterm::{cursor::MoveTo, queue};
use std::io::Write;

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
}

fn write_style<W: Write>(out: &mut W, style: &CellStyle) -> std::io::Result<()> {
    queue!(out, ResetColor)?;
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
