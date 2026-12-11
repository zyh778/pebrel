//! One workspace-owned sidebar for files, VCS and the active document.
//! Content views own their data; this module owns selection, geometry and gestures.

use super::*;
use crate::display::side_panel::PanelView;
use crate::gpui_shell::ai_chat_panel::{AiChatPanel, AiChatPanelEvent};
use crate::gpui_shell::file_editor::{DocumentDetails, DocumentSection, TextFileView};
use crate::gpui_shell::widgets::toolbar_button;
use crate::i18n::Message;

mod monitor;
#[cfg(all(test, feature = "gpui-test-support"))]
#[path = "details_panel_tests.rs"]
mod tests;

const DEFAULT_WIDTH: f32 = 320.0;
const MIN_WIDTH: f32 = 240.0;
const MAX_WIDTH: f32 = 560.0;
const RESIZE_HIT_WIDTH: f32 = 8.0;
const HEADER_CONTROL_SIZE: f32 = 32.0;

pub(super) struct DetailsPanelState {
    pub(super) section: Option<DocumentSection>,
    width: f32,
    closing_width: Option<f32>,
    resize: Option<super::sidebar_resize::ResizeDrag>,
    document: Option<(Entity<TextFileView>, Entity<DocumentDetails>)>,
    tab: Option<u8>,
    previous_tab: Option<u8>,
    transition: u64,
    monitor: monitor::MonitorPanel,
    pub(super) ai_chat_open: bool,
    pub(super) ai_chat_fullscreen: bool,
    ai_chat: Option<(Entity<AiChatPanel>, Subscription)>,
}

impl Default for DetailsPanelState {
    fn default() -> Self {
        Self {
            section: Some(DocumentSection::Outline),
            width: DEFAULT_WIDTH,
            closing_width: None,
            resize: None,
            document: None,
            tab: None,
            previous_tab: None,
            transition: 0,
            monitor: monitor::MonitorPanel::default(),
            ai_chat_open: false,
            ai_chat_fullscreen: false,
            ai_chat: None,
        }
    }
}

fn panel_width(preferred: f32, available: f32) -> f32 {
    // Preserve a useful document/terminal area in narrow windows. Do not change
    // the preferred width when the window temporarily gets smaller.
    let maximum = (available * 0.46).clamp(160.0, MAX_WIDTH);
    preferred.clamp(MIN_WIDTH.min(maximum), maximum)
}

impl NebulaWorkspace {
    pub(super) fn ensure_ai_chat_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<AiChatPanel> {
        if let Some((panel, _)) = &self.details_panel.ai_chat {
            return panel.clone();
        }
        let panel = cx.new(|cx| AiChatPanel::new(window, cx));
        let sub = cx.subscribe_in(
            &panel,
            window,
            |workspace, _, event: &AiChatPanelEvent, window, cx| match event {
                AiChatPanelEvent::OpenProviderSettings => {
                    workspace.set_ai_chat_fullscreen(false, cx);
                    workspace.open_provider_settings(window, cx);
                },
                AiChatPanelEvent::ToggleFullscreen => {
                    workspace.toggle_ai_chat_fullscreen(cx);
                },
                AiChatPanelEvent::ExitFullscreen => {
                    workspace.set_ai_chat_fullscreen(false, cx);
                },
                AiChatPanelEvent::SendCodeToTerminal(code) => {
                    workspace.set_ai_chat_fullscreen(false, cx);
                    workspace.insert_text_into_active_terminal(code.clone(), window, cx);
                },
                AiChatPanelEvent::SavedCommandAdded { name, group_name } => {
                    let _ = workspace.saved_commands.reload();
                    let language = crate::gpui_shell::config::ui_language(cx);
                    let notice = match group_name.as_deref() {
                        Some(group) if !group.is_empty() => language.format(
                            Message::AiChatAddedToCommandsInGroup,
                            &[("group", group), ("name", name.as_str())],
                        ),
                        _ => language
                            .format(Message::AiChatAddedToCommands, &[("name", name.as_str())]),
                    };
                    crate::gpui_shell::toast::toast(
                        window,
                        cx,
                        crate::display::ToastKind::Success,
                        notice,
                    );
                    cx.notify();
                },
            },
        );
        self.details_panel.ai_chat = Some((panel.clone(), sub));
        panel
    }

