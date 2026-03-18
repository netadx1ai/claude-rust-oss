# Lessons Learned: AG-UI + Dioxus Full Feature Sprint

**Date:** 2026-03-19

## 1. pulldown-cmark needs `html` feature for wasm

The `html` module in pulldown-cmark 0.12 is behind a feature flag. `default-features = false` disables it.
Fix: `pulldown-cmark = { version = "0.12", default-features = false, features = ["html"] }`

## 2. highlight.js via mutationobserver beats js interop

Instead of calling hljs from rust via wasm-bindgen eval, use a MutationObserver in index.html that auto-highlights `pre code:not(.hljs)` elements. Zero rust-side js interop needed.

## 3. dioxus format strings don't support rust format specifiers

`"{:.4}", value` doesn't work in dioxus rsx. Must pre-format: `let s = format!("${:.4}", value); rsx! { "{s}" }`.

## 4. Signal requires `mut self` for write access

`AppState` is `Copy` (all Signals). But methods that call `.write()` need `mut self`, not `&self`. Easy to miss.

## 5. web_sys deprecated setters

`RequestInit::method()`, `.body()`, `.headers()` are deprecated in web-sys 0.3. Use `set_method()`, `set_body()`, `set_headers()` instead.

## 6. global keyboard shortcuts via custom events bridge

Dioxus wasm can't easily listen to global document events. Solution: add JS event listeners in index.html that dispatch CustomEvents, then use `use_effect` + `wasm_bindgen::Closure` to subscribe from rust. Works cleanly with Closure::forget().

## 7. ToolResultContent is an enum, not a vec

`claude_api::ToolResultBlock.content` is `ToolResultContent::Text(String) | Blocks(Vec<ContentBlock>)`, not a direct vec. `ContentBlock::Text` wraps `TextBlock` (struct), not a bare string. Always check actual api types before assuming structure.

## 8. auto-scroll detection pattern

Track `scroll_anchor` signal. On scroll event, check if `scroll_height - scroll_top - client_height < threshold`. Only auto-scroll when user is already at bottom. Show a "scroll to bottom" floating button when scrolled up.

## 9. batch parallel file writes for speed

When writing 15+ files, batch independent writes in parallel tool calls. Foundation files first (types, state, cargo.toml), then components that depend on them.

## 10. pre-existing errors don't block your crate

If `claude-tools` has a pre-existing compile error, `cargo check -p claude-ui` still works because claude-ui doesn't depend on claude-tools. Always check your specific crate, not the whole workspace.
