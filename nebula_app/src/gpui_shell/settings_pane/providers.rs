use super::*;
use crate::ai_agents::AgentKind;
use crate::ai_providers::{AiProvider, ProviderKind};

mod brand;
mod select_trigger;
use select_trigger::ProviderSelectTrigger;

#[cfg(all(test, feature = "gpui-test-support"))]
mod interaction_tests {
    use super::*;

    #[gpui::test]
    fn provider_editor_opens_edits_key_and_clears_draft_on_close(cx: &mut gpui::TestAppContext) {
        use crate::gpui_shell::settings_fixture::{SettingsBytesGuard, lock_theme_studio};
        let _lock = lock_theme_studio();
        let _settings = SettingsBytesGuard::capture();
        cx.update(|cx| {
            gpui_component::init(cx);
            cx.set_reduce_motion(true);
            cx.set_global(crate::gpui_shell::config::Settings::load(ThemeName::Nord));
        });
        let mut pane = None;
        let (_, window) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| SettingsPane::new(window, cx));
            pane = Some(view.clone());
            gpui_component::Root::new(view, window, cx)
        });
        let pane = pane.unwrap();
        window.update(|window, cx| {
            pane.update(cx, |pane, cx| {
                pane.provider_store = crate::ai_providers::ProviderStore {
                    active_id: "ui-draft-only".into(),
                    providers: vec![AiProvider::preset(ProviderKind::Custom, "ui-draft-only")],
                    cli_active: Default::default(),
                };
                pane.select_provider("ui-draft-only".into(), window, cx);
            })
        });
        window.run_until_parked();
        window.update(|window, cx| {
            pane.update(cx, |pane, cx| {
                pane.provider_ui
                    .api_key
                    .update(cx, |input, cx| input.replace_all("draft-key", window, cx))
            })
        });
        window.run_until_parked();
        assert_eq!(
            pane.read_with(window, |pane, cx| pane
                .provider_ui
                .api_key
                .read(cx)
                .value()
                .to_string()),
            "draft-key"
        );
        window.update(|window, cx| {
            pane.update(cx, |pane, cx| pane.close_provider_editor(window, cx))
        });
        window.run_until_parked();
        pane.read_with(window, |pane, cx| {
            assert!(pane.provider_ui.editing.is_none());
            assert!(pane.provider_ui.api_key.read(cx).value().is_empty());
        });
    }
}

mod editor;
mod key;
mod view;

pub(super) struct ProviderUi {
    editing: Option<String>,
    search: Entity<InputState>,
    models: Entity<InputState>,
    api_key: Entity<InputState>,
    fetching: bool,
    sequence: u64,
    focus: FocusHandle,
    task: Option<Task<()>>,
    draft_kind: Option<ProviderKind>,
    draft_enabled: Option<bool>,
    model_picker_open: bool,
    closing: bool,
    close_generation: usize,
    close_task: Option<Task<()>>,
    brands: brand::BrandIcons,
    write_task: Option<Task<()>>,
}

impl ProviderUi {
    pub(super) fn new(window: &mut Window, cx: &mut Context<SettingsPane>) -> Self {
        Self {
            editing: None,
            search: cx.new(|cx| InputState::new(window, cx)),
            models: cx.new(|cx| InputState::new(window, cx).multi_line(true)),
            api_key: cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("API Key")),
            fetching: false,
            sequence: 0,
            focus: cx.focus_handle(),
            task: None,
            draft_kind: None,
            draft_enabled: None,
            model_picker_open: false,
            closing: false,
            close_generation: 0,
            close_task: None,
            brands: brand::BrandIcons::default(),
            write_task: None,
        }
    }

    pub(super) fn subscribe(
        &self,
        inputs: &[Entity<InputState>],
        _window: &mut Window,
        cx: &mut Context<SettingsPane>,
    ) -> Vec<Subscription> {
        let mut subscriptions =
            vec![cx.subscribe(&self.search, |_: &mut SettingsPane, _, _: &InputEvent, cx| {
                cx.notify()
            })];
        for input in inputs.iter().chain([&self.models, &self.api_key]) {
            subscriptions.push(cx.subscribe(
                input,
                |this: &mut SettingsPane, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.provider_ui.sequence = this.provider_ui.sequence.wrapping_add(1);
                        this.provider_ui.task = None;
                        this.provider_ui.fetching = false;
                        this.provider_test_seq = this.provider_test_seq.wrapping_add(1);
                        this.provider_test_running = false;
                        cx.notify();
                    }
                },
            ));
        }
        subscriptions
    }
}

impl SettingsPane {
    pub fn focus_providers_section(&mut self, cx: &mut Context<Self>) {
        self.active_section = 3;
        cx.notify();
    }

