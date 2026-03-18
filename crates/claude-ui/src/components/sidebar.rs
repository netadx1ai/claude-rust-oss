use dioxus::prelude::*;
use dioxus_free_icons::icons::ld_icons::{LdPlus, LdX, LdCheck, LdServer};
use dioxus_free_icons::Icon;
use crate::state::{AppState, InstanceConfig};
use crate::storage::save_instances;

#[component]
pub fn Sidebar(state: AppState) -> Element {
    let mut show_add = use_signal(|| false);
    let mut new_name = use_signal(String::new);
    let mut new_url = use_signal(String::new);
    let mut new_token = use_signal(String::new);

    let collapsed = *state.sidebar_collapsed.read();
    let instances = state.instances.read().clone();

    let sidebar_class = if collapsed {
        "w-0 overflow-hidden md:w-0"
    } else {
        "w-64"
    };

    rsx! {
        aside {
            class: "flex-shrink-0 flex flex-col bg-slate-900 border-r border-slate-700/50 overflow-y-auto transition-all duration-200 {sidebar_class}
                    max-md:fixed max-md:inset-y-0 max-md:left-0 max-md:z-40 max-md:shadow-2xl",
            // Header
            div { class: "flex items-center justify-between px-4 py-4 border-b border-slate-700/50",
                div { class: "flex items-center gap-2",
                    Icon { icon: LdServer, width: 16, height: 16, class: "text-indigo-400" }
                    h2 { class: "text-sm font-semibold text-slate-200", "claude-ui" }
                }
                span { class: "text-xs text-slate-500", "v{env!(\"CARGO_PKG_VERSION\")}" }
            }

            // Instance list
            div { class: "flex-1 overflow-y-auto",
                for (idx, inst) in instances.iter().enumerate() {
                    InstanceItem {
                        key: "{inst.id}",
                        instance: inst.clone(),
                        idx,
                        state,
                    }
                }
            }

            // Add instance
            if *show_add.read() {
                div { class: "p-4 flex flex-col gap-2 border-t border-slate-700/50",
                    input {
                        class: "bg-slate-950 border border-slate-700 rounded-md px-3 py-2 text-sm text-slate-200 outline-none focus:border-indigo-500 w-full",
                        placeholder: "Name",
                        value: "{new_name}",
                        oninput: move |e| new_name.set(e.value()),
                    }
                    input {
                        class: "bg-slate-950 border border-slate-700 rounded-md px-3 py-2 text-sm text-slate-200 outline-none focus:border-indigo-500 w-full",
                        placeholder: "URL (http://host:8081)",
                        value: "{new_url}",
                        oninput: move |e| new_url.set(e.value()),
                    }
                    input {
                        class: "bg-slate-950 border border-slate-700 rounded-md px-3 py-2 text-sm text-slate-200 outline-none focus:border-indigo-500 w-full",
                        placeholder: "Auth token (optional)",
                        value: "{new_token}",
                        oninput: move |e| new_token.set(e.value()),
                    }
                    div { class: "flex gap-2",
                        button {
                            class: "flex-1 flex items-center justify-center gap-1.5 px-3 py-2 bg-indigo-600 hover:bg-indigo-500 text-white rounded-md text-sm transition-colors",
                            onclick: {
                                let mut instances_sig = state.instances;
                                move |_| {
                                    let mut list = instances_sig.write();
                                    let t = new_token.read().clone();
                                    list.push(InstanceConfig {
                                        id: uuid::Uuid::new_v4().to_string(),
                                        name: new_name.read().clone(),
                                        url: new_url.read().clone(),
                                        auth_token: if t.is_empty() { None } else { Some(t) },
                                    });
                                    save_instances(&list);
                                    show_add.set(false);
                                    new_name.set(String::new());
                                    new_url.set(String::new());
                                    new_token.set(String::new());
                                }
                            },
                            Icon { icon: LdCheck, width: 14, height: 14 }
                            "Add"
                        }
                        button {
                            class: "flex-1 flex items-center justify-center gap-1.5 px-3 py-2 bg-slate-800 hover:bg-slate-700 text-slate-300 border border-slate-700 rounded-md text-sm transition-colors",
                            onclick: move |_| show_add.set(false),
                            Icon { icon: LdX, width: 14, height: 14 }
                            "Cancel"
                        }
                    }
                }
            } else {
                button {
                    class: "mx-4 my-3 flex items-center justify-center gap-1.5 px-3 py-2 border border-dashed border-slate-700 hover:border-indigo-500 text-slate-500 hover:text-indigo-400 rounded-md text-sm transition-colors",
                    onclick: move |_| show_add.set(true),
                    Icon { icon: LdPlus, width: 14, height: 14 }
                    "Add Instance"
                }
            }
        }
    }
}

#[component]
fn InstanceItem(instance: InstanceConfig, idx: usize, state: AppState) -> Element {
    let active = *state.active_instance_idx.read() == Some(idx);
    let class = if active {
        "flex flex-col px-4 py-2.5 cursor-pointer border-b border-slate-700/50 bg-indigo-500/20 border-l-2 border-l-indigo-500 transition-colors"
    } else {
        "flex flex-col px-4 py-2.5 cursor-pointer border-b border-slate-700/50 hover:bg-indigo-500/10 transition-colors"
    };
    let inst_name = instance.name.clone();
    let inst_url = instance.url.clone();

    rsx! {
        div {
            class: "{class}",
            onclick: move |_| {
                state.active_instance_idx.set(Some(idx));
                state.active_thread_id.set(None);
                state.messages.write().clear();
            },
            span { class: "font-semibold text-slate-200 text-sm", "{inst_name}" }
            span { class: "text-xs text-slate-500 truncate", "{inst_url}" }
        }
    }
}
