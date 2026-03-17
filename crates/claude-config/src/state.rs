//! In-memory reactive state store.
//!
//! Provides a Zustand-like reactive store for runtime application state.
//! Subscribers are notified via a `tokio::sync::watch` channel whenever any
//! field is mutated through the public setter API.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use tokio::sync::{watch, RwLock};

/// Reactive application state store.
///
/// All mutations go through setter methods which bump the internal version
/// counter and notify any subscribers.
///
/// ```rust
/// use claude_config::state::AppState;
///
/// let state = AppState::new();
/// let mut rx = state.subscribe();
///
/// state.set_model("claude-opus-4-20250514".to_string());
/// assert_eq!(state.model(), "claude-opus-4-20250514");
/// ```
#[derive(Clone)]
pub struct AppState {
    inner: Arc<AppStateInner>,
    tx: Arc<watch::Sender<u64>>,
}

/// The inner fields of the application state.
///
/// Fields use appropriate atomic or `RwLock` types depending on their size
/// and access patterns.
pub struct AppStateInner {
    /// Currently selected model identifier.
    pub model: RwLock<String>,
    /// Whether "fast mode" (smaller/cheaper model) is enabled.
    pub fast_mode: AtomicBool,
    /// Verbose logging toggle.
    pub verbose: AtomicBool,
    /// Whether extended thinking is enabled.
    pub thinking_enabled: AtomicBool,
    /// Permission mode (e.g. "default", "plan", "bypass-permissions").
    pub permission_mode: RwLock<String>,
    /// Cumulative token usage for the session.
    pub total_tokens: AtomicU64,
    /// Cumulative estimated cost for the session.
    pub total_cost: RwLock<f64>,
    /// Current working directory.
    pub cwd: RwLock<PathBuf>,
    /// Active session identifier.
    pub session_id: RwLock<String>,
    /// Connected MCP client names.
    pub mcp_clients: RwLock<Vec<String>>,
    /// In-flight TODO items (stored as opaque JSON values).
    pub todos: RwLock<Vec<serde_json::Value>>,
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

impl AppState {
    /// Create a new state store with sensible defaults.
    pub fn new() -> Self {
        let (tx, _rx) = watch::channel(0u64);
        let inner = Arc::new(AppStateInner {
            model: RwLock::new("claude-sonnet-4-20250514".to_string()),
            fast_mode: AtomicBool::new(false),
            verbose: AtomicBool::new(false),
            thinking_enabled: AtomicBool::new(true),
            permission_mode: RwLock::new("default".to_string()),
            total_tokens: AtomicU64::new(0),
            total_cost: RwLock::new(0.0),
            cwd: RwLock::new(std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))),
            session_id: RwLock::new(uuid::Uuid::new_v4().to_string()),
            mcp_clients: RwLock::new(Vec::new()),
            todos: RwLock::new(Vec::new()),
        });

