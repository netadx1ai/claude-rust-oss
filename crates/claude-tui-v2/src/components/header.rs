use crate::core::view::{AlignItems, SizeConstraint, View};
use crate::theme::ThemeColors;

pub fn render_header(title: &str, model: &str, session_info: &str, colors: &ThemeColors) -> View {
    View::row()
        .height(SizeConstraint::Fixed(1))
        .align(AlignItems::Center)
        .child(View::text(format!(" {} ", title)).fg(colors.fg).bold())
        .child(View::text(model.to_string()).fg(colors.claude).flex_grow(1.0))
        .child(View::text(format!("{} ", session_info)).fg(colors.dim))
}