    pub(super) fn set_all_providers_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.provider_ui.write_task.is_some() || self.provider_store.providers.is_empty() {
            return;
        }
        let mut next = self.provider_store.clone();
        for provider in &mut next.providers {
            provider.enabled = enabled;
        }
        match crate::ai_providers::save(&next) {
            Ok(()) => {
                self.provider_store = next;
                self.provider_status = Some(ProviderStatus::Saved);
                cx.emit(SettingsPaneEvent::Changed);
            },
            Err(error) => self.provider_status = Some(ProviderStatus::Error(error.to_string())),
        }
        cx.notify();
    }

    pub(super) fn switch_provider(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.provider_ui.write_task.is_some() {
            return;
        }
        let mut next = self.provider_store.clone();
        let Some(provider) = next.providers.iter_mut().find(|p| p.id == id) else {
            return;
        };
        provider.enabled = true;
        next.active_id = provider.id.clone();
        match crate::ai_providers::save(&next) {
            Ok(()) => {
                self.provider_store = next;
                self.provider_status = Some(ProviderStatus::Saved);
                cx.emit(SettingsPaneEvent::Changed);
            },
            Err(error) => self.provider_status = Some(ProviderStatus::Error(error.to_string())),
        }
        cx.notify();
    }

    pub(super) fn toggle_provider_enabled(
        &mut self,
        id: &str,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        if self.provider_ui.write_task.is_some() {
            return;
        }
        let mut next = self.provider_store.clone();
        let Some(provider) = next.providers.iter_mut().find(|p| p.id == id) else {
            return;
        };
        provider.enabled = enabled;
        match crate::ai_providers::save(&next) {
            Ok(()) => {
                self.provider_store = next;
                self.provider_status = Some(ProviderStatus::Saved);
                cx.emit(SettingsPaneEvent::Changed);
            },
            Err(error) => self.provider_status = Some(ProviderStatus::Error(error.to_string())),
        }
        cx.notify();
    }

    pub(super) fn active_provider_index(&self) -> Option<usize> {
        self.provider_store
            .providers
            .iter()
            .position(|provider| Some(&provider.id) == self.provider_ui.editing.as_ref())
            .or_else(|| {
                self.provider_store
                    .providers
                    .iter()
                    .position(|p| p.id == self.provider_store.active_id)
            })
            .or_else(|| (!self.provider_store.providers.is_empty()).then_some(0))
    }

    pub(super) fn sync_provider_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.active_provider_index() else { return };
        let provider = self.provider_store.providers[index].clone();
        let draft = crate::ai_providers::ProviderMetadataDraft::from(&provider);
        let key_placeholder = if !provider.api_key_hint.is_empty() {
            provider.api_key_hint.clone()
        } else if !provider.kind.requires_api_key() {
            "Optional (local)".to_owned()
        } else {
            "API Key".to_owned()
        };
        self.provider_ui.api_key.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.set_placeholder(key_placeholder, window, cx);
        });
        self.provider_ui
            .models
            .update(cx, |input, cx| input.set_value(provider.models.join("\n"), window, cx));
        let values = [draft.name, draft.note, draft.website_url, draft.base_url, draft.model];
        for (input, value) in self.provider_inputs.iter().zip(values) {
            input.update(cx, |input, cx| input.set_value(value, window, cx));
        }
    }

    pub(super) fn select_provider(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.provider_ui.write_task.is_some() {
            return;
        }
        if self.provider_store.providers.iter().any(|provider| provider.id == id) {
            self.provider_ui.close_generation = self.provider_ui.close_generation.wrapping_add(1);
            self.provider_ui.closing = false;
            self.provider_ui.close_task = None;
            self.provider_ui.editing = Some(id);
            self.provider_ui.draft_kind = None;
            self.provider_ui.draft_enabled = None;
            self.provider_ui.model_picker_open = false;
            self.provider_ui.sequence = self.provider_ui.sequence.wrapping_add(1);
            self.provider_ui.task = None;
            self.provider_ui.fetching = false;
            self.provider_test_running = false;
            self.provider_test_seq = self.provider_test_seq.wrapping_add(1);
            self.provider_ui.focus.focus(window, cx);
            self.provider_status = None;
            self.sync_provider_inputs(window, cx);
            cx.notify();
        }
    }

    fn provider_draft(&self, cx: &Context<Self>) -> Result<AiProvider, String> {
        let index = self.active_provider_index().ok_or("No provider selected")?;
        let values: Vec<String> =
            self.provider_inputs.iter().map(|input| input.read(cx).value().to_string()).collect();
        let draft = crate::ai_providers::ProviderMetadataDraft {
            name: values[0].clone(),
            note: values[1].clone(),
            website_url: values[2].clone(),
            base_url: values[3].clone(),
            model: values[4].clone(),
            models: String::new(),
        };
        let mut snapshot = self.provider_store.providers[index].clone();
        if let Some(kind) = self.provider_ui.draft_kind {
            snapshot.kind = kind;
        }
        if let Some(enabled) = self.provider_ui.draft_enabled {
            snapshot.enabled = enabled;
        }
        crate::ai_providers::apply_metadata_draft(&mut snapshot, draft);
        if snapshot.name.is_empty() {
            snapshot.name = snapshot.kind.label().to_owned();
        }
        snapshot.models = crate::ai_providers::parse_model_list(
            self.provider_ui.models.read(cx).value().as_ref(),
        );
        Ok(snapshot)
    }

    pub(super) fn test_provider_connection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.provider_test_running || self.provider_ui.write_task.is_some() {
            return;
        }
        let provider = match self.provider_draft(cx) {
            Ok(provider) => provider,
            Err(error) => {
                self.provider_status = Some(ProviderStatus::Error(error));
                cx.notify();
                return;
            },
        };
        let id = provider.id.clone();
        self.provider_test_seq = self.provider_test_seq.wrapping_add(1);
        let seq = self.provider_test_seq;
        self.provider_test_running = true;
        self.provider_status = Some(ProviderStatus::Testing);
        let work = cx
            .background_executor()
            .spawn(async move { crate::ai_providers::test_provider(&provider) });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, _, cx| {
                if this.provider_test_seq != seq || this.provider_ui.editing.as_ref() != Some(&id) {
                    return;
                }
                this.provider_test_running = false;
                this.provider_status = Some(ProviderStatus::TestResult {
                    outcome: result.outcome,
                    elapsed_ms: result.elapsed_ms,
                });
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn save_provider_metadata(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.provider_ui.write_task.is_some() {
            return;
        }
        let mut provider = match self.provider_draft(cx) {
            Ok(provider) => provider,
            Err(error) => {
                self.provider_status = Some(ProviderStatus::Error(error));
                cx.notify();
                return;
            },
        };
        let mut store = self.provider_store.clone();
        let draft_key =
            zeroize::Zeroizing::new(self.provider_ui.api_key.read(cx).value().trim().to_owned());
        self.provider_status = Some(ProviderStatus::Notice(crate::i18n::Message::ProvidersSaving));
        let work = cx.background_executor().spawn(async move {
            let Some(index) = store.providers.iter().position(|p| p.id == provider.id) else {
                return Err(std::io::Error::other("Provider no longer exists"));
            };
            if !draft_key.is_empty() && draft_key.as_str() != provider.api_key_hint.as_str() {
                crate::ai_providers::store_provider_api_key(&mut provider, &draft_key)?;
            }
            store.providers[index] = provider;
            crate::ai_providers::save(&store)?;
            Ok(store)
        });
        let owner = cx.entity();
        self.provider_ui.write_task = Some(cx.spawn_in(window, async move |_, cx| {
            let result = work.await;
            let _ = owner.update(cx, |this, cx| {
                this.provider_ui.write_task = None;
                match result {
                    Ok(store) => {
                        this.provider_store = store;
                        this.provider_status = Some(ProviderStatus::Saved);
                        cx.emit(SettingsPaneEvent::Changed);
                    },
                    Err(error) => {
                        this.provider_status = Some(ProviderStatus::Error(error.to_string()))
                    },
                }
                cx.notify();
            });
            let _ = cx.update(|window, cx| {
                owner.update(cx, |this, cx| {
                    if matches!(this.provider_status, Some(ProviderStatus::Saved)) {
                        this.close_provider_editor(window, cx);
                    }
                });
            });
        }));
        cx.notify();
    }

    pub(super) fn add_provider_with_kind(
        &mut self,
        kind: ProviderKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.provider_ui.write_task.is_some() {
            return;
        }
        let id = crate::ai_providers::next_custom_id(&self.provider_store);
        let provider = AiProvider::preset(kind, &id);
        let mut next = self.provider_store.clone();
        next.providers.push(provider);
        match crate::ai_providers::save(&next) {
            Ok(()) => {
                self.provider_store = next;
                self.select_provider(id, window, cx);
                self.provider_status = Some(ProviderStatus::Added);
                cx.emit(SettingsPaneEvent::Changed);
            },
            Err(error) => self.provider_status = Some(ProviderStatus::Error(error.to_string())),
        }
        cx.notify();
    }

    pub(super) fn delete_provider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.active_provider_index() else { return };
        let id = self.provider_store.providers[index].id.clone();
        self.delete_provider_by_id(id, window, cx);
    }

    pub(super) fn delete_provider_by_id(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.provider_ui.write_task.is_some() {
            return;
        }
        if !self.provider_store.providers.iter().any(|provider| provider.id == id) {
            return;
        }
        let editing_same = self.provider_ui.editing.as_deref() == Some(id.as_str());
        let mut store = self.provider_store.clone();
        let work = cx.background_executor().spawn(async move {
            crate::ai_providers::remove_provider(&mut store, &id).map(|()| store)
        });
        let owner = cx.entity();
        self.provider_ui.write_task = Some(cx.spawn_in(window, async move |_, cx| {
            let result = work.await;
            let _ = owner.update(cx, |this, cx| {
                this.provider_ui.write_task = None;
                match result {
                    Ok(store) => {
                        this.provider_store = store;
                        this.provider_status = Some(ProviderStatus::Deleted);
                        cx.emit(SettingsPaneEvent::Changed);
                    },
                    Err(error) => {
                        this.provider_status = Some(ProviderStatus::Error(error.to_string()))
                    },
                }
                cx.notify();
            });
            let _ = cx.update(|window, cx| {
                owner.update(cx, |this, cx| {
                    if editing_same
                        && matches!(this.provider_status, Some(ProviderStatus::Deleted))
                    {
                        this.close_provider_editor(window, cx);
                    }
                })
            });
        }));
        cx.notify();
    }
}
