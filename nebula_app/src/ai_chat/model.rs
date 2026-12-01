//! Shared data model for sidebar AI conversations, model choices, and thinking levels.

use serde::{Deserialize, Serialize};

use crate::ai_providers::{AiProvider, ProviderStore, is_provider_configured};
use crate::i18n::Message;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThinkingLevel {
    Off,
    Low,
    #[default]
    Medium,
    High,
}

impl ThinkingLevel {
    pub const ALL: [Self; 4] = [Self::Off, Self::Low, Self::Medium, Self::High];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "off" | "none" => Some(Self::Off),
            "low" => Some(Self::Low),
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            _ => None,
        }
    }

    pub fn label(self, language: crate::display::UiLanguage) -> &'static str {
        match self {
            Self::Off => language.text(Message::AiChatThinkingOff),
            Self::Low => language.text(Message::AiChatThinkingLow),
            Self::Medium => language.text(Message::AiChatThinkingMedium),
            Self::High => language.text(Message::AiChatThinkingHigh),
        }
    }

    pub fn openai_effort(self) -> Option<&'static str> {
        match self {
            Self::Off => None,
            Self::Low => Some("low"),
            Self::Medium => Some("medium"),
            Self::High => Some("high"),
        }
    }

    pub fn anthropic_budget_tokens(self) -> Option<u32> {
        match self {
            Self::Off => None,
            Self::Low => Some(1_024),
            Self::Medium => Some(4_096),
            Self::High => Some(16_000),
        }
    }

    pub fn gemini_thinking_budget(self) -> u32 {
        match self {
            Self::Off => 0,
            Self::Low => 1_024,
            Self::Medium => 4_096,
            Self::High => 16_384,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatRole {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: String,
    pub role: ChatRole,
    pub content: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reasoning: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub stopped: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatSession {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default)]
    pub provider_id: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub thinking: ThinkingLevel,
    #[serde(default)]
    pub messages: Vec<ChatMessage>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelChoice {
    pub provider_id: String,
    pub provider_name: String,
    pub model: String,
    pub configured: bool,
}

impl ModelChoice {
    pub fn display_label(&self) -> String {
        format!("{} · {}", self.provider_name, self.model)
    }
}

/// Enumerate selectable models across enabled providers, placing configured
/// providers ahead of unconfigured presets while keeping stable relative order.
pub fn available_model_choices(store: &ProviderStore) -> Vec<ModelChoice> {
    let mut configured_choices = Vec::new();
    let mut fallback_choices = Vec::new();
    for provider in store.providers.iter().filter(|provider| provider.enabled) {
        let configured = is_provider_configured(provider);
        let provider_name = if provider.name.trim().is_empty() {
            provider.kind.label().to_owned()
        } else {
            provider.name.clone()
        };
        for model in provider.available_models() {
            let choice = ModelChoice {
                provider_id: provider.id.clone(),
                provider_name: provider_name.clone(),
                model,
                configured,
            };
            if configured {
                configured_choices.push(choice);
            } else {
                fallback_choices.push(choice);
            }
        }
    }
    configured_choices.extend(fallback_choices);
    configured_choices
}

/// Pick the best default `(provider, model)` from `ProviderStore`.
pub fn preferred_provider_and_model(store: &ProviderStore) -> Option<(AiProvider, String)> {
    let active_configured = store
        .providers
        .iter()
        .find(|provider| provider.id == store.active_id && is_provider_configured(provider));
    let any_configured = store.providers.iter().find(|provider| is_provider_configured(provider));
    let active_enabled =
        store.providers.iter().find(|provider| provider.id == store.active_id && provider.enabled);
    let any_enabled = store.providers.iter().find(|provider| provider.enabled);

    let chosen = active_configured.or(any_configured).or(active_enabled).or(any_enabled)?;
    let model = chosen
        .available_models()
        .into_iter()
        .next()
        .unwrap_or_else(|| chosen.model.trim().to_owned());
    Some((chosen.clone(), model))
}

pub fn derive_session_title(prompt: &str) -> String {
    let collapsed: String = prompt.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = collapsed.chars();
    let head: String = chars.by_ref().take(42).collect();
    if chars.next().is_some() { format!("{head}…") } else { head }
}
