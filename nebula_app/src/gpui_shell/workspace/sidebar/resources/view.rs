//! 资源监控的紧凑侧栏视图；所有数字来自已完成的采样帧。

use super::*;
use crate::gpui_shell::prelude::*;
use crate::i18n::Message;
use crate::resource_monitor::{Usage, format_bytes};

impl NebulaWorkspace {
    /// 监控区位于标签列表下方，可折叠且内容独立滚动，不挤出窗口边界。
    pub(in crate::gpui_shell::workspace) fn render_resource_monitor(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let language = crate::gpui_shell::config::ui_language(cx);
        let panel = &self.sidebar_sections.resources;
        let muted = cx.theme().muted_foreground;
        let foreground = cx.theme().foreground;
        let border = cx.theme().border;
        let primary = cx.theme().primary;
        let success = cx.theme().success;
        let track = cx.theme().muted;
        let font = cx
            .try_global::<crate::gpui_shell::config::Settings>()
            .map(|settings| settings.ui_font_size_px)
            .unwrap_or(15.0);
        let host = match panel.target.as_ref() {
            Some(Target::Remote { destination, .. }) => destination.clone(),
            _ => language.text(Message::ResourceMonitorLocalMachine).to_owned(),
        };
        let waiting = matches!(panel.target, Some(Target::Remote { ready: false, .. }));
        let focus = window
            .use_keyed_state("resource-monitor-focus", cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone()
            .tab_index(0);
        let pointer_focus = focus.clone();
        let hover = cx.theme().list_hover;
        let active = cx.theme().list_active;
        let ring = cx.theme().ring;
        // 与标签分区同样使用整行命中区，但单独持有可导航焦点与键盘激活路径。
        let title = h_flex()
            .id("resource-monitor-header")
            .debug_selector(|| "resource-monitor-header".to_owned())
            .track_focus(&focus)
            .role(gpui::Role::Button)
            .aria_label(language.text(Message::ResourceMonitorTitle))
            .w_full()
            .h(px(32.0))
            .flex_shrink_0()
            .px_2()
            .gap_2()
            .items_center()
            .rounded_md()
            .border_1()
            .border_color(gpui::transparent_black())
            .text_size(px(font * 0.82))
            .text_color(muted)
            .cursor_pointer()
            .hover(move |row| row.bg(hover))
            .active(move |row| row.bg(active))
            .when(focus.is_focused(window), |row| row.border_color(ring))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                window.focus(&pointer_focus, cx);
                cx.stop_propagation();
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.toggle_resource_monitor(cx);
                cx.stop_propagation();
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.modifiers == gpui::Modifiers::default()
                    && matches!(event.keystroke.key.as_str(), "enter" | "space")
                {
                    this.toggle_resource_monitor(cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                Icon::new(if panel.expanded {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .xsmall(),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .child(language.text(Message::ResourceMonitorTitle)),
            );
        let mut frame = v_flex()
            .id("resource-monitor")
            .debug_selector(|| "resource-monitor".to_owned())
            .w_full()
            .max_h(relative(0.72))
            .flex_shrink_0()
            .min_h(px(32.0))
            .border_t_1()
            .border_color(border)
            .child(title);
        if !panel.expanded {
            return frame.into_any_element();
        }
        // 主机身份固定在滚动区外，查看磁盘底部时仍能辨认数据归属。
        frame = frame.child(
            div()
                .id("resource-monitor-host")
                .debug_selector(|| "resource-monitor-host".to_owned())
                .w_full()
                .px_1()
                .mb_2()
                .flex_shrink_0()
                .truncate()
                .text_size(px(font * 0.8))
                .text_color(foreground)
                .font_weight(FontWeight::MEDIUM)
                .child(host),
        );
        let mut body = v_flex()
            .id("resource-monitor-body")
            .debug_selector(|| "resource-monitor-body".to_owned())
            .w_full()
            .min_h(px(0.0))
            .px_1()
            .pb_2()
            .gap_2()
            .text_size(px(font * 0.8))
            .text_color(foreground)
            .overflow_y_scroll()
            .track_scroll(&panel.scroll);
        if waiting {
            return frame
                .child(
                    body.child(
                        div()
                            .text_color(muted)
                            .child(language.text(Message::ResourceMonitorWaitingConnection)),
                    ),
                )
                .into_any_element();
        }
        if let Some(error) = panel.error.as_ref() {
            let label = if *error == SampleError::Unsupported {
                Message::ResourceMonitorUnsupported
            } else {
                Message::ResourceMonitorUnavailable
            };
            body = body
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    if event.keystroke.modifiers == gpui::Modifiers::default()
                        && matches!(event.keystroke.key.as_str(), "enter" | "space")
                    {
                        this.sidebar_sections.resources.cancel();
                        cx.notify();
                        cx.stop_propagation();
                    }
                }))
                .child(
                    div()
                        .id("resource-monitor-error")
                        .text_color(muted)
                        .child(language.text(label)),
                )
                .child(
                    Button::new("resource-monitor-retry")
                        .ghost()
                        .small()
                        .label(language.text(Message::ResourceMonitorRetry))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.sidebar_sections.resources.cancel();
                            cx.notify();
                        })),
                );
            return frame.child(body).into_any_element();
        }
        let empty = Snapshot::default();
        let snapshot = panel.snapshot.as_ref().unwrap_or(&empty);
        let cpu = snapshot
            .cpu_percent
            .map(|value| format!("{value:.0}%"))
            .unwrap_or_else(|| "—".to_owned());
        body = body.child(
            v_flex()
                .flex_shrink_0()
                .gap_1()
                .child(metric_header(language.text(Message::ResourceMonitorCpu), cpu, muted))
                .child(sparkline(
                    "resource-monitor-cpu-history",
                    panel
                        .history
                        .iter()
                        .map(|sample| [sample.cpu_percent.map(f64::from), None])
                        .collect(),
                    [primary, success],
                    Some(100.0),
                    track,
                )),
        );
        body = body
            .child(capacity_row(
                language.text(Message::ResourceMonitorMemory),
                &snapshot.memory,
                panel.snapshot.is_some(),
                false,
                primary,
                track,
                muted,
            ))
            .child(capacity_row(
                language.text(if panel.snapshot.is_some() && snapshot.swap.total == 0 {
                    Message::ResourceMonitorSwapDisabled
                } else {
                    Message::ResourceMonitorSwap
                }),
                &snapshot.swap,
                panel.snapshot.is_some(),
                true,
                primary,
                track,
                muted,
            ));
        let (upload, download) = snapshot
            .network
            .map(|rate| {
                (
                    format!("{}/s", format_bytes(rate.transmitted)),
                    format!("{}/s", format_bytes(rate.received)),
                )
            })
            .unwrap_or_else(|| ("—".to_owned(), "—".to_owned()));
        body = body.child(
            v_flex()
                .flex_shrink_0()
                .gap_1()
                .child(
                    div().text_color(muted).child(language.text(Message::ResourceMonitorNetwork)),
                )
                .child(metric_header(
                    language.text(Message::ResourceMonitorUpload),
                    upload,
                    success,
                ))
                .child(metric_header(
                    language.text(Message::ResourceMonitorDownload),
                    download,
                    primary,
                ))
                .child(sparkline(
                    "resource-monitor-network-history",
                    panel
                        .history
                        .iter()
                        .map(|sample| {
                            [
                                sample.network.map(|rate| rate.transmitted),
                                sample.network.map(|rate| rate.received),
                            ]
                        })
                        .collect(),
                    [success, primary],
                    None,
                    track,
                )),
        );
        let mut disks = v_flex()
            .flex_shrink_0()
            .gap_2()
            .child(div().text_color(muted).child(language.text(Message::ResourceMonitorDisks)));
        if snapshot.disks.is_empty() {
            disks = disks.child(div().text_color(muted).child(language.text(
                if panel.snapshot.is_some() {
                    Message::ResourceMonitorNoDisks
                } else {
                    Message::ResourceMonitorLoading
                },
            )));
        } else {
            for disk in &snapshot.disks {
                disks = disks.child(capacity_row(
                    &disk.mount,
                    &disk.usage,
                    true,
                    false,
                    primary,
                    track,
                    muted,
                ));
            }
        }
        body = body.child(disks).child(
            div().flex_shrink_0().text_size(px(font * 0.72)).text_color(muted).child(
                language.text(if panel.snapshot.is_some() {
                    Message::ResourceMonitorRefreshInterval
                } else {
                    Message::ResourceMonitorLoading
                }),
            ),
        );
        frame = frame.child(body);
        frame.into_any_element()
    }
}

