//! Sidebar AI Chat panel with streaming output, conversation history,
//! new-chat creation, searchable model selector, and thinking level selector.

mod markdown;
mod quick_command;
#[cfg(all(test, feature = "gpui-test-support"))]
mod tests;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures::StreamExt as _;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, AppContext as _, ClipboardItem, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::select::{SearchableVec, Select, SelectEvent, SelectItem, SelectState};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, IndexPath, Selectable as _, Sizable as _,
    StyledExt as _, h_flex, v_flex,
};

use crate::ai_chat::model::{
    ChatRole, ModelChoice, ThinkingLevel, available_model_choices, preferred_provider_and_model,
};
use crate::ai_chat::store::ChatStore;
use crate::ai_chat::stream::{ChatStreamRequest, ChatTurnMessage, StreamEvent, stream_chat};
use crate::ai_providers::{ProviderStore, is_provider_configured};
use crate::i18n::Message;
use markdown::{MessageViewCache, render_message_markdown};

const SYSTEM_PROMPT: &str = "You are a concise, accurate technical assistant integrated into the Pebrel terminal workspace. Format commands, file paths, and code blocks using clean Markdown with explicit language tags.";

pub enum AiChatPanelEvent {
    OpenProviderSettings,
    ToggleFullscreen,
    ExitFullscreen,
    SendCodeToTerminal(String),
    SavedCommandAdded { name: String, group_name: Option<String> },
}

fn chat_system_prompt(cx: &App) -> String {
    let language = crate::gpui_shell::config::ui_language(cx);
    let (native, code) = quick_command::language_instruction_name(language);
    format!(
        "{SYSTEM_PROMPT} Default to replying in {native} ({code}) unless the user explicitly writes in or requests another language."
    )
}

impl EventEmitter<AiChatPanelEvent> for AiChatPanel {}

#[derive(Clone)]
struct ModelSelectItem {
    key: String,
    provider_id: String,
    provider_name: SharedString,
    model: SharedString,
    configured: bool,
}

impl ModelSelectItem {
    fn from_choice(choice: &ModelChoice) -> Self {
        Self {
            key: format!("{}\t{}", choice.provider_id, choice.model),
            provider_id: choice.provider_id.clone(),
            provider_name: choice.provider_name.clone().into(),
            model: choice.model.clone().into(),
            configured: choice.configured,
        }
    }
}

impl SelectItem for ModelSelectItem {
    type Value = String;

    fn title(&self) -> SharedString {
        SharedString::from(format!("{} · {}", self.provider_name, self.model))
    }

    fn display_title(&self) -> Option<gpui::AnyElement> {
        Some(
            h_flex()
                .w_full()
                .min_w_0()
                .gap_1p5()
                .items_center()
                .child(Icon::new(IconName::Bot).size(px(13.0)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .child(format!("{} · {}", self.provider_name, self.model)),
                )
                .into_any_element(),
        )
    }

    fn render(&self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let dot_color = if self.configured { cx.theme().success } else { muted.opacity(0.45) };
        h_flex()
            .h(px(24.0))
            .w_full()
            .min_w_0()
            .gap_2()
            .items_center()
            .child(div().size(px(6.0)).rounded_full().bg(dot_color).flex_shrink_0())
            .child(div().flex_1().min_w_0().truncate().text_xs().child(self.model.clone()))
            .child(
                div()
                    .max_w(px(96.0))
                    .flex_shrink_0()
                    .truncate()
                    .text_xs()
                    .text_color(muted)
                    .child(self.provider_name.clone()),
            )
    }

    fn value(&self) -> &Self::Value {
        &self.key
    }

    fn matches(&self, query: &str) -> bool {
        let needle = query.trim().to_lowercase();
        needle.is_empty()
            || self.model.to_lowercase().contains(&needle)
            || self.provider_name.to_lowercase().contains(&needle)
            || self.provider_id.to_lowercase().contains(&needle)
    }
}

struct ActiveStream {
    session_id: String,
    message_id: String,
    cancel: Arc<AtomicBool>,
    _task: Task<()>,
}

pub struct AiChatPanel {
    focus_handle: FocusHandle,
    store_path: PathBuf,
    store: ChatStore,
    provider_store: ProviderStore,
    selected_provider_id: String,
    selected_model: String,
    thinking: ThinkingLevel,
    show_history: bool,
    fullscreen: bool,
    model_select: Entity<SelectState<SearchableVec<ModelSelectItem>>>,
    syncing_model_select: bool,
    composer_input: Entity<InputState>,
    scroll_handle: ScrollHandle,
    message_views: HashMap<String, MessageViewCache>,
    streaming: Option<ActiveStream>,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for AiChatPanel {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl AiChatPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::with_stores(
            ChatStore::store_path(),
            ChatStore::load(),
            crate::ai_providers::load(),
            window,
            cx,
        )
    }

