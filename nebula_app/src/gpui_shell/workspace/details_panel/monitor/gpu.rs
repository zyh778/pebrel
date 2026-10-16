//! GPU 卡片按设备逐一展示，历史曲线只使用相同 UUID 的已完成采样。

use super::view::{capacity_row, metric_header, sparkline};
use super::*;
use crate::resource_monitor::Usage;

impl NebulaWorkspace {
    /// 多卡逐张展示且容许部分传感器缺测，不合并成会掩盖单卡满载的平均值。
    pub(super) fn render_gpu_metrics(&self, cx: &App) -> gpui::Div {
        let language = crate::gpui_shell::config::ui_language(cx);
        let panel = &self.details_panel.monitor;
        let muted = cx.theme().muted_foreground;
        let primary = cx.theme().primary;
        let track = cx.theme().muted;
        let devices = panel.snapshot.as_ref().and_then(Sample::devices).unwrap_or_default();
        let mut body = v_flex().w_full().gap_4();
        if devices.is_empty() {
            return body
                .child(div().text_color(muted).child(language.text(Message::GpuMonitorNoDevices)));
        }
        for device in devices {
            let utilization = device
                .utilization
                .map(|value| format!("{value:.0}%"))
                .unwrap_or_else(|| "—".into());
            let temperature = device
                .temperature
                .map(|value| format!("{value:.0} °C"))
                .unwrap_or_else(|| "—".into());
            let power = match (device.power, device.power_limit) {
                (Some(used), Some(limit)) => format!("{used:.1} / {limit:.0} W"),
                (Some(used), None) => format!("{used:.1} W"),
                _ => "—".into(),
            };
            let history = panel
                .history
                .iter()
                .map(|sample| {
                    let utilization = sample
                        .devices()
                        .and_then(|devices| {
                            devices.iter().find(|previous| previous.uuid == device.uuid)
                        })
                        .and_then(|device| device.utilization)
                        .map(f64::from);
                    [utilization, None]
                })
                .collect();
            let empty = Usage::default();
            body = body.child(
                v_flex()
                    .id(gpui::SharedString::from(format!("gpu-card-{}", device.uuid)))
                    .debug_selector(|| "gpu-monitor-card".to_owned())
                    .w_full()
                    .flex_shrink_0()
                    .gap_2()
                    .pb_3()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(language.format(
                        Message::GpuMonitorDevice,
                        &[("index", &device.index.to_string())],
                    )))
                    .child(div().w_full().truncate().text_color(muted).child(device.name.clone()))
                    .child(metric_header(
                        language.text(Message::GpuMonitorUtilization),
                        utilization,
                        muted,
                    ))
                    .child(sparkline(
                        "gpu-monitor-utilization-history",
                        history,
                        [primary, primary],
                        Some(100.0),
                        track,
                    ))
                    .child(capacity_row(
                        language.text(Message::GpuMonitorMemory),
                        device.memory.as_ref().unwrap_or(&empty),
                        device.memory.is_some(),
                        false,
                        primary,
                        track,
                        muted,
                    ))
                    .child(metric_header(
                        language.text(Message::GpuMonitorTemperature),
                        temperature,
                        muted,
                    ))
                    .child(metric_header(language.text(Message::GpuMonitorPower), power, muted)),
            );
        }
        body.child(
            div()
                .text_size(px(11.0))
                .text_color(muted)
                .child(language.text(Message::ResourceMonitorRefreshInterval)),
        )
    }
}