        Self {
            inner,
            tx: Arc::new(tx),
        }
    }

    /// Subscribe to state change notifications.
    ///
    /// The receiver yields a monotonically increasing version counter each
    /// time any field is modified through a setter.
    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.tx.subscribe()
    }

    /// Bump the version counter and notify all subscribers.
    fn notify(&self) {
        self.tx.send_modify(|v| *v += 1);
    }

    // -- Getters & setters for each field --

    /// Get the current model identifier.
    pub fn model(&self) -> String {
        self.inner.model.blocking_read().clone()
    }

    /// Set the model identifier.
    pub fn set_model(&self, model: String) {
        *self.inner.model.blocking_write() = model;
        self.notify();
    }

    /// Async variant of [`Self::model`].
    pub async fn model_async(&self) -> String {
        self.inner.model.read().await.clone()
    }

    /// Async variant of [`Self::set_model`].
    pub async fn set_model_async(&self, model: String) {
        *self.inner.model.write().await = model;
        self.notify();
    }

    /// Get whether fast mode is enabled.
    pub fn fast_mode(&self) -> bool {
        self.inner.fast_mode.load(Ordering::Relaxed)
    }

    /// Set fast mode.
    pub fn set_fast_mode(&self, enabled: bool) {
        self.inner.fast_mode.store(enabled, Ordering::Relaxed);
        self.notify();
    }

    /// Get verbose flag.
    pub fn verbose(&self) -> bool {
        self.inner.verbose.load(Ordering::Relaxed)
    }

    /// Set verbose flag.
    pub fn set_verbose(&self, enabled: bool) {
        self.inner.verbose.store(enabled, Ordering::Relaxed);
        self.notify();
    }

    /// Get thinking-enabled flag.
    pub fn thinking_enabled(&self) -> bool {
        self.inner.thinking_enabled.load(Ordering::Relaxed)
    }

    /// Set thinking-enabled flag.
    pub fn set_thinking_enabled(&self, enabled: bool) {
        self.inner.thinking_enabled.store(enabled, Ordering::Relaxed);
        self.notify();
    }

    /// Get the permission mode.
    pub fn permission_mode(&self) -> String {
        self.inner.permission_mode.blocking_read().clone()
    }

    /// Set the permission mode.
    pub fn set_permission_mode(&self, mode: String) {
        *self.inner.permission_mode.blocking_write() = mode;
        self.notify();
    }

    /// Get total tokens consumed.
    pub fn total_tokens(&self) -> u64 {
        self.inner.total_tokens.load(Ordering::Relaxed)
    }

    /// Add to the total token count.
    pub fn add_tokens(&self, count: u64) {
        self.inner.total_tokens.fetch_add(count, Ordering::Relaxed);
        self.notify();
    }

    /// Get total estimated cost.
    pub fn total_cost(&self) -> f64 {
        *self.inner.total_cost.blocking_read()
    }

    /// Add to the total cost.
    pub fn add_cost(&self, amount: f64) {
        let mut cost = self.inner.total_cost.blocking_write();
        *cost += amount;
        drop(cost);
        self.notify();
    }

    /// Get the current working directory.
    pub fn cwd(&self) -> PathBuf {
        self.inner.cwd.blocking_read().clone()
    }

    /// Set the current working directory.
    pub fn set_cwd(&self, path: PathBuf) {
        *self.inner.cwd.blocking_write() = path;
        self.notify();
    }

    /// Get the session ID.
    pub fn session_id(&self) -> String {
        self.inner.session_id.blocking_read().clone()
    }

    /// Set the session ID.
    pub fn set_session_id(&self, id: String) {
        *self.inner.session_id.blocking_write() = id;
        self.notify();
    }

    /// Get the list of connected MCP clients.
    pub fn mcp_clients(&self) -> Vec<String> {
        self.inner.mcp_clients.blocking_read().clone()
    }

    /// Set the MCP client list.
    pub fn set_mcp_clients(&self, clients: Vec<String>) {
        *self.inner.mcp_clients.blocking_write() = clients;
        self.notify();
    }

    /// Add an MCP client.
    pub fn add_mcp_client(&self, name: String) {
        self.inner.mcp_clients.blocking_write().push(name);
        self.notify();
    }

    /// Get the current TODO list.
    pub fn todos(&self) -> Vec<serde_json::Value> {
        self.inner.todos.blocking_read().clone()
    }

    /// Set the TODO list.
    pub fn set_todos(&self, todos: Vec<serde_json::Value>) {
        *self.inner.todos.blocking_write() = todos;
        self.notify();
    }

    /// Add a TODO item.
    pub fn add_todo(&self, todo: serde_json::Value) {
        self.inner.todos.blocking_write().push(todo);
        self.notify();
    }

    /// Get the current version counter (useful for debugging / testing).
    pub fn version(&self) -> u64 {
        *self.tx.borrow()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_state_has_defaults() {
        let state = AppState::new();
        assert_eq!(state.model(), "claude-sonnet-4-20250514");
        assert!(!state.fast_mode());
        assert!(!state.verbose());
        assert!(state.thinking_enabled());
        assert_eq!(state.permission_mode(), "default");
        assert_eq!(state.total_tokens(), 0);
        assert_eq!(state.total_cost(), 0.0);
        assert!(!state.session_id().is_empty());
    }

    #[test]
    fn setters_notify_subscribers() {
        let state = AppState::new();
        let v0 = state.version();

        state.set_fast_mode(true);
        assert!(state.version() > v0);
        assert!(state.fast_mode());
    }

    #[test]
    fn add_tokens_accumulates() {
        let state = AppState::new();
        state.add_tokens(100);
        state.add_tokens(50);
        assert_eq!(state.total_tokens(), 150);
    }

    #[test]
    fn add_cost_accumulates() {
        let state = AppState::new();
        state.add_cost(0.01);
        state.add_cost(0.02);
        assert!((state.total_cost() - 0.03).abs() < f64::EPSILON);
    }

    #[test]
    fn mcp_clients_management() {
        let state = AppState::new();
        state.add_mcp_client("client-a".to_string());
        state.add_mcp_client("client-b".to_string());
        assert_eq!(state.mcp_clients(), vec!["client-a", "client-b"]);
    }

    #[test]
    fn clone_shares_state() {
        let state = AppState::new();
        let state2 = state.clone();
        state.set_verbose(true);
        assert!(state2.verbose());
    }

    #[tokio::test]
    async fn async_model_setter() {
        let state = AppState::new();
        state.set_model_async("claude-opus-4-20250514".to_string()).await;
        assert_eq!(state.model_async().await, "claude-opus-4-20250514");
    }

    #[tokio::test]
    async fn watch_receiver_sees_changes() {
        let state = AppState::new();
        let mut rx = state.subscribe();

        state.set_fast_mode(true);

        // The receiver should see the updated version.
        rx.changed().await.unwrap();
        assert!(*rx.borrow() > 0);
    }
}