    pub(crate) fn with_stores(
        store_path: PathBuf,
        mut store: ChatStore,
        provider_store: ProviderStore,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let language = crate::gpui_shell::config::ui_language(cx);
        let (default_provider_id, default_model) = preferred_provider_and_model(&provider_store)
            .map_or_else(
                || (provider_store.active_id.clone(), String::new()),
                |(provider, model)| (provider.id, model),
            );
        store.ensure_active_session(&default_provider_id, &default_model, ThinkingLevel::Medium);

        let (selected_provider_id, selected_model, thinking) = store
            .active_session()
            .map(|session| {
                let pid = if session.provider_id.is_empty() {
                    default_provider_id.clone()
                } else {
                    session.provider_id.clone()
                };
                let mdl = if session.model.is_empty() {
                    default_model.clone()
                } else {
                    session.model.clone()
                };
                (pid, mdl, session.thinking)
            })
            .unwrap_or((default_provider_id, default_model, ThinkingLevel::Medium));

        let (items, selected_row) =
            build_select_items(&provider_store, &selected_provider_id, &selected_model);
        let model_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(items),
                selected_row.map(|row| IndexPath::default().row(row)),
                window,
                cx,
            )
            .searchable(true)
        });

        let mut subscriptions = Vec::new();
        subscriptions.push(cx.subscribe_in(
            &model_select,
            window,
            |this: &mut Self,
             _,
             event: &SelectEvent<SearchableVec<ModelSelectItem>>,
             _,
             cx: &mut Context<Self>| {
                if this.syncing_model_select {
                    return;
                }
                if let SelectEvent::Confirm(Some(key)) = event {
                    if let Some((provider_id, model)) = key.split_once('\t') {
                        this.apply_model_selection(provider_id.to_owned(), model.to_owned(), cx);
                    }
                }
            },
        ));

        let composer_input = cx.new(|cx| {
            InputState::new(window, cx)
                .multi_line(true)
                .submit_on_enter(true)
                .soft_wrap(true)
                .placeholder(language.text(Message::AiChatInputPlaceholder))
        });
        subscriptions.push(cx.subscribe_in(
            &composer_input,
            window,
            |this: &mut Self, _, event: &InputEvent, window, cx: &mut Context<Self>| match event {
                InputEvent::PressEnter { shift: false, .. } => this.send_prompt(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {},
            },
        ));

        Self {
            focus_handle: cx.focus_handle(),
            store_path,
            store,
            provider_store,
            selected_provider_id,
            selected_model,
            thinking,
            show_history: false,
            fullscreen: false,
            model_select,
            syncing_model_select: false,
            composer_input,
            scroll_handle: ScrollHandle::new(),
            message_views: HashMap::new(),
            streaming: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn focus_composer(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.composer_input.update(cx, |input, cx| input.focus(window, cx));
    }

    pub fn set_fullscreen(&mut self, fullscreen: bool, cx: &mut Context<Self>) {
        if self.fullscreen != fullscreen {
            self.fullscreen = fullscreen;
            cx.notify();
        }
    }

    pub fn refresh_providers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_with_provider_store(crate::ai_providers::load(), window, cx);
    }

    pub(crate) fn refresh_with_provider_store(
        &mut self,
        provider_store: ProviderStore,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.provider_store = provider_store;
        let language = crate::gpui_shell::config::ui_language(cx);
        self.composer_input.update(cx, |input, cx| {
            input.set_placeholder(language.text(Message::AiChatInputPlaceholder), window, cx);
        });

        let still_valid = self.provider_store.providers.iter().any(|provider| {
            provider.enabled
                && provider.id == self.selected_provider_id
                && (provider.available_models().iter().any(|m| m == &self.selected_model)
                    || provider.model == self.selected_model)
        });
        if !still_valid {
            if let Some((provider, model)) = preferred_provider_and_model(&self.provider_store) {
                self.selected_provider_id = provider.id;
                self.selected_model = model;
            }
        }
        self.sync_model_select_widget(window, cx);
        cx.notify();
    }

    fn sync_model_select_widget(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (items, selected_row) = build_select_items(
            &self.provider_store,
            &self.selected_provider_id,
            &self.selected_model,
        );
        self.syncing_model_select = true;
        self.model_select.update(cx, |state, cx| {
            state.set_items(SearchableVec::new(items), window, cx);
            state.set_selected_index(
                selected_row.map(|row| IndexPath::default().row(row)),
                window,
                cx,
            );
        });
        self.syncing_model_select = false;
    }

    fn apply_model_selection(
        &mut self,
        provider_id: String,
        model: String,
        cx: &mut Context<Self>,
    ) {
        self.selected_provider_id = provider_id.clone();
        self.selected_model = model.clone();
        if let Some(session) = self.store.active_session_mut() {
            session.provider_id = provider_id;
            session.model = model;
            let _ = self.store.save_to(&self.store_path);
        }
        cx.notify();
    }

    pub fn set_thinking_level(&mut self, thinking: ThinkingLevel, cx: &mut Context<Self>) {
        self.thinking = thinking;
        if let Some(session) = self.store.active_session_mut() {
            session.thinking = thinking;
            let _ = self.store.save_to(&self.store_path);
        }
        cx.notify();
    }

    pub fn new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_streaming(cx);
        self.show_history = false;
        self.store.create_session(
            self.selected_provider_id.clone(),
            self.selected_model.clone(),
            self.thinking,
        );
        let _ = self.store.save_to(&self.store_path);
        self.focus_composer(window, cx);
        cx.notify();
    }

    pub fn select_session(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.store.select_session(id) {
            self.show_history = false;
            if let Some(session) = self.store.active_session() {
                if !session.provider_id.is_empty() {
                    self.selected_provider_id = session.provider_id.clone();
                }
                if !session.model.is_empty() {
                    self.selected_model = session.model.clone();
                }
                self.thinking = session.thinking;
            }
            self.sync_model_select_widget(window, cx);
            let _ = self.store.save_to(&self.store_path);
            cx.notify();
        }
    }

    pub fn delete_session(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.streaming.as_ref().is_some_and(|active| active.session_id == id) {
            self.stop_streaming(cx);
        }
        if self.store.delete_session(
            id,
            &self.selected_provider_id,
            &self.selected_model,
            self.thinking,
        ) {
            self.sync_model_select_widget(window, cx);
            let _ = self.store.save_to(&self.store_path);
            cx.notify();
        }
    }

    pub fn stop_streaming(&mut self, cx: &mut Context<Self>) {
        if let Some(active) = self.streaming.take() {
            active.cancel.store(true, Ordering::Relaxed);
            self.store.finish_turn(&active.session_id, &active.message_id, true, None);
            let _ = self.store.save_to(&self.store_path);
            if let Some(cache) = self.message_views.get_mut(&active.message_id) {
                let final_text = self
                    .store
                    .sessions
                    .iter()
                    .find(|s| s.id == active.session_id)
                    .and_then(|s| s.messages.iter().find(|m| m.id == active.message_id))
                    .map(|m| m.content.clone())
                    .unwrap_or_default();
                cache.sync(&final_text, false, cx);
            }
            cx.notify();
        }
    }

    fn has_configured_provider(&self) -> bool {
        self.provider_store.providers.iter().any(is_provider_configured)
    }

    pub fn ask_prompt(&mut self, prompt: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.streaming.is_some() {
            self.stop_streaming(cx);
        }
        self.composer_input.update(cx, |input, cx| input.set_value(prompt, window, cx));
        self.send_prompt(window, cx);
    }

    pub fn send_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.streaming.is_some() {
            return;
        }
        let prompt = self.composer_input.read(cx).value().trim().to_owned();
        if prompt.is_empty() {
            return;
        }
        let provider = self
            .provider_store
            .providers
            .iter()
            .find(|p| p.id == self.selected_provider_id && p.enabled)
            .cloned()
            .or_else(|| preferred_provider_and_model(&self.provider_store).map(|(p, _)| p));
        let Some(provider) = provider else {
            cx.emit(AiChatPanelEvent::OpenProviderSettings);
            return;
        };
        if !is_provider_configured(&provider) {
            cx.emit(AiChatPanelEvent::OpenProviderSettings);
            return;
        }
        let model = if self.selected_model.trim().is_empty() {
            provider.model.clone()
        } else {
            self.selected_model.clone()
        };
        if model.trim().is_empty() {
            cx.emit(AiChatPanelEvent::OpenProviderSettings);
            return;
        }

        self.composer_input.update(cx, |input, cx| input.set_value("", window, cx));
        self.show_history = false;

        let (session_id, assistant_id) =
            self.store.begin_turn(prompt, provider.id.clone(), model.clone(), self.thinking);
        let _ = self.store.save_to(&self.store_path);

        let history: Vec<ChatTurnMessage> = self
            .store
            .active_session()
            .map(|session| {
                session
                    .messages
                    .iter()
                    .filter(|msg| msg.id != assistant_id && !msg.content.trim().is_empty())
                    .map(|msg| ChatTurnMessage { role: msg.role, content: msg.content.clone() })
                    .collect()
            })
            .unwrap_or_default();

        let request = ChatStreamRequest {
            provider,
            model,
            thinking: self.thinking,
            system_prompt: Some(chat_system_prompt(cx)),
            messages: history,
            max_tokens: None,
            temperature: None,
            timeout: Duration::from_secs(120),
        };

        let cancel = Arc::new(AtomicBool::new(false));
        let thread_cancel = Arc::clone(&cancel);
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<StreamEvent>();

        let _ = std::thread::Builder::new().name("pebrel-ai-chat".into()).spawn(move || {
            stream_chat(&request, &thread_cancel, |event| tx.unbounded_send(event).is_ok());
        });

        let sid = session_id.clone();
        let mid = assistant_id.clone();
        let task = cx.spawn(async move |this, cx| {
            while let Some(event) = rx.next().await {
                let keep_going = this
                    .update(cx, |panel, cx| panel.handle_stream_event(&sid, &mid, event, cx))
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        });

        self.streaming =
            Some(ActiveStream { session_id, message_id: assistant_id, cancel, _task: task });
        self.scroll_handle.scroll_to_bottom();
        cx.notify();
    }

    fn handle_stream_event(
        &mut self,
        session_id: &str,
        message_id: &str,
        event: StreamEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let is_current = self
            .streaming
            .as_ref()
            .is_some_and(|s| s.session_id == session_id && s.message_id == message_id);
        if !is_current {
            return false;
        }
        match event {
            StreamEvent::ContentDelta(chunk) => {
                self.store.append_delta(session_id, message_id, &chunk, "");
                self.sync_streaming_view(session_id, message_id, true, cx);
                self.scroll_handle.scroll_to_bottom();
                cx.notify();
                true
            },
            StreamEvent::ReasoningDelta(chunk) => {
                self.store.append_delta(session_id, message_id, "", &chunk);
                self.scroll_handle.scroll_to_bottom();
                cx.notify();
                true
            },
            StreamEvent::Done => {
                self.streaming = None;
                self.store.finish_turn(session_id, message_id, false, None);
                self.sync_streaming_view(session_id, message_id, false, cx);
                let _ = self.store.save_to(&self.store_path);
                cx.notify();
                false
            },
            StreamEvent::Stopped => {
                self.streaming = None;
                self.store.finish_turn(session_id, message_id, true, None);
                self.sync_streaming_view(session_id, message_id, false, cx);
                let _ = self.store.save_to(&self.store_path);
                cx.notify();
                false
            },
            StreamEvent::Error(err) => {
                self.streaming = None;
                self.store.finish_turn(session_id, message_id, false, Some(err));
                self.sync_streaming_view(session_id, message_id, false, cx);
                let _ = self.store.save_to(&self.store_path);
                cx.notify();
                false
            },
        }
    }

    pub(super) fn emit_send_code_to_terminal(&mut self, code: String, cx: &mut Context<Self>) {
        let trimmed = code.trim().to_owned();
        if !trimmed.is_empty() {
            cx.emit(AiChatPanelEvent::SendCodeToTerminal(trimmed));
        }
    }

    pub(super) fn quick_add_code_to_commands(
        &mut self,
        code: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let trimmed = code.trim().to_owned();
        if trimmed.is_empty() {
            return;
        }
        let ui_language = crate::gpui_shell::config::ui_language(cx);
        let provider_and_model = self
            .provider_store
            .providers
            .iter()
            .find(|p| p.id == self.selected_provider_id)
            .cloned()
            .or_else(|| {
                self.provider_store.providers.iter().find(|p| is_provider_configured(p)).cloned()
            })
            .map(|provider| {
                let model = if self.selected_model.trim().is_empty() {
                    provider.model.clone()
                } else {
                    self.selected_model.clone()
                };
                (provider, model)
            });

        crate::gpui_shell::toast::toast(
            window,
            cx,
            crate::display::ToastKind::Info,
            ui_language.text(Message::AiChatAddingToCommands),
        );

        let (tx, rx) = futures::channel::oneshot::channel();
        let _ = std::thread::Builder::new().name("pebrel-ai-cmd-save".into()).spawn(move || {
            let result =
                quick_command::classify_and_save_command(provider_and_model, trimmed, ui_language);
            let _ = tx.send(result);
        });

        cx.spawn_in(window, async move |this, cx| {
            let Ok(result) = rx.await else {
                return;
            };
            let _ = this.update_in(cx, |_panel, window, cx| match result {
                Ok(saved) => {
                    cx.emit(AiChatPanelEvent::SavedCommandAdded {
                        name: saved.name,
                        group_name: saved.group_name,
                    });
                },
                Err(error) => {
                    let language = crate::gpui_shell::config::ui_language(cx);
                    crate::gpui_shell::toast::toast(
                        window,
                        cx,
                        crate::display::ToastKind::Warning,
                        language.format(Message::AiChatAddToCommandsFailed, &[("error", &error)]),
                    );
                },
            });
        })
        .detach();
    }

    fn sync_streaming_view(
        &mut self,
        session_id: &str,
        message_id: &str,
        is_streaming: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(content) = self
            .store
            .sessions
            .iter()
            .find(|s| s.id == session_id)
            .and_then(|s| s.messages.iter().find(|m| m.id == message_id))
            .map(|m| m.content.clone())
        else {
            return;
        };
        if let Some(cache) = self.message_views.get_mut(message_id) {
            cache.sync(&content, is_streaming, cx);
        } else {
            self.message_views.insert(
                message_id.to_owned(),
                MessageViewCache::new(
                    message_id,
                    &content,
                    is_streaming,
                    cx.entity().downgrade(),
                    cx,
                ),
            );
        }
    }

    fn render_controls_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let language = crate::gpui_shell::config::ui_language(cx);
        let theme = cx.theme();
        let show_history = self.show_history;

        let top_actions = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_1()
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .child(
                        Button::new("ai-chat-new")
                            .debug_selector(|| "ai-chat-new".to_owned())
                            .ghost()
                            .small()
                            .icon(Icon::new(IconName::Plus).size(px(14.0)))
                            .label(language.text(Message::AiChatNewChat))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.new_chat(window, cx);
                            })),
                    )
                    .child(
                        Button::new("ai-chat-history-toggle")
                            .debug_selector(|| "ai-chat-history-toggle".to_owned())
                            .ghost()
                            .small()
                            .selected(show_history)
                            .icon(Icon::new(IconName::Inbox).size(px(14.0)))
                            .label(if show_history {
                                language.text(Message::AiChatBackToChat)
                            } else {
                                language.text(Message::AiChatHistory)
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_history = !this.show_history;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .child(
                        Button::new("ai-chat-fullscreen-toggle")
                            .debug_selector(|| "ai-chat-fullscreen-toggle".to_owned())
                            .ghost()
                            .size(px(28.0))
                            .icon(
                                Icon::new(if self.fullscreen {
                                    IconName::Minimize
                                } else {
                                    IconName::Maximize
                                })
                                .size(px(14.0)),
                            )
                            .tooltip(language.text(if self.fullscreen {
                                Message::EditorExitFullscreen
                            } else {
                                Message::EditorFullscreen
                            }))
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(AiChatPanelEvent::ToggleFullscreen);
                            })),
                    )
                    .child(
                        Button::new("ai-chat-open-settings")
                            .debug_selector(|| "ai-chat-open-settings".to_owned())
                            .ghost()
                            .size(px(28.0))
                            .icon(Icon::new(IconName::Settings).size(px(14.0)))
                            .tooltip(language.text(Message::AiChatConfigureProviders))
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(AiChatPanelEvent::OpenProviderSettings);
                            })),
                    ),
            );

        v_flex()
            .w_full()
            .flex_shrink_0()
            .px_2p5()
            .py_2()
            .border_b_1()
            .border_color(theme.border)
            .child(top_actions)
    }

    fn render_history_list(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let language = crate::gpui_shell::config::ui_language(cx);
        let theme = cx.theme();
        let active_id = self.store.active_session_id.clone();

        if self.store.sessions.is_empty() {
            return v_flex()
                .w_full()
                .p_4()
                .items_center()
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(language.text(Message::AiChatNoHistory)),
                )
                .into_any_element();
        }

        let rows = self.store.sessions.iter().map(|session| {
            let sid = session.id.clone();
            let delete_sid = session.id.clone();
            let selected = session.id == active_id;
            let title: SharedString = if session.title.trim().is_empty() {
                language.text(Message::AiChatUntitled).into()
            } else {
                session.title.clone().into()
            };
            let count_str = session.messages.len().to_string();
            let meta = format!(
                "{} · {}",
                if session.model.is_empty() { "-" } else { &session.model },
                language.format(Message::AiChatMessagesCount, &[("count", &count_str)])
            );
            let row_id = SharedString::from(format!("ai-chat-session-{}", session.id));
            let row_sel = format!("ai-chat-session-{}", session.id);
            let del_id = SharedString::from(format!("ai-chat-delete-{}", session.id));
            let hover_group = SharedString::from(format!("ai-chat-hist-{}", session.id));

            h_flex()
                .id(row_id)
                .debug_selector(move || row_sel.clone())
                .group(hover_group.clone())
                .w_full()
                .px_2p5()
                .py_2()
                .gap_2()
                .items_center()
                .rounded_md()
                .cursor_pointer()
                .when(selected, |el| el.bg(theme.list_active))
                .when(!selected, |el| el.hover(|s| s.bg(theme.list_hover)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.select_session(&sid, window, cx);
                }))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(div().text_sm().truncate().child(title))
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .truncate()
                                .child(meta),
                        ),
                )
                .child(
                    Button::new(del_id)
                        .ghost()
                        .size(px(32.0))
                        .flex_shrink_0()
                        .icon(Icon::new(IconName::Delete).size(px(14.0)))
                        .tooltip(language.text(Message::AiChatDeleteChat))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.delete_session(&delete_sid, window, cx);
                        })),
                )
        });

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .w_full()
                    .when(self.fullscreen, |col| col.max_w(px(920.0)).mx_auto())
                    .p_2()
                    .gap_1()
                    .children(rows),
            )
            .into_any_element()
    }

    fn render_messages(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let language = crate::gpui_shell::config::ui_language(cx);
        let muted_fg = cx.theme().muted_foreground;
        let streaming_msg_id = self.streaming.as_ref().map(|s| s.message_id.clone());
        let messages =
            self.store.active_session().map(|session| session.messages.clone()).unwrap_or_default();

        if messages.is_empty() {
            let configured = self.has_configured_provider();
            return div()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scrollbar()
                .child(
                    v_flex()
                        .w_full()
                        .when(self.fullscreen, |col| col.max_w(px(920.0)).mx_auto())
                        .p_4()
                        .gap_3()
                        .items_start()
                        .child(div().text_sm().text_color(muted_fg).child(if configured {
                            language.text(Message::AiChatEmptyHint)
                        } else {
                            language.text(Message::AiChatNoProvider)
                        }))
                        .when(!configured, |col| {
                            col.child(
                                Button::new("ai-chat-empty-open-settings")
                                    .debug_selector(|| "ai-chat-empty-open-settings".to_owned())
                                    .primary()
                                    .small()
                                    .icon(Icon::new(IconName::Settings).size(px(14.0)))
                                    .label(language.text(Message::AiChatOpenSettings))
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.emit(AiChatPanelEvent::OpenProviderSettings);
                                    })),
                            )
                        }),
                )
                .into_any_element();
        }

        for msg in &messages {
            if msg.role == ChatRole::Assistant {
                let is_streaming = streaming_msg_id.as_deref() == Some(msg.id.as_str());
                if let Some(cache) = self.message_views.get_mut(&msg.id) {
                    cache.sync(&msg.content, is_streaming, cx);
                } else {
                    self.message_views.insert(
                        msg.id.clone(),
                        MessageViewCache::new(
                            &msg.id,
                            &msg.content,
                            is_streaming,
                            cx.entity().downgrade(),
                            cx,
                        ),
                    );
                }
            }
        }

        let secondary_bg = cx.theme().secondary.opacity(0.65);
        let border_color = cx.theme().border.opacity(0.8);
        let card_bg = cx.theme().background;
        let reasoning_bg = cx.theme().muted.opacity(0.65);
        let danger_fg = cx.theme().danger;
        let danger_bg = danger_fg.opacity(0.12);

        let rendered_cards: Vec<gpui::AnyElement> = messages
            .into_iter()
            .map(|msg| {
                let is_streaming = streaming_msg_id.as_deref() == Some(msg.id.as_str());
                match msg.role {
                    ChatRole::User => v_flex()
                        .w_full()
                        .gap_1()
                        .px_3()
                        .py_2()
                        .rounded_md()
                        .bg(secondary_bg)
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(muted_fg)
                                .child(language.text(Message::AiChatYou)),
                        )
                        .child(div().w_full().min_w_0().text_sm().child(msg.content))
                        .into_any_element(),
                    ChatRole::Assistant => {
                        let Some(cache) = self.message_views.get(&msg.id) else {
                            return div().into_any_element();
                        };
                        let copied = cache.reply_copy_feedback.read(cx).is_copied();
                        let reply_feedback = cache.reply_copy_feedback.clone();
                        let reply_source = msg.content.clone();
                        let reasoning_expanded = cache.reasoning_expanded;
                        let msg_id_toggle = msg.id.clone();
                        let header_title = if msg.model.is_empty() {
                            language.text(Message::AiChatAssistant).to_owned()
                        } else {
                            format!("{} · {}", language.text(Message::AiChatAssistant), msg.model)
                        };
                        let copy_id = SharedString::from(format!("ai-chat-copy-reply-{}", msg.id));
                        let copy_sel = format!("ai-chat-copy-reply-{}", msg.id);
                        let reason_id = SharedString::from(format!("ai-chat-reasoning-{}", msg.id));
                        let markdown_el = render_message_markdown(cache, cx);

                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap_2()
                            .px_3()
                            .py_2p5()
                            .rounded_md()
                            .border_1()
                            .border_color(border_color)
                            .bg(card_bg)
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(muted_fg)
                                            .child(header_title),
                                    )
                                    .when(!reply_source.is_empty(), |row| {
                                        row.child(
                                            Button::new(copy_id)
                                                .debug_selector(move || copy_sel.clone())
                                                .ghost()
                                                .size(px(28.0))
                                                .icon(
                                                    Icon::new(if copied {
                                                        IconName::Check
                                                    } else {
                                                        IconName::Copy
                                                    })
                                                    .size(px(13.0)),
                                                )
                                                .tooltip(if copied {
                                                    language.text(Message::AiChatCopied)
                                                } else {
                                                    language.text(Message::AiChatCopyReply)
                                                })
                                                .on_click(move |_, _, cx| {
                                                    cx.write_to_clipboard(
                                                        ClipboardItem::new_string(
                                                            reply_source.clone(),
                                                        ),
                                                    );
                                                    reply_feedback.update(cx, |fb, cx| {
                                                        fb.mark_copied(cx);
                                                    });
                                                }),
                                        )
                                    }),
                            )
                            .when(!msg.reasoning.trim().is_empty(), |card| {
                                let reasoning_body = msg.reasoning.clone();
                                card.child(
                                    v_flex()
                                        .w_full()
                                        .min_w_0()
                                        .rounded_sm()
                                        .bg(reasoning_bg)
                                        .px_2p5()
                                        .py_1p5()
                                        .gap_1()
                                        .child(
                                            h_flex()
                                                .id(reason_id)
                                                .w_full()
                                                .gap_1p5()
                                                .items_center()
                                                .cursor_pointer()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    if let Some(entry) =
                                                        this.message_views.get_mut(&msg_id_toggle)
                                                    {
                                                        entry.reasoning_expanded =
                                                            !entry.reasoning_expanded;
                                                        cx.notify();
                                                    }
                                                }))
                                                .child(
                                                    Icon::new(if reasoning_expanded {
                                                        IconName::ChevronDown
                                                    } else {
                                                        IconName::ChevronRight
                                                    })
                                                    .size(px(12.0))
                                                    .text_color(muted_fg),
                                                )
                                                .child(div().text_xs().text_color(muted_fg).child(
                                                    language.text(Message::AiChatReasoningProcess),
                                                )),
                                        )
                                        .when(reasoning_expanded, |box_el| {
                                            box_el.child(
                                                div()
                                                    .w_full()
                                                    .min_w_0()
                                                    .text_xs()
                                                    .text_color(muted_fg)
                                                    .child(reasoning_body),
                                            )
                                        }),
                                )
                            })
                            .when(!msg.content.is_empty(), |card| {
                                card.child(div().w_full().min_w_0().child(markdown_el))
                            })
                            .when(is_streaming, |card| {
                                card.child(
                                    div()
                                        .text_xs()
                                        .text_color(muted_fg)
                                        .child(language.text(Message::AiChatGenerating)),
                                )
                            })
                            .when(msg.stopped && !is_streaming, |card| {
                                card.child(
                                    div()
                                        .text_xs()
                                        .text_color(muted_fg)
                                        .child(language.text(Message::AiChatStopped)),
                                )
                            })
                            .when_some(msg.error, |card, err| {
                                card.child(
                                    div()
                                        .w_full()
                                        .px_2()
                                        .py_1p5()
                                        .rounded_sm()
                                        .bg(danger_bg)
                                        .text_xs()
                                        .text_color(danger_fg)
                                        .child(err),
                                )
                            })
                            .into_any_element()
                    },
                }
            })
            .collect();

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .relative()
            .child(
                div()
                    .id("ai-chat-messages-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll_handle)
                    .child(
                        v_flex()
                            .w_full()
                            .when(self.fullscreen, |col| {
                                col.max_w(px(920.0)).mx_auto().px_6().py_4()
                            })
                            .when(!self.fullscreen, |col| col.p_2p5())
                            .gap_2p5()
                            .children(rendered_cards),
                    ),
            )
            .child(gpui_component::scroll::Scrollbar::vertical(&self.scroll_handle))
            .into_any_element()
    }

    fn render_composer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let language = crate::gpui_shell::config::ui_language(cx);
        let theme = cx.theme();
        let is_streaming = self.streaming.is_some();
        let prompt_empty = self.composer_input.read(cx).value().trim().is_empty();

        let model_row = div().w_full().h(px(30.0)).child(
            Select::new(&self.model_select)
                .small()
                .placeholder(language.text(Message::AiChatSelectModel))
                .search_placeholder(language.text(Message::AiChatSearchModel)),
        );

        let current_thinking = self.thinking;
        let thinking_pills = ThinkingLevel::ALL.into_iter().map(|level| {
            let active = level == current_thinking;
            let pill_id = SharedString::from(format!("ai-chat-thinking-{}", level.as_str()));
            let selector = format!("ai-chat-thinking-{}", level.as_str());
            div()
                .id(pill_id)
                .debug_selector(move || selector.clone())
                .h(px(22.0))
                .px_1p5()
                .rounded_sm()
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .when(active, |el| el.bg(theme.secondary).text_color(theme.foreground))
                .when(!active, |el| {
                    el.text_color(theme.muted_foreground)
                        .hover(|s| s.bg(theme.list_hover).text_color(theme.foreground))
                })
                .child(level.label(language))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_thinking_level(level, cx);
                }))
        });

        let thinking_group = h_flex()
            .items_center()
            .gap_1p5()
            .flex_shrink_0()
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .flex_shrink_0()
                    .child(language.text(Message::AiChatThinking)),
            )
            .child(
                h_flex()
                    .gap(px(2.0))
                    .p(px(2.0))
                    .rounded_md()
                    .border_1()
                    .border_color(theme.border.opacity(0.7))
                    .children(thinking_pills),
            );

        let composer_height = if self.fullscreen { px(96.0) } else { px(76.0) };
        div().w_full().flex_shrink_0().border_t_1().border_color(theme.border).child(
            v_flex()
                .w_full()
                .when(self.fullscreen, |col| col.max_w(px(920.0)).mx_auto().px_6().py_3())
                .when(!self.fullscreen, |col| col.p_2p5())
                .gap_2()
                .child(
                    div()
                        .w_full()
                        .h(composer_height)
                        .debug_selector(|| "ai-chat-composer-input".to_owned())
                        .child(Input::new(&self.composer_input).h_full()),
                )
                .child(model_row)
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(thinking_group)
                        .child(if is_streaming {
                            Button::new("ai-chat-stop")
                                .debug_selector(|| "ai-chat-stop".to_owned())
                                .danger()
                                .small()
                                .label(language.text(Message::AiChatStop))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.stop_streaming(cx);
                                }))
                        } else {
                            Button::new("ai-chat-send")
                                .debug_selector(|| "ai-chat-send".to_owned())
                                .primary()
                                .small()
                                .disabled(prompt_empty)
                                .icon(Icon::new(IconName::ArrowUp).size(px(14.0)))
                                .label(language.text(Message::AiChatSend))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.send_prompt(window, cx);
                                }))
                        }),
                ),
        )
    }
}

