#![allow(unused_imports)]
use taffy::prelude::*;
use unicode_width::UnicodeWidthStr;
use crate::core::view::{View, ViewContent, FlexDirection, JustifyContent, AlignItems, SizeConstraint, Overflow, Span};

#[derive(Clone)]
pub struct LayoutNode {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
    pub children: Vec<LayoutNode>,
    pub view_index: usize,
}

pub fn compute_layout(root: &View, term_width: u16, term_height: u16) -> LayoutNode {
    let mut taffy: TaffyTree<()> = TaffyTree::new();
    let root_id = build_taffy_tree(&mut taffy, root, term_width);

    taffy.compute_layout(
        root_id,
        Size {
            width: AvailableSpace::Definite(term_width as f32),
            height: AvailableSpace::Definite(term_height as f32),
        },
    ).expect("taffy layout failed");

    extract_layout(&taffy, root_id, 0, 0, 0)
}

fn build_taffy_tree(taffy: &mut TaffyTree<()>, view: &View, available_width: u16) -> NodeId {
    let style = view_to_taffy_style(view, available_width);
    let children: Vec<NodeId> = view.children.iter()
        .map(|child| build_taffy_tree(taffy, child, available_width))
        .collect();
    taffy.new_with_children(style, &children).expect("taffy node creation failed")
}

/// Width of a string in terminal columns.
fn str_width(s: &str) -> usize {
    use unicode_width::UnicodeWidthChar;
    s.chars().map(|c| UnicodeWidthChar::width(c).unwrap_or(1)).sum()
}

/// Calculate the intrinsic size of text content (width in columns, height in lines).
/// Uses word-aware wrapping: breaks at spaces when possible, falls back to
/// character-level break for words longer than the available width.
fn text_intrinsic_size(spans: &[Span], max_width: u16) -> (u16, u16) {
    if spans.is_empty() {
        return (0, 0);
    }

    let mut total_text = String::new();
    for span in spans {
        total_text.push_str(&span.text);
    }

    if total_text.is_empty() {
        return (0, 1);
    }

    let max_w = max_width.max(1) as usize;
    let mut lines = 0u16;
    let mut max_line_width = 0u16;

    for hard_line in total_text.split('\n') {
        lines += 1;
        if hard_line.is_empty() {
            continue;
        }
        let mut col = 0usize;
        for (i, word) in hard_line.split(' ').enumerate() {
            let ww = str_width(word);
            let space = if i > 0 { 1 } else { 0 };
            if col > 0 && col + space + ww > max_w {
                // Wrap: finish current line, start new one
                max_line_width = max_line_width.max(col as u16);
                lines += 1;
                col = 0;
            }
            if col > 0 {
                col += 1; // space before word
            }
            if ww <= max_w {
                col += ww;
            } else {
                // Word wider than max — character-level break
                use unicode_width::UnicodeWidthChar;
                for ch in word.chars() {
                    let cw = UnicodeWidthChar::width(ch).unwrap_or(1);
                    if col + cw > max_w {
                        max_line_width = max_line_width.max(col as u16);
                        lines += 1;
                        col = 0;
                    }
                    col += cw;
                }
            }
        }
        max_line_width = max_line_width.max(col as u16);
    }

    (max_line_width, lines)
}