    fn insert_text_into_active_terminal(
        &mut self,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let language = crate::gpui_shell::config::ui_language(cx);
        let view = self.tabs.get(self.active).and_then(WorkspaceTab::focused_view).cloned();
        let Some(view) = view else {
            crate::gpui_shell::toast::toast(
                window,
                cx,
                crate::display::ToastKind::Warning,
                language.text(Message::CommandsNoTerminal),
            );
            return;
        };
        match view.update(cx, |view, cx| view.runtime_prompt(text, false, cx)) {
            Ok(()) => {
                self.focus_active(window, cx);
                cx.notify();
            },
            Err(error) => crate::gpui_shell::toast::toast(
                window,
                cx,
                crate::display::ToastKind::Warning,
                language.format(Message::CommandsSendFailed, &[("error", &error.message)]),
            ),
        }
    }

    pub(super) fn refresh_ai_chat_providers(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((panel, _)) = &self.details_panel.ai_chat {
            panel.update(cx, |chat, cx| chat.refresh_providers(window, cx));
        }
    }

    pub(super) fn ai_chat_fullscreen_active(&self) -> bool {
        self.side_panel.open
            && self.details_panel.ai_chat_open
            && self.details_panel.ai_chat_fullscreen
            && !self.settings_open
    }

    pub(super) fn set_ai_chat_fullscreen(&mut self, fullscreen: bool, cx: &mut Context<Self>) {
        if self.details_panel.ai_chat_fullscreen == fullscreen {
            return;
        }
        self.details_panel.ai_chat_fullscreen = fullscreen;
        if fullscreen {
            self.details_panel.resize = None;
        }
        if let Some((panel, _)) = &self.details_panel.ai_chat {
            panel.update(cx, |chat, cx| chat.set_fullscreen(fullscreen, cx));
        }
        cx.notify();
    }

    pub(super) fn toggle_ai_chat_fullscreen(&mut self, cx: &mut Context<Self>) {
        let next = !self.details_panel.ai_chat_fullscreen;
        self.set_ai_chat_fullscreen(next, cx);
    }

