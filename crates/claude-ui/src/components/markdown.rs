use dioxus::prelude::*;

/// Render markdown text as HTML using pulldown-cmark.
///
/// Code blocks get syntax highlighting via highlight.js (loaded in index.html).
/// A MutationObserver in index.html auto-applies hljs + adds copy buttons.
#[component]
pub fn Markdown(text: String) -> Element {
    let html = render_markdown(&text);

    rsx! {
        div {
            class: "md-content",
            dangerous_inner_html: "{html}",
        }
    }
}

/// Convert markdown to HTML string.
fn render_markdown(input: &str) -> String {
    use pulldown_cmark::{Options, Parser};

    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);

    let parser = Parser::new_ext(input, options);
    let mut html_output = String::with_capacity(input.len() * 2);
    pulldown_cmark::html::push_html(&mut html_output, parser);

    // Sanitize: escape dangerous HTML that pulldown-cmark might pass through
    html_output = html_output.replace("<script", "&lt;script");
    html_output = html_output.replace("</script", "&lt;/script");
    html_output = html_output.replace("javascript:", "");
    html_output = html_output.replace("onerror=", "data-blocked=");
    html_output = html_output.replace("onload=", "data-blocked=");
    html_output = html_output.replace("onclick=", "data-blocked=");

    html_output
}
