//! 本机采样仅刷新 CPU、内存、网卡和磁盘，不扫描进程列表。

use std::time::Instant;

use sysinfo::{Disks, Networks, System};

use super::{DiskUsage, NetworkDelta, Snapshot, Usage, is_loopback};

/// 在后台执行器创建并复用，避免渲染线程执行系统 I/O。
pub(crate) struct LocalSampler {
    system: System,
    networks: Networks,
    disks: Disks,
    network_delta: NetworkDelta,
    primed: bool,
}

impl LocalSampler {
    /// 初始快照只建立基线，CPU 与网络不会伪装成实测零值。
    pub fn new() -> Self {
        Self {
            system: System::new(),
            networks: Networks::new(),
            disks: Disks::new(),
            network_delta: NetworkDelta::default(),
            primed: false,
        }
    }

    /// 每次在后台刷新，挂载点和网卡热插拔也会反映到下一帧。
    pub fn sample(&mut self) -> Snapshot {
        self.system.refresh_cpu_usage();
        self.system.refresh_memory();
        self.networks.refresh_list();
        self.networks.refresh();
        self.disks.refresh_list();
        self.disks.refresh();
        let counters = self
            .networks
            .iter()
            .filter(|(name, _)| !is_loopback(name))
            .map(|(name, data)| (name.clone(), (data.total_received(), data.total_transmitted())))
            .collect();
        let network = self.network_delta.sample(Instant::now(), counters);
        let cpu = self.system.global_cpu_usage();
        let cpu_percent = (self.primed && cpu.is_finite()).then(|| cpu.clamp(0.0, 100.0));
        self.primed = true;
        let mut disks = self
            .disks
            .iter()
            .filter(|disk| {
                disk.total_space() > 0
                    && !matches!(
                        disk.file_system().to_str(),
                        Some("tmpfs" | "devtmpfs" | "squashfs")
                    )
            })
            .map(|disk| DiskUsage {
                mount: disk.mount_point().to_string_lossy().into_owned(),
                usage: Usage {
                    used: disk.total_space().saturating_sub(disk.available_space()),
                    total: disk.total_space(),
                },
            })
            .collect::<Vec<_>>();
        disks.sort_by(|left, right| left.mount.cmp(&right.mount));
        Snapshot {
            cpu_percent,
            memory: Usage { used: self.system.used_memory(), total: self.system.total_memory() },
            swap: Usage { used: self.system.used_swap(), total: self.system.total_swap() },
            network,
            disks,
        }
    }
}
