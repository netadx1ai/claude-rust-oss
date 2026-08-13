//! Conversation state management — message history with tree structure.

use chrono::{DateTime, Utc};
use claude_api::types::{ContentBlock, Message, Role};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// A message in the conversation with additional metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationMessage {
    /// Unique identifier for this message node.
    pub uuid: String,
    /// Parent message UUID (None for root messages).
    pub parent_uuid: Option<String>,
    /// The underlying API message.
    pub message: Message,
    /// When this message was added.
    pub timestamp: DateTime<Utc>,
    /// Whether this message is synthetic (injected by the system).
    pub is_synthetic: bool,
}

impl ConversationMessage {
    /// Create a new conversation message wrapping an API message.
    pub fn new(message: Message, parent_uuid: Option<String>) -> Self {
        Self {
            uuid: Uuid::new_v4().to_string(),
            parent_uuid,
            message,
            timestamp: Utc::now(),
            is_synthetic: false,
        }
    }

    /// Create a synthetic system-injected message.
    pub fn synthetic(message: Message, parent_uuid: Option<String>) -> Self {
        let mut msg = Self::new(message, parent_uuid);
        msg.is_synthetic = true;
        msg
    }
}

/// The full conversation state.
#[derive(Debug, Clone, Default)]
pub struct Conversation {
    /// All messages in chronological order for the current branch.
    messages: Vec<ConversationMessage>,
    /// The session ID for this conversation.
    session_id: String,
}

impl Conversation {
    /// Create a new empty conversation.
    pub fn new(session_id: String) -> Self {
        Self {
            messages: Vec::new(),
            session_id,
        }
    }

    /// Get the session ID.
    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    /// Push a conversation message and return its UUID.
    fn push_inner(&mut self, msg: ConversationMessage) -> String {
        let uuid = msg.uuid.clone();
        self.messages.push(msg);
        uuid
    }

    /// Append a user message and return its UUID.
    pub fn push_user(&mut self, text: impl Into<String>) -> String {
        let parent = self.messages.last().map(|m| m.uuid.clone());
        self.push_inner(ConversationMessage::new(Message::user(text), parent))
    }

    /// Append an assistant message (typically from the API response).
    pub fn push_assistant(&mut self, message: Message) -> String {
        let parent = self.messages.last().map(|m| m.uuid.clone());
        self.push_inner(ConversationMessage::new(message, parent))
    }

    /// Append a user message containing tool results.
    pub fn push_tool_results(&mut self, content: Vec<ContentBlock>) -> String {
        let parent = self.messages.last().map(|m| m.uuid.clone());
        let message = Message {
            role: Role::User,
            content,
            model: None,
            stop_reason: None,
            id: None,
            usage: None,
        };
        self.push_inner(ConversationMessage::new(message, parent))
    }

    /// Append a synthetic message (system reminder, resume prompt, etc.).
    pub fn push_synthetic(&mut self, message: Message) -> String {
        let parent = self.messages.last().map(|m| m.uuid.clone());
        self.push_inner(ConversationMessage::synthetic(message, parent))
    }

    /// Truncate the conversation to the message with the given UUID (inclusive).
    /// All messages after it are removed. Returns the number of messages removed.
    pub fn truncate_to(&mut self, uuid: &str) -> usize {
        if let Some(pos) = self.messages.iter().position(|m| m.uuid == uuid) {
            let removed = self.messages.len() - pos - 1;
            self.messages.truncate(pos + 1);
            removed
        } else {
            0
        }
    }

    /// Get all messages in order.
    pub fn messages(&self) -> &[ConversationMessage] {
        &self.messages
    }

    /// Get only the API messages (for sending to the API).
    pub fn api_messages(&self) -> Vec<&Message> {
        self.messages.iter().map(|m| &m.message).collect()
    }

    /// Get the total number of messages.
    pub fn len(&self) -> usize {
        self.messages.len()
    }

