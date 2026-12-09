use super::*;
use crate::ai_providers::is_provider_configured;
use crate::i18n::Message;
use gpui_component::menu::PopupMenuItem;

pub(super) fn agent_icon(agent: AgentKind) -> Icon {
    use crate::gpui_shell::assets::nav;
    let path = match agent {
        AgentKind::Claude => nav::AGENT_CLAUDE,
        AgentKind::Codex => nav::AGENT_OPENAI,
        AgentKind::Gemini => "icons/nebula-provider-gemini.svg",
        AgentKind::OpenCode => nav::AGENT_OPENCODE,
        AgentKind::Pi => nav::AGENT_PI,
        AgentKind::Grok => nav::AGENT_GROK,
        AgentKind::Kimi => nav::AGENT_KIMI,
        AgentKind::OhMyPi => nav::AGENT_OMP,
        AgentKind::Cursor => nav::AGENT_CURSOR,
        AgentKind::Copilot => nav::AGENT_COPILOT,
        _ => return Icon::new(IconName::Bot),
    };
    Icon::default().path(path)
}

pub(super) fn provider_icon(kind: ProviderKind) -> Icon {
    use crate::gpui_shell::assets::nav;
    let path = match kind {
        ProviderKind::OpenAi => nav::AGENT_OPENAI,
        ProviderKind::Anthropic => "icons/nebula-provider-anthropic.svg",
        ProviderKind::Google => "icons/nebula-provider-gemini.svg",
        ProviderKind::Ollama => "icons/nebula-provider-ollama.svg",
        ProviderKind::OpenRouter => "icons/nebula-provider-openrouter.svg",
        ProviderKind::Qwen => "icons/nebula-provider-qwen.svg",
        ProviderKind::DeepSeek => "icons/nebula-provider-deepseek.svg",
        ProviderKind::Kimi => nav::AGENT_KIMI,
        ProviderKind::Zhipu => "icons/nebula-provider-zhipu.svg",
        ProviderKind::Doubao => "icons/nebula-provider-doubao.svg",
        ProviderKind::Mimo => "icons/nebula-provider-xiaomimimo.svg",
        ProviderKind::AzureOpenAi => "icons/nebula-provider-azure.svg",
        ProviderKind::Custom => return Icon::new(IconName::Globe),
    };
    Icon::default().path(path)
}

