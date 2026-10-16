//! 右侧资源监控的指标视图与监控共有的主机、状态和滚动区域。

use super::*;
use crate::gpui_shell::prelude::*;
use crate::i18n::Message;
use crate::resource_monitor::{Usage, format_bytes};

impl NebulaWorkspace {
    /// 主机身份固定在滚动区外，切换资源/GPU 入口沿用同一可取消任务。
    pub(in crate::gpui_shell::workspace) fn render_monitor(
        &self,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let language = crate::gpui_shell::config::ui_language(cx);
        let panel = &self.details_panel.monitor;
        let host = match panel.target.as_ref() {
            Some(Target::Remote { destination, .. }) => destination.clone(),
            _ => language.text(Message::ResourceMonitorLocalMachine).to_owned(),
        };
        let muted = cx.theme().muted_foreground;
        let mut body = v_flex()
            .id("monitor-body")
            .debug_selector(|| "monitor-body".to_owned())
            .w_full()
            .flex_1()
            .min_h_0()
            .pb_3()
            .gap_3()
            .overflow_y_scroll()
            .track_scroll(&panel.scroll);
        let status = if matches!(panel.target, Some(Target::Remote { ready: false, .. })) {
            Some(Message::ResourceMonitorWaitingConnection)
        } else if let Some(error) = &panel.error {
            Some(match error {
                Error::Resources(SampleError::Unsupported) => Message::ResourceMonitorUnsupported,
                Error::Resources(_) => Message::ResourceMonitorUnavailable,
                Error::Gpu(gpu_probe::Error::MissingTool) => Message::GpuMonitorMissingTool,
                Error::Gpu(gpu_probe::Error::TimedOut) => Message::GpuMonitorTimedOut,
                Error::Gpu(_) => Message::GpuMonitorUnavailable,
            })
        } else if panel.snapshot.is_none() {
            Some(Message::ResourceMonitorLoading)
        } else {
            None
        };
        if let Some(status) = status {
            body = body.child(div().text_color(muted).child(language.text(status)));
            if panel.error.is_some() {
                body = body.child(
                    Button::new("monitor-retry")
                        .debug_selector(|| "monitor-retry".to_owned())
                        .ghost()
                        .small()
                        .label(language.text(Message::ResourceMonitorRetry))
                        .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                            if event.keystroke.modifiers == gpui::Modifiers::default()
                                && matches!(event.keystroke.key.as_str(), "enter" | "space")
                            {
                                this.details_panel.monitor.cancel();
                                cx.notify();
                                cx.stop_propagation();
                            }
                        }))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.details_panel.monitor.cancel();
                            cx.notify();
                        })),
                );
            }
        } else {
            body = body.child(match panel.kind {
                Some(Kind::Gpu) => self.render_gpu_metrics(cx),
                _ => self.render_resource_metrics(cx),
            });
        }
        v_flex()
            .id("resource-monitor")
            .debug_selector(|| "resource-monitor".to_owned())
            .size_full()
            .min_h_0()
            .px_3()
            .gap_3()
            .text_size(px(13.0))
            .text_color(cx.theme().foreground)
            .child(
                div()
                    .id("resource-monitor-host")
                    .debug_selector(|| "resource-monitor-host".to_owned())
                    .w_full()
                    .flex_shrink_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(host),
            )
            .child(body)
            .into_any_element()
    }

    /// 容量与历史均只读已完成采样，渲染不调用系统接口。
    fn render_resource_metrics(&self, cx: &App) -> gpui::Div {
        let language = crate::gpui_shell::config::ui_language(cx);
        let panel = &self.details_panel.monitor;
        let muted = cx.theme().muted_foreground;
        let primary = cx.theme().primary;
        let success = cx.theme().success;
        let track = cx.theme().muted;
        let font = 15.0;
        let mut body = v_flex().w_full().gap_3();
        let empty = Snapshot::default();
        let snapshot = panel.snapshot.as_ref().and_then(Sample::resources).unwrap_or(&empty);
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
                        .filter_map(Sample::resources)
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
                        .filter_map(Sample::resources)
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
        body
    }
}

/// 标签和数值各占明确的弹性槽位，长挂载路径不会把数值推出窄侧栏。
pub(super) fn metric_header(label: &str, value: String, muted: gpui::Hsla) -> gpui::Div {
    h_flex()
        .w_full()
        .items_center()
        .gap_1()
        .child(div().flex_1().min_w(px(0.0)).truncate().text_color(muted).child(label.to_owned()))
        .child(div().flex_shrink_0().child(value))
}

/// 交换未启用与首次缺测分别显示；所有容量条由统一的有界比例驱动。
pub(super) fn capacity_row(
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
pub(super) fn sparkline(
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
