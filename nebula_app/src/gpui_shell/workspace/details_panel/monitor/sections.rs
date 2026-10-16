//! 监控分组的临时折叠状态和共用控件，不参与采样任务生命周期。

use super::*;

/// 资源分组固定，显卡按稳定 UUID 分组，不能把可变化的显示序号当身份。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Section {
    Cpu,
    Memory,
    Swap,
    Network,
    Disks,
    Gpu(String),
}

const RESOURCES: [Section; 5] =
    [Section::Cpu, Section::Memory, Section::Swap, Section::Network, Section::Disks];

impl Section {
    /// 控件身份只取稳定分组键，采样数值、显卡名称和显示序号变化不重建焦点。
    fn id(&self) -> gpui::SharedString {
        match self {
            Self::Cpu => "monitor-section-cpu".into(),
            Self::Memory => "monitor-section-memory".into(),
            Self::Swap => "monitor-section-swap".into(),
            Self::Network => "monitor-section-network".into(),
            Self::Disks => "monitor-section-disks".into(),
            Self::Gpu(uuid) => format!("monitor-section-gpu-{uuid}").into(),
        }
    }
}

impl MonitorPanel {
    /// 未操作的分组默认展开；数据快照清空不会改变该状态。
    pub(super) fn section_collapsed(&self, section: &Section) -> bool {
        self.collapsed_sections.contains(section)
    }

    /// 单组切换保持任务和历史不变，只增删一个界面分组键。
    fn toggle_section(&mut self, section: Section) {
        if !self.collapsed_sections.remove(&section) {
            self.collapsed_sections.insert(section);
        }
    }

    /// 批量操作只作用于当前入口；显卡只改变当前采样所列出的设备。
    fn set_all_sections(&mut self, collapsed: bool) {
        let sections = match self.kind {
            Some(Kind::Resources) => RESOURCES.to_vec(),
            Some(Kind::Gpu) => self
                .snapshot
                .as_ref()
                .and_then(Sample::devices)
                .unwrap_or_default()
                .iter()
                .map(|device| Section::Gpu(device.uuid.clone()))
                .collect(),
            None => return,
        };
        for section in sections {
            if collapsed {
                self.collapsed_sections.insert(section);
            } else {
                self.collapsed_sections.remove(&section);
            }
        }
        // 收起大量内容后从顶部展示结果，避免保留底部滚动位置造成空白错觉。
        self.scroll.set_offset(gpui::point(px(0.0), px(0.0)));
    }
}

impl NebulaWorkspace {
    /// 鼠标和键盘共享分组切换入口，不取消采样或清空最新数据。
    fn toggle_monitor_section(&mut self, section: Section, cx: &mut Context<Self>) {
        self.details_panel.monitor.toggle_section(section);
        cx.notify();
    }

    /// 整行标题为 32px 命中区，默认组件保留 hover、pressed 和键盘焦点样式。
    pub(super) fn render_monitor_section_header(
        &self,
        section: Section,
        label: gpui::SharedString,
        summary: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let collapsed = self.details_panel.monitor.section_collapsed(&section);
        let id = section.id();
        let selector = id.to_string();
        let click_section = section.clone();
        let focus = window
            .use_keyed_state(gpui::SharedString::from(format!("{id}-focus")), cx, |_, cx| {
                cx.focus_handle()
            })
            .read(cx)
            .clone()
            .tab_index(0)
            .tab_stop(true);
        let pointer_focus = focus.clone();
        let tooltip = label.clone();
        let hover = cx.theme().list_hover;
        let active = cx.theme().list_active;
        let ring = cx.theme().ring;
        h_flex()
            .id(id)
            .debug_selector(move || selector.clone())
            .track_focus(&focus)
            .role(gpui::Role::Button)
            .aria_label(label.clone())
            .aria_expanded(!collapsed)
            .w_full()
            .min_w_0()
            .h(px(32.0))
            .px_1()
            .gap_2()
            .items_center()
            .cursor_pointer()
            .rounded_md()
            .border_1()
            .border_color(gpui::transparent_black())
            .hover(move |row| row.bg(hover))
            .active(move |row| row.bg(active))
            .when(focus.is_focused(window), |row| row.border_color(ring))
            .tooltip(move |window, cx| {
                gpui_component::tooltip::Tooltip::new(tooltip.clone()).build(window, cx)
            })
            .child(
                Icon::new(if collapsed { IconName::ChevronRight } else { IconName::ChevronDown })
                    .size(px(14.0)),
            )
            .child(div().flex_1().min_w_0().truncate().child(label))
            .when_some(summary, |row, summary| {
                row.child(div().flex_shrink_0().text_size(px(13.0)).child(summary))
            })
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                gpui_component::GlobalState::suppress_text_selection(cx);
                window.focus(&pointer_focus, cx);
                cx.stop_propagation();
            })
            .on_click(cx.listener(move |view, _, _, cx| {
                view.toggle_monitor_section(click_section.clone(), cx)
            }))
            .on_key_down(cx.listener(move |view, event: &KeyDownEvent, _, cx| {
                if event.keystroke.modifiers == gpui::Modifiers::default()
                    && matches!(event.keystroke.key.as_str(), "enter" | "space")
                {
                    view.toggle_monitor_section(section.clone(), cx);
                    cx.stop_propagation();
                }
            }))
    }

    /// 批量按钮固定在滚动区外，长磁盘列表或多显卡场景始终能操作。
    pub(super) fn render_monitor_fold_actions(
        &self,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let language = crate::gpui_shell::config::ui_language(cx);
        let panel = &self.details_panel.monitor;
        let disabled = match panel.kind {
            Some(Kind::Resources) => panel.snapshot.as_ref().and_then(Sample::resources).is_none(),
            Some(Kind::Gpu) => panel
                .snapshot
                .as_ref()
                .and_then(Sample::devices)
                .is_none_or(|devices| devices.is_empty()),
            None => true,
        };
        let mut row = h_flex()
            .id("monitor-fold-actions")
            .debug_selector(|| "monitor-fold-actions".to_owned())
            .w_full()
            .flex_shrink_0()
            .gap_1();
        for (id, label, collapsed) in [
            ("monitor-collapse-all", Message::ResourceMonitorCollapseAll, true),
            ("monitor-expand-all", Message::ResourceMonitorExpandAll, false),
        ] {
            row = row.child(
                Button::new(id)
                    .debug_selector(move || id.to_owned())
                    .ghost()
                    .small()
                    .flex_1()
                    .min_w_0()
                    .px_1()
                    .disabled(disabled)
                    .label(language.text(label))
                    .tooltip(language.text(label))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.details_panel.monitor.set_all_sections(collapsed);
                        cx.notify();
                    }))
                    .on_key_down(cx.listener(move |view, event: &KeyDownEvent, _, cx| {
                        if !disabled
                            && event.keystroke.modifiers == gpui::Modifiers::default()
                            && matches!(event.keystroke.key.as_str(), "enter" | "space")
                        {
                            view.details_panel.monitor.set_all_sections(collapsed);
                            cx.notify();
                            cx.stop_propagation();
                        }
                    })),
            );
        }
        row
    }
}
