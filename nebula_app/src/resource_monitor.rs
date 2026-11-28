//! 资源监控的数据与差分计算；平台采集不依赖窗口、终端网格或持久化设置。

pub(crate) mod gpu;
mod local;
mod remote;
mod remote_probe;
mod windows;

use std::collections::BTreeMap;
use std::time::Instant;

pub(crate) use local::LocalSampler;
pub(crate) use remote::RemoteSampler;

/// 所有容量统一使用字节，零总量表示该资源未启用或不可用。
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Usage {
    pub used: u64,
    pub total: u64,
}

impl Usage {
    /// 进度条始终有界，交换空间未启用时不产生除零或 NaN。
    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            (self.used as f64 / self.total as f64).clamp(0.0, 1.0) as f32
        }
    }
}

/// 一个文件系统的容量，不把挂载路径用于任何命令或文件操作。
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DiskUsage {
    pub mount: String,
    pub usage: Usage,
}

/// 网速以字节每秒表示；首次采样或计数器重置时保留缺测状态。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct NetworkRate {
    pub received: f64,
    pub transmitted: f64,
}

/// UI 的完整采样帧；缺测与实测零负载分别表达。
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Snapshot {
    pub cpu_percent: Option<f32>,
    pub memory: Usage,
    pub swap: Usage,
    pub network: Option<NetworkRate>,
    pub disks: Vec<DiskUsage>,
}

/// 不支持远端协议与一次采集失败使用不同的 UI 状态。
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SampleError {
    Unsupported,
    PermissionDenied,
    TimedOut,
    Unavailable(String),
}

impl std::fmt::Display for SampleError {
    /// 错误只携带诊断原因，不回显远端完整输出。
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported => {
                f.write_str("resource monitoring requires Linux /proc or Windows PowerShell/CIM")
            },
            Self::PermissionDenied => {
                f.write_str("permission denied while querying remote resource counters")
            },
            Self::TimedOut => f.write_str("resource probe timed out"),
            Self::Unavailable(message) => f.write_str(message),
        }
    }
}

pub(super) type NetworkCounters = BTreeMap<String, (u64, u64)>;

/// 按网卡分别求差，新增、移除或重置一张网卡不会污染其他网卡的速率。
#[derive(Default)]
pub(super) struct NetworkDelta {
    previous: Option<(Instant, NetworkCounters)>,
}

impl NetworkDelta {
    /// 使用实际间隔计算速率；暂停后由采样器所有者重新建立基线。
    pub fn sample(&mut self, now: Instant, counters: NetworkCounters) -> Option<NetworkRate> {
        let previous = self.previous.replace((now, counters));
        let (previous_at, previous) = previous?;
        let elapsed = now.checked_duration_since(previous_at)?.as_secs_f64();
        if elapsed <= 0.0 {
            return None;
        }
        let current = &self.previous.as_ref()?.1;
        let mut matched = false;
        let mut rate = NetworkRate::default();
        for (name, &(rx, tx)) in current {
            let Some(&(old_rx, old_tx)) = previous.get(name) else { continue };
            let (Some(rx), Some(tx)) = (rx.checked_sub(old_rx), tx.checked_sub(old_tx)) else {
                continue;
            };
            matched = true;
            rate.received += rx as f64 / elapsed;
            rate.transmitted += tx as f64 / elapsed;
        }
        matched.then_some(rate)
    }
}

/// 本机与远端使用同一回环过滤口径，其余接口按计数合计。
pub(super) fn is_loopback(name: &str) -> bool {
    matches!(name, "lo" | "lo0") || name.starts_with("Loopback")
}

/// 窄侧栏容量统一使用二进制单位，避免把 GiB 标成 GB。
pub(crate) fn format_bytes(bytes: f64) -> String {
    let mut value = if bytes.is_finite() { bytes.max(0.0) } else { 0.0 };
    let units = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < units.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{value:.0} {}", units[unit])
    } else {
        format!("{value:.1} {}", units[unit])
    }
}

#[cfg(test)]
mod tests;
