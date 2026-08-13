#[allow(unused_imports)]
use crate::state::{ChatMessage, InstanceConfig, Settings};

#[allow(dead_code)]
const INSTANCES_KEY: &str = "claude_ui_instances";
#[allow(dead_code)]
const SETTINGS_KEY: &str = "claude_ui_settings";
#[allow(dead_code)]
const MESSAGES_KEY_PREFIX: &str = "claude_ui_msgs_";

// ── Instances ────────────────────────────────────────────────────────────────

pub fn load_instances() -> Vec<InstanceConfig> {
    #[cfg(target_arch = "wasm32")]
    {
        use gloo_storage::{LocalStorage, Storage};
        LocalStorage::get::<Vec<InstanceConfig>>(INSTANCES_KEY).unwrap_or_default()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        vec![]
    }
}

pub fn save_instances(instances: &[InstanceConfig]) {
    #[cfg(target_arch = "wasm32")]
    {
        use gloo_storage::{LocalStorage, Storage};
        let _ = LocalStorage::set(INSTANCES_KEY, instances);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = instances;
    }
}

// ── Settings ─────────────────────────────────────────────────────────────────

pub fn load_settings() -> Settings {
    #[cfg(target_arch = "wasm32")]
    {
        use gloo_storage::{LocalStorage, Storage};
        LocalStorage::get::<Settings>(SETTINGS_KEY).unwrap_or_default()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        Settings::default()
    }
}

pub fn save_settings(settings: &Settings) {
    #[cfg(target_arch = "wasm32")]
    {
        use gloo_storage::{LocalStorage, Storage};
        let _ = LocalStorage::set(SETTINGS_KEY, settings);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = settings;
    }
}

// ── Message history ──────────────────────────────────────────────────────────

/// Serializable message for localStorage persistence.
#[allow(dead_code)]
#[derive(serde::Serialize, serde::Deserialize)]
struct StoredMessage {
    id: String,
    role: String,
    content: String,
    thinking: Option<String>,
}

pub fn save_messages(thread_id: &str, messages: &[ChatMessage]) {
    #[cfg(target_arch = "wasm32")]
    {
        use gloo_storage::{LocalStorage, Storage};
        let key = format!("{}{}", MESSAGES_KEY_PREFIX, thread_id);
        let stored: Vec<StoredMessage> = messages.iter().map(|m| StoredMessage {
            id: m.id.clone(),
            role: match m.role {
                crate::types::MessageRole::User => "user".to_string(),
                crate::types::MessageRole::Assistant => "assistant".to_string(),
            },
            content: m.content.clone(),
            thinking: m.thinking.clone(),
        }).collect();
        let _ = LocalStorage::set(&key, stored);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (thread_id, messages);
    }
}

pub fn load_messages(thread_id: &str) -> Vec<ChatMessage> {
    #[cfg(target_arch = "wasm32")]
    {
        use gloo_storage::{LocalStorage, Storage};
        let key = format!("{}{}", MESSAGES_KEY_PREFIX, thread_id);
        let stored: Vec<StoredMessage> = LocalStorage::get(&key).unwrap_or_default();
        stored.into_iter().map(|s| ChatMessage {
            id: s.id,
            role: if s.role == "user" {
                crate::types::MessageRole::User
            } else {
                crate::types::MessageRole::Assistant
            },
            content: s.content,
            tool_calls: vec![],
            is_streaming: false,
            thinking: s.thinking,
        }).collect()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = thread_id;
        vec![]
    }
}