/// 标签和数值各占明确的弹性槽位，长挂载路径不会把数值推出窄侧栏。
fn metric_header(label: &str, value: String, muted: gpui::Hsla) -> gpui::Div {
    h_flex()
        .w_full()
        .items_center()
        .gap_1()
        .child(div().flex_1().min_w(px(0.0)).truncate().text_color(muted).child(label.to_owned()))
        .child(div().flex_shrink_0().child(value))
}

/// 交换未启用与首次缺测分别显示；所有容量条由统一的有界比例驱动。
fn capacity_row(
    label: &str,
    usage: &Usage,
    available: bool,
    swap: bool,
    color: gpui::Hsla,
    track: gpui::Hsla,
    muted: gpui::Hsla,
) -> gpui::Div {
    let percent = if available && usage.total > 0 {
        format!("{:.0}%", usage.fraction() * 100.0)
    } else {
        "—".to_owned()
    };
    let detail = if available && usage.total > 0 {
        format!("{} / {}", format_bytes(usage.used as f64), format_bytes(usage.total as f64))
    } else if available && swap {
        // 无交换时使用明确的 0 B，避免伪造百分比或执行额外系统查询。
        format_bytes(0.0)
    } else {
        "—".to_owned()
    };
    v_flex()
        .w_full()
        .flex_shrink_0()
        .gap_1()
        .child(metric_header(label, percent, muted))
        .child(
            div()
                .w_full()
                .h(px(3.0))
                .rounded_full()
                .bg(track)
                .overflow_hidden()
                .child(div().h_full().w(relative(usage.fraction())).bg(color)),
        )
        .child(div().text_color(muted).child(detail))
}

