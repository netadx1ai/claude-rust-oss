# Lessons Learned: Dioxus 0.6 → 0.7 Migration + Tailwind

**Date:** 2026-03-18

## 1. dioxus 0.7 requires PartialEq on all component props

In 0.6, `#[derive(Clone)]` was enough. In 0.7, the `#[component]` macro generates equality checks for memoization, so every prop type needs `PartialEq`. Since `Signal<T>` is `Copy` in 0.7, adding `#[derive(Clone, Copy, PartialEq)]` to state structs is trivial.

## 2. dioxus-web merged into dioxus core

No more `dioxus-web = "0.6"` dependency. Just `dioxus = { version = "0.7", features = ["web"] }`. The `dioxus::launch()` API stays the same.

## 3. onkeypress → onkeydown

`onkeypress` is deprecated in 0.7 (matches web platform deprecation). Use `onkeydown` with `e.prevent_default()` for Enter-to-send.

## 4. dioxus-free-icons naming convention

Lucide icon names follow the pattern `Ld` + PascalCase of the lucide name. But the order matters: it's `LdCircleCheck` not `LdCheckCircle`, `LdCircleAlert` not `LdAlertCircle`. When an icon import fails, grep the source file directly.

## 5. tailwind cdn works great for wasm

Adding `<script src="https://cdn.tailwindcss.com">` to index.html with inline config is zero-friction. No build tooling needed. The cdn script scans the DOM (including wasm-rendered elements) and generates styles. Dark mode via `class="dark"` on `<html>`.

## 6. Dioxus.toml format changed in 0.7

The `[web.resource]` section now requires a `dev` sub-key: `dev = { style = ["assets/main.css"] }`. The 0.6 format `style = [...]` directly under `[web.resource]` fails with "missing field `dev`".

## 7. Signal<T> is Copy in 0.7

No more `.clone()` spam when passing state around. `AppState` with all `Signal<T>` fields can be `Copy`, making component prop passing cleaner. Combined with `PartialEq` derive, this is a nice ergonomic win.
