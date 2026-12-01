//! Durable bounded store for sidebar AI conversation history.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use super::model::{ChatMessage, ChatRole, ChatSession, ThinkingLevel, derive_session_title};

const STORE_FILE: &str = "pebrel_ai_chats.json";
pub const MAX_SESSIONS: usize = 100;
pub const MAX_MESSAGES_PER_SESSION: usize = 200;
pub const MAX_TEXT_BYTES: usize = 128 * 1024;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatStore {
    #[serde(default)]
    pub active_session_id: String,
    #[serde(default)]
    pub sessions: Vec<ChatSession>,
}

fn now_epoch_seconds() -> i64 {
    chrono::Utc::now().timestamp()
}

fn next_unique_id(prefix: &str) -> String {
    let millis = chrono::Utc::now().timestamp_millis();
    let seq = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}-{millis}-{seq}")
}

fn truncate_utf8(value: &mut String, max_bytes: usize) {
    if value.len() <= max_bytes {
        return;
    }
    let mut boundary = max_bytes;
    while boundary > 0 && !value.is_char_boundary(boundary) {
        boundary -= 1;
    }
    value.truncate(boundary);
}

impl ChatStore {
    pub fn store_path() -> PathBuf {
        crate::platform::dirs::data_dir().join(STORE_FILE)
    }

    pub fn load() -> Self {
        Self::load_from(&Self::store_path())
    }

    pub fn load_from(path: &Path) -> Self {
        let mut store: Self = std::fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        store.normalize();
        store
    }

