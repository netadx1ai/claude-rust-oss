#![allow(unused_imports)]
use taffy::prelude::*;
use crate::core::view::{View, FlexDirection, JustifyContent, AlignItems, SizeConstraint, Overflow};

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
    let root_id = build_taffy_tree(&mut taffy, root);
    
    taffy.compute_layout(
        root_id,
        Size {
            width: AvailableSpace::Definite(term_width as f32),
            height: AvailableSpace::Definite(term_height as f32),
        },
    ).expect("taffy layout failed");
    
    extract_layout(&taffy, root_id, 0, 0, 0)
}

fn build_taffy_tree(taffy: &mut TaffyTree<()>, view: &View) -> NodeId {
    let style = view_to_taffy_style(view);
    let children: Vec<NodeId> = view.children.iter()
        .map(|child| build_taffy_tree(taffy, child))
        .collect();
    taffy.new_with_children(style, &children).expect("taffy node creation failed")
}

fn view_to_taffy_style(view: &View) -> Style {
    let f = &view.flex;
    let border_extra = if f.border.show { 1.0_f32 } else { 0.0_f32 };
    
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
            width: size_constraint_to_dim(&f.width),
            height: size_constraint_to_dim(&f.height),
        },
        flex_grow: f.flex_grow,
        flex_shrink: if f.flex_shrink > 0.0 { f.flex_shrink } else { 1.0 },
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
