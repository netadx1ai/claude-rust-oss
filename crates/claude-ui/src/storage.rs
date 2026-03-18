use crate::state::InstanceConfig;

const KEY: &str = "claude_ui_instances";

pub fn load_instances() -> Vec<InstanceConfig> {
    #[cfg(target_arch = "wasm32")]
    {
        use gloo_storage::{LocalStorage, Storage};
        LocalStorage::get::<Vec<InstanceConfig>>(KEY).unwrap_or_default()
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
        let _ = LocalStorage::set(KEY, instances);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = instances;
    }
}