    pub fn save(&self) -> io::Result<()> {
        self.save_to(&Self::store_path())
    }

    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        let _lock = crate::atomic_file::try_lock(path)?;
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        crate::atomic_file::write(path, &bytes)
    }

    pub fn normalize(&mut self) {
        for session in &mut self.sessions {
            truncate_utf8(&mut session.title, 256);
            if session.messages.len() > MAX_MESSAGES_PER_SESSION {
                let drop_count = session.messages.len() - MAX_MESSAGES_PER_SESSION;
                session.messages.drain(0..drop_count);
            }
            for message in &mut session.messages {
                truncate_utf8(&mut message.content, MAX_TEXT_BYTES);
                truncate_utf8(&mut message.reasoning, MAX_TEXT_BYTES);
            }
        }
        self.sessions.sort_by(|left, right| right.updated_at.cmp(&left.updated_at));
        if self.sessions.len() > MAX_SESSIONS {
            self.sessions.truncate(MAX_SESSIONS);
        }
        let has_active = self.sessions.iter().any(|session| session.id == self.active_session_id);
        if !has_active {
            self.active_session_id =
                self.sessions.first().map(|session| session.id.clone()).unwrap_or_default();
        }
    }

    pub fn active_session(&self) -> Option<&ChatSession> {
        self.sessions
            .iter()
            .find(|session| session.id == self.active_session_id)
            .or_else(|| self.sessions.first())
    }

    pub fn active_session_mut(&mut self) -> Option<&mut ChatSession> {
        let active_id = self.active_session_id.clone();
        if let Some(index) = self.sessions.iter().position(|session| session.id == active_id) {
            return self.sessions.get_mut(index);
        }
        self.sessions.first_mut()
    }

    pub fn ensure_active_session(
        &mut self,
        provider_id: &str,
        model: &str,
        thinking: ThinkingLevel,
    ) -> String {
        if let Some(existing) = self.active_session() {
            let id = existing.id.clone();
            self.active_session_id = id.clone();
            return id;
        }
        self.create_session(provider_id.to_owned(), model.to_owned(), thinking)
    }

    /// Create a fresh conversation (or reuse the active one if it has no messages yet).
    pub fn create_session(
        &mut self,
        provider_id: String,
        model: String,
        thinking: ThinkingLevel,
    ) -> String {
        if let Some(index) = self
            .sessions
            .iter()
            .position(|session| session.id == self.active_session_id && session.messages.is_empty())
        {
            let now = now_epoch_seconds();
            let session = &mut self.sessions[index];
            session.provider_id = provider_id;
            session.model = model;
            session.thinking = thinking;
            session.updated_at = now;
            let id = session.id.clone();
            if index > 0 {
                let moved = self.sessions.remove(index);
                self.sessions.insert(0, moved);
            }
            return id;
        }

        let now = now_epoch_seconds();
        let id = next_unique_id("chat");
        let session = ChatSession {
            id: id.clone(),
            title: String::new(),
            created_at: now,
            updated_at: now,
            provider_id,
            model,
            thinking,
            messages: Vec::new(),
        };
        self.sessions.insert(0, session);
        if self.sessions.len() > MAX_SESSIONS {
            self.sessions.truncate(MAX_SESSIONS);
        }
        self.active_session_id = id.clone();
        id
    }

    pub fn select_session(&mut self, id: &str) -> bool {
        if self.sessions.iter().any(|session| session.id == id) {
            self.active_session_id = id.to_owned();
            true
        } else {
            false
        }
    }

    pub fn delete_session(
        &mut self,
        id: &str,
        fallback_provider: &str,
        fallback_model: &str,
        fallback_thinking: ThinkingLevel,
    ) -> bool {
        let Some(index) = self.sessions.iter().position(|session| session.id == id) else {
            return false;
        };
        self.sessions.remove(index);
        if self.sessions.is_empty() {
            self.create_session(
                fallback_provider.to_owned(),
                fallback_model.to_owned(),
                fallback_thinking,
            );
        } else if self.active_session_id == id {
            let next_index = index.min(self.sessions.len() - 1);
            self.active_session_id = self.sessions[next_index].id.clone();
        }
        true
    }

    /// Append a user message and an assistant streaming placeholder, returning
    /// `(session_id, assistant_message_id)`.
    pub fn begin_turn(
        &mut self,
        mut prompt: String,
        provider_id: String,
        model: String,
        thinking: ThinkingLevel,
    ) -> (String, String) {
        truncate_utf8(&mut prompt, MAX_TEXT_BYTES);
        let session_id = self.ensure_active_session(&provider_id, &model, thinking);
        let now = now_epoch_seconds();
        let user_id = next_unique_id("msg-u");
        let assistant_id = next_unique_id("msg-a");

        if let Some(index) = self.sessions.iter().position(|s| s.id == session_id) {
            {
                let session = &mut self.sessions[index];
                if session.title.trim().is_empty() {
                    session.title = derive_session_title(&prompt);
                }
                session.provider_id = provider_id;
                session.model = model.clone();
                session.thinking = thinking;
                session.updated_at = now;
                session.messages.push(ChatMessage {
                    id: user_id,
                    role: ChatRole::User,
                    content: prompt,
                    reasoning: String::new(),
                    model: String::new(),
                    created_at: now,
                    error: None,
                    stopped: false,
                });
                session.messages.push(ChatMessage {
                    id: assistant_id.clone(),
                    role: ChatRole::Assistant,
                    content: String::new(),
                    reasoning: String::new(),
                    model,
                    created_at: now,
                    error: None,
                    stopped: false,
                });
                if session.messages.len() > MAX_MESSAGES_PER_SESSION {
                    let overflow = session.messages.len() - MAX_MESSAGES_PER_SESSION;
                    session.messages.drain(0..overflow);
                }
            }
            if index > 0 {
                let session = self.sessions.remove(index);
                self.sessions.insert(0, session);
            }
        }
        self.active_session_id = session_id.clone();
        (session_id, assistant_id)
    }

    pub fn append_delta(
        &mut self,
        session_id: &str,
        message_id: &str,
        content_delta: &str,
        reasoning_delta: &str,
    ) -> bool {
        let Some(session) = self.sessions.iter_mut().find(|s| s.id == session_id) else {
            return false;
        };
        let Some(message) = session.messages.iter_mut().rev().find(|m| m.id == message_id) else {
            return false;
        };
        if !content_delta.is_empty() && message.content.len() < MAX_TEXT_BYTES {
            message.content.push_str(content_delta);
            truncate_utf8(&mut message.content, MAX_TEXT_BYTES);
        }
        if !reasoning_delta.is_empty() && message.reasoning.len() < MAX_TEXT_BYTES {
            message.reasoning.push_str(reasoning_delta);
            truncate_utf8(&mut message.reasoning, MAX_TEXT_BYTES);
        }
        session.updated_at = now_epoch_seconds();
        true
    }

    pub fn finish_turn(
        &mut self,
        session_id: &str,
        message_id: &str,
        stopped: bool,
        error: Option<String>,
    ) {
        let Some(session) = self.sessions.iter_mut().find(|s| s.id == session_id) else {
            return;
        };
        if let Some(message) = session.messages.iter_mut().rev().find(|m| m.id == message_id) {
            message.stopped = stopped;
            message.error = error;
        }
        session.updated_at = now_epoch_seconds();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_store_persists_sessions_and_streaming_turns_atomically() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("chats.json");

        let mut store = ChatStore::default();
        let first = store.create_session(
            "preset-openai".into(),
            "gpt-5.4-mini".into(),
            ThinkingLevel::High,
        );
        // Clicking New Chat again on an empty session reuses it instead of creating clutter.
        let reused =
            store.create_session("preset-openai".into(), "gpt-5.4".into(), ThinkingLevel::Medium);
        assert_eq!(first, reused);

        let (sid, aid) = store.begin_turn(
            "Explain how Rust lifetimes work in async closures".into(),
            "preset-openai".into(),
            "gpt-5.4".into(),
            ThinkingLevel::Medium,
        );
        assert!(store.append_delta(&sid, &aid, "Lifetimes ", "Checking borrow rules..."));
        assert!(store.append_delta(&sid, &aid, "tie references.", ""));
        store.finish_turn(&sid, &aid, false, None);
        store.save_to(&path).unwrap();

        let reloaded = ChatStore::load_from(&path);
        assert_eq!(reloaded.sessions.len(), 1);
        let active = reloaded.active_session().unwrap();
        assert!(active.title.starts_with("Explain how Rust lifetimes"));
        assert_eq!(active.messages.len(), 2);
        assert_eq!(active.messages[1].content, "Lifetimes tie references.");
        assert_eq!(active.messages[1].reasoning, "Checking borrow rules...");
    }

    #[test]
    fn deleting_last_session_recreates_clean_default_session() {
        let mut store = ChatStore::default();
        let id = store.create_session("p1".into(), "m1".into(), ThinkingLevel::Low);
        let (_, _) = store.begin_turn("hello".into(), "p1".into(), "m1".into(), ThinkingLevel::Low);
        let second = store.create_session("p1".into(), "m2".into(), ThinkingLevel::Off);
        assert_ne!(id, second);
        assert_eq!(store.sessions.len(), 2);

        assert!(store.delete_session(&second, "p1", "m1", ThinkingLevel::Medium));
        assert_eq!(store.sessions.len(), 1);
        assert_eq!(store.active_session_id, id);

        assert!(store.delete_session(&id, "p1", "m1", ThinkingLevel::Medium));
        assert_eq!(store.sessions.len(), 1);
        assert!(store.active_session().unwrap().messages.is_empty());
    }
}