impl SettingsPane {
    pub(in crate::gpui_shell::settings_pane) fn section_providers(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let language = crate::gpui_shell::config::ui_language(cx);
        let muted = cx.theme().muted_foreground;
        let query = self.provider_ui.search.read(cx).value().to_lowercase();
        let providers: Vec<_> = self
            .provider_store
            .providers
            .iter()
            .filter(|p| {
                query.is_empty()
                    || format!("{} {} {} {}", p.name, p.kind.label(), p.base_url, p.model)
                        .to_lowercase()
                        .contains(&query)
            })
            .cloned()
            .collect();
        let count = providers.len();
        let surface = cx.theme().secondary.opacity(0.45);
        let border = cx.theme().border.opacity(0.6);

        let mut table = v_flex()
            .w_full()
            .min_w(px(640.0))
            .rounded(px(12.0))
            .border_1()
            .border_color(border)
            .overflow_hidden()
            .child(
                h_flex()
                    .h(px(44.0))
                    .px_4()
                    .gap_4()
                    .bg(surface)
                    .border_b_1()
                    .border_color(border)
                    .text_size(px(12.0))
                    .text_color(muted)
                    .child(div().w(px(12.0)).flex_shrink_0())
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(200.0))
                            .child(language.text(Message::ProvidersNameUrl)),
                    )
                    .child(
                        div()
                            .w(px(176.0))
                            .flex_shrink_0()
                            .text_center()
                            .child(language.text(Message::ProvidersCurrentModel)),
                    )
                    .child(
                        div()
                            .w(px(64.0))
                            .flex_shrink_0()
                            .text_center()
                            .child(language.text(Message::ProvidersEnabled)),
                    )
                    .child(
                        div()
                            .w(px(176.0))
                            .flex_shrink_0()
                            .text_right()
                            .child(language.text(Message::ProvidersActions)),
                    ),
            );
        for provider in providers {
            table = table.child(self.provider_table_row(provider, cx));
        }
        if count == 0 {
            table = table.child(
                div()
                    .w_full()
                    .min_h(px(120.0))
                    .px_4()
                    .py_8()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_center()
                    .text_color(muted)
                    .child(language.text(Message::ProvidersEmpty)),
            );
        }

        let has_providers = !self.provider_store.providers.is_empty();
        let all_enabled =
            has_providers && self.provider_store.providers.iter().all(|provider| provider.enabled);
        let any_enabled = self.provider_store.providers.iter().any(|provider| provider.enabled);
        let write_busy = self.provider_ui.write_task.is_some();
        let add_owner = cx.entity().downgrade();
        let custom_label =
            format!("{} ({})", language.text(Message::CommonCustom), ProviderKind::Custom.label());
        let add_button = Button::new("provider-add")
            .primary()
            .h(px(32.0))
            .label(language.text(Message::ProvidersAdd))
            .dropdown_menu(move |mut menu, _, _| {
                let owner = add_owner.clone();
                menu = menu.item(PopupMenuItem::new(custom_label.clone()).on_click(
                    move |_, window, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            this.add_provider_with_kind(ProviderKind::Custom, window, cx);
                        });
                    },
                ));
                menu = menu.separator();
                for kind in
                    ProviderKind::PRESETS.into_iter().filter(|kind| *kind != ProviderKind::Custom)
                {
                    let owner = add_owner.clone();
                    menu = menu.item(PopupMenuItem::new(kind.label()).on_click(
                        move |_, window, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                this.add_provider_with_kind(kind, window, cx);
                            });
                        },
                    ));
                }
                menu
            });

        v_flex()
            .w_full()
            .min_w_0()
            .text_size(px(14.0))
            .child(
                h_flex()
                    .min_h(px(64.0))
                    .py_3()
                    .flex_wrap()
                    .px_6()
                    .gap_3()
                    .items_center()
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(
                                        div()
                                            .text_size(px(18.0))
                                            .child(language.text(Message::ProvidersTitle)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(muted)
                                            .px_2()
                                            .py_1()
                                            .rounded_full()
                                            .bg(surface)
                                            .child(
                                                language
                                                    .text(Message::ProvidersConfigCount)
                                                    .replace("{count}", &count.to_string()),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .child(language.text(Message::ProvidersDescription)),
                            ),
                    )
                    .child(div().flex_1())
                    .child(
                        div().w(px(200.0)).child(
                            Input::new(&self.provider_ui.search)
                                .h(px(32.0))
                                .text_size(px(14.0))
                                .prefix(IconName::Search),
                        ),
                    )
                    .when(has_providers, |header| {
                        header
                            .child(
                                Button::new("provider-enable-all")
                                    .outline()
                                    .h(px(32.0))
                                    .disabled(write_busy || all_enabled)
                                    .label(language.text(Message::ProvidersEnableAll))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_all_providers_enabled(true, cx);
                                    })),
                            )
                            .child(
                                Button::new("provider-disable-all")
                                    .outline()
                                    .h(px(32.0))
                                    .disabled(write_busy || !any_enabled)
                                    .label(language.text(Message::ProvidersDisableAll))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_all_providers_enabled(false, cx);
                                    })),
                            )
                    })
                    .child(add_button),
            )
            .child(
                v_flex()
                    .px_6()
                    .pt_2()
                    .pb_6()
                    .gap_4()
                    .child(div().w_full().min_w_0().overflow_x_scrollbar().child(table)),
            )
            .when_some(
                self.provider_status.clone().filter(|_| self.provider_ui.editing.is_none()),
                |main, status| {
                    main.child(
                        div()
                            .px_6()
                            .pb_4()
                            .text_size(px(12.0))
                            .text_color(if status.is_error() { cx.theme().danger } else { muted })
                            .child(status.text(language)),
                    )
                },
            )
    }

    fn provider_table_row(&self, provider: AiProvider, cx: &mut Context<Self>) -> impl IntoElement {
        let language = crate::gpui_shell::config::ui_language(cx);
        let muted = cx.theme().muted_foreground;
        let primary = cx.theme().primary;
        let surface = cx.theme().secondary.opacity(0.65);
        let is_default = self.provider_store.active_id == provider.id;
        let configured = is_provider_configured(&provider);
        let owner = cx.entity().downgrade();
        let models = provider.available_models();
        let id = provider.id.clone();
        let model_id = id.clone();
        let toggle_id = id.clone();
        let switch_id = id.clone();
        let delete_id = id.clone();
        let current_model = provider.model.clone();
        let model_choices = models.clone();
        let model_owner = owner.clone();
        let hover_group: SharedString = format!("provider-hover-{id}").into();
        let url = provider.base_url.clone();
        let valid_url = url.starts_with("https://") || url.starts_with("http://");
        let link_group: SharedString = format!("provider-url-{id}").into();
        let hover_bg = cx.theme().foreground.opacity(0.025);
        let key_missing = provider.kind.requires_api_key() && !configured;
        let is_custom = provider.kind == ProviderKind::Custom;

        h_flex()
            .id(SharedString::from(format!("provider-row-{id}")))
            .group(hover_group.clone())
            .w_full()
            .min_w_0()
            .px_4()
            .py_3()
            .gap_4()
            .items_center()
            .border_b_1()
            .border_color(cx.theme().border.opacity(0.35))
            .hover(move |row| row.bg(hover_bg))
            .child(div().w(px(12.0)).flex_shrink_0().flex().justify_center().child(
                div().size(px(8.0)).rounded_full().bg(if configured {
                    cx.theme().success
                } else {
                    muted.opacity(0.4)
                }),
            ))
            .child(
                h_flex()
                    .flex_1()
                    .min_w(px(200.0))
                    .gap_3()
                    .items_center()
                    .child(
                        div()
                            .size(px(28.0))
                            .flex_shrink_0()
                            .rounded(px(6.0))
                            .bg(surface)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(provider_icon(provider.kind).size(px(16.0))),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .items_center()
                                    .child(
                                        div()
                                            .text_size(px(14.0))
                                            .truncate()
                                            .child(provider.name.clone()),
                                    )
                                    .when(is_default, |row| {
                                        row.child(
                                            div()
                                                .px_1p5()
                                                .py(px(1.0))
                                                .rounded(px(4.0))
                                                .bg(primary.opacity(0.16))
                                                .text_size(px(10.0))
                                                .text_color(primary)
                                                .flex_shrink_0()
                                                .child(language.text(Message::CommonDefault)),
                                        )
                                    })
                                    .when(is_custom, |row| {
                                        row.child(
                                            div()
                                                .px_1p5()
                                                .py(px(1.0))
                                                .rounded(px(4.0))
                                                .bg(surface)
                                                .text_size(px(10.0))
                                                .text_color(muted)
                                                .flex_shrink_0()
                                                .child(language.text(Message::CommonCustom)),
                                        )
                                    })
                                    .when(key_missing, |row| {
                                        row.child(
                                            div()
                                                .px_1p5()
                                                .py(px(1.0))
                                                .rounded(px(4.0))
                                                .bg(surface)
                                                .text_size(px(10.0))
                                                .text_color(muted)
                                                .flex_shrink_0()
                                                .child(language.text(Message::ProvidersKeyMissing)),
                                        )
                                    }),
                            )
                            .child(
                                Button::new(SharedString::from(format!("provider-url-link-{id}")))
                                    .text()
                                    .group(link_group.clone())
                                    .w_full()
                                    .h(px(18.0))
                                    .px_0()
                                    .disabled(!valid_url)
                                    .tooltip(url.clone())
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_left()
                                            .text_size(px(11.0))
                                            .text_color(muted)
                                            .truncate()
                                            .group_hover(link_group, move |text| {
                                                text.text_color(primary).underline()
                                            })
                                            .child(if url.is_empty() {
                                                "—".to_owned()
                                            } else {
                                                url.trim_start_matches("https://")
                                                    .trim_start_matches("http://")
                                                    .to_owned()
                                            }),
                                    )
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        cx.open_url(&url);
                                    }),
                            ),
                    ),
            )
            .child(
                Button::new(SharedString::from(format!("provider-model-{id}")))
                    .ghost()
                    .w(px(176.0))
                    .flex_shrink_0()
                    .h(px(32.0))
                    .bg(cx.theme().secondary.opacity(0.55))
                    .rounded(px(6.0))
                    .tooltip(provider.model.clone())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_center()
                            .text_size(px(12.0))
                            .truncate()
                            .font_family(cx.theme().mono_font_family.clone())
                            .py_1()
                            .rounded(px(4.0))
                            .child(if provider.model.is_empty() {
                                "—".to_owned()
                            } else {
                                provider.model.clone()
                            }),
                    )
                    .map(ProviderSelectTrigger::new)
                    .dropdown_menu(move |mut menu, _, _| {
                        for model in &model_choices {
                            let (owner, id, value) =
                                (model_owner.clone(), model_id.clone(), model.clone());
                            menu = menu.item(
                                PopupMenuItem::new(model.clone())
                                    .checked(model == &current_model)
                                    .on_click(move |_, _, cx| {
                                        let _ = owner.update(cx, |this, cx| {
                                            this.update_provider_model(&id, &value, cx)
                                        });
                                    }),
                            );
                        }
                        menu
                    }),
            )
            .child(
                div().w(px(64.0)).flex_shrink_0().flex().justify_center().child(
                    crate::gpui_shell::widgets::NebulaSwitch::new(SharedString::from(format!(
                        "provider-enabled-{toggle_id}"
                    )))
                    .checked(provider.enabled)
                    .disabled(self.provider_ui.write_task.is_some())
                    .on_click(cx.listener(
                        move |this, value: &bool, _, cx| {
                            this.toggle_provider_enabled(&toggle_id, *value, cx);
                        },
                    )),
                ),
            )
            .child(
                h_flex()
                    .w(px(176.0))
                    .flex_shrink_0()
                    .gap_1()
                    .justify_end()
                    .when(!is_default && provider.enabled, |row| {
                        row.child(
                            Button::new(SharedString::from(format!("provider-switch-{id}")))
                                .disabled(self.provider_ui.write_task.is_some())
                                .outline()
                                .small()
                                .h(px(30.0))
                                .label(language.text(Message::ProvidersSwitch))
                                .opacity(0.0)
                                .group_hover(hover_group, |style| style.opacity(1.0))
                                .focus(|style| style.opacity(1.0))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.switch_provider(&switch_id, cx)
                                })),
                        )
                    })
                    .child(
                        Button::new(SharedString::from(format!("provider-edit-{id}")))
                            .ghost()
                            .w(px(52.0))
                            .flex_shrink_0()
                            .h(px(32.0))
                            .label(language.text(Message::ProvidersEditAction))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.select_provider(id.clone(), window, cx)
                            })),
                    )
                    .child(
                        Button::new(SharedString::from(format!("provider-delete-{delete_id}")))
                            .ghost()
                            .w(px(52.0))
                            .flex_shrink_0()
                            .h(px(32.0))
                            .text_color(cx.theme().danger)
                            .disabled(self.provider_ui.write_task.is_some())
                            .label(language.text(Message::CommonDelete))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.delete_provider_by_id(delete_id.clone(), window, cx)
                            })),
                    ),
            )
    }

    fn update_provider_model(&mut self, id: &str, value: &str, cx: &mut Context<Self>) {
        if self.provider_ui.write_task.is_some() {
            return;
        }
        let mut next = self.provider_store.clone();
        let Some(provider) = next.providers.iter_mut().find(|p| p.id == id) else { return };
        provider.models = crate::ai_providers::configured_models(provider);
        provider.model = value.to_owned();
        self.provider_status = Some(match crate::ai_providers::save(&next) {
            Ok(()) => {
                self.provider_store = next;
                cx.emit(SettingsPaneEvent::Changed);
                ProviderStatus::Saved
            },
            Err(error) => ProviderStatus::Error(error.to_string()),
        });
        cx.notify();
    }
}
