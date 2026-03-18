use dioxus::prelude::*;
use crate::state::{AppState, InstanceConfig};
use crate::storage::save_instances;

#[component]
pub fn Sidebar(state: AppState) -> Element {
    let mut show_add = use_signal(|| false);
    let mut new_name = use_signal(String::new);
    let mut new_url = use_signal(String::new);
    let mut new_token = use_signal(String::new);

    let collapsed = *state.sidebar_collapsed.read();
    let sidebar_class = if collapsed { "sidebar collapsed" } else { "sidebar" };
    let instances = state.instances.read().clone();

    rsx! {
        aside { class: "{sidebar_class}",
            div { class: "sidebar-header",
                h2 { "claude-ui" }
                span { class: "version", "v{env!(\"CARGO_PKG_VERSION\")}" }
            }
            div { class: "instance-list",
                for (idx, inst) in instances.iter().enumerate() {
                    InstanceItem {
                        key: "{inst.id}",
                        instance: inst.clone(),
                        idx,
                        state: state.clone(),
                    }
                }
            }
            if *show_add.read() {
                div { class: "add-instance-form",
                    input {
                        placeholder: "Name",
                        value: "{new_name}",
                        oninput: move |e| new_name.set(e.value()),
                    }
                    input {
                        placeholder: "URL (http://host:8081)",
                        value: "{new_url}",
                        oninput: move |e| new_url.set(e.value()),
                    }
                    input {
                        placeholder: "Auth token (optional)",
                        value: "{new_token}",
                        oninput: move |e| new_token.set(e.value()),
                    }
                    div { class: "form-buttons",
                        button {
                            onclick: {
                                let mut instances_sig = state.instances.clone();
                                let name = new_name.clone();
                                let url_sig = new_url.clone();
                                let tok = new_token.clone();
                                let mut show = show_add.clone();
                                move |_| {
                                    let mut list = instances_sig.write();
                                    let t = tok.read().clone();
                                    list.push(InstanceConfig {
                                        id: uuid::Uuid::new_v4().to_string(),
                                        name: name.read().clone(),
                                        url: url_sig.read().clone(),
                                        auth_token: if t.is_empty() { None } else { Some(t) },
                                    });
                                    save_instances(&list);
                                    show.set(false);
                                }
                            },
                            "Add"
                        }
                        button {
                            onclick: move |_| show_add.set(false),
                            "Cancel"
                        }
                    }
                }
            } else {
                button {
                    class: "add-btn",
                    onclick: move |_| show_add.set(true),
                    "+ Add Instance"
                }
            }
        }
    }
}

#[component]
fn InstanceItem(instance: InstanceConfig, idx: usize, state: AppState) -> Element {
    let active = *state.active_instance_idx.read() == Some(idx);
    let class = if active {
        "instance-item active"
    } else {
        "instance-item"
    };
    let inst_name = instance.name.clone();
    let inst_url = instance.url.clone();
    let mut st = state.clone();

    rsx! {
        div {
            class: "{class}",
            onclick: move |_| {
                st.active_instance_idx.set(Some(idx));
                st.active_thread_id.set(None);
                st.messages.write().clear();
            },
            span { class: "inst-name", "{inst_name}" }
            span { class: "inst-url", "{inst_url}" }
        }
    }
}