fn view_to_taffy_style(view: &View, available_width: u16) -> Style {
    let f = &view.flex;
    let border_extra = if f.border.show { 1.0_f32 } else { 0.0_f32 };

    // Calculate intrinsic text size for leaf nodes
    let (text_width, text_height) = match &view.content {
        ViewContent::Text(spans) | ViewContent::TextNoWrap(spans) if !spans.is_empty() => {
            let pad_h = f.padding.left + f.padding.right + if f.border.show { 2 } else { 0 };
            let inner_width = available_width.saturating_sub(pad_h);
            text_intrinsic_size(spans, inner_width)
        }
        _ => (0, 0),
    };

    // For leaf nodes with text content, set min_size based on text
    let is_text_leaf = matches!(&view.content, ViewContent::Text(_) | ViewContent::TextNoWrap(_))
        && view.children.is_empty();

    // Width: use explicit constraint if set, otherwise Auto (let flex handle it).
    // Text leaves get min_size from content so they don't collapse to 0 in rows.
    let width_dim = size_constraint_to_dim(&f.width);

    // Height: set from text content so nodes have proper vertical sizing.
    let height_dim = match &f.height {
        SizeConstraint::Auto => {
            if text_height > 0 {
                Dimension::length(text_height as f32)
            } else {
                Dimension::auto()
            }
        }
        other => size_constraint_to_dim(other),
    };

    // Min width for text leaves: prevents collapsing to 0 in row containers.
    // Cap at available_width to avoid overflow.
    let min_width = if is_text_leaf && text_width > 0 && matches!(&f.width, SizeConstraint::Auto) {
        Dimension::length((text_width as u16).min(available_width) as f32)
    } else {
        Dimension::auto()
    };

    Style {
        display: Display::Flex,
        flex_direction: match f.direction {
            FlexDirection::Column => taffy::FlexDirection::Column,
            FlexDirection::Row => taffy::FlexDirection::Row,
        },
        gap: Size {
            width: LengthPercentage::length(f.gap),
            height: LengthPercentage::length(f.gap),
        },
        padding: Rect {
            top: LengthPercentage::length(f.padding.top as f32 + border_extra),
            right: LengthPercentage::length(f.padding.right as f32 + border_extra),
            bottom: LengthPercentage::length(f.padding.bottom as f32 + border_extra),
            left: LengthPercentage::length(f.padding.left as f32 + border_extra),
        },
        margin: Rect {
            top: LengthPercentageAuto::length(f.margin.top as f32),
            right: LengthPercentageAuto::length(f.margin.right as f32),
            bottom: LengthPercentageAuto::length(f.margin.bottom as f32),
            left: LengthPercentageAuto::length(f.margin.left as f32),
        },
        size: Size {
            width: width_dim,
            height: height_dim,
        },
        flex_grow: f.flex_grow,
        min_size: Size {
            width: min_width,
            height: Dimension::auto(),
        },
        flex_shrink: if f.flex_shrink > 0.0 { f.flex_shrink } else {
            // Don't shrink fixed-height items
            match &f.height {
                SizeConstraint::Fixed(_) => 0.0,
                _ => 1.0,
            }
        },
        justify_content: Some(match f.justify_content {
            JustifyContent::Start => taffy::JustifyContent::FlexStart,
            JustifyContent::Center => taffy::JustifyContent::Center,
            JustifyContent::End => taffy::JustifyContent::FlexEnd,
            JustifyContent::SpaceBetween => taffy::JustifyContent::SpaceBetween,
            JustifyContent::SpaceAround => taffy::JustifyContent::SpaceAround,
        }),
        align_items: Some(match f.align_items {
            AlignItems::Stretch => taffy::AlignItems::Stretch,
            AlignItems::Start => taffy::AlignItems::FlexStart,
            AlignItems::Center => taffy::AlignItems::Center,
            AlignItems::End => taffy::AlignItems::FlexEnd,
        }),
        overflow: taffy::geometry::Point {
            x: taffy::Overflow::Visible,
            y: match f.overflow_y {
                Overflow::Visible => taffy::Overflow::Visible,
                Overflow::Hidden => taffy::Overflow::Hidden,
                Overflow::Scroll => taffy::Overflow::Scroll,
            },
        },
        ..Default::default()
    }
}

fn size_constraint_to_dim(sc: &SizeConstraint) -> Dimension {
    match sc {
        SizeConstraint::Auto => Dimension::auto(),
        SizeConstraint::Fixed(n) => Dimension::length(*n as f32),
        SizeConstraint::Percent(p) => Dimension::percent(*p / 100.0),
        SizeConstraint::Fraction(_) => Dimension::auto(),
        SizeConstraint::Min(_) | SizeConstraint::Max(_) => Dimension::auto(),
    }
}

fn extract_layout(taffy: &TaffyTree<()>, node: NodeId, parent_x: u16, parent_y: u16, view_index: usize) -> LayoutNode {
    let layout = taffy.layout(node).expect("layout missing");
    let x = parent_x + layout.location.x as u16;
    let y = parent_y + layout.location.y as u16;
    let width = layout.size.width as u16;
    let height = layout.size.height as u16;

    let child_ids: Vec<NodeId> = taffy.children(node).expect("children failed");
    let children: Vec<LayoutNode> = child_ids.iter().enumerate()
        .map(|(i, &child_id)| extract_layout(taffy, child_id, x, y, i))
        .collect();

    LayoutNode { x, y, width, height, children, view_index }
}