impl Render for AiChatPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body =
            if self.show_history { self.render_history_list(cx) } else { self.render_messages(cx) };
        v_flex()
            .id("ai-chat-panel")
            .debug_selector(|| "ai-chat-panel".to_owned())
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if this.fullscreen
                    && event.keystroke.modifiers == gpui::Modifiers::default()
                    && event.keystroke.key == "escape"
                {
                    cx.emit(AiChatPanelEvent::ExitFullscreen);
                    cx.stop_propagation();
                }
            }))
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .child(self.render_controls_bar(cx))
            .child(body)
            .when(!self.show_history, |panel| panel.child(self.render_composer(cx)))
    }
}

fn build_select_items(
    provider_store: &ProviderStore,
    selected_provider_id: &str,
    selected_model: &str,
) -> (Vec<ModelSelectItem>, Option<usize>) {
    let mut items: Vec<ModelSelectItem> =
        available_model_choices(provider_store).iter().map(ModelSelectItem::from_choice).collect();
    if !selected_provider_id.is_empty()
        && !selected_model.is_empty()
        && !items.iter().any(|item| {
            item.provider_id == selected_provider_id && item.model.as_ref() == selected_model
        })
    {
        let provider_name = provider_store
            .providers
            .iter()
            .find(|p| p.id == selected_provider_id)
            .map_or_else(|| selected_provider_id.to_owned(), |p| p.name.clone());
        items.insert(
            0,
            ModelSelectItem {
                key: format!("{selected_provider_id}\t{selected_model}"),
                provider_id: selected_provider_id.to_owned(),
                provider_name: provider_name.into(),
                model: selected_model.to_owned().into(),
                configured: true,
            },
        );
    }
    let selected = items
        .iter()
        .position(|item| {
            item.provider_id == selected_provider_id && item.model.as_ref() == selected_model
        })
        .or_else(|| (!items.is_empty()).then_some(0));
    (items, selected)
}