    /// Whether the conversation is empty.
    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }

    /// Get the last message UUID.
    pub fn last_uuid(&self) -> Option<&str> {
        self.messages.last().map(|m| m.uuid.as_str())
    }

    /// Fork the conversation at a given message UUID, creating a new branch.
    ///
    /// Returns a new `Conversation` containing messages up to and including the
    /// specified UUID.
    pub fn fork_at(&self, uuid: &str) -> Option<Conversation> {
        let idx = self.messages.iter().position(|m| m.uuid == uuid)?;
        let mut forked = Conversation::new(format!("{}-fork-{}", self.session_id, Uuid::new_v4()));
        forked.messages = self.messages[..=idx].to_vec();
        Some(forked)
    }

    /// Resume a conversation by appending to the current state.
    pub fn resume_from(messages: Vec<ConversationMessage>, session_id: String) -> Self {
        Self {
            messages,
            session_id,
        }
    }

    /// Replace the message list (used after compaction).
    pub fn replace_messages(&mut self, messages: Vec<ConversationMessage>) {
        self.messages = messages;
    }

    /// Compact the conversation by trimming old tool results and keeping recent
    /// messages intact. An optional `focus` topic is logged but currently unused
    /// (future: could be used to guide LLM-based summarisation).
    pub fn compact(&mut self, _focus: Option<&str>) {
        use crate::compaction::microcompact;
        let api_msgs: Vec<_> = self.messages.iter().map(|m| m.message.clone()).collect();
        let compacted = microcompact(&api_msgs, 6); // keep last 6 messages untouched
        debug_assert_eq!(
            self.messages.len(),
            compacted.len(),
            "microcompact must return same number of messages"
        );
        // Move (not clone) compacted messages back into conversation.
        for (cm, new_msg) in self.messages.iter_mut().zip(compacted.into_iter()) {
            cm.message = new_msg;
        }
    }

    /// Estimate the total token count (rough heuristic: ~4 chars per token).
    pub fn estimated_tokens(&self) -> u64 {
        let total_chars: u64 = self
            .messages
            .iter()
            .map(|m| {
                serde_json::to_string(&m.message)
                    .map(|s| s.len() as u64)
                    .unwrap_or(0)
            })
            .sum();
        total_chars / 4
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_user_and_assistant_roundtrip() {
        let mut conv = Conversation::new("test-session".to_string());
        assert!(conv.is_empty());

        let uuid1 = conv.push_user("Hello");
        assert!(!uuid1.is_empty());
        assert_eq!(conv.len(), 1);

        let uuid2 = conv.push_assistant(Message::assistant("Hi there!"));
        assert!(!uuid2.is_empty());
        assert_eq!(conv.len(), 2);

        // Check api_messages returns both in order.
        let msgs = conv.api_messages();
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].role, Role::User);
        assert_eq!(msgs[1].role, Role::Assistant);
    }

    #[test]
    fn api_messages_preserves_content() {
        let mut conv = Conversation::new("test".to_string());
        conv.push_user("What is Rust?");
        conv.push_assistant(Message::assistant("Rust is a systems programming language."));

        let msgs = conv.api_messages();
        // Check user message text.
        match &msgs[0].content[0] {
            ContentBlock::Text(t) => assert_eq!(t.text, "What is Rust?"),
            _ => panic!("expected text block"),
        }
        // Check assistant message text.
        match &msgs[1].content[0] {
            ContentBlock::Text(t) => assert_eq!(t.text, "Rust is a systems programming language."),
            _ => panic!("expected text block"),
        }
    }

    #[test]
    fn push_synthetic_marks_as_synthetic() {
        let mut conv = Conversation::new("test".to_string());
        conv.push_synthetic(Message::user("system injected"));
        assert!(conv.messages()[0].is_synthetic);
    }

    #[test]
    fn parent_uuid_chain() {
        let mut conv = Conversation::new("test".to_string());
        let u1 = conv.push_user("First");
        let u2 = conv.push_assistant(Message::assistant("Second"));
        let u3 = conv.push_user("Third");

        assert!(conv.messages()[0].parent_uuid.is_none());
        assert_eq!(conv.messages()[1].parent_uuid.as_deref(), Some(u1.as_str()));
        assert_eq!(conv.messages()[2].parent_uuid.as_deref(), Some(u2.as_str()));
        assert_eq!(conv.last_uuid(), Some(u3.as_str()));
    }

    #[test]
    fn estimated_tokens_is_nonzero_for_nonempty_conversation() {
        let mut conv = Conversation::new("test".to_string());
        conv.push_user("Hello, world! This is a test message with some content.");
        let tokens = conv.estimated_tokens();
        assert!(
            tokens > 0,
            "estimated tokens should be > 0 for non-empty conversation"
        );
    }

    #[test]
    fn fork_at_creates_partial_conversation() {
        let mut conv = Conversation::new("test".to_string());
        let u1 = conv.push_user("First");
        conv.push_assistant(Message::assistant("Second"));
        conv.push_user("Third");

        let forked = conv.fork_at(&u1).expect("fork should succeed");
        assert_eq!(forked.len(), 1);
        assert_eq!(forked.api_messages()[0].role, Role::User);
    }

    #[test]
    fn fork_at_nonexistent_returns_none() {
        let conv = Conversation::new("test".to_string());
        assert!(conv.fork_at("nonexistent").is_none());
    }

    #[test]
    fn new_conversation_is_empty() {
        let conv = Conversation::new("my-session".to_string());
        assert!(conv.is_empty());
        assert_eq!(conv.len(), 0);
        assert_eq!(conv.session_id(), "my-session");
        assert!(conv.last_uuid().is_none());
    }

    #[test]
    fn estimated_tokens_zero_for_empty_conversation() {
        let conv = Conversation::new("empty".to_string());
        assert_eq!(conv.estimated_tokens(), 0);
    }

    #[test]
    fn push_tool_results_adds_user_message() {
        let mut conv = Conversation::new("test".to_string());
        conv.push_user("First");
        conv.push_tool_results(vec![ContentBlock::Text(
            claude_api::types::TextBlock {
                text: "tool output".to_string(),
                cache_control: None,
                citations: vec![],
            },
        )]);
        assert_eq!(conv.len(), 2);
        assert_eq!(conv.api_messages()[1].role, Role::User);
    }

    #[test]
    fn message_count_after_multiple_pushes() {
        let mut conv = Conversation::new("test".to_string());
        for i in 0..5 {
            conv.push_user(format!("message {i}"));
            conv.push_assistant(Message::assistant(format!("reply {i}")));
        }
        assert_eq!(conv.len(), 10);
    }

    #[test]
    fn alternating_user_assistant_roles() {
        let mut conv = Conversation::new("test".to_string());
        conv.push_user("q1");
        conv.push_assistant(Message::assistant("a1"));
        conv.push_user("q2");
        conv.push_assistant(Message::assistant("a2"));

        let msgs = conv.api_messages();
        assert_eq!(msgs[0].role, Role::User);
        assert_eq!(msgs[1].role, Role::Assistant);
        assert_eq!(msgs[2].role, Role::User);
        assert_eq!(msgs[3].role, Role::Assistant);
    }

    #[test]
    fn resume_from_restores_messages() {
        let mut conv = Conversation::new("original".to_string());
        conv.push_user("hello");
        conv.push_assistant(Message::assistant("hi"));
        let messages = conv.messages().to_vec();

        let resumed = Conversation::resume_from(messages, "resumed".to_string());
        assert_eq!(resumed.len(), 2);
        assert_eq!(resumed.session_id(), "resumed");
    }

    #[test]
    fn replace_messages_clears_and_replaces() {
        let mut conv = Conversation::new("test".to_string());
        conv.push_user("old message");
        assert_eq!(conv.len(), 1);

        // Replace with empty.
        conv.replace_messages(vec![]);
        assert!(conv.is_empty());
    }

    #[test]
    fn fork_at_middle_message() {
        let mut conv = Conversation::new("test".to_string());
        conv.push_user("msg1");
        let u2 = conv.push_user("msg2");
        conv.push_user("msg3");

        let forked = conv.fork_at(&u2).expect("fork at middle should work");
        assert_eq!(forked.len(), 2);
    }

    #[test]
    fn conversation_message_new_has_unique_uuids() {
        let mut conv = Conversation::new("test".to_string());
        let u1 = conv.push_user("first");
        let u2 = conv.push_user("second");
        assert_ne!(u1, u2, "each message should have a unique UUID");
    }

    #[test]
    fn synthetic_message_parent_chain() {
        let mut conv = Conversation::new("test".to_string());
        let u1 = conv.push_user("real message");
        conv.push_synthetic(Message::user("injected"));

        let msgs = conv.messages();
        assert!(msgs[0].parent_uuid.is_none());
        assert_eq!(msgs[1].parent_uuid.as_deref(), Some(u1.as_str()));
        assert!(msgs[1].is_synthetic);
    }
}
