//! Windows CIM/.NET 输出解码；所有数值先校验，再交给共享采样和图表模型。

use serde::Deserialize;

use super::remote::{CpuReading, Parsed};
use super::{DiskUsage, NetworkCounters, SampleError, Usage};

pub(super) const SCRIPT: &str = include_str!("windows.ps1");
pub(super) const PREFIX: &str = "PEBREL_RESOURCE_WINDOWS_V1";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame {
    cpu_percent: f32,
    memory: Capacity,
    swap: Capacity,
    network: Vec<Interface>,
    disks: Vec<Disk>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Capacity {
    used: u64,
    total: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Interface {
    name: String,
    received: u64,
    transmitted: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Disk {
    mount: String,
    used: u64,
    total: u64,
}

/// Windows CRLF 和 UTF-8 BOM 仅在协议边界归一化，不放宽字段或容量约束。
pub(super) fn parse(text: &str) -> Result<Parsed, SampleError> {
    if text.len() > 1024 * 1024 {
        return Err(invalid());
    }
    let text = text.trim_start_matches('\u{feff}');
    let (prefix, json) = text.split_once('\n').ok_or_else(invalid)?;
    if prefix.trim_end_matches('\r') != PREFIX {
        return Err(invalid());
    }
    let frame: Frame = serde_json::from_str(json).map_err(|_| invalid())?;
    if !frame.cpu_percent.is_finite()
        || !(0.0..=100.0).contains(&frame.cpu_percent)
        || frame.memory.total == 0
        || frame.network.len() > 4096
        || frame.disks.len() > 4096
    {
        return Err(invalid());
    }
    let memory = frame.memory.usage()?;
    let swap = frame.swap.usage()?;
    let mut network = NetworkCounters::new();
    for item in frame.network {
        if item.name.is_empty()
            || item.name.len() > 1024
            || item.name.chars().any(char::is_control)
            || network.insert(item.name, (item.received, item.transmitted)).is_some()
        {
            return Err(invalid());
        }
    }
    let mut disks = std::collections::BTreeMap::new();
    for item in frame.disks {
        let usage = Capacity { used: item.used, total: item.total }.usage()?;
        if item.mount.is_empty()
            || item.mount.len() > 32 * 1024
            || item.mount.chars().any(char::is_control)
            || usage.total == 0
            || disks.insert(item.mount, usage).is_some()
        {
            return Err(invalid());
        }
    }
    Ok(Parsed {
        cpu: CpuReading::Percent(frame.cpu_percent),
        memory,
        swap,
        network,
        disks: disks.into_iter().map(|(mount, usage)| DiskUsage { mount, usage }).collect(),
    })
}

impl Capacity {
    /// 已用不能超过总量；零容量仅用于真实未启用的页面文件。
    fn usage(self) -> Result<Usage, SampleError> {
        if self.used > self.total {
            return Err(invalid());
        }
        Ok(Usage { used: self.used, total: self.total })
    }
}

/// 解析失败与真正的零使用量保持分离。
fn invalid() -> SampleError {
    SampleError::Unavailable("invalid Windows resource response".into())
}

#[cfg(test)]
mod tests;
