#[derive(Debug, Clone, Default)]
pub struct View {
    pub flex: FlexStyle,
    pub content: ViewContent,
    pub children: Vec<View>,
}

#[derive(Debug, Clone, Default)]
pub struct FlexStyle {
    pub direction: FlexDirection,
    pub gap: f32,
    pub padding: Sides,
    pub margin: Sides,
    pub width: SizeConstraint,
    pub height: SizeConstraint,
    pub flex_grow: f32,
    pub flex_shrink: f32,
    pub justify_content: JustifyContent,
    pub align_items: AlignItems,
    pub overflow_y: Overflow,
    pub border: BorderStyle,
}

#[derive(Debug, Clone, Default)]
pub struct Sides { pub top: u16, pub right: u16, pub bottom: u16, pub left: u16 }

#[derive(Debug, Clone, Default)]
pub enum SizeConstraint {
    #[default]
    Auto,
    Fixed(u16),
    Fraction(f32),
    Percent(f32),
    Min(u16),
    Max(u16),
}

#[derive(Debug, Clone, Default)]
pub enum FlexDirection { #[default] Column, Row }

#[derive(Debug, Clone, Default)]
pub enum JustifyContent { #[default] Start, Center, End, SpaceBetween, SpaceAround }

#[derive(Debug, Clone, Default)]
pub enum AlignItems { #[default] Stretch, Start, Center, End }

#[derive(Debug, Clone, Default)]
pub enum Overflow { #[default] Visible, Hidden, Scroll }

#[derive(Debug, Clone, Default)]
pub struct BorderStyle {
    pub show: bool,
    pub color: Option<CellColor>,
    pub title: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub enum ViewContent {
    #[default]
    Empty,
    Text(Vec<Span>),
    TextNoWrap(Vec<Span>),
    Scroll(ScrollState),
}

#[derive(Debug, Clone, Default)]
pub struct ScrollState {
    pub offset: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Span {
    pub text: String,
    pub style: SpanStyle,
}

#[derive(Debug, Clone, Default)]
pub struct SpanStyle {
    pub fg: Option<CellColor>,
    pub bg: Option<CellColor>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub dim: bool,
    pub strikethrough: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellColor {
    Reset,
    Black, Red, Green, Yellow, Blue, Magenta, Cyan, White,
    BrightBlack, BrightRed, BrightGreen, BrightYellow, BrightBlue, BrightMagenta, BrightCyan, BrightWhite,
    Rgb(u8, u8, u8),
    AnsiValue(u8),
}

impl Default for CellColor {
    fn default() -> Self { CellColor::Reset }
}

impl View {
    pub fn new() -> Self { Self::default() }
    
    pub fn column() -> Self { 
        Self { 
            flex: FlexStyle { direction: FlexDirection::Column, ..Default::default() }, 
            content: ViewContent::Empty,
            children: Vec::new(),
        } 
    }
    
    pub fn row() -> Self { 
        Self { 
            flex: FlexStyle { direction: FlexDirection::Row, ..Default::default() }, 
            content: ViewContent::Empty,
            children: Vec::new(),
        } 
    }
    
    pub fn text(s: impl Into<String>) -> Self { 
        Self { 
            content: ViewContent::Text(vec![Span { text: s.into(), style: Default::default() }]), 
            flex: FlexStyle::default(),
            children: Vec::new(),
        } 
    }
    
    pub fn empty() -> Self { Self::default() }

    pub fn gap(mut self, g: f32) -> Self { self.flex.gap = g; self }
    pub fn padding(mut self, p: u16) -> Self {
        self.flex.padding = Sides { top: p, right: p, bottom: p, left: p }; self
    }
    pub fn padding_h(mut self, h: u16) -> Self {
        self.flex.padding.left = h; self.flex.padding.right = h; self
    }
    pub fn padding_v(mut self, v: u16) -> Self {
        self.flex.padding.top = v; self.flex.padding.bottom = v; self
    }
    pub fn width(mut self, w: SizeConstraint) -> Self { self.flex.width = w; self }
    pub fn height(mut self, h: SizeConstraint) -> Self { self.flex.height = h; self }
    pub fn flex_grow(mut self, g: f32) -> Self { self.flex.flex_grow = g; self }
    pub fn flex_shrink(mut self, s: f32) -> Self { self.flex.flex_shrink = s; self }
    pub fn justify(mut self, j: JustifyContent) -> Self { self.flex.justify_content = j; self }
    pub fn align(mut self, a: AlignItems) -> Self { self.flex.align_items = a; self }
    pub fn overflow_y(mut self, o: Overflow) -> Self { self.flex.overflow_y = o; self }
    pub fn border(mut self, b: bool) -> Self { self.flex.border.show = b; self }
    pub fn border_color(mut self, c: CellColor) -> Self { self.flex.border.color = Some(c); self }
    pub fn border_title(mut self, t: impl Into<String>) -> Self { self.flex.border.title = Some(t.into()); self }
    pub fn child(mut self, c: View) -> Self { self.children.push(c); self }
    pub fn children(mut self, cs: Vec<View>) -> Self { self.children.extend(cs); self }
    
    pub fn bold(mut self) -> Self { 
        self.map_spans(|s| s.style.bold = true);
        self
    }
    pub fn dim(mut self) -> Self { 
        self.map_spans(|s| s.style.dim = true);
        self
    }
    pub fn italic(mut self) -> Self { 
        self.map_spans(|s| s.style.italic = true);
        self
    }
    pub fn underline(mut self) -> Self { 
        self.map_spans(|s| s.style.underline = true);
        self
    }
    pub fn fg(mut self, color: CellColor) -> Self { 
        self.map_spans(|s| s.style.fg = Some(color));
        self
    }
    pub fn bg(mut self, color: CellColor) -> Self { 
        self.map_spans(|s| s.style.bg = Some(color));
        self
    }

    fn map_spans(&mut self, f: impl Fn(&mut Span)) {
        match &mut self.content {
            ViewContent::Text(spans) | ViewContent::TextNoWrap(spans) => spans.iter_mut().for_each(|s| f(s)),
            _ => {}
        }
    }
}

impl From<String> for View {
    fn from(s: String) -> Self { View::text(s) }
}

impl From<&str> for View {
    fn from(s: &str) -> Self { View::text(s) }
}
