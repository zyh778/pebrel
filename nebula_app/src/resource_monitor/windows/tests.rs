use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::*;
use crate::resource_monitor::{NetworkRate, RemoteSampler};

/// 合成帧只给输入数据，校验仍经过生产 Windows 协议与共享差分计算。
fn frame(received: u64, transmitted: u64) -> Value {
    json!({
        "cpu_percent": 12.5,
        "memory": {"used": 4096, "total": 8192},
        "swap": {"used": 0, "total": 0},
        "network": [{"name": "网卡-1", "received": received, "transmitted": transmitted}],
        "disks": [{"mount": "C:\\", "used": 1024, "total": 4096}],
    })
}

/// 与 Windows Console 的 UTF-8、CRLF 一致，中文和值中的特殊字符不作二次解释。
fn wire(value: &Value) -> String {
    format!("{PREFIX}\r\n{value}\r\n")
}

/// 首帧 CPU 为 CIM 的实测值，网络仍需连续帧；切回 Linux 后不能沿用虚构 ticks。
#[test]
fn windows_frames_keep_real_cpu_capacity_and_network_deltas() {
    let mut sampler = RemoteSampler::default();
    let now = Instant::now();
    let first = sampler.sample(&wire(&frame(100, 200)), now).unwrap();
    assert_eq!(first.cpu_percent, Some(12.5));
    assert_eq!(first.memory, Usage { used: 4096, total: 8192 });
    assert_eq!(first.network, None);
    let second = sampler.sample(&wire(&frame(3100, 1200)), now + Duration::from_secs(2)).unwrap();
    assert_eq!(second.network, Some(NetworkRate { received: 1500.0, transmitted: 500.0 }));
    let mut reset = frame(0, 0);
    reset["cpu_percent"] = json!(0.0);
    let reset = sampler.sample(&wire(&reset), now + Duration::from_secs(3)).unwrap();
    assert_eq!(reset.cpu_percent, Some(0.0));
    assert_eq!(reset.network, None);
    let linux = sampler
        .sample(
            &super::super::tests::probe("cpu 100 0 100 800", 100, 200),
            now + Duration::from_secs(4),
        )
        .unwrap();
    assert_eq!(linux.cpu_percent, None, "Windows percentages cannot seed a Linux tick baseline");
}

/// 损坏或异常数据不覆盖上一帧的网络基线，也不能伪造零使用量。
#[test]
fn invalid_windows_frames_are_rejected_before_updating_baselines() {
    let mut invalid_frames = Vec::new();
    for (field, invalid) in [
        ("cpu_percent", json!(101.0)),
        ("cpu_percent", json!(-0.1)),
        ("cpu_percent", json!(null)),
        ("memory", json!({"used":1,"total":0})),
        ("swap", json!({"used":1,"total":0})),
        ("network", json!([{"name":"x","received":-1,"transmitted":2}])),
        (
            "network",
            json!([{"name":"x","received":1,"transmitted":2},{"name":"x","received":3,"transmitted":4}]),
        ),
        ("disks", json!([{"mount":"C:\\","used":5,"total":4}])),
        ("disks", json!([{"mount":"bad\npath","used":1,"total":4}])),
    ] {
        let mut value = frame(100, 200);
        value[field] = invalid;
        invalid_frames.push(wire(&value));
    }
    invalid_frames.extend([
        "PEBREL_RESOURCE_WINDOWS_V1\n{}".into(),
        format!("{PREFIX}\n{} trailing", frame(100, 200)),
        "x".repeat(1024 * 1024 + 1),
    ]);
    let now = Instant::now();
    let mut sampler = RemoteSampler::default();
    sampler.sample(&wire(&frame(100, 200)), now).unwrap();
    for text in invalid_frames {
        assert!(sampler.sample(&text, now).is_err());
    }
    let next = sampler.sample(&wire(&frame(2100, 4200)), now + Duration::from_secs(2)).unwrap();
    assert_eq!(next.network, Some(NetworkRate { received: 1000.0, transmitted: 2000.0 }));
}

/// 固定错误类别保留权限与暂时失败的差异；多余诊断输出仍作为协议损坏处理。
#[test]
fn windows_error_markers_are_not_reported_as_empty_or_zero_metrics() {
    let now = Instant::now();
    let mut sampler = RemoteSampler::default();
    assert_eq!(
        sampler.sample("PEBREL_RESOURCE_PERMISSION_DENIED\r\n", now),
        Err(SampleError::PermissionDenied)
    );
    assert!(matches!(
        sampler.sample("PEBREL_RESOURCE_QUERY_FAILED", now),
        Err(SampleError::Unavailable(_))
    ));
    assert!(sampler.sample(&format!("banner\n{}", wire(&frame(100, 200))), now).is_err());
    assert!(sampler.sample(&format!("\u{feff}{}", wire(&frame(100, 200))), now).is_ok());
}

/// 实际执行 Windows PowerShell 和指定 pwsh，验证本机 CIM/.NET 采集和文化设置。
#[cfg(windows)]
#[test]
fn native_windows_collectors_return_parseable_resources() {
    crate::ssh_session::runtime().unwrap().block_on(async {
        let mut shells = vec![std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
            .join("System32/WindowsPowerShell/v1.0/powershell.exe")];
        if let Some(pwsh) = std::env::var_os("PEBREL_TEST_POWERSHELL") { shells.push(pwsh.into()); }
        for shell in shells {
            let script = format!("[Threading.Thread]::CurrentThread.CurrentCulture = [Globalization.CultureInfo]::GetCultureInfo('fr-FR')\n{SCRIPT}");
            let mut command = tokio::process::Command::new(&shell);
            command.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-EncodedCommand",
                &crate::ssh_session::encode_powershell_script(&script)])
                .env_remove("PSModulePath")
                .creation_flags(crate::platform::process::CREATE_NO_WINDOW)
                .kill_on_drop(true);
            let started = Instant::now();
            let output = tokio::time::timeout(Duration::from_secs(20), command.output()).await.unwrap().unwrap();
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            let text = String::from_utf8(output.stdout).unwrap();
            let sample = RemoteSampler::default().sample(&text, Instant::now()).unwrap();
            assert!(sample.cpu_percent.is_some());
            assert!(sample.memory.total > 0 && sample.memory.used <= sample.memory.total);
            assert!(!sample.disks.is_empty());
            println!("native Windows resources ({:?}): {} ms, {} local volumes", shell.file_name().unwrap(), started.elapsed().as_millis(), sample.disks.len());
        }
    });
}

/// OpenSSH 默认 CMD 有命令行上限；真实中转必须能执行带长注释的采集模板。
#[cfg(windows)]
#[test]
fn native_cmd_transport_keeps_the_monitor_command_within_its_limit() {
    crate::ssh_session::runtime().unwrap().block_on(async {
        let script = format!("# {}\n{SCRIPT}", "传输注释".repeat(500));
        let command = super::super::remote_probe::windows_command(&script);
        assert!(command.len() < 8100, "leave space for the cmd.exe wrapper");
        let output = tokio::time::timeout(
            Duration::from_secs(20),
            tokio::process::Command::new(std::env::var_os("ComSpec").unwrap())
                .args(["/D", "/S", "/C", &command])
                .env_remove("PSModulePath")
                .creation_flags(crate::platform::process::CREATE_NO_WINDOW)
                .kill_on_drop(true)
                .output(),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let text = String::from_utf8(output.stdout).unwrap();
        let snapshot = RemoteSampler::default().sample(&text, Instant::now()).unwrap();
        assert!(snapshot.memory.total > 0);
    });
}