/// 历史仅保留 60 帧；缺测断开折线，网络自动缩放而 CPU 固定为百分比。
fn sparkline(
    id: &'static str,
    values: Vec<[Option<f64>; 2]>,
    colors: [gpui::Hsla; 2],
    maximum: Option<f64>,
    track: gpui::Hsla,
) -> gpui::Stateful<gpui::Div> {
    let ceiling = maximum
        .unwrap_or_else(|| {
            values
                .iter()
                .flatten()
                .flatten()
                .copied()
                .filter(|value| value.is_finite())
                .fold(1.0_f64, f64::max)
        })
        .max(1.0);
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .w_full()
        .h(px(28.0))
        .border_b_1()
        .border_color(track)
        .child(
            canvas(
                move |_, _, _| (),
                move |bounds, _, window, _| {
                    if values.len() < 2 {
                        return;
                    }
                    let width = f32::from(bounds.size.width).max(1.0);
                    let height = f32::from(bounds.size.height).max(1.0);
                    for series in 0..2 {
                        let mut path = gpui::PathBuilder::stroke(px(1.35));
                        let mut connected = false;
                        for (index, value) in values.iter().enumerate() {
                            let Some(value) = value[series].filter(|value| value.is_finite())
                            else {
                                connected = false;
                                continue;
                            };
                            let position = gpui::point(
                                bounds.left()
                                    + px(index as f32 / (values.len() - 1) as f32 * width),
                                bounds.bottom()
                                    - px((value / ceiling).clamp(0.0, 1.0) as f32 * height),
                            );
                            if connected {
                                path.line_to(position);
                            } else {
                                path.move_to(position);
                            }
                            connected = true;
                        }
                        if let Ok(path) = path.build() {
                            window.paint_path(path, colors[series]);
                        }
                    }
                },
            )
            .size_full(),
        )
}
