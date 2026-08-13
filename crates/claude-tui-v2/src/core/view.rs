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
    /// Background color for the entire container area (fills all cells).
    pub bg_color: Option<CellColor>,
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

    /// Create a text view from pre-built spans (useful for syntax highlighting).
    pub fn from_spans(spans: Vec<Span>) -> Self {
        Self {
            content: ViewContent::Text(spans),
            flex: FlexStyle::default(),
            children: Vec::new(),
        }
    }

    /// Create a no-wrap text view from pre-built spans (clips at container width).
    pub fn from_spans_nowrap(spans: Vec<Span>) -> Self {
        Self {
            content: ViewContent::TextNoWrap(spans),
            flex: FlexStyle::default(),
            children: Vec::new(),
        }
    }
    
    /// Empty spacer view — takes 1 line of height for spacing.
    pub fn empty() -> Self {
        Self {
            flex: FlexStyle {
                height: SizeConstraint::Fixed(1),
                ..Default::default()
            },
            content: ViewContent::Empty,
            children: Vec::new(),
        }
    }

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
    /// Set a background color that fills the entire container area (not just text spans).
    pub fn container_bg(mut self, c: CellColor) -> Self { self.flex.bg_color = Some(c); self }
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
    pub fn strikethrough(mut self) -> Self {
        self.map_spans(|s| s.style.strikethrough = true);
        self
    }
    /// Convert this text view to no-wrap mode (clips at container width).
    pub fn nowrap(mut self) -> Self {
        if let ViewContent::Text(spans) = self.content {
            self.content = ViewContent::TextNoWrap(spans);
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flex_style_defaults() {
        let fs = FlexStyle::default();
        assert_eq!(fs.gap, 0.0);
        assert_eq!(fs.flex_grow, 0.0);
        assert_eq!(fs.flex_shrink, 0.0);
        assert!(matches!(fs.direction, FlexDirection::Column));
        assert!(matches!(fs.width, SizeConstraint::Auto));
        assert!(matches!(fs.height, SizeConstraint::Auto));
        assert!(fs.bg_color.is_none());
    }

    #[test]
    fn view_column_and_row_constructors() {
        let col = View::column();
        assert!(matches!(col.flex.direction, FlexDirection::Column));
        let row = View::row();
        assert!(matches!(row.flex.direction, FlexDirection::Row));
    }

    #[test]
    fn view_text_sets_content() {
        let v = View::text("hello");
        match &v.content {
            ViewContent::Text(spans) => {
                assert_eq!(spans.len(), 1);
                assert_eq!(spans[0].text, "hello");
            }
            _ => panic!("expected Text content"),
        }
    }

    #[test]
    fn builder_methods_chain() {
        let v = View::column()
            .gap(4.0)
            .padding(2)
            .flex_grow(1.0)
            .border(true)
            .border_title("Title");
        assert_eq!(v.flex.gap, 4.0);
        assert_eq!(v.flex.padding.top, 2);
        assert_eq!(v.flex.padding.left, 2);
        assert_eq!(v.flex.flex_grow, 1.0);
        assert!(v.flex.border.show);
        assert_eq!(v.flex.border.title.as_deref(), Some("Title"));
    }

    #[test]
    fn child_and_children_append() {
        let v = View::column()
            .child(View::text("a"))
            .children(vec![View::text("b"), View::text("c")]);
        assert_eq!(v.children.len(), 3);
    }
}
