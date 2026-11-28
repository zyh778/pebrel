//! Linux/Windows 远端只读采样：复用 SSH exec，不向交互终端写入探测命令。

use std::time::{Duration, Instant};

use super::{DiskUsage, NetworkCounters, NetworkDelta, SampleError, Snapshot, Usage, is_loopback};

const BUDGET: Duration = Duration::from_secs(3);
// Windows CIM 冷启动曾实测超过 11 秒；常规查询仍保持独立且较短的时限。
const WINDOWS_INITIAL_BUDGET: Duration = Duration::from_secs(15);
const WINDOWS_BUDGET: Duration = Duration::from_secs(5);
// 固定脚本不插入主机名或用户路径；df 只查询本地文件系统，避免阻塞于网络挂载。
const SCRIPT: &str = r#"LC_ALL=C
export LC_ALL
if [ ! -r /proc/stat ] || [ ! -r /proc/meminfo ]; then
    printf 'PEBREL_RESOURCE_UNSUPPORTED\n'
    exit 0
fi
printf 'PEBREL_RESOURCE_V1\n[cpu]\n'
head -n 1 /proc/stat
printf '[memory]\n'
cat /proc/meminfo
printf '[network]\n'
cat /proc/net/dev 2>/dev/null
printf '[disks]\n'
df -lkP -x tmpfs -x devtmpfs -x squashfs 2>/dev/null || true
"#;

/// CPU 总量不含 guest 两列，避免其重复计入 user/nice。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CpuTicks {
    total: u64,
    idle: u64,
}

/// Linux 采用累计 ticks，Windows CIM 已给出百分比；两者不能混用差分基线。
pub(super) enum CpuReading {
    Ticks(CpuTicks),
    Percent(f32),
}

/// 远端和本机一样以目标专属的连续采样计算速率。
#[derive(Default)]
pub(crate) struct RemoteSampler {
    cpu: Option<CpuTicks>,
    network: NetworkDelta,
    probe: super::remote_probe::Probe,
}

impl RemoteSampler {
    /// 协议不完整时整帧失败，不把缺少数据默认为零负载。
    pub fn sample(&mut self, text: &str, now: Instant) -> Result<Snapshot, SampleError> {
        let parsed = parse(text)?;
        let cpu_percent = match parsed.cpu {
            CpuReading::Percent(percent) => {
                self.cpu = None;
                Some(percent)
            },
            CpuReading::Ticks(current) => {
                let percent = self.cpu.and_then(|previous| {
                    let total = current.total.checked_sub(previous.total)?;
                    let idle = current.idle.checked_sub(previous.idle)?;
                    let busy = total.checked_sub(idle)?;
                    (total > 0).then(|| (busy as f64 / total as f64 * 100.0) as f32)
                });
                self.cpu = Some(current);
                percent
            },
        };
        Ok(Snapshot {
            cpu_percent,
            memory: parsed.memory,
            swap: parsed.swap,
            network: self.network.sample(now, parsed.network),
            disks: parsed.disks,
        })
    }

    /// 首次 Windows CIM 初始化采用独立限时；成功后缓存采集方式并恢复常规预算。
    pub async fn read(&mut self, destination: &str) -> Result<Snapshot, SampleError> {
        use super::remote_probe::{Error, Query};
        let text = self
            .probe
            .read(
                destination,
                Query {
                    unix: SCRIPT,
                    windows: super::windows::SCRIPT,
                    fallback_marker: "PEBREL_RESOURCE_UNSUPPORTED",
                    budget: BUDGET,
                    windows_budget: WINDOWS_BUDGET,
                    windows_initial_budget: WINDOWS_INITIAL_BUDGET,
                    limit: 1024 * 1024,
                },
            )
            .await
            .map_err(|error| match error {
                Error::TimedOut => SampleError::TimedOut,
                Error::Unavailable(message) => SampleError::Unavailable(message),
            })?;
        self.sample(&text, Instant::now())
    }
}

pub(super) struct Parsed {
    pub cpu: CpuReading,
    pub memory: Usage,
    pub swap: Usage,
    pub network: NetworkCounters,
    pub disks: Vec<DiskUsage>,
}

/// 数字、单位与溢出都校验，错误消息不携带远端整段输出。
fn invalid() -> SampleError {
    SampleError::Unavailable("incomplete or invalid resource probe output".into())
}

