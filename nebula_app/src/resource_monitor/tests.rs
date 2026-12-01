use super::*;
use std::time::Duration;

/// 构造可控的 /proc 与 df 快照，覆盖数值口径而不依赖本机实时负载。
pub(super) fn probe(cpu: &str, rx: u64, tx: u64) -> String {
    format!(
        "PEBREL_RESOURCE_V1\n[cpu]\n{cpu}\n[memory]\nMemTotal: 1024 kB\nMemAvailable: 256 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB\n[network]\nlo: 999 0 0 0 0 0 0 0 999 0 0 0 0 0 0 0\neth0: {rx} 0 0 0 0 0 0 0 {tx} 0 0 0 0 0 0 0\n[disks]\nFilesystem 1024-blocks Used Available Capacity Mounted on\n/dev/test 1000 300 650 32% /data with spaces\n"
    )
}

/// guest 已计入 user/nice，采样不能重复累加；首次与交换未启用保留语义。
#[test]
fn remote_usage_and_rates_use_two_snapshots_and_elapsed_time() {
    let mut sampler = RemoteSampler::default();
    let now = Instant::now();
    let first = sampler.sample(&probe("cpu 100 0 100 800 0 0 0 0 50 0", 100, 200), now).unwrap();
    assert_eq!(first.cpu_percent, None);
    assert_eq!(first.network, None);
    assert_eq!(first.memory, Usage { used: 768 * 1024, total: 1024 * 1024 });
    assert_eq!(first.swap.fraction(), 0.0);
    assert_eq!(first.disks[0].mount, "/data with spaces");
    assert_eq!(first.disks[0].usage, Usage { used: 350 * 1024, total: 1000 * 1024 });
    let second = sampler
        .sample(&probe("cpu 150 0 150 900 0 0 0 0 80 0", 3100, 1200), now + Duration::from_secs(2))
        .unwrap();
    assert_eq!(second.cpu_percent, Some(50.0));
    assert_eq!(second.network, Some(NetworkRate { received: 1500.0, transmitted: 500.0 }));
}

/// 不同目标各持有自己的差分器；重启后的计数器不能产生巨大的虚假峰值。
#[test]
fn counter_reset_and_new_remote_start_with_missing_rates() {
    let now = Instant::now();
    let mut sampler = RemoteSampler::default();
    sampler.sample(&probe("cpu 100 0 100 800", 5000, 9000), now).unwrap();
    let reset = sampler.sample(&probe("cpu 1 0 1 8", 5, 9), now + Duration::from_secs(2)).unwrap();
    assert_eq!(reset.cpu_percent, None);
    assert_eq!(reset.network, None);
    // 分项计数回退但总计上升时，不能用饱和减法伪装成健康的零占用。
    let mixed_reset =
        sampler.sample(&probe("cpu 0 0 0 20", 10, 18), now + Duration::from_secs(4)).unwrap();
    assert_eq!(mixed_reset.cpu_percent, None);
    let another =
        RemoteSampler::default().sample(&probe("cpu 1000 0 1000 8000", 99999, 99999), now).unwrap();
    assert_eq!(another.cpu_percent, None);
    assert_eq!(another.network, None);
}

/// 一张网卡移除或新增，不应让其他正常网卡的计数被抵消或累计为新流量。
#[test]
fn interface_changes_preserve_only_comparable_counters() {
    let now = Instant::now();
    let mut delta = NetworkDelta::default();
    delta.sample(now, BTreeMap::from([("eth0".into(), (100, 100)), ("old".into(), (9000, 9000))]));
    let result = delta.sample(
        now + Duration::from_secs(2),
        BTreeMap::from([("eth0".into(), (300, 200)), ("new".into(), (100000, 100000))]),
    );
    assert_eq!(result, Some(NetworkRate { received: 100.0, transmitted: 50.0 }));
}

/// 缺失、异常单位、负数、溢出与错误帧必须显式失败，不显示为健康的零值。
#[test]
fn invalid_remote_frames_are_rejected_without_replacing_the_baseline() {
    let valid = probe("cpu 100 0 100 800", 100, 200);
    for bad in [
        String::new(),
        valid.replace("PEBREL_RESOURCE_V1", "wrong"),
        valid.replace("MemAvailable: 256 kB\n", ""),
        valid.replace("MemAvailable: 256 kB", "MemAvailable: 2048 kB"),
        valid.replace("MemTotal: 1024 kB", "MemTotal: -1 kB"),
        valid.replace("MemTotal: 1024 kB", "MemTotal: 1024 MB"),
        valid.replace("MemTotal: 1024 kB", "MemTotal: 18446744073709551615 kB"),
        valid.replace("cpu 100 0 100 800", "cpu invalid"),
        valid.replace("cpu 100 0 100 800", "cpu 18446744073709551615 1 1 1"),
        valid.replace("/dev/test 1000 300 650", "/dev/test 1000 300 2000"),
    ] {
        assert!(RemoteSampler::default().sample(&bad, Instant::now()).is_err());
    }
    assert_eq!(
        RemoteSampler::default().sample("PEBREL_RESOURCE_UNSUPPORTED\n", Instant::now()),
        Err(SampleError::Unsupported)
    );
}

/// 字节单位和极端比例有界，未知值不会进入图表布局。
#[test]
fn formatting_and_zero_capacities_are_bounded() {
    assert_eq!(format_bytes(1024.0), "1.0 KiB");
    assert_eq!(format_bytes(1024.0_f64.powi(3)), "1.0 GiB");
    assert_eq!(format_bytes(f64::NAN), "0 B");
    assert_eq!(Usage::default().fraction(), 0.0);
    assert_eq!(Usage { used: 99, total: 10 }.fraction(), 1.0);
}

/// 原始探测脚本在本机只读运行，保证协议与真实 /proc、df 输出兼容。
#[cfg(target_os = "linux")]
#[test]
fn linux_probe_script_matches_live_proc_and_disk_output() {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut process =
        Command::new("sh").arg("-s").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    process.stdin.take().unwrap().write_all(remote::probe_script().as_bytes()).unwrap();
    let output = process.wait_with_output().unwrap();
    assert!(output.status.success());
    let snapshot = RemoteSampler::default()
        .sample(std::str::from_utf8(&output.stdout).unwrap(), Instant::now())
        .unwrap();
    assert!(snapshot.memory.total > 0);
    assert!(snapshot.memory.used <= snapshot.memory.total);
    assert!(snapshot.disks.iter().any(|disk| disk.mount == "/"));
}

/// 实际本机采集不枚举进程，首次快照只提供容量并建立速率基线。
#[test]
fn local_sampler_returns_real_memory_and_missing_initial_rates() {
    let first = LocalSampler::new().sample();
    assert!(first.memory.total > 0);
    assert_eq!(first.cpu_percent, None);
    assert_eq!(first.network, None);
}
