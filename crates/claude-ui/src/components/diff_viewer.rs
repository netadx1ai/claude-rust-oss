use dioxus::prelude::*;

/// Render a unified diff with colored lines.
#[component]
pub fn DiffViewer(diff_text: String) -> Element {
    let lines: Vec<&str> = diff_text.lines().collect();

    rsx! {
        div { class: "bg-slate-950 border border-slate-700/50 rounded-lg overflow-x-auto text-xs font-mono my-1",
            for (i, line) in lines.iter().enumerate() {
                {
                    let class = if line.starts_with("+++") || line.starts_with("---") {
                        "diff-line-header px-3 py-0.5"
                    } else if line.starts_with("@@") {
                        "diff-line-header px-3 py-0.5 text-indigo-400"
                    } else if line.starts_with('+') {
                        "diff-line-add px-3 py-0.5"
                    } else if line.starts_with('-') {
                        "diff-line-remove px-3 py-0.5"
                    } else {
                        "diff-line-context px-3 py-0.5"
                    };
                    rsx! {
                        div { key: "{i}", class: "{class}", "{line}" }
                    }
                }
            }
        }
    }
}