/// 有界文本协议允许某台主机缺少 df 或网卡数据，但 CPU/内存必须完整。
fn parse(text: &str) -> Result<Parsed, SampleError> {
    if text.len() > 1024 * 1024 {
        return Err(invalid());
    }
    let text = text.trim_start_matches('\u{feff}');
    if text.starts_with(super::windows::PREFIX) {
        return super::windows::parse(text);
    }
    match text.trim() {
        "PEBREL_RESOURCE_PERMISSION_DENIED" => return Err(SampleError::PermissionDenied),
        "PEBREL_RESOURCE_QUERY_FAILED" => {
            return Err(SampleError::Unavailable("Windows resource query failed".into()));
        },
        _ => {},
    }
    if text.trim() == "PEBREL_RESOURCE_UNSUPPORTED" {
        return Err(SampleError::Unsupported);
    }
    if text.len() > 1024 * 1024 || !text.starts_with("PEBREL_RESOURCE_V1\n[cpu]\n") {
        return Err(invalid());
    }
    let (_, text) = text.split_once("\n[cpu]\n").ok_or_else(invalid)?;
    let (cpu, text) = text.split_once("\n[memory]\n").ok_or_else(invalid)?;
    let (memory, text) = text.split_once("\n[network]\n").ok_or_else(invalid)?;
    let (network, disks) = text.split_once("\n[disks]\n").ok_or_else(invalid)?;
    let mut fields = cpu.split_whitespace();
    if fields.next() != Some("cpu") {
        return Err(invalid());
    }
    let ticks = fields
        .take(8)
        .map(|value| value.parse::<u64>().map_err(|_| invalid()))
        .collect::<Result<Vec<_>, _>>()?;
    if ticks.len() < 4 {
        return Err(invalid());
    }
    let total =
        ticks.iter().try_fold(0_u64, |sum, &value| sum.checked_add(value)).ok_or_else(invalid)?;
    let idle = ticks[3].checked_add(ticks.get(4).copied().unwrap_or(0)).ok_or_else(invalid)?;
    let mut values = std::collections::BTreeMap::new();
    for line in memory.lines() {
        let mut fields = line.split_whitespace();
        let Some(name) = fields.next() else { continue };
        if !matches!(name, "MemTotal:" | "MemAvailable:" | "SwapTotal:" | "SwapFree:") {
            continue;
        }
        let value = fields
            .next()
            .and_then(|value| value.parse::<u64>().ok())
            .and_then(|value| value.checked_mul(1024))
            .ok_or_else(invalid)?;
        if fields.next() != Some("kB") || values.insert(name, value).is_some() {
            return Err(invalid());
        }
    }
    let usage = |total, available| -> Result<Usage, SampleError> {
        let total = *values.get(total).ok_or_else(invalid)?;
        let available = *values.get(available).ok_or_else(invalid)?;
        let used = total.checked_sub(available).ok_or_else(invalid)?;
        Ok(Usage { used, total })
    };
    let memory = usage("MemTotal:", "MemAvailable:")?;
    if memory.total == 0 {
        return Err(invalid());
    }
    let swap = if values.contains_key("SwapTotal:") || values.contains_key("SwapFree:") {
        usage("SwapTotal:", "SwapFree:")?
    } else {
        Usage::default()
    };
    let mut counters = NetworkCounters::new();
    for line in network.lines() {
        let Some((name, data)) = line.split_once(':') else { continue };
        let name = name.trim();
        if is_loopback(name) {
            continue;
        }
        let fields = data.split_whitespace().collect::<Vec<_>>();
        if fields.len() < 16 || name.is_empty() {
            return Err(invalid());
        }
        let rx = fields[0].parse().map_err(|_| invalid())?;
        let tx = fields[8].parse().map_err(|_| invalid())?;
        if counters.insert(name.to_owned(), (rx, tx)).is_some() {
            return Err(invalid());
        }
    }
    let mut disk_rows = Vec::new();
    for line in disks.lines().filter(|line| !line.trim().is_empty()) {
        let mut fields = line.split_whitespace();
        if fields.next() == Some("Filesystem") {
            continue;
        }
        let total = fields
            .next()
            .and_then(|value| value.parse::<u64>().ok())
            .and_then(|value| value.checked_mul(1024))
            .ok_or_else(invalid)?;
        let _used =
            fields.next().and_then(|value| value.parse::<u64>().ok()).ok_or_else(invalid)?;
        let available = fields
            .next()
            .and_then(|value| value.parse::<u64>().ok())
            .and_then(|value| value.checked_mul(1024))
            .ok_or_else(invalid)?;
        fields.next().ok_or_else(invalid)?;
        let mount = fields.collect::<Vec<_>>().join(" ");
        let used = total.checked_sub(available).ok_or_else(invalid)?;
        if mount.is_empty() {
            return Err(invalid());
        }
        if total > 0 {
            disk_rows.push(DiskUsage { mount, usage: Usage { used, total } });
        }
    }
    disk_rows.sort_by(|left, right| left.mount.cmp(&right.mount));
    Ok(Parsed {
        cpu: CpuReading::Ticks(CpuTicks { total, idle }),
        memory,
        swap,
        network: counters,
        disks: disk_rows,
    })
}

#[cfg(test)]
pub(super) fn probe_script() -> &'static str {
    SCRIPT
}