    pub(super) fn select_ai_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panel = self.ensure_ai_chat_panel(window, cx);
        panel.update(cx, |chat, cx| chat.refresh_providers(window, cx));
        self.details_panel.ai_chat_open = true;
        self.details_panel.monitor.select(None);
        self.details_panel.section = None;
        self.file_tree_menu = None;
        if self.reader_focus_active(cx) {
            self.clear_reader_focus(cx);
        }
        if !self.side_panel.open {
            self.toggle_side_panel(self.side_panel.view, cx);
        }
        cx.notify();
    }

    pub(super) fn ask_ai_chat(
        &mut self,
        prompt: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_ai_chat(window, cx);
        if let Some((panel, _)) = &self.details_panel.ai_chat {
            let panel = panel.clone();
            panel.update(cx, |chat, cx| chat.ask_prompt(prompt, window, cx));
        }
    }

    pub(super) fn toggle_ai_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.side_panel.open && self.details_panel.ai_chat_open && !self.reader_focus_active(cx)
        {
            self.toggle_side_panel(self.side_panel.view, cx);
        } else {
            self.select_ai_chat(window, cx);
            if let Some((panel, _)) = &self.details_panel.ai_chat {
                panel.update(cx, |chat, cx| chat.focus_composer(window, cx));
            }
        }
    }

    /// 右侧监控入口复用既有面板开关；选中状态和后台任务同步切换。
    fn select_monitor(&mut self, kind: monitor::Kind, cx: &mut Context<Self>) {
        self.set_ai_chat_fullscreen(false, cx);
        self.details_panel.ai_chat_open = false;
        self.details_panel.monitor.select(Some(kind));
        self.details_panel.section = None;
        self.file_tree_menu = None;
        if !self.side_panel.open {
            self.toggle_side_panel(self.side_panel.view, cx);
        }
        cx.notify();
    }

    /// 文件与版本控制切换同时退出监控，避免快捷键只改变背后的旧面板。
    pub(super) fn select_side_panel_view(
        &mut self,
        view: crate::display::side_panel::PanelView,
        cx: &mut Context<Self>,
    ) {
        self.set_ai_chat_fullscreen(false, cx);
        self.details_panel.ai_chat_open = false;
        self.details_panel.monitor.select(None);
        if !self.side_panel.open {
            self.toggle_side_panel(view, cx);
            return;
        }
        if self.side_panel.view == view {
            cx.notify();
            return;
        }
        self.file_tree_menu = None;
        self.side_panel.toggle(view);
        let (cwd, wsl) = self.side_panel_follow(cx);
        self.side_panel.sync_at(cwd, wsl);
        cx.notify();
    }

    /// 文件快捷键在文档和监控面板中均可切换到文件入口。
    pub(super) fn toggle_file_tree(&mut self, cx: &mut Context<Self>) {
        if self.active_document_section(cx).is_some()
            || self.details_panel.monitor.kind.is_some()
            || self.details_panel.ai_chat_open
        {
            self.details_panel.section = None;
            self.select_side_panel_view(crate::display::side_panel::PanelView::Files, cx);
            return;
        }
        self.details_panel.section = None;
        self.toggle_side_panel(crate::display::side_panel::PanelView::Files, cx);
    }

    /// 版本控制快捷键遵循相同的右栏选择规则。
    pub(super) fn toggle_git_tree(&mut self, cx: &mut Context<Self>) {
        if self.active_document_section(cx).is_some()
            || self.details_panel.monitor.kind.is_some()
            || self.details_panel.ai_chat_open
        {
            self.details_panel.section = None;
            self.select_side_panel_view(crate::display::side_panel::PanelView::Git, cx);
            return;
        }
        self.details_panel.section = None;
        self.toggle_side_panel(crate::display::side_panel::PanelView::Git, cx);
    }

    pub(super) fn toggle_side_panel(
        &mut self,
        view: crate::display::side_panel::PanelView,
        cx: &mut Context<Self>,
    ) {
        self.side_panel_anim_armed = !tab_reveal_instant(cx);
        self.side_panel.toggle(view);
        self.file_tree_menu = None;
        if !self.side_panel.open {
            self.set_ai_chat_fullscreen(false, cx);
            cx.notify();
            return;
        }

        self.sync_side_panel_to_active(true, cx);

        // The shared model builds snapshots on a worker and exposes a cheap,
        // throttled `sync`. GPUI polls only while the drawer is open; it does
        // not move filesystem business logic into the render function.
        if !self.side_panel_polling {
            self.side_panel_polling = true;
            let executor = cx.background_executor().clone();
            cx.spawn(async move |this, cx| {
                loop {
                    executor.timer(Duration::from_millis(100)).await;
                    let keep_polling = this
                        .update(cx, |workspace, cx| {
                            if !workspace.side_panel.open {
                                workspace.side_panel_polling = false;
                                return false;
                            }
                            if workspace.sync_side_panel_to_active(false, cx) {
                                cx.notify();
                            }
                            true
                        })
                        .unwrap_or(false);
                    if !keep_polling {
                        break;
                    }
                }
            })
            .detach();
        }
        cx.notify();
    }

    fn active_details_document(&self, _cx: &App) -> Option<Entity<TextFileView>> {
        if self.settings_open {
            return None;
        }
        match self.tabs.get(self.active) {
            Some(WorkspaceTab::Document { view, .. }) => Some(view.clone()),
            _ => None,
        }
    }

    pub(super) fn active_document_section(&self, cx: &App) -> Option<DocumentSection> {
        if self.details_panel.monitor.kind.is_some() || self.details_panel.ai_chat_open {
            return None;
        }
        let document = self.active_details_document(cx)?;
        self.details_panel.section.filter(|section| {
            *section != DocumentSection::Outline || document.read(cx).has_outline()
        })
    }

    pub(super) fn sync_document_details(&mut self, cx: &mut Context<Self>) {
        let document = self.active_details_document(cx);
        if document.as_ref() != self.details_panel.document.as_ref().map(|(file, _)| file) {
            self.details_panel.resize = None;
            self.details_panel.document = document.clone().map(|file| {
                let section = self.details_panel.section.unwrap_or(DocumentSection::Outline);
                let panel = cx.new(|cx| DocumentDetails::new(file.clone(), section, cx));
                (file, panel)
            });
        }
        if let Some((file, panel)) = &self.details_panel.document {
            let open = self.side_panel.open;
            file.update(cx, |view, cx| view.host_details(open, cx));
            if let Some(section) = self.active_document_section(cx) {
                panel.update(cx, |view, cx| view.set_section(section, cx));
            }
        }
        if !self.side_panel.open || self.reader_focus_active(cx) {
            self.details_panel.resize = None;
        }
    }

    pub(super) fn toggle_document_details(&mut self, cx: &mut Context<Self>) {
        if self.side_panel.open {
            self.toggle_side_panel(self.side_panel.view, cx);
        } else {
            self.select_document_section(DocumentSection::Outline, cx);
        }
    }

    pub(super) fn render_ai_chat_button(&self, disabled: bool, cx: &mut Context<Self>) -> Button {
        let active = self.side_panel.open
            && self.details_panel.ai_chat_open
            && !self.reader_focus_active(cx);
        toolbar_button("toggle-ai-chat", IconName::Bot, disabled)
            .selected(active)
            .when(active, |button| button.bg(cx.theme().secondary))
            .tooltip(crate::gpui_shell::config::ui_language(cx).text(Message::AiChatTitle))
            .on_click(cx.listener(|this, _, window, cx| {
                this.toggle_ai_chat(window, cx);
            }))
    }

    pub(super) fn render_right_sidebar_button(
        &self,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> Button {
        let visible = self.side_panel.open && !self.reader_focus_active(cx);
        let icon = if visible {
            Icon::new(Icon::empty()).path(crate::gpui_shell::assets::nav::SIDEBAR_RIGHT_EXPANDED)
        } else {
            Icon::new(IconName::PanelRight)
        };
        let label = crate::gpui_shell::config::ui_language(cx).text(Message::EditorRightSidebar);
        toolbar_button("toggle-right-sidebar", icon, disabled)
            .debug_selector(|| "toggle-right-sidebar".to_owned())
            .aria_label(label)
            .tooltip(label)
            .on_click(cx.listener(|this, _, _, cx| {
                if this.ai_chat_fullscreen_active() {
                    this.set_ai_chat_fullscreen(false, cx);
                } else if this.reader_focus_active(cx) {
                    this.clear_reader_focus(cx);
                    if !this.side_panel.open {
                        this.toggle_side_panel(this.side_panel.view, cx);
                    }
                } else {
                    this.toggle_side_panel(this.side_panel.view, cx);
                }
            }))
    }

    fn select_document_section(&mut self, section: DocumentSection, cx: &mut Context<Self>) {
        let Some(file) = self.active_details_document(cx) else { return };
        let section = if section == DocumentSection::Outline && !file.read(cx).has_outline() {
            DocumentSection::Info
        } else {
            section
        };
        if !self.side_panel.open {
            self.toggle_side_panel(self.side_panel.view, cx);
        }
        self.set_ai_chat_fullscreen(false, cx);
        self.details_panel.ai_chat_open = false;
        self.details_panel.monitor.select(None);
        self.details_panel.section = Some(section);
        self.file_tree_menu = None;
        cx.notify();
    }

    /// 鼠标和键盘共用同一次标签选择，重复激活当前入口会关闭右栏。
    fn activate_details_tab(&mut self, index: u8, cx: &mut Context<Self>) {
        if self.side_panel.open && self.details_tab(cx) == index {
            self.toggle_side_panel(self.side_panel.view, cx);
            return;
        }
        match index {
            0 => self.select_document_section(DocumentSection::Info, cx),
            1 => self.select_document_section(DocumentSection::Outline, cx),
            4 => self.select_monitor(monitor::Kind::Resources, cx),
            5 => self.select_monitor(monitor::Kind::Gpu, cx),
            _ => {
                self.details_panel.section = None;
                self.select_side_panel_view(
                    if index == 2 { PanelView::Files } else { PanelView::Git },
                    cx,
                );
            },
        }
    }

    fn details_tab(&self, cx: &App) -> u8 {
        if self.details_panel.ai_chat_open {
            return 6;
        }
        match self.details_panel.monitor.kind {
            Some(monitor::Kind::Resources) => return 4,
            Some(monitor::Kind::Gpu) => return 5,
            None => {},
        }
        match self.active_document_section(cx) {
            Some(DocumentSection::Info) => 0,
            Some(DocumentSection::Outline) => 1,
            None if self.side_panel.view == PanelView::Files => 2,
            None => 3,
        }
    }

    fn render_details_header(
        &self,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let language = crate::gpui_shell::config::ui_language(cx);
        let document = self.active_details_document(cx);
        let vcs_name = match self.side_panel.vcs() {
            Some(crate::display::side_panel::VcsKind::Svn)
            | Some(crate::display::side_panel::VcsKind::SvnRepository) => "SVN",
            _ => "Git",
        };
        let mut tabs = Vec::new();
        if let Some(document) = &document {
            tabs.push((0, "details-info", language.text(Message::EditorInfo), IconName::Info));
            if document.read(cx).has_outline() {
                tabs.push((
                    1,
                    "details-outline",
                    language.text(Message::EditorOutline),
                    IconName::Menu,
                ));
            }
        }
        tabs.push((
            2,
            "side-panel-files",
            language.text(Message::CommonFiles),
            IconName::FolderClosed,
        ));
        tabs.push((3, "side-panel-git", vcs_name, IconName::Github));
        tabs.push((
            4,
            "side-panel-resources",
            language.text(Message::ResourceMonitorTitle),
            IconName::ChartPie,
        ));
        tabs.push((5, "side-panel-gpu", language.text(Message::GpuMonitorTitle), IconName::Cpu));
        let label_limit =
            (width - 16.0 - tabs.len() as f32 * HEADER_CONTROL_SIZE - tabs.len() as f32 * 2.0)
                .max(0.0);
        let selected = self.details_tab(cx);
        let previous = self.details_panel.previous_tab;
        let serial = self.details_panel.transition;
        let background = cx.theme().secondary;
        // 文档与监控入口较多时标签横向滚动，保持单一方形命中目标。
        let mut header = h_flex()
            .id("workspace-details-tabs")
            .flex_1()
            .min_w_0()
            .overflow_x_scroll()
            .gap(px(2.0));
        for (index, id, label, icon) in tabs {
            let measured = window.text_system().shape_line(
                label.into(),
                px(13.0),
                &[window.text_style().to_run(label.len())],
                None,
            );
            let extra = (f32::from(measured.width) + 10.0).min(label_limit);
            let from = if previous == Some(index) { 1.0 } else { 0.0 };
            let to = if selected == index { 1.0 } else { 0.0 };
            let tooltip = label;
            let label = div()
                .flex_shrink_0()
                .overflow_hidden()
                .text_size(px(13.0))
                .child(div().w(px(extra)).pr(px(8.0)).truncate().child(label))
                .with_animation(
                    (id, serial),
                    Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint()),
                    move |label, t| {
                        label
                            .w(px(extra * (from + (to - from) * t)))
                            .opacity(from + (to - from) * t)
                    },
                );
            let button = Button::new(id)
                .ghost()
                .h(px(HEADER_CONTROL_SIZE))
                .min_w(px(HEADER_CONTROL_SIZE))
                .px_0()
                .flex_shrink_0()
                .overflow_hidden()
                .tooltip(tooltip)
                .selected(selected == index)
                .debug_selector(move || id.to_owned())
                .child(
                    h_flex()
                        .gap_0()
                        .child(
                            div()
                                .w(px(HEADER_CONTROL_SIZE))
                                .h(px(HEADER_CONTROL_SIZE))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(Icon::new(icon).size(px(16.0))),
                        )
                        .child(label),
                )
                .on_click(
                    cx.listener(move |view, _, _, cx| view.activate_details_tab(index, cx)),
                )
                .on_key_down(cx.listener(move |view, event: &KeyDownEvent, _, cx| {
                    if event.keystroke.modifiers == gpui::Modifiers::default()
                        && matches!(event.keystroke.key.as_str(), "enter" | "space")
                    {
                        view.activate_details_tab(index, cx);
                        cx.stop_propagation();
                    }
                }))
                // 动画只拥有标签尺寸，按钮身份保持稳定，切换后键盘焦点才不会丢失。
                .when(selected == index, |button| button.bg(background));
            header = header.child(button);
        }
        h_flex()
            .id("workspace-details-header")
            .debug_selector(|| "workspace-details-header".to_owned())
            .h(px(48.0))
            .w_full()
            .flex_shrink_0()
            .px(px(8.0))
            .gap(px(2.0))
            .child(header.child(div().flex_1()))
            .into_any_element()
    }

    pub(super) fn render_side_panel_slot(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let instant = tab_reveal_instant(cx);
        if instant {
            // 切换偏好时面板可能已经关闭，旧动画标志不得保留布局占位。
            self.side_panel_anim_armed = false;
        }
        if !self.side_panel_anim_armed && !self.side_panel.open {
            return div().into_any_element();
        }
        let active = self.details_tab(cx);
        if self.details_panel.tab != Some(active) {
            self.details_panel.previous_tab = self.details_panel.tab;
            self.details_panel.tab = Some(active);
            self.details_panel.transition = self.details_panel.transition.wrapping_add(1);
        }
        let open = self.side_panel.open;
        if open {
            self.details_panel.closing_width = None;
        }
        let width = if !open && self.details_panel.closing_width.is_some() {
            self.details_panel.closing_width.unwrap()
        } else if self.details_panel.resize.is_some() {
            self.details_panel.width
        } else {
            panel_width(self.details_panel.width, f32::from(window.viewport_size().width))
        };
        let section = self.active_document_section(cx);
        let monitoring = self.details_panel.monitor.kind.is_some();
        let ai_chat_active = self.details_panel.ai_chat_open;
        let remote = open
            && !ai_chat_active
            && !monitoring
            && section.is_none()
            && self.route_remote_browser(window, cx);
        let panel = if ai_chat_active {
            self.ensure_ai_chat_panel(window, cx).into_any_element()
        } else if monitoring {
            self.render_monitor(window, cx)
        } else if section.is_some() {
            self.details_panel.document.as_ref().unwrap().1.clone().into_any_element()
        } else {
            match self.side_panel.view {
                PanelView::Files if remote => self.render_remote_files(cx),
                PanelView::Files => self.render_file_tree(cx),
                PanelView::Git => self.render_git_tree(window, cx),
            }
        };
        let band = v_flex()
            .relative()
            .w(px(width))
            .h_full()
            .pb(px(if remote && matches!(self.side_panel.view, PanelView::Files) {
                0.0
            } else {
                crate::gpui_shell::theme::PaneCardStyle::current(cx).margin.bottom
            }))
            .child(self.render_details_header(width, window, cx))
            .child(div().flex_1().min_h_0().w_full().child(panel).with_animation(
                ("details-content", self.details_panel.transition),
                Animation::new(Duration::from_millis(140)).with_easing(ease_out_quint()),
                |content, t| content.opacity(t),
            ));
        // Instant: both 240 ms translations are dropped and the band rests at
        // its final width, so the panel appears in place instead of sliding.
        let band: gpui::AnyElement = if instant {
            band.into_any_element()
        } else {
            band.with_animation(
                ("side-panel-push", open as usize),
                Animation::new(Duration::from_millis(240)).with_easing(ease_out_quint()),
                move |band, t| band.left(px(width * if open { 1.0 - t } else { t })),
            )
            .into_any_element()
        };
        let slot = div()
            .id("workspace-details-slot")
            .debug_selector(|| "workspace-details-slot".to_owned())
            .relative()
            .h_full()
            .flex_shrink_0()
            .child(div().size_full().overflow_hidden().bg(cx.theme().background).child(band));
        if instant {
            slot.w(px(width)).into_any_element()
        } else {
            slot.with_animation(
                ("side-panel-slide", open as usize),
                Animation::new(Duration::from_millis(240)).with_easing(ease_out_quint()),
                move |slot, t| slot.w(px(width * if open { t } else { 1.0 - t })),
            )
            .into_any_element()
        }
    }

    pub(super) fn render_details_panel_resize_handle(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        if !self.side_panel.open
            || self.reader_focus_active(cx)
            || self.ai_chat_fullscreen_active()
            || self.settings_open
        {
            return None;
        }
        let width = if self.details_panel.resize.is_some() {
            self.details_panel.width
        } else {
            panel_width(self.details_panel.width, f32::from(window.viewport_size().width))
        };
        Some(
            div()
                .id("workspace-details-resize")
                .debug_selector(|| "workspace-details-resize".to_owned())
                .absolute()
                .top_0()
                .bottom_0()
                .right(px(width - RESIZE_HIT_WIDTH * 0.5))
                .w(px(RESIZE_HIT_WIDTH))
                .occlude()
                .cursor_col_resize()
                .group("details-divider")
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(px(RESIZE_HIT_WIDTH * 0.5 - 1.0))
                        .w(px(1.0))
                        .bg(cx.theme().border)
                        .group_hover("details-divider", |line| line.bg(cx.theme().ring))
                        .when(self.details_panel.resize.is_some(), |line| line.bg(cx.theme().ring)),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                        gpui_component::GlobalState::suppress_text_selection(cx);
                        this.details_panel.resize = Some(super::sidebar_resize::ResizeDrag::new(
                            f32::from(event.position.x),
                            width,
                        ));
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .into_any_element(),
        )
    }

    pub(super) fn details_panel_resizing(&self) -> bool {
        self.details_panel.resize.is_some()
    }

    pub(super) fn details_panel_visible_width(&self, window: &Window, cx: &App) -> Option<f32> {
        if !self.side_panel.open
            || self.settings_open
            || self.reader_focus_active(cx)
            || self.ai_chat_fullscreen_active()
        {
            return None;
        }
        let width = if self.details_panel.resize.is_some() {
            self.details_panel.width
        } else {
            panel_width(self.details_panel.width, f32::from(window.viewport_size().width))
        };
        Some(width)
    }

    pub(super) fn update_details_panel_resize(
        &mut self,
        event: &gpui::MouseMoveEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = &mut self.details_panel.resize else { return };
        if !window.is_window_active() {
            self.cancel_details_panel_resize(cx);
            return;
        }
        // Non-client moves can omit button state while capture is still active.
        // Only MouseUp commits the drag; Escape or window deactivation cancels it.
        if event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let maximum = panel_width(MAX_WIDTH, f32::from(window.viewport_size().width));
        let minimum = MIN_WIDTH.min(maximum);
        let raw = drag.start_width + drag.start_x - f32::from(event.position.x);
        self.details_panel.width = drag.width(raw, minimum, maximum);
        cx.notify();
    }

    pub(super) fn finish_details_panel_resize(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(drag) = self.details_panel.resize.take() else { return false };
        if drag.close {
            self.details_panel.closing_width = Some(self.details_panel.width);
        }
        self.details_panel.width = if drag.close { drag.start_width } else { drag.open_width };
        if drag.close {
            self.toggle_side_panel(self.side_panel.view, cx);
        }
        cx.notify();
        true
    }

    pub(super) fn cancel_details_panel_resize(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(drag) = self.details_panel.resize.take() else { return false };
        self.details_panel.width = drag.start_width;
        cx.notify();
        true
    }

    pub(super) fn render_details_panel_resize_overlay(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        self.details_panel.resize.map(|drag| {
            div()
                .id("workspace-details-resize-overlay")
                .absolute()
                .inset_0()
                .occlude()
                .cursor_col_resize()
                .on_mouse_move(cx.listener(|this, event, window, cx| {
                    this.update_details_panel_resize(event, window, cx);
                    cx.stop_propagation();
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.finish_details_panel_resize(cx);
                        cx.stop_propagation();
                    }),
                )
                .when(drag.close, |overlay| {
                    overlay.child(super::sidebar_resize::collapse_hint(
                        false,
                        self.details_panel.width,
                        cx,
                    ))
                })
                .into_any_element()
        })
    }
}
